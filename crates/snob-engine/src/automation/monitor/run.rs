//! One run of the monitor: the accounts it covers, each read as its viewer,
//! and the things that happen once around them.
//!
//! Both modes come through here — scheduled on a timer and `once` by hand — so
//! The rule that the queue is drained once per run, after every account,
//! (docs/engine.md, "The monitor") is one rule in one place rather than two
//! copies that drift.

use crate::store::db::{Store, deliveries, shared::Shared};
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::registry::Registry;
use crate::store::secrets::SecretStore;
use anyhow::Result;
use snob_core::model::{ListKind, printable};
use snob_core::{Epoch, Pk};
use snob_ig::pace::CancelToken;

use super::delivery::{Delivery, Route, deliver_routed, drain};
use super::posts::PostsSkipped;
use super::{RunTiming, Skipped, TickReport, Watched, group_by_viewer};
use crate::foundations::exit::{ExitError, exit_code_for, from_chain};
use crate::foundations::host::Front;
use crate::session::app::{Acting, OpenConfig, Viewer};
use snob_core::outcome::Outcome;
use snob_core::telemetry::{Event, MonitorEvent};

/// Said when a scheduled or timer-started run holds back for a critical battery.
pub const BATTERY_CRITICAL_HOLD: &str =
    "the battery is critical; the run that is due waits until power returns";

/// The abandoned-reports sentence, plural tuple and all, written once.
pub fn given_up_sentence(given_up: usize) -> String {
    let (subject, what) = if given_up == 1 {
        ("report was", "what it said is")
    } else {
        ("reports were", "what they said is")
    };
    format!(
        "{given_up} {subject} given up on, for being too old to be news, for running out of \
         attempts, or for having no request that could be sent; {what} not reported a second \
         time."
    )
}

/// What a front does with each account's tick and failure during a run,
/// and how it turns a tick into the summary a webhook or history carries.
pub trait RunObserver {
    /// Called once a viewer's `Acting` has been opened, before its accounts run.
    fn viewer_opened(&mut self, _viewer: &Viewer) {}

    /// Builds the plain-text summary lines for `tick`, used for webhook
    /// formatting and [`RunSummary::said`].
    fn describe_tick(&self, _tick: &TickReport) -> Vec<String> {
        Vec::new()
    }

    /// Emits or records a completed tick.
    fn on_tick(&mut self, _tick: &TickReport, _lines: &[String]) {}

    /// Emits or records a refusal warning for a skipped list.
    fn on_list_refusal(&mut self, _kind: ListKind, _skipped: Skipped) {}

    /// Emits or records a refusal warning for skipped posts.
    fn on_posts_refusal(&mut self, _username: Option<&str>, _skipped: PostsSkipped) {}

    /// Emits or records a failed tick (or skipped viewer).
    fn on_failed_tick(
        &mut self,
        _viewer: Option<&Viewer>,
        _watched: &Watched,
        _error: &anyhow::Error,
        _at: Epoch,
        _requests: u32,
    ) {
    }

    /// Reports an earlier failure when a run has multiple failures; the last
    /// failure is returned in [`RunSummary::failed`].
    fn on_earlier_error(&mut self, _viewer: Option<&Viewer>, _error: &anyhow::Error) {}
}

/// An observer that records nothing to a terminal and leaves summaries empty.
pub struct QuietObserver;

impl RunObserver for QuietObserver {}

/// Structured outcome of one item in a run, without naming `automations`.
#[derive(Debug)]
pub enum RunItem {
    Tick(Box<TickReport>),
    Failed {
        code: Outcome,
        reason: Option<String>,
    },
}

/// What a run over several accounts came to.
pub struct RunSummary {
    /// Requests spent by every account that got as far as spending any.
    pub spent: u32,
    /// The first non-`Ok` verdict a tick reported, the accounts being in the
    /// order the file names them.
    pub code: Outcome,
    /// The last failure, unprinted.
    pub failed: Option<anyhow::Error>,
    /// The viewer acting when `failed` occurred, if known.
    pub failed_viewer: Option<Viewer>,
    /// What each account's tick found and each failure, as lines.
    pub said: Vec<String>,
    /// Structured outcomes for ticks and failures.
    pub outcomes: Vec<RunItem>,
}

