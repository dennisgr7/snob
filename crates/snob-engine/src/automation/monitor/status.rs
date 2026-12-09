//! Multi-account watch status snapshot and health evaluation.
//!
//! `health` is where that answer is decided, in `status`'s output **and** in its
//! exit code, so a machine and a person are told the same thing.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::store::config::{self, WatchConfig};
use crate::store::db::shared::PowerWait;
use crate::store::db::{Store, deliveries, watch as watch_store};
use crate::store::paths::AppPaths;
use crate::store::registry::Registry;
use anyhow::Result;
use snob_core::model::ListKind;
use snob_core::outcome::Outcome;
use snob_core::watch::schedule;
use snob_core::{Epoch, Pk};

use super::RunTiming;
use super::Watched;
use super::check::Verdict;
use super::schedule::{names_no_schedule, schedule_from};
use super::watched::watched_from;
use crate::session::app::Viewer;

/// What a machine with no `watch.toml` is told.
pub const NOTHING_CONFIGURED: &str =
    "nothing is configured, so a bare \"snob watch\" has no schedule to run on";

/// Whether the monitor is doing what it was configured to do.
#[derive(Debug, Clone)]
pub struct Health {
    pub verdict: Verdict,
    pub notes: Vec<String>,
}

/// Complete status snapshot across all account databases and `watch.toml`.
#[derive(Debug)]
pub struct StatusSnapshot {
    pub config: Option<WatchConfig>,
    pub config_path: PathBuf,
    pub recorded: Recorded,
    pub health: Health,
    pub next: Option<NextRun>,
}

/// Reads the multi-account status snapshot at `now` without writing anything.
pub fn snapshot(paths: &AppPaths, in_use: Option<Pk>, now: Epoch) -> Result<StatusSnapshot> {
    let config = config::load(paths)?;
    let recorded = recorded(paths, config.as_ref(), in_use)?;
    let mut health = health(
        config.as_ref(),
        &recorded.runs,
        &recorded.reported,
        recorded.owed,
        now,
        waiting_for_power(paths),
    );
    limited_notes(&mut health, &recorded.limited);
    let next = config
        .as_ref()
        .and_then(|config| next_run(paths, config, now));

    Ok(StatusSnapshot {
        config,
        config_path: config::path(paths),
        recorded,
        health,
        next,
    })
}

/// The accounts the configuration has `viewer` watch right now, as ids, with
/// `db` being `viewer`'s database.
pub(crate) fn watched_pks(
    db: &Store,
    watched: Option<&[Watched]>,
    viewer: Pk,
) -> Result<Option<Vec<Pk>>> {
    let Some(watched) = watched else {
        return Ok(None);
    };
    let mut pks = Vec::new();
    for entry in watched {
        match (entry.viewer(), entry.name()) {
            // Read as the account in use, and nobody is signed in.
            (None, _) => return Ok(None),
            (Some(other), _) if other != viewer => {}
            (Some(_), None) => pks.push(viewer),
            (Some(_), Some(named)) => {
                if let Some(pk) = crate::store::db::accounts::find_pk_by_username(db.conn(), named)?
                {
                    pks.push(pk);
                }
            }
        }
    }
    Ok(Some(pks))
}

/// One account's newest run, with the two things [`health`] cannot work out for
/// itself: what to call the account, and whether the file still names it.
#[derive(Debug)]
pub struct RunOf {
    pub run: watch_store::Run,
    /// `@name`, or the id when the name was never learned.
    pub who: String,
    /// Whether `watch.toml` still lists this account.
    pub watched: bool,
    /// The account whose database recorded it: the one the run read as.
    pub viewer: Viewer,
}

/// One receipt, with what to call its account and whose database holds it.
#[derive(Debug)]
pub struct MarkOf {
    pub mark: watch_store::AccountMark,
    pub who: String,
    pub viewer: Viewer,
}

/// The receipt for one account's posts, with what to call it, whose database
/// holds it, and how many of its new posts still owe a file.
#[derive(Debug)]
pub struct PostsOf {
    pub mark: crate::store::db::watch_posts::Mark,
    pub who: String,
    pub viewer: Viewer,
    pub owed: usize,
}

/// What every account's database says the monitor did.
///
/// **Every database, not the account in use's.**
#[derive(Debug, Default)]
pub struct Recorded {
    /// The accounts read, in the order their databases were.
    pub viewers: Vec<Viewer>,
    /// What every account owes, added up.
    pub owed: deliveries::Owed,
    pub runs: Vec<RunOf>,
    pub marks: Vec<MarkOf>,
    pub posts: Vec<PostsOf>,
    pub reported: Vec<HalfRead>,
    pub limited: Vec<LimitedOf>,
}

/// A watched list whose newest capture Instagram showed only part of.
#[derive(Debug)]
pub struct LimitedOf {
    pub who: String,
    pub kind: ListKind,
    pub capture: crate::store::db::snapshots::LimitedCapture,
}

/// Reads what every account with a database recorded.
pub fn recorded(
    paths: &AppPaths,
    config: Option<&WatchConfig>,
    in_use: Option<Pk>,
) -> Result<Recorded> {
    // The address this configuration could post to, spelled the way the outbox
    // records it — `status` builds no delivery of its own, so it goes through
    // the same function `delivery_from` does rather than comparing the file's
    // raw string against a normalized URL.
    let destination = config
        .and_then(|c| c.webhook.as_ref())
        .and_then(|w| url::Url::parse(&w.url).ok())
        .map(|url| super::delivery::destination_of(&url));
    let watched = config.map(|config| watched_from(None, Some(config), in_use));
    let registry = Registry::load(paths).unwrap_or_default();

    let mut recorded = Recorded::default();
    for account in super::run::account_databases(paths) {
        let viewer = Viewer {
            pk: account.pk(),
            username: crate::session::account::username(&registry, account.pk())
                .map(str::to_string),
        };
        // Gone since it was listed: `purge` removed it meanwhile.
        let Some(db) = Store::read_existing(&account)? else {
            continue;
        };
        recorded.read(&db, viewer, watched.as_deref(), destination.as_deref())?;
    }
    Ok(recorded)
}

impl Recorded {
    /// Adds what `db`, `viewer`'s database, recorded.
    fn read(
        &mut self,
        db: &Store,
        viewer: Viewer,
        watched: Option<&[Watched]>,
        destination: Option<&str>,
    ) -> Result<()> {
        let conn = db.conn();
        let owed = deliveries::owed(conn, destination)?;
        self.owed.waiting += owed.waiting;
        self.owed.elsewhere += owed.elsewhere;
        self.owed.given_up += owed.given_up;

        // Resolved once per account, here where the store is open, so every
        // line names an account the same way.
        let mut labels: BTreeMap<Pk, String> = BTreeMap::new();
        let mut who = |pk: Pk| -> Result<String> {
            if let Some(label) = labels.get(&pk) {
                return Ok(label.clone());
            }
            let name = crate::store::db::users::name(conn, pk)?;
            let label = crate::foundations::sentences::label(pk, name.as_deref());
            labels.insert(pk, label.clone());
            Ok(label)
        };

        // Per account, and reported per account: a run covers every configured
        // one, so one unqualified "last ran" line is whichever account happened
        // to be last in the file.
        let named = watched_pks(db, watched, viewer.pk)?;
        for run in watch_store::last_runs(conn)? {
            self.runs.push(RunOf {
                who: who(run.account_pk)?,
                watched: named
                    .as_ref()
                    .is_none_or(|pks| pks.contains(&run.account_pk)),
                viewer: viewer.clone(),
                run,
            });
        }

        // Which accounts have had exactly one of their two lists reported on.
        let mut seen: BTreeMap<Pk, Vec<ListKind>> = BTreeMap::new();
        for mark in watch_store::all_marks(conn)? {
            seen.entry(mark.account_pk).or_default().push(mark.kind);
            self.marks.push(MarkOf {
                who: who(mark.account_pk)?,
                viewer: viewer.clone(),
                mark,
            });
        }
        for mark in crate::store::db::watch_posts::all_marks(conn)? {
            self.posts.push(PostsOf {
                who: who(mark.account_pk)?,
                viewer: viewer.clone(),
                owed: crate::store::db::watch_posts::pending_saves(conn, mark.account_pk)?.len(),
                mark,
            });
        }
        // **A list Instagram shows only part of is never reported on**: said
        // here, of the accounts the configuration watches.
        for pk in named.iter().flatten() {
            for kind in [ListKind::Followers, ListKind::Following] {
                if let Some(capture) = crate::store::db::snapshots::newest_limited(conn, *pk, kind)?
                {
                    self.limited.push(LimitedOf {
                        who: who(*pk)?,
                        kind,
                        capture,
                    });
                }
            }
        }
        for (pk, kinds) in seen {
            self.reported.push(HalfRead {
                who: who(pk)?,
                reported: kinds[0],
                missing: (kinds.len() == 1).then(|| match kinds[0] {
                    ListKind::Followers => ListKind::Following,
                    ListKind::Following => ListKind::Followers,
                }),
            });
        }

        self.viewers.push(viewer);
        Ok(())
    }
}

/// Adds to `health` a note for each watched list Instagram showed only part
/// of when it was last read: the monitor never compares it.
pub fn limited_notes(health: &mut Health, limited: &[LimitedOf]) {
    for LimitedOf { who, kind, capture } in limited {
        health.verdict = health.verdict.max(Verdict::Warned);
        let of = capture
            .declared
            .map_or_else(String::new, |declared| format!(" of {declared}"));
        health.notes.push(format!(
            "{who}: Instagram showed only part of its {kind} list when it was last read, on {} \
             ({} accounts{of}), so that list is never compared or reported on",
            crate::foundations::sentences::stored_on(capture.taken_at),
            capture.shown,
        ));
    }
}

/// How many scheduled runs may be missed before silence is a failure rather
/// than a warning.
const MISSED_BEFORE_FAILED: i64 = 3;

/// When a recorded run was due and began, when it was recorded with both: what
/// `status` and its `--json` tell a late run by.
pub fn timing_of(run: &watch_store::Run) -> Option<RunTiming> {
    Some(RunTiming {
        ended_at: run.finished_at,
        ..RunTiming::due(Some(run.due_at?), run.began_at?, std::time::Duration::ZERO)
    })
}

/// How often the timer `watch unit` prints asks whether a run is due: a
/// quarter of an hour (`unit::ASK_EVERY_MINUTES`), so a run under it starts
/// up to that late, on time.
const TIMER_ASKS_EVERY_SECS: i64 = 15 * 60;

/// How long this configuration means the monitor may be silent for.
///
/// **The widest gap in a cycle, not the distance between the next two
/// moments.**
pub fn expected_gap(config: &WatchConfig, now: Epoch) -> Option<i64> {
    /// Far enough to see a whole week's pattern, and one day over so a weekly
    /// schedule is measured rather than truncated.
    const HORIZON_SECS: i64 = 8 * 24 * 3600;
    /// A backstop for a schedule that fires often enough to make the horizon
    /// expensive. Two hundred steps of `--every 5m` is under a day, and a
    /// uniform grid has already given its answer by step one.
    const MOST_STEPS: usize = 200;

    let schedule = schedule_from(&Default::default(), Some(config)).ok()?;
    let zone = jiff::tz::TimeZone::system();
    let first = schedule::next_after(&schedule, Some(now), now, &zone)?;

    let mut at = first;
    let mut widest = 0;
    for _ in 0..MOST_STEPS {
        let Some(next) = schedule::next_after(&schedule, Some(at), at, &zone) else {
            break;
        };
        widest = widest.max(next - at);
        at = next;
        if at - first >= HORIZON_SECS {
            break;
        }
    }
    (widest > 0).then_some(widest)
}

/// An account with exactly one of its two lists ever reported on.
#[derive(Debug)]
pub struct HalfRead {
    pub who: String,
    pub reported: ListKind,
    /// The one that never has been, or `None` when both have.
    pub missing: Option<ListKind>,
}