impl RunSummary {
    /// The run as a result: its unprinted failure, if it had one.
    pub fn into_result(self) -> Result<()> {
        match self.failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// One run: each viewer's entries read as that viewer, then what every account
/// owes sent, then every account's database settled.
#[expect(
    clippy::too_many_arguments,
    reason = "what a run is handed, each from its own place"
)]
pub async fn run_viewers(
    paths: &AppPaths,
    secrets: &SecretStore,
    watched: &[Watched],
    delivery: Option<&Delivery>,
    timing: RunTiming,
    open_config: OpenConfig,
    make_front: impl FnMut() -> Front,
    observer: &mut dyn RunObserver,
) -> RunSummary {
    let routes: Vec<Route<'_>> = delivery.map(Route::all).into_iter().collect();
    run_viewers_routed(
        paths,
        secrets,
        watched,
        &routes,
        timing,
        open_config,
        make_front,
        observer,
    )
    .await
}

/// [`run_viewers`] reporting to each of `routes`, each told what its own
/// filters let through: an automation's outputs.
#[expect(
    clippy::too_many_arguments,
    reason = "what a run is handed, each from its own place"
)]
pub async fn run_viewers_routed(
    paths: &AppPaths,
    secrets: &SecretStore,
    watched: &[Watched],
    routes: &[Route<'_>],
    timing: RunTiming,
    open_config: OpenConfig,
    mut make_front: impl FnMut() -> Front,
    observer: &mut dyn RunObserver,
) -> RunSummary {
    started(paths, timing.began_at);
    let cancel = crate::platform::system::interrupt::root();
    run_groups_routed(
        paths,
        watched,
        routes,
        timing,
        &cancel,
        observer,
        |account| {
            let opened = Acting::open_with(
                &secrets.session_of(account),
                account,
                &mut make_front,
                open_config.clone(),
            )?;
            Ok(opened.map(|mut app| {
                app.stops_on_a_critical_battery(crate::platform::system::power::battery::critical);
                Box::new(app)
            }))
        },
    )
    .await
}

/// Writes down that a run starts, before any of its work: **a run counts from
/// its start**, so one that fails before any account writes its row in
/// `watch_runs` is not due again at a timer's next look, and one still walking
/// when that look comes is not started twice.
pub fn started(paths: &AppPaths, at: Epoch) {
    match Shared::open(paths).and_then(|shared| shared.monitor_started(at)) {
        Ok(()) => {}
        Err(e) => tracing::debug!(error = %e, "could not write down that the run started"),
    }
}

/// Whether the run that is due waits for power: the battery is critical, so the
/// system is about to hibernate or shut down under a run started now
/// (`power::battery`).
pub fn waits_for_power(paths: &AppPaths, now: Epoch) -> bool {
    if !crate::platform::system::power::battery::critical() {
        return false;
    }
    match Shared::open(paths) {
        Ok(shared) => {
            if let Err(e) = shared.wait_for_power(now) {
                tracing::debug!(error = %e, "could not write down that the run waits for power");
            }
        }
        Err(e) => tracing::debug!(error = %e, "could not open shared.db"),
    }
    true
}

/// The run that waited for power is running: `snob watch status` stops
/// saying it waits.
pub fn power_is_back(paths: &AppPaths) {
    match Shared::open(paths).and_then(|shared| shared.power_is_back()) {
        Ok(()) => {}
        Err(e) => tracing::debug!(error = %e, "could not write down that power is back"),
    }
}

/// [`run_viewers`] with the opening handed in, so a test can open an `Acting`
/// against a mock server for one viewer and none for another.
pub async fn run_groups(
    paths: &AppPaths,
    watched: &[Watched],
    delivery: Option<&Delivery>,
    timing: RunTiming,
    cancel: &CancelToken,
    observer: &mut dyn RunObserver,
    open: impl FnMut(&AccountPaths) -> Result<Option<Box<Acting>>>,
) -> RunSummary {
    let routes: Vec<Route<'_>> = delivery.map(Route::all).into_iter().collect();
    run_groups_routed(paths, watched, &routes, timing, cancel, observer, open).await
}

/// [`run_groups`] reporting to each of `routes`.
pub async fn run_groups_routed(
    paths: &AppPaths,
    watched: &[Watched],
    routes: &[Route<'_>],
    timing: RunTiming,
    cancel: &CancelToken,
    observer: &mut dyn RunObserver,
    mut open: impl FnMut(&AccountPaths) -> Result<Option<Box<Acting>>>,
) -> RunSummary {
    let mut tally = Tally::default();
    let registry = Registry::load(paths).unwrap_or_default();
    if timing.late() {
        told(MonitorEvent::Late, None);
    }

    for (viewer, entries) in group_by_viewer(watched) {
        if cancel.is_canceled() {
            break;
        }
        let account = viewer.map(|pk| paths.account(pk));
        let opened = match &account {
            Some(account) => open(account),
            None => Ok(None),
        };
        let reader = viewer.map(|pk| Viewer {
            pk,
            username: crate::session::account::username(&registry, pk).map(str::to_string),
        });
        let as_whom = reader.as_ref().map(Viewer::label);
        let why = match opened {
            Ok(Some(mut app)) => {
                observer.viewer_opened(app.viewer());
                app.consent_comes_from_the_config();
                run_accounts(&mut app, &entries, routes, timing, observer, &mut tally).await;
                continue;
            }
            Ok(None) => no_session_for(viewer, &registry, as_whom.as_deref(), &entries),
            Err(e) => e,
        };
        skip(
            account.as_ref(),
            reader.as_ref(),
            &entries,
            why,
            timing,
            observer,
            &mut tally,
        );
    }

    let mut drained: Vec<&str> = Vec::new();
    for route in routes {
        if cancel.is_canceled() {
            break;
        }
        let destination = route.delivery.destination.as_str();
        if !drained.contains(&destination) {
            drained.push(destination);
            drain_all(paths, cancel, route.delivery, false).await;
        }
    }
    settle_all(paths);

    tally.summary(observer)
}

/// Every account with a database: the registry's, and any directory left
/// behind. One that never had a database gets none made for it here.
pub fn account_databases(paths: &AppPaths) -> Vec<AccountPaths> {
    Registry::known_accounts(paths)
        .into_iter()
        .map(|pk| paths.account(pk))
        .filter(|account| account.db_file().exists())
        .collect()
}

/// Sends what every account owes, each account's queue once, and says how
/// many reports it tried. `at_once` is `watch deliver`'s, for `drain`.
pub async fn drain_all(
    paths: &AppPaths,
    cancel: &CancelToken,
    delivery: &Delivery,
    at_once: bool,
) -> usize {
    let mut tried = 0;
    for account in account_databases(paths) {
        if cancel.is_canceled() {
            return tried;
        }
        match Store::open_existing(&account) {
            Ok(Some(db)) => tried += drain(&db, cancel, delivery, at_once).await,
            Ok(None) => {}
            Err(e) => crate::foundations::host::warn(&format!(
                "could not read what account {} owes: {e}",
                account.pk()
            )),
        }
    }
    tried
}

/// What every account's queue still owes, to `destination` and elsewhere,
/// read the way [`drain_all`] reads the queues it drains.
pub fn owed_all(paths: &AppPaths, destination: &str) -> deliveries::Owed {
    let mut left = deliveries::Owed::default();
    for account in account_databases(paths) {
        if let Ok(Some(db)) = Store::open_existing(&account)
            && let Ok(owed) = deliveries::owed(db.conn(), Some(destination))
        {
            left.waiting += owed.waiting;
            left.elsewhere += owed.elsewhere;
        }
    }
    left
}

/// Retention for every account's database, with no session needed.
/// Warns via `host::warn` if any reports were abandoned and returns how many.
pub fn settle_all(paths: &AppPaths) -> usize {
    let now = snob_core::clock::now();
    let given_up: usize = account_databases(paths)
        .iter()
        .map(|account| crate::actions::lists::retention::settle_account(account, now))
        .sum();
    if given_up > 0 {
        crate::foundations::host::warn(&given_up_sentence(given_up));
    }
    given_up
}

/// The refusal for a viewer with no session, or for entries nobody is signed
/// in to read as.
fn no_session_for(
    viewer: Option<Pk>,
    registry: &Registry,
    as_whom: Option<&str>,
    entries: &[Watched],
) -> anyhow::Error {
    let hint = match viewer {
        Some(pk) => format!(
            "run \"snob login --account {}\"",
            crate::session::account::username(registry, pk)
                .map_or_else(|| pk.to_string(), printable)
        ),
        None => "run \"snob login\"".to_string(),
    };
    let why = if viewer.is_some() {
        "no session is stored"
    } else {
        "nobody is signed in"
    };
    skipped_because(as_whom, why, entries)
        .with_hint(hint)
        .into()
}

/// "@viewer: why, so @a and @b are skipped this run", as a missing session.
fn skipped_because(as_whom: Option<&str>, why: &str, entries: &[Watched]) -> ExitError {
    let names: Vec<String> = entries
        .iter()
        .map(|entry| match (entry.name(), as_whom) {
            (Some(name), _) => format!("@{}", printable(name)),
            (None, Some(viewer)) => viewer.to_string(),
            (None, None) => "your account".to_string(),
        })
        .collect();
    let verb = if names.len() > 1 { "are" } else { "is" };
    let named =
        crate::foundations::sentences::and_list(&names).unwrap_or_else(|| "nothing".to_string());
    let message = match as_whom {
        Some(viewer) => format!("{viewer}: {why}, so {named} {verb} skipped this run"),
        None => format!("{why}, so {named} {verb} skipped this run"),
    };
    ExitError::new(Outcome::NoSession, message)
}

/// What a group that was not read leaves behind: a failed run per entry in
/// its viewer's run log, an observer callback per entry, and the reason
/// among the run's failures.
fn skip(
    account: Option<&AccountPaths>,
    viewer: Option<&Viewer>,
    entries: &[Watched],
    why: anyhow::Error,
    timing: RunTiming,
    observer: &mut dyn RunObserver,
    tally: &mut Tally,
) {
    let at = snob_core::clock::now();
    let db = account.and_then(|account| match Store::open_existing(account) {
        Ok(db) => db.map(|db| (db, account.pk())),
        Err(e) => {
            tracing::warn!(error = %e, "the skipped runs could not be recorded");
            None
        }
    });
    for entry in entries {
        if let Some((db, viewer_pk)) = &db {
            record_failed_run(db, *viewer_pk, entry, &why, 0, at, timing);
        }
        observer.on_failed_tick(viewer, entry, &why, at, 0);
        told(
            MonitorEvent::Tick,
            Some(from_chain(&why).unwrap_or(Outcome::Error)),
        );
    }
    crate::telemetry::failed(&why);
    tally.failures.push((viewer.cloned(), why));
}

/// Records what the monitor did, and what it came to.
pub(crate) fn told(what: MonitorEvent, outcome: Option<Outcome>) {
    crate::telemetry::record(Event::Monitor {
        what,
        outcome,
        attempt: None,
    });
}

/// A run's summary while it is being added up, across every viewer.
struct Tally {
    spent: u32,
    code: Outcome,
    failures: Vec<(Option<Viewer>, anyhow::Error)>,
    said: Vec<String>,
    outcomes: Vec<RunItem>,
}

impl Default for Tally {
    fn default() -> Self {
        Self {
            spent: 0,
            code: Outcome::Ok,
            failures: Vec::new(),
            said: Vec::new(),
            outcomes: Vec::new(),
        }
    }
}

impl Tally {
    /// Emits every failure but the last through `observer`, and hands the last
    /// failure back in [`RunSummary`].
    fn summary(mut self, observer: &mut dyn RunObserver) -> RunSummary {
        self.said
            .extend(self.failures.iter().map(|(_, e)| format!("{e:#}")));
        self.outcomes.extend(self.failures.iter().map(|(_, e)| {
            RunItem::Failed {
                code: exit_code_for(e),
                reason: e
                    .chain()
                    .find_map(|cause| cause.downcast_ref::<ExitError>())
                    .and_then(ExitError::reason)
                    .map(str::to_string),
            }
        }));
        let (earlier, failed) = to_print_and_to_return(self.failures);
        for (viewer, err) in earlier {
            observer.on_earlier_error(viewer.as_ref(), &err);
        }
        let (failed_viewer, failed) = match failed {
            Some((viewer, e)) => (viewer, Some(e)),
            None => (None, None),
        };
        RunSummary {
            spent: self.spent,
            code: self.code,
            failed,
            failed_viewer,
            said: self.said,
            outcomes: self.outcomes,
        }
    }
}

/// Every account one viewer watches, through that viewer's `Acting`.
async fn run_accounts(
    app: &mut Acting,
    watched: &[Watched],
    routes: &[Route<'_>],
    timing: RunTiming,
    observer: &mut dyn RunObserver,
    tally: &mut Tally,
) {
    for (index, account) in watched.iter().enumerate() {
        if app.cancel().is_canceled() {
            break;
        }
        if index > 0
            && app
                .client()
                .dwell_before_a_list(&snob_ig::pace::Pace::default())
                .await
        {
            break;
        }
        let before = app.client().pacer().spent();
        let outcome = tick_one(app, account, routes, timing, observer).await;
        let charged = app.client().pacer().spent().saturating_sub(before);
        tally.spent += charged;

        match outcome {
            Ok((tick, lines)) => {
                told(MonitorEvent::Tick, Some(tick.outcome()));
                tally.code = first_reason(tally.code, tick.outcome());
                tally.said.extend(lines);
                tally.outcomes.push(RunItem::Tick(Box::new(tick)));
            }
            Err(e) => {
                told(
                    MonitorEvent::Tick,
                    Some(from_chain(&e).unwrap_or(Outcome::Error)),
                );
                crate::telemetry::failed(&e);
                let at = snob_core::clock::now();
                record_failed_run(app.db(), app.viewer().pk, account, &e, charged, at, timing);
                observer.on_failed_tick(Some(app.viewer()), account, &e, at, charged);
                tally.failures.push((Some(app.viewer().clone()), e));
            }
        }
    }
}

/// Writes the row a failed tick owes the run log of `viewer`, the account `db`
/// belongs to.
fn record_failed_run(
    db: &Store,
    viewer: Pk,
    watched: &Watched,
    error: &anyhow::Error,
    requests: u32,
    at: Epoch,
    timing: RunTiming,
) {
    let pk = match watched.name() {
        Some(name) => crate::store::db::accounts::find_pk_by_username(
            db.conn(),
            snob_core::model::printable(name).trim(),
        )
        .ok()
        .flatten(),
        None => Some(viewer),
    };
    let Some(account_pk) = pk else {
        return;
    };

    let outcome = from_chain(error).unwrap_or(Outcome::Error);
    let record = crate::store::db::watch::record_run(
        db.conn(),
        &crate::store::db::watch::Run {
            account_pk,
            started_at: at,
            finished_at: Some(at),
            requests,
            outcome: Some(outcome.into()),
            changes: 0,
            posts_skipped: None,
            due_at: timing.due_at,
            began_at: Some(timing.began_at),
        },
    );
    if let Err(e) = record {
        tracing::warn!(error = %e, "the failed run could not be recorded");
    }
}

/// Splits a run's failures into the earlier ones and the last one.
fn to_print_and_to_return<T>(failures: Vec<T>) -> (Vec<T>, Option<T>) {
    let mut failures = failures.into_iter();
    let last = failures.next_back();
    (failures.collect(), last)
}

/// The verdict a run answers with, folded over the ticks that succeeded.
///
/// **The first non-`Ok` one, not the worst.**
fn first_reason(so_far: Outcome, tick: Outcome) -> Outcome {
    match so_far {
        Outcome::Ok => tick,
        earlier => earlier,
    }
}

/// One account, inside a run that may cover several.
async fn tick_one(
    app: &mut Acting,
    watched: &Watched,
    routes: &[Route<'_>],
    timing: RunTiming,
    observer: &mut dyn RunObserver,
) -> Result<(TickReport, Vec<String>)> {
    let tick = super::tick(app, watched).await;
    app.progress().finish();
    let mut tick = tick?;
    super::posts::save_new(app, &mut tick, watched).await?;
    tick.timing = Some(RunTiming {
        ended_at: Some(snob_core::clock::now()),
        ..timing
    });

    let lines = observer.describe_tick(&tick);
    observer.on_tick(&tick, &lines);

    for (kind, skipped) in tick
        .lists
        .iter()
        .filter_map(|l| l.skipped.map(|s| (l.kind, s)))
    {
        observer.on_list_refusal(kind, skipped);
    }
    if let Some(skipped) = tick.posts_skipped() {
        observer.on_posts_refusal(tick.report.username.as_deref(), skipped);
    }

    deliver_routed(app, &tick, routes, |told| {
        if std::ptr::eq(told, &tick) {
            lines.join("\n")
        } else {
            observer.describe_tick(told).join("\n")
        }
    })
    .await?;
    Ok((tick, lines))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::monitor::Consent;
    use crate::automation::monitor::test_fixtures::{
        app_on, app_posting_to, delivery_to, known_account, owed_long_ago,
    };
    use std::cell::RefCell;

    #[test]
    fn the_skipped_entries_are_named_and_the_verb_agrees() {
        let friend = Watched::consented("friend".into(), Consent);
        let one = skipped_because(Some("@me"), "no session", &[Watched::own()]);
        assert_eq!(
            one.to_string(),
            "@me: no session, so @me is skipped this run"
        );
        let two = skipped_because(None, "no session", &[Watched::own(), friend]);
        assert_eq!(
            two.to_string(),
            "no session, so your account and @friend are skipped this run"
        );
    }

    #[tokio::test]
    async fn a_run_that_failed_is_recorded_and_counts_what_it_spent() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .respond_with(wiremock::ResponseTemplate::new(404))
            .mount(&server)
            .await;

        let (mut app, _delivery) = app_posting_to(&server);
        known_account(app.db(), Pk::new(99), "friend", false);

        let watched = [Watched::consented("friend".into(), Consent)];
        let mut outcome = Tally::default();
        let mut observer = QuietObserver;
        run_accounts(
            &mut app,
            &watched,
            &[],
            RunTiming::by_hand(snob_core::clock::now()),
            &mut observer,
            &mut outcome,
        )
        .await;

        assert!(!outcome.failures.is_empty());
        assert!(outcome.spent >= 1);

        let runs = crate::store::db::watch::last_runs(app.db().conn()).unwrap();
        let recorded = runs
            .iter()
            .find(|r| r.account_pk == Pk::new(99))
            .expect("a tick that failed is a tick that happened");
        assert_ne!(recorded.outcome, Some(Outcome::Ok.into()));
        assert!(recorded.requests >= 1);
    }

    #[test]
    fn every_failure_is_printed_once_and_the_run_still_carries_one() {
        let (printed, returned) = to_print_and_to_return(vec![
            anyhow::anyhow!("first"),
            anyhow::anyhow!("second"),
            anyhow::anyhow!("third"),
        ]);
        assert_eq!(
            printed.iter().map(ToString::to_string).collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert_eq!(returned.unwrap().to_string(), "third");

        let (printed, returned) = to_print_and_to_return(vec![anyhow::anyhow!("only")]);
        assert!(printed.is_empty());
        assert_eq!(returned.unwrap().to_string(), "only");

        let (printed, returned) = to_print_and_to_return(Vec::<anyhow::Error>::new());
        assert!(printed.is_empty() && returned.is_none());
    }

    #[test]
    fn the_run_answers_with_the_first_reason_not_the_worst() {
        assert_eq!(
            first_reason(Outcome::Ok, Outcome::RateLimited),
            Outcome::RateLimited
        );
        assert_eq!(
            first_reason(Outcome::RateLimited, Outcome::NoSession),
            Outcome::RateLimited
        );
        assert_eq!(
            first_reason(Outcome::Interrupted, Outcome::Error),
            Outcome::Interrupted
        );
        assert_eq!(first_reason(Outcome::Ok, Outcome::Ok), Outcome::Ok);
    }

    #[tokio::test]
    async fn a_run_with_no_session_still_settles_the_queue() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let account = paths.account(Pk::new(42));
        let now = snob_core::clock::now();
        let id = owed_long_ago(&account, now);

        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-settle-{}", std::process::id()));
        let watched = [Watched::own().read_as(Some(Pk::new(42)))];

        run_viewers(
            &paths,
            &secrets,
            &watched,
            None,
            RunTiming::by_hand(snob_core::clock::now()),
            OpenConfig::default(),
            Front::quiet,
            &mut QuietObserver,
        )
        .await;

        let db = Store::open(&account).unwrap();
        assert_eq!(
            deliveries::state(db.conn(), id).unwrap().as_deref(),
            Some("expired")
        );
    }

    fn database(paths: &AppPaths, pk: Pk, name: &str) -> Store {
        let db = Store::open(&paths.account(pk)).unwrap();
        known_account(&db, pk, name, true);
        db
    }

    #[tokio::test]
    async fn a_viewer_without_a_session_skips_only_its_own_entries() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .respond_with(wiremock::ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let (signed_in, logged_out) = (Pk::new(42), Pk::new(43));
        drop(database(&paths, signed_in, "me"));
        drop(database(&paths, logged_out, "other"));

        let watched = [
            Watched::own().read_as(Some(signed_in)),
            Watched::own().read_as(Some(logged_out)),
        ];
        let opened = RefCell::new(Vec::new());
        let summary = run_groups(
            &paths,
            &watched,
            None,
            RunTiming::by_hand(snob_core::clock::now()),
            &CancelToken::default(),
            &mut QuietObserver,
            |account| {
                opened.borrow_mut().push(account.pk());
                Ok(if account.pk() == signed_in {
                    Some(Box::new(app_on(Store::open(account).unwrap(), &server)))
                } else {
                    None
                })
            },
        )
        .await;

        assert_eq!(*opened.borrow(), [signed_in, logged_out]);
        assert!(!server.received_requests().await.unwrap().is_empty());
        let failed = summary.failed.expect("the skipped viewer is a failure");
        assert_eq!(from_chain(&failed), Some(Outcome::NoSession));
        assert!(failed.to_string().contains("skipped"), "{failed}");

        let outcomes = |pk: Pk| -> Vec<_> {
            let db = Store::open(&paths.account(pk)).unwrap();
            crate::store::db::watch::last_runs(db.conn())
                .unwrap()
                .into_iter()
                .map(|run| (run.account_pk, run.outcome))
                .collect()
        };
        assert_eq!(
            outcomes(logged_out),
            [(logged_out, Some(Outcome::NoSession.into()))]
        );
        assert!(
            outcomes(signed_in)
                .iter()
                .all(|(_, outcome)| *outcome != Some(Outcome::NoSession.into()))
        );
    }

    #[tokio::test]
    async fn the_drain_covers_every_account_once() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .respond_with(wiremock::ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let delivery = delivery_to(&server);
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let now = snob_core::clock::now();
        Registry::update(&paths, |registry| {
            registry.upsert(Pk::new(42), "me", now);
        })
        .unwrap();
        for (pk, name) in [(Pk::new(42), "me"), (Pk::new(43), "other")] {
            let db = database(&paths, pk, name);
            deliveries::enqueue(
                db.conn(),
                &format!("run-{pk}"),
                pk,
                r#"{"schema":1,"event":"watch.changes"}"#,
                now,
                &delivery.destination,
            )
            .unwrap();
        }

        run_groups(
            &paths,
            &[],
            Some(&delivery),
            RunTiming::by_hand(snob_core::clock::now()),
            &CancelToken::default(),
            &mut QuietObserver,
            |_| unreachable!("nothing is watched"),
        )
        .await;

        assert_eq!(server.received_requests().await.unwrap().len(), 2);
        for pk in [Pk::new(42), Pk::new(43)] {
            let db = Store::open(&paths.account(pk)).unwrap();
            assert_eq!(deliveries::pending(db.conn()).unwrap(), 0);
        }
    }

    #[tokio::test]
    async fn a_canceled_run_opens_no_further_viewer() {
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .respond_with(wiremock::ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let delivery = delivery_to(&server);
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let (first, second) = (Pk::new(43), Pk::new(44));
        let db = database(&paths, first, "first");
        deliveries::enqueue(
            db.conn(),
            "run-owed",
            first,
            "{}",
            snob_core::clock::now(),
            &delivery.destination,
        )
        .unwrap();
        drop(db);
        drop(database(&paths, second, "second"));

        let watched = [
            Watched::own().read_as(Some(first)),
            Watched::own().read_as(Some(second)),
        ];
        let cancel = CancelToken::default();
        let opened = RefCell::new(Vec::new());
        run_groups(
            &paths,
            &watched,
            Some(&delivery),
            RunTiming::by_hand(snob_core::clock::now()),
            &cancel,
            &mut QuietObserver,
            |account| {
                opened.borrow_mut().push(account.pk());
                cancel.cancel();
                Ok(None)
            },
        )
        .await;

        assert_eq!(*opened.borrow(), [first]);
        let db = Store::open(&paths.account(second)).unwrap();
        assert!(
            crate::store::db::watch::last_runs(db.conn())
                .unwrap()
                .is_empty()
        );
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}