/// The due run the monitor holds back for a critical battery, as the run
/// loop wrote it down; `None` when it is not, or nothing can tell.
pub fn waiting_for_power(paths: &AppPaths) -> Option<PowerWait> {
    let shared = crate::store::db::shared::Shared::read_existing(paths).ok()??;
    shared.waiting_for_power().ok()?
}

pub fn health(
    config: Option<&WatchConfig>,
    runs: &[RunOf],
    reported: &[HalfRead],
    owed: deliveries::Owed,
    now: Epoch,
    waiting_for_power: Option<PowerWait>,
) -> Health {
    let mut notes = Vec::new();
    let mut verdict = Verdict::Ok;
    let mut at_least = |level: Verdict| verdict = verdict.max(level);

    if config.is_none() {
        at_least(Verdict::Warned);
        notes.push(NOTHING_CONFIGURED.to_string());
    }

    if runs.is_empty() {
        at_least(Verdict::Warned);
        notes.push("it has not run yet".to_string());
    }

    // **One list being read while the other never is.**
    //
    // Every run, forever, on the account docs/instagram.md files under "Known walls":
    // `following` meets the truncation wall on every walk while `followers`
    // completes.
    for half in reported.iter().filter(|r| r.missing.is_some()) {
        let (read, never) = (half.reported, half.missing.expect("filtered"));
        at_least(Verdict::Warned);
        notes.push(format!(
            "{}: {read} has been reported on and {never} never has, so one of the two \
             lists is not being read",
            half.who
        ));
    }

    // A schedule the scheduler refuses is a monitor that cannot start.
    //
    // **A file that names no schedule is not one of those**: the schedule can
    // come from the command line, as `snob watch --every 6h` run as a service
    // takes it, and calling that broken made a working monitor exit 1.
    if let Some(config) = config
        && names_no_schedule(config)
    {
        at_least(Verdict::Warned);
        notes.push(
            "the file names no schedule, so it runs only where one is given on the command \
             line, as \"snob watch --every 6h\""
                .to_string(),
        );
    } else if let Some(config) = config
        && let Err(e) = schedule_from(&Default::default(), Some(config))
    {
        at_least(Verdict::Failed);
        notes.push(format!("the configured schedule cannot be built: {e}"));
    }

    // And an address the delivery refuses is a monitor that cannot finish:
    // `delivery_from` runs before anything is opened or spent, so a bad address
    // kills every run before `record_failed_run` can file one, and the table
    // stays empty.
    if let Some(webhook) = config.and_then(|c| c.webhook.as_ref())
        && let Some(problem) = super::webhook::problem_with_config(&webhook.url, &webhook.headers)
    {
        at_least(Verdict::Failed);
        notes.push(problem);
    }

    // **Whether it is still running at all.**
    let gap = config.and_then(|c| expected_gap(c, now));
    let waiting_for_power =
        waiting_for_power.filter(|wait| gap.is_none_or(|gap| now - wait.seen <= gap));
    if let Some(wait) = waiting_for_power {
        at_least(Verdict::Warned);
        notes.push(format!(
            "the run that is due is waiting for power: the battery has been critical since {}",
            crate::foundations::sentences::stored_on(wait.since)
        ));
    } else if let Some(gap) = gap
        && let Some(newest) = runs.iter().map(|r| r.run.started_at).max()
    {
        // A run on time may still start this much after its moment: the jitter
        // only ever delays it, and the timer `watch unit` prints asks once a
        // quarter of an hour.
        let slack = config
            .and_then(|c| schedule_from(&Default::default(), Some(c)).ok())
            .map_or(0, |schedule| schedule.jitter().as_secs() as i64)
            + TIMER_ASKS_EVERY_SECS;
        let silent = (now - newest - slack).max(0);
        let missed = silent / gap.max(1);
        if missed >= MISSED_BEFORE_FAILED {
            at_least(Verdict::Failed);
            notes.push(format!(
                "it has not run since {}, which is {missed} scheduled runs ago",
                crate::foundations::sentences::stored_on(newest)
            ));
        } else if missed >= 1 {
            at_least(Verdict::Warned);
            notes.push(format!(
                "it has not run since {}, and one was due by now",
                crate::foundations::sentences::stored_on(newest)
            ));
        }
    }

    // What stopped the last run of each account.
    //
    // **Only for accounts the file still names.**
    for RunOf {
        run, who, watched, ..
    } in runs
    {
        // Posts that a run could not look at for a reason that does not lift
        // by itself, while its lists were read and the outcome says `ok`.
        if *watched
            && let Some(why) = run.posts_skipped.as_deref()
            && matches!(why, "hidden" | "no_browser")
        {
            at_least(Verdict::Warned);
            notes.push(format!(
                "{who}'s posts could not be read on its last run ({})",
                if why == "hidden" {
                    "the account is private and not followed"
                } else {
                    "SNOB_NO_BROWSER is set, and a grid is read from the browser"
                }
            ));
        }
        // A last run that began well after the moment it was due for: the
        // machine slept through it, the timer missed it, or it waited for the
        // budget or a cooldown.
        if *watched
            && let Some(timing) = timing_of(run).filter(|t| t.late())
            && let Some(late) = timing.late_by()
        {
            at_least(Verdict::Warned);
            notes.push(format!(
                "{who}'s last run began {} after the moment it was due for",
                snob_core::duration::format(std::time::Duration::from_secs(late.unsigned_abs()))
            ));
        }
        let Some(code) = run.outcome.as_ref().filter(|c| **c != Outcome::Ok) else {
            continue;
        };
        if !watched {
            notes.push(format!(
                "{who} last ended in {code}, and the configuration no longer names it"
            ));
            continue;
        }
        // **Matched as an outcome, not against literals spelled again here**:
        // `as_str`'s own doc says the vocabulary exists "so nothing has to
        // invent tokens inline, which is how two spellings of one condition get
        // shipped".
        match code.known() {
            // A cooldown lifts by itself and an interrupt was the user.
            Some(Outcome::RateLimited | Outcome::Interrupted) => {
                at_least(Verdict::Warned);
                notes.push(format!("{who}'s last run ended in {code}"));
            }
            _ => {
                at_least(Verdict::Failed);
                notes.push(format!("{who}'s last run ended in {code}"));
            }
        }
    }

    // **Which queue it is, asked of the queue**, not of one `pending` count or
    // of the file: a monitor whose `[webhook] url` moved must not be scored on
    // rows `due` can never return, and a run given the address on the command
    // line from a unit with no `watch.toml` (the README's own example) has rows
    // with a real address the next run drains.
    if owed.elsewhere > 0 {
        if config.and_then(|c| c.webhook.as_ref()).is_some() {
            // The file names an address and these are for a different one, so
            // nothing will ever post them: they expire where they are, and the
            // changes in them are already marked as reported, which makes them
            // the only copy.
            at_least(Verdict::Failed);
            notes.push(format!(
                "{} queued report(s) are addressed somewhere this configuration does not send \
                 to, so nothing here will try them",
                owed.elsewhere
            ));
        } else {
            // With no address in the file, a run given `--webhook` and a
            // `[webhook]` somebody deleted look identical from here, and
            // guessing in the alarming direction would fail the supported one.
            at_least(Verdict::Warned);
            notes.push(format!(
                "{} queued report(s) are addressed to a webhook this file does not name, so \
                 only a run given --webhook can send them",
                owed.elsewhere
            ));
        }
    }

    if owed.waiting > 0 {
        at_least(Verdict::Warned);
        notes.push(format!(
            "{} report(s) still waiting to be delivered",
            owed.waiting
        ));
    }

    // A report given up on is not a failure of the monitor -- it is usually a
    // receiver that was down for a day -- but it must not be silent, and it
    // must not be the thing that lets the verdict go green: counting only
    // `pending` would turn `warning` into `ok` the moment the change was thrown
    // away.
    if owed.given_up > 0 {
        at_least(Verdict::Warned);
        notes.push(format!(
            "{} report(s) were given up on, too old, out of attempts or with no request that \
             could be sent",
            owed.given_up
        ));
    }

    Health { verdict, notes }
}

/// When the schedule in the file next comes round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextRun {
    /// On the grid or past the floor at this moment, before any jitter.
    At(Epoch),
    /// Already owed: the next start of the monitor, or its timer, runs it.
    Now,
    /// An interval whose clock no run or start has begun: one interval
    /// after the monitor first starts.
    AfterFirstStart(std::time::Duration),
}

/// The next run, asked of the evaluator the scheduled mode sleeps on
/// (`schedule::due`) from the last run it would start from
/// (`scheduled::seed_as_stored`, read and never written).
pub fn next_run(paths: &AppPaths, config: &WatchConfig, now: Epoch) -> Option<NextRun> {
    let schedule = schedule_from(&Default::default(), Some(config)).ok()?;
    let last_run = super::scheduled::seed_as_stored(paths, &schedule).ok()?;
    if last_run.is_none() && !schedule.is_on_a_calendar() {
        return config.every.map(NextRun::AfterFirstStart);
    }
    let asked_since = crate::store::db::shared::Shared::read_existing(paths)
        .ok()
        .flatten()
        .and_then(|shared| shared.asked_since().ok().flatten());
    let zone = jiff::tz::TimeZone::system();
    let due = match asked_since {
        Some(asked) => schedule::due_asked_since(&schedule, last_run, asked, now, &zone),
        None => schedule::due(&schedule, last_run, now, &zone),
    };
    match due {
        schedule::Due::At(at) => Some(NextRun::At(at)),
        schedule::Due::Now { .. } => Some(NextRun::Now),
        schedule::Due::Never => None,
    }
}

impl snob_core::doc::Document for StatusSnapshot {
    const NAME: &'static str = "watch_status";

    fn to_json(&self) -> serde_json::Value {
        super::payload::status_json(
            self.config.is_some(),
            &self.config_path,
            &self.recorded.owed,
            &self.health,
            &self.recorded.runs,
            &self.recorded.marks,
            &self.recorded.posts,
            self.next,
        )
    }
}

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    vec![(StatusSnapshot::NAME, populated().to_json())]
}

/// A status with a run, a receipt of each kind, reports owed and a note.
#[cfg(any(test, feature = "samples"))]
fn populated() -> StatusSnapshot {
    let viewer = Viewer {
        pk: Pk::new(42),
        username: Some("me".into()),
    };
    StatusSnapshot {
        config: None,
        config_path: PathBuf::from("snob/watch.toml"),
        recorded: Recorded {
            viewers: vec![viewer.clone()],
            owed: deliveries::Owed {
                waiting: 1,
                elsewhere: 2,
                given_up: 3,
            },
            runs: vec![RunOf {
                run: watch_store::Run {
                    account_pk: Pk::new(7),
                    started_at: Epoch::new(1_700_000_000),
                    finished_at: Some(Epoch::new(1_700_000_060)),
                    requests: 4,
                    outcome: Some(snob_core::outcome::RecordedOutcome::Known(Outcome::Ok)),
                    changes: 2,
                    posts_skipped: Some("cooldown".into()),
                    due_at: Some(Epoch::new(1_699_996_000)),
                    began_at: Some(Epoch::new(1_700_000_000)),
                },
                who: "@someone".into(),
                watched: true,
                viewer: viewer.clone(),
            }],
            marks: vec![MarkOf {
                mark: watch_store::AccountMark {
                    account_pk: Pk::new(7),
                    kind: ListKind::Followers,
                    snapshot_id: Some(3),
                    compared_at: Epoch::new(1_700_000_060),
                },
                who: "@someone".into(),
                viewer: viewer.clone(),
            }],
            posts: vec![PostsOf {
                mark: crate::store::db::watch_posts::Mark {
                    account_pk: Pk::new(7),
                    baseline_at: Epoch::new(1_690_000_000),
                    read_at: Epoch::new(1_700_000_060),
                    reported_at: Some(Epoch::new(1_695_000_000)),
                    newest_taken_at: Epoch::new(1_694_000_000),
                },
                who: "@someone".into(),
                viewer,
                owed: 1,
            }],
            reported: Vec::new(),
            limited: Vec::new(),
        },
        health: Health {
            verdict: Verdict::Warned,
            notes: vec!["@someone ran an hour late.".into()],
        },
        next: Some(NextRun::At(Epoch::new(1_700_003_600))),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_populated_status_serializes_to_the_contract_shape() {
        use snob_core::doc::Document as _;
        assert_eq!(samples().len(), 1);
        insta::assert_snapshot!(
            StatusSnapshot::NAME,
            serde_json::to_string_pretty(&populated().to_json()).unwrap()
        );
    }

    use super::*;
    use crate::automation::monitor::test_fixtures::{known_account, watch_toml};
    use snob_core::Pk;
    use snob_core::outcome::Outcome;
    use snob_core::outcome::RecordedOutcome;
    use std::time::Duration;

    /// A name written with an at sign still names the account it watches.
    #[test]
    fn a_name_written_with_an_at_sign_is_still_an_account_the_file_watches() {
        let db = Store::in_memory().unwrap();
        known_account(&db, Pk::new(7), "friend", false);

        let edited =
            watch_toml("schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"@friend\"\n");
        let watched = watched_from(None, Some(&edited), Some(Pk::new(42)));
        assert_eq!(
            watched_pks(&db, Some(&watched), Pk::new(42)).unwrap(),
            Some(vec![Pk::new(7)]),
            "the file names @friend and the store knows friend; they are one account"
        );
    }

    /// `self` is the account its entry is read as, which is not necessarily the
    /// one this database belongs to.
    #[test]
    fn self_is_the_account_its_entry_is_read_as() {
        let db = Store::in_memory().unwrap();
        let file = watch_toml(
            r#"
schema = 2
every = "6h"

[[account]]
target = "self"
viewer = 1

[[account]]
target = "self"
"#,
        );

        let signed_in = watched_from(None, Some(&file), Some(Pk::new(3)));
        assert_eq!(
            watched_pks(&db, Some(&signed_in), Pk::new(1)).unwrap(),
            Some(vec![Pk::new(1)])
        );
        assert_eq!(
            watched_pks(&db, Some(&signed_in), Pk::new(3)).unwrap(),
            Some(vec![Pk::new(3)]),
            "the second names no viewer, so it is the account in use"
        );
        let nobody = watched_from(None, Some(&file), None);
        assert_eq!(
            watched_pks(&db, Some(&nobody), Pk::new(1)).unwrap(),
            None,
            "with nobody signed in, whose the second is cannot be settled"
        );
    }

    const NOW: Epoch = Epoch::new(1_700_000_000);

    fn ran(outcome: Outcome) -> watch_store::Run {
        watch_store::Run {
            account_pk: Pk::new(42),
            started_at: NOW - Duration::from_secs(60),
            finished_at: Some(NOW - Duration::from_secs(60)),
            requests: 1,
            outcome: Some(outcome.into()),
            changes: 0,
            posts_skipped: None,
            due_at: None,
            began_at: None,
        }
    }

    fn of(run: &watch_store::Run) -> RunOf {
        RunOf {
            run: run.clone(),
            who: "@me".to_string(),
            watched: true,
            viewer: me(),
        }
    }

    fn me() -> Viewer {
        Viewer {
            pk: Pk::new(42),
            username: Some("me".into()),
        }
    }

    /// Which states count as a monitor that has stopped doing its job.
    #[test]
    fn a_healthy_monitor_is_told_apart_from_one_that_has_stopped_working() {
        let configured = watch_toml(
            "schema = 1
every = \"6h\"

[webhook]
url = \"https://n8n.internal/hook\"
",
        );

        let ok = ran(Outcome::Ok);
        assert_eq!(
            health(
                Some(&configured),
                &[of(&ok)],
                &[],
                deliveries::Owed::default(),
                NOW,
                None
            )
            .verdict,
            Verdict::Ok,
            "configured, ran just now, nothing owed"
        );

        for lifts in [Outcome::RateLimited, Outcome::Interrupted] {
            let run = ran(lifts);
            assert_eq!(
                health(
                    Some(&configured),
                    &[of(&run)],
                    &[],
                    deliveries::Owed::default(),
                    NOW,
                    None
                )
                .verdict,
                Verdict::Warned,
                "{lifts:?} passes on its own"
            );
        }

        let dead = ran(Outcome::NoSession);
        assert_eq!(
            health(
                Some(&configured),
                &[of(&dead)],
                &[],
                deliveries::Owed::default(),
                NOW,
                None
            )
            .verdict,
            Verdict::Failed
        );

        assert_eq!(
            health(
                Some(&configured),
                &[of(&ok)],
                &[],
                deliveries::Owed {
                    waiting: 2,
                    elsewhere: 0,
                    given_up: 0,
                },
                NOW,
                None
            )
            .verdict,
            Verdict::Warned
        );

        let no_webhook = watch_toml(
            "schema = 1
every = \"6h\"
",
        );
        assert_eq!(
            health(
                Some(&no_webhook),
                &[of(&ok)],
                &[],
                deliveries::Owed {
                    waiting: 0,
                    elsewhere: 2,
                    given_up: 0,
                },
                NOW,
                None
            )
            .verdict,
            Verdict::Warned,
            "a file with no address cannot tell --webhook from a deleted section"
        );

        let nothing = health(None, &[], &[], deliveries::Owed::default(), NOW, None);
        assert_eq!(nothing.verdict, Verdict::Warned);
        assert_eq!(nothing.notes.len(), 2, "{:?}", nothing.notes);
    }

    /// **An address that kills every run before it starts is a failure, not a
    /// quiet month.**
    #[test]
    fn an_address_that_can_never_work_is_a_failure_and_not_a_quiet_monitor() {
        let no_scheme = watch_toml(
            "schema = 1
every = \"6h\"

[webhook]
url = \"n8n.local/hook\"
",
        );
        let found = health(
            Some(&no_scheme),
            &[],
            &[],
            deliveries::Owed::default(),
            NOW,
            None,
        );
        assert_eq!(
            found.verdict,
            Verdict::Failed,
            "an unusable address with an empty run log: {:?}",
            found.notes
        );
        assert_eq!(found.verdict.exit_code(), Outcome::Error);

        let in_the_url = watch_toml(
            "schema = 1
every = \"6h\"

[webhook]
url = \"https://user:pw@example.com/hook\"
",
        );
        assert_eq!(
            health(
                Some(&in_the_url),
                &[],
                &[],
                deliveries::Owed::default(),
                NOW,
                None
            )
            .verdict,
            Verdict::Failed
        );

        let fine = watch_toml(
            "schema = 1
every = \"6h\"

[webhook]
url = \"https://example.com/hook\"
",
        );
        let ok = health(
            Some(&fine),
            &[],
            &[],
            deliveries::Owed::default(),
            NOW,
            None,
        );
        assert_eq!(ok.verdict, Verdict::Warned, "{:?}", ok.notes);
    }

    /// What stopped the last run is read in the vocabulary exit codes are
    /// written in.
    #[test]
    fn what_stopped_the_last_run_is_read_in_the_tokens_exit_codes_are_written_in() {
        let configured = watch_toml("schema = 1\nevery = \"6h\"\n");
        let verdict_of = |run: &watch_store::Run| {
            health(
                Some(&configured),
                &[of(run)],
                &[],
                deliveries::Owed::default(),
                NOW,
                None,
            )
            .verdict
        };

        for code in Outcome::ALL {
            let run = ran(code);
            let expected = match code {
                Outcome::Ok => Verdict::Ok,
                Outcome::RateLimited | Outcome::Interrupted => Verdict::Warned,
                _ => Verdict::Failed,
            };
            assert_eq!(
                verdict_of(&run),
                expected,
                "a run recorded as {code:?} ({})",
                code.as_str()
            );
        }

        let cooled = ran(Outcome::RateLimited);
        assert_eq!(verdict_of(&cooled), Verdict::Warned);

        let unknown = watch_store::Run {
            outcome: Some(RecordedOutcome::Unknown("rate-limited".into())),
            ..ran(Outcome::Ok)
        };
        assert_eq!(
            verdict_of(&unknown),
            Verdict::Failed,
            "a token this build does not know is not a healthy run"
        );
    }

    /// A queue for an address the file does not name is not a monitor with
    /// nowhere to send, and one for an address it *has* moved away from is.
    #[test]
    fn a_report_addressed_elsewhere_is_not_owed_to_this_run() {
        let ok = ran(Outcome::Ok);
        let two_elsewhere = deliveries::Owed {
            waiting: 0,
            elsewhere: 2,
            given_up: 0,
        };

        let moved = watch_toml(
            "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"https://n8n.new.local/hook\"\n",
        );
        let stranded = health(Some(&moved), &[of(&ok)], &[], two_elsewhere, NOW, None);
        assert_eq!(stranded.verdict, Verdict::Failed, "{:?}", stranded.notes);

        let from_the_flag = watch_toml("schema = 1\nevery = \"6h\"\n");
        let fine = health(
            Some(&from_the_flag),
            &[of(&ok)],
            &[],
            two_elsewhere,
            NOW,
            None,
        );
        assert_eq!(fine.verdict, Verdict::Warned, "{:?}", fine.notes);
        assert_eq!(fine.verdict.exit_code(), Outcome::Ok);
        assert!(
            fine.notes.iter().any(|n| n.contains("--webhook")),
            "and it has to say what would send them: {:?}",
            fine.notes
        );
    }

    /// A file whose schedule the scheduler refuses is a monitor that cannot start.
    #[test]
    fn a_schedule_the_scheduler_refuses_is_not_healthy() {
        for refused in [
            "schema = 1\nevery = \"5m\"\n",
            "schema = 1\ncron = \"0 9 * *\"\n",
            "schema = 1\nat = [\"25:00\"]\n",
        ] {
            let configured = watch_toml(refused);
            let ok = ran(Outcome::Ok);
            let health = health(
                Some(&configured),
                &[of(&ok)],
                &[],
                deliveries::Owed::default(),
                NOW,
                None,
            );
            assert_eq!(
                health.verdict,
                Verdict::Failed,
                "{refused:?} kills every run: {:?}",
                health.notes
            );
        }

        let good = watch_toml("schema = 1\nevery = \"6h\"\n");
        let ok = ran(Outcome::Ok);
        assert_eq!(
            health(
                Some(&good),
                &[of(&ok)],
                &[],
                deliveries::Owed::default(),
                NOW,
                None
            )
            .verdict,
            Verdict::Ok
        );
    }

    #[test]
    fn a_list_instagram_shows_only_part_of_is_said_as_why_it_is_never_reported() {
        let mut health = Health {
            verdict: Verdict::Ok,
            notes: Vec::new(),
        };
        limited_notes(
            &mut health,
            &[LimitedOf {
                who: "@someone".into(),
                kind: ListKind::Followers,
                capture: crate::store::db::snapshots::LimitedCapture {
                    shown: 49,
                    declared: Some(60),
                    taken_at: NOW,
                },
            }],
        );
        assert_eq!(health.verdict, Verdict::Warned);
        assert_eq!(health.notes.len(), 1);
        let note = &health.notes[0];
        assert!(
            note.starts_with("@someone: Instagram showed only part of its followers list"),
            "{note}"
        );
        assert!(note.contains("(49 accounts of 60)"), "{note}");
        assert!(note.contains("never compared or reported on"), "{note}");

        let mut fine = Health {
            verdict: Verdict::Ok,
            notes: Vec::new(),
        };
        limited_notes(&mut fine, &[]);
        assert_eq!(fine.verdict, Verdict::Ok);
    }

    #[test]
    fn one_list_never_being_read_is_not_a_healthy_monitor() {
        let configured = watch_toml("schema = 1\nevery = \"6h\"\n");
        let ok = ran(Outcome::Ok);

        let half = HalfRead {
            who: "@me".to_string(),
            reported: ListKind::Followers,
            missing: Some(ListKind::Following),
        };
        let blind = health(
            Some(&configured),
            &[of(&ok)],
            &[half],
            deliveries::Owed::default(),
            NOW,
            None,
        );
        assert_eq!(blind.verdict, Verdict::Warned, "{:?}", blind.notes);
        assert!(
            blind
                .notes
                .iter()
                .any(|n| n.contains("following") && n.contains("@me")),
            "the line has to name the list and the account: {:?}",
            blind.notes
        );

        let whole = HalfRead {
            who: "@me".to_string(),
            reported: ListKind::Followers,
            missing: None,
        };
        assert_eq!(
            health(
                Some(&configured),
                &[of(&ok)],
                &[whole],
                deliveries::Owed::default(),
                NOW,
                None
            )
            .verdict,
            Verdict::Ok
        );
    }

    #[test]
    fn a_monitor_that_stopped_is_not_healthy() {
        let configured = watch_toml("schema = 1\nevery = \"6h\"\n");

        let recent = ran(Outcome::Ok);
        assert_eq!(
            health(
                Some(&configured),
                &[of(&recent)],
                &[],
                deliveries::Owed::default(),
                NOW,
                None
            )
            .verdict,
            Verdict::Ok
        );

        let late = watch_store::Run {
            started_at: NOW - Duration::from_secs(7 * 3_600),
            ..ran(Outcome::Ok)
        };
        let one = health(
            Some(&configured),
            &[of(&late)],
            &[],
            deliveries::Owed::default(),
            NOW,
            None,
        );
        assert_eq!(one.verdict, Verdict::Warned, "{:?}", one.notes);

        let gone = watch_store::Run {
            started_at: NOW - Duration::from_secs(21 * 86_400),
            ..ran(Outcome::Ok)
        };
        let stopped = health(
            Some(&configured),
            &[of(&gone)],
            &[],
            deliveries::Owed::default(),
            NOW,
            None,
        );
        assert_eq!(stopped.verdict, Verdict::Failed, "{:?}", stopped.notes);
        assert!(
            stopped
                .notes
                .iter()
                .any(|n| n.contains("has not run since")),
            "and it has to say so: {:?}",
            stopped.notes
        );
    }

    #[test]
    fn a_monitor_waiting_for_power_is_not_late() {
        let configured = watch_toml("schema = 1\nevery = \"6h\"\n");
        let gone = watch_store::Run {
            started_at: NOW - Duration::from_secs(2 * 86_400),
            ..ran(Outcome::Ok)
        };
        let waiting = health(
            Some(&configured),
            &[of(&gone)],
            &[],
            deliveries::Owed::default(),
            NOW,
            Some(PowerWait {
                since: NOW - Duration::from_secs(3_600),
                seen: NOW - Duration::from_secs(60),
            }),
        );
        assert_eq!(waiting.verdict, Verdict::Warned, "{:?}", waiting.notes);
        assert!(
            waiting
                .notes
                .iter()
                .any(|n| n.contains("waiting for power")),
            "{:?}",
            waiting.notes
        );
        assert!(
            !waiting
                .notes
                .iter()
                .any(|n| n.contains("has not run since")),
            "{:?}",
            waiting.notes
        );
    }

    #[test]
    fn a_marker_left_behind_does_not_hide_a_dead_monitor() {
        let configured = watch_toml(
            "schema = 1
every = \"6h\"
",
        );
        let gone = watch_store::Run {
            started_at: NOW - Duration::from_secs(2 * 86_400),
            ..ran(Outcome::Ok)
        };
        let left_behind = health(
            Some(&configured),
            &[of(&gone)],
            &[],
            deliveries::Owed::default(),
            NOW,
            Some(PowerWait {
                since: NOW - Duration::from_secs(43_200),
                seen: NOW - Duration::from_secs(7 * 3_600),
            }),
        );
        assert_eq!(
            left_behind.verdict,
            Verdict::Failed,
            "{:?}",
            left_behind.notes
        );
        assert!(
            !left_behind
                .notes
                .iter()
                .any(|n| n.contains("waiting for power")),
            "{:?}",
            left_behind.notes
        );
        assert!(
            left_behind
                .notes
                .iter()
                .any(|n| n.contains("has not run since")),
            "{:?}",
            left_behind.notes
        );
    }

    #[test]
    fn how_late_is_late_depends_on_the_schedule() {
        let two_days_ago = watch_store::Run {
            started_at: NOW - Duration::from_secs(2 * 86_400),
            ..ran(Outcome::Ok)
        };

        let weekly = watch_toml("schema = 1\non = [\"mon\"]\nat = [\"09:00\"]\n");
        assert_eq!(
            health(
                Some(&weekly),
                &[of(&two_days_ago)],
                &[],
                deliveries::Owed::default(),
                NOW,
                None
            )
            .verdict,
            Verdict::Ok,
            "two days is not late for a weekly schedule"
        );

        let six_hourly = watch_toml("schema = 1\nevery = \"6h\"\n");
        assert_ne!(
            health(
                Some(&six_hourly),
                &[of(&two_days_ago)],
                &[],
                deliveries::Owed::default(),
                NOW,
                None
            )
            .verdict,
            Verdict::Ok,
            "and it very much is for a six-hourly one"
        );
    }

    #[test]
    fn an_uneven_schedule_is_measured_by_its_widest_gap_and_not_its_narrowest() {
        let uneven = watch_toml(
            "schema = 1
on = [\"mon\", \"thu\"]
at = [\"09:00\", \"21:00\"]
",
        );
        let gap = expected_gap(&uneven, NOW).expect("the schedule builds and fires");
        assert!(
            gap >= 80 * 3600,
            "the widest gap in this week is 84h; got {}h",
            gap / 3600
        );

        let daily_pair = watch_toml(
            "schema = 1
at = [\"09:00\", \"10:00\"]
",
        );
        let gap = expected_gap(&daily_pair, NOW).expect("fires");
        assert!(
            gap >= 22 * 3600,
            "09:00 and 10:00 leaves 23 hours overnight; got {}h",
            gap / 3600
        );

        let uniform = watch_toml(
            "schema = 1
every = \"6h\"
",
        );
        assert_eq!(expected_gap(&uniform, NOW), Some(6 * 3600));
    }

    #[test]
    fn a_run_for_an_account_nobody_watches_any_more_does_not_fail_the_verdict() {
        let configured = watch_toml("schema = 1\nevery = \"6h\"\n");
        let failed = ran(Outcome::NoSession);

        let orphan = RunOf {
            run: failed,
            who: "@stranger".to_string(),
            watched: false,
            viewer: me(),
        };
        let health = health(
            Some(&configured),
            &[orphan],
            &[],
            deliveries::Owed::default(),
            NOW,
            None,
        );

        assert_eq!(health.verdict, Verdict::Ok, "{:?}", health.notes);
        assert!(
            health.notes.iter().any(|n| n.contains("@stranger")),
            "the line has to say which account: {:?}",
            health.notes
        );
    }

    #[test]
    fn status_groups_what_each_account_recorded_by_viewer() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        for (pk, name) in [(1, "one"), (2, "two")] {
            let db = Store::open(&paths.account(Pk::new(pk))).unwrap();
            known_account(&db, Pk::new(pk), name, true);
            watch_store::record_run(
                db.conn(),
                &watch_store::Run {
                    account_pk: Pk::new(pk),
                    ..ran(Outcome::Ok)
                },
            )
            .unwrap();
        }
        let file = watch_toml(
            "schema = 2\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\nviewer = 1\n\n\
             [[account]]\ntarget = \"self\"\nviewer = 2\n",
        );

        let recorded = recorded(&paths, Some(&file), Some(Pk::new(1))).unwrap();

        assert_eq!(recorded.runs.len(), 2);
        assert!(recorded.runs.iter().all(|of| of.watched), "both are named");

        let health = health(
            Some(&file),
            &recorded.runs,
            &recorded.reported,
            recorded.owed,
            NOW,
            None,
        );
        let document = super::super::payload::status_json(
            true,
            std::path::Path::new("watch.toml"),
            &recorded.owed,
            &health,
            &recorded.runs,
            &recorded.marks,
            &recorded.posts,
            None,
        );
        let viewers: Vec<_> = document["last_runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|run| (run["pk"].clone(), run["viewer"]["pk"].clone()))
            .collect();
        assert_eq!(
            viewers,
            [(1.into(), 1.into()), (2.into(), 2.into())],
            "{document}"
        );
    }

    #[test]
    fn a_run_late_by_the_jitter_and_the_timer_is_not_called_late() {
        let configured = watch_toml("schema = 1\nevery = \"6h\"\njitter = \"15m\"\n");
        let just_late = watch_store::Run {
            started_at: NOW - Duration::from_secs(6 * 3_600 + 25 * 60),
            ..ran(Outcome::Ok)
        };
        let found = health(
            Some(&configured),
            &[of(&just_late)],
            &[],
            Default::default(),
            NOW,
            None,
        );
        assert_eq!(found.verdict, Verdict::Ok, "{:?}", found.notes);

        let late = watch_store::Run {
            started_at: NOW - Duration::from_secs(6 * 3_600 + 31 * 60),
            ..ran(Outcome::Ok)
        };
        let found = health(
            Some(&configured),
            &[of(&late)],
            &[],
            Default::default(),
            NOW,
            None,
        );
        assert_eq!(found.verdict, Verdict::Warned, "{:?}", found.notes);
    }

    #[test]
    fn a_run_that_began_late_is_noted() {
        let configured = watch_toml("schema = 1\nevery = \"6h\"\n");
        let late = watch_store::Run {
            due_at: Some(NOW - Duration::from_secs(3 * 3_600)),
            began_at: Some(NOW - Duration::from_secs(60)),
            ..ran(Outcome::Ok)
        };
        let found = health(
            Some(&configured),
            &[of(&late)],
            &[],
            Default::default(),
            NOW,
            None,
        );
        assert_eq!(found.verdict, Verdict::Warned, "{:?}", found.notes);
        assert!(
            found
                .notes
                .iter()
                .any(|n| n.contains("after the moment it was due for")),
            "{:?}",
            found.notes
        );

        let on_time = watch_store::Run {
            due_at: Some(NOW - Duration::from_secs(120)),
            began_at: Some(NOW - Duration::from_secs(60)),
            ..ran(Outcome::Ok)
        };
        let found = health(
            Some(&configured),
            &[of(&on_time)],
            &[],
            Default::default(),
            NOW,
            None,
        );
        assert_eq!(found.verdict, Verdict::Ok, "{:?}", found.notes);
    }

    #[test]
    fn a_file_with_no_schedule_is_a_warning() {
        let bare = watch_toml("schema = 2\n");
        let found = health(
            Some(&bare),
            &[of(&ran(Outcome::Ok))],
            &[],
            Default::default(),
            NOW,
            None,
        );
        assert_eq!(found.verdict, Verdict::Warned, "{:?}", found.notes);
        assert!(
            found.notes.iter().any(|n| n.contains("names no schedule")),
            "{:?}",
            found.notes
        );
    }

    #[test]
    fn posts_a_run_could_not_read_are_noted() {
        let configured = watch_toml("schema = 1\nevery = \"6h\"\n");
        let hidden = watch_store::Run {
            posts_skipped: Some("hidden".into()),
            ..ran(Outcome::Ok)
        };
        let found = health(
            Some(&configured),
            &[of(&hidden)],
            &[],
            Default::default(),
            NOW,
            None,
        );
        assert_eq!(found.verdict, Verdict::Warned);
        assert!(
            found
                .notes
                .iter()
                .any(|n| n.contains("posts could not be read")),
            "{:?}",
            found.notes
        );

        let recent = watch_store::Run {
            posts_skipped: Some("not_verified".into()),
            ..ran(Outcome::Ok)
        };
        let found = health(
            Some(&configured),
            &[of(&recent)],
            &[],
            Default::default(),
            NOW,
            None,
        );
        assert_eq!(found.verdict, Verdict::Ok, "{:?}", found.notes);
    }
}
