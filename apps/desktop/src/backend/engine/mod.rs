use std::sync::{Arc, Mutex};

use snob_core::doc::error::{ErrorDoc, Reason};
use snob_core::outcome::Outcome;
use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;
use snob_engine::api::{Failure, WhenHeld, Who};
use snob_engine::foundations::host;
use snob_engine::local::layout::Settled;
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::platform::log;
use snob_engine::session::account;
use snob_engine::session::app::{Acting, OpenConfig};
use snob_engine::{EngineConfig, Helper, Layout, Transport};

use super::{Account, Unread};
use crate::runtime::Runtime;
use crate::state::flow::Named;
use crate::state::prefs::Prefs;

mod app;
mod auth;
mod automations;
mod feed;
mod mcp;
mod playing;
mod posts;
mod profile;
mod reels;
mod scans;
mod storage;
mod stories;
mod telemetry;

pub use app::chosen_at_start;

type Engine = EngineBackend;

pub struct EngineBackend {
    engine: snob_engine::Engine,
    runtime: Arc<Runtime>,
    paths: AppPaths,
    secrets: SecretStore,
    detail: log::Detail,
    files: Arc<log::Files>,
    about: String,
    cursors: Arc<Mutex<profile::Cursors>>,
    feed_cursors: Arc<Mutex<profile::Cursors<String, Pk>>>,
    reels: Arc<reels::EngineReels>,
    stories: Arc<stories::EngineStories>,
    posts: Arc<posts::EnginePosts>,
    snob_looked: Arc<Mutex<Option<std::time::Instant>>>,
    shutdown: Arc<tokio::sync::OnceCell<()>>,
    saving: Arc<tokio::sync::Mutex<()>>,
    #[cfg(feature = "testing")]
    listed: Option<usize>,
    #[cfg(feature = "testing")]
    fixed_storage: bool,
    #[cfg(feature = "testing")]
    feed_fixtures: bool,
}

const SCRATCH: [&str; 4] = ["home", "posts", "reels", "viewer"];

fn scratch_dir(paths: &AppPaths, kind: &str) -> std::path::PathBuf {
    debug_assert!(SCRATCH.contains(&kind));
    paths
        .stories_root()
        .join(format!("{kind}-{}", std::process::id()))
}

fn forget_scratch(paths: &AppPaths) {
    for kind in SCRATCH {
        let _ = std::fs::remove_dir_all(scratch_dir(paths, kind));
    }
}

impl EngineBackend {
    fn remember(&self, change: impl FnOnce(&mut Prefs) + Send + 'static) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            Prefs::change(&paths, change);
        }));
    }

    pub fn new(
        engine: snob_engine::Engine,
        runtime: Arc<Runtime>,
        log: (log::Detail, Arc<log::Files>),
        about: String,
    ) -> Self {
        let (paths, secrets) = (engine.paths().clone(), engine.secrets().clone());
        let left = paths.stories_root();
        runtime.handle().spawn_blocking(move || {
            snob_engine::local::fs_security::sweep_old_scratch(
                &left,
                snob_engine::platform::files::ABANDONED_AFTER,
            );
        });
        let reels = Arc::new(reels::EngineReels::new(
            Arc::clone(&runtime),
            engine.clone(),
        ));
        let stories = Arc::new(stories::EngineStories::new(
            Arc::clone(&runtime),
            engine.clone(),
        ));
        let posts = Arc::new(posts::EnginePosts::new(
            Arc::clone(&runtime),
            engine.clone(),
        ));
        Self {
            engine,
            runtime,
            paths,
            secrets,
            detail: log.0,
            files: log.1,
            about,
            cursors: Arc::default(),
            feed_cursors: Arc::default(),
            reels,
            stories,
            posts,
            snob_looked: Arc::default(),
            shutdown: Arc::new(tokio::sync::OnceCell::new()),
            saving: Arc::default(),
            #[cfg(feature = "testing")]
            listed: None,
            #[cfg(feature = "testing")]
            fixed_storage: false,
            #[cfg(feature = "testing")]
            feed_fixtures: false,
        }
    }

    pub fn engine(&self) -> &snob_engine::Engine {
        &self.engine
    }

    #[cfg(feature = "testing")]
    #[must_use]
    pub fn still_reels(mut self) -> Self {
        self.reels = Arc::new(
            reels::EngineReels::new(Arc::clone(&self.runtime), self.engine.clone()).still_reels(),
        );
        self.stories = Arc::new(
            stories::EngineStories::new(Arc::clone(&self.runtime), self.engine.clone()).still(),
        );
        self.posts = Arc::new(
            posts::EnginePosts::new(Arc::clone(&self.runtime), self.engine.clone()).still(),
        );
        self
    }

    #[cfg(feature = "testing")]
    #[must_use]
    pub fn listing_browsers(mut self, count: usize) -> Self {
        self.listed = Some(count);
        self
    }

    #[cfg(feature = "testing")]
    #[must_use]
    pub fn fixing_storage(mut self) -> Self {
        self.fixed_storage = true;
        self
    }

    #[cfg(feature = "testing")]
    #[must_use]
    pub fn feed_fixtures(mut self) -> Self {
        self.feed_fixtures = true;
        self
    }

    fn fixed_version(&self) -> Option<&'static str> {
        #[cfg(feature = "testing")]
        if self.fixed_storage {
            return Some("1.2.3");
        }
        None
    }

    fn fixed_scan(&self) -> Option<Epoch> {
        #[cfg(feature = "testing")]
        if self.fixed_storage {
            return Some(Epoch::new(1_790_000_000));
        }
        None
    }
}

struct ToTheLog;

impl host::Notices for ToTheLog {
    fn info(&self, line: &str) {
        tracing::info!(notice = line, "the engine said");
    }

    fn warn(&self, line: &str) {
        tracing::warn!(notice = line, "the engine warned");
    }
}

pub fn open(
    runtime: &Runtime,
    paths: AppPaths,
    secrets: SecretStore,
    helper: Option<Helper>,
) -> anyhow::Result<snob_engine::Engine> {
    open_finding(runtime, paths, secrets, helper, None)
}

pub fn open_finding(
    runtime: &Runtime,
    paths: AppPaths,
    secrets: SecretStore,
    helper: Option<Helper>,
    find_helper: Option<snob_engine::FindHelper>,
) -> anyhow::Result<snob_engine::Engine> {
    let stop = CancelToken::default();
    let config = |layout| EngineConfig {
        helper: helper.clone(),
        find_helper: find_helper.clone(),
        transport: Transport::from_env(),
        layout,
        attended: true,
        limits: OpenConfig::default(),
        notices: Arc::new(ToTheLog),
        stop: stop.clone(),
        process: crate::state::telemetry::APP,
        host: snob_engine::HostKind::DesktopApp,
        ..EngineConfig::new(paths.clone(), secrets.clone())
    };
    let opened = match runtime.block_on(snob_engine::Engine::open(config(Layout::Settle))) {
        Ok(opened) => Ok(opened),
        Err(e) if snob_engine::local::layout::pending(&paths) => {
            log::failed(&e.context("the old layout was not moved"));
            runtime.block_on(snob_engine::Engine::open(config(Layout::LeaveAsIs)))
        }
        Err(e) => Err(e),
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(e) => {
            let e = e.context("the engine did not open");
            log::failed(&e);
            return Err(e);
        }
    };
    if let Some(settled) = &opened.settled {
        say_settled(settled);
    }
    Ok(opened.engine)
}

fn say_settled(settled: &Settled) {
    if settled.parked.is_some() {
        tracing::warn!(
            "a database from before several accounts could be signed in was set \
             aside, because its account already had one"
        );
    }
    if settled.unreadable.is_some() {
        tracing::warn!(
            "the session stored before several accounts could be signed in did \
             not read, so it was set aside and nobody is signed in"
        );
    }
}

async fn answered<U: snob_engine::api::UseCase>(
    engine: &snob_engine::Engine,
    request: U::Request,
    failed: &'static str,
) -> Option<U::Out> {
    engine
        .run::<U>(snob_engine::api::Call::quiet(Who::Nobody), request)
        .await
        .map_err(|failure| log::failed(&failure.into_error().context(failed)))
        .ok()
}

async fn accounts_here(engine: &snob_engine::Engine) -> (Vec<Account>, Option<Named>) {
    let request = snob_engine::api::accounts::accounts::Request { cards: true };
    let Ok(listed) = engine
        .run::<snob_engine::api::accounts::Accounts>(
            snob_engine::api::Call::quiet(Who::Active),
            request,
        )
        .await
    else {
        return (Vec::new(), None);
    };
    let active = listed.doc.active.and_then(|pk| {
        listed
            .doc
            .accounts
            .iter()
            .find(|account| account.pk == pk)
            .map(|account| Named {
                pk: account.pk,
                username: Some(snob_core::model::printable(&account.username)),
            })
    });
    let signed_in = listed
        .signed_in
        .into_iter()
        .map(|entry| Account {
            named: Named {
                pk: entry.pk,
                username: entry.username,
            },
            full_name: entry.full_name,
            biography: entry.biography,
            picture: entry.picture,
            picture_kept_at: entry.picture_kept_at,
            active: entry.active,
        })
        .collect();
    (signed_in, active)
}

async fn has_a_job_going(engine: &snob_engine::Engine, pk: Pk) -> bool {
    let request = snob_engine::api::jobs::list::Request { all: false };
    match engine
        .run::<snob_engine::api::jobs::JobList>(snob_engine::api::Call::quiet(Who::Pk(pk)), request)
        .await
    {
        Ok(listed) => listed.jobs.jobs.iter().any(|job| !job.status.is_over()),
        Err(failure) => {
            tracing::debug!(error = %failure.error(), "the account's jobs were not read");
            true
        }
    }
}

async fn an_automation_runs(engine: &snob_engine::Engine) -> bool {
    let request = snob_engine::api::automations::list::Request {};
    match engine
        .run::<snob_engine::api::automations::AutomationsList>(
            snob_engine::api::Call::quiet(Who::Nobody),
            request,
        )
        .await
    {
        Ok(listed) => listed
            .document
            .automations
            .iter()
            .any(|automation| automation.runs.iter().any(|run| run.running)),
        Err(refused) => {
            tracing::debug!(why = %refused.doc.message, "the automations were not read");
            true
        }
    }
}

async fn only_the_browser_in_use(engine: &snob_engine::Engine) {
    for pk in not_in_use(engine).await {
        tracing::debug!(account = %pk, "letting go of the browser of an account not in use");
        engine.let_go_of_the_browser(pk).await;
    }
}

async fn not_in_use(engine: &snob_engine::Engine) -> Vec<Pk> {
    let mut idle = Vec::new();
    if an_automation_runs(engine).await {
        return idle;
    }
    for account in signed_in(engine).await {
        let pk = account.named.pk;
        if !account.active && !has_a_job_going(engine, pk).await {
            idle.push(pk);
        }
    }
    idle
}

async fn signed_in(engine: &snob_engine::Engine) -> Vec<Account> {
    accounts_here(engine).await.0
}

fn paused(paths: &AppPaths, pk: Pk) -> Option<Epoch> {
    snob_engine::session::budget::paused_until(paths, pk)
}

fn in_use(paths: &AppPaths) -> Option<Pk> {
    account::load_registry(paths)
        .ok()?
        .active
        .filter(|pk| paths.account(*pk).anybody_signed_in())
}

fn acting_as(paths: &AppPaths, viewer: Pk) -> Option<Pk> {
    let now = in_use(paths);
    if now != Some(viewer) {
        tracing::info!("the account in use is not the one the view acts as");
        return None;
    }
    now
}

fn opened_as(
    engine: &snob_engine::Engine,
    viewer: Pk,
    stop: Option<CancelToken>,
    progress: Option<Arc<dyn host::Progress>>,
) -> Result<(Pk, Acting), Unread> {
    let viewer = acting_as(engine.paths(), viewer).ok_or(Unread::NoSession)?;
    open_as(engine, viewer, stop, progress)
}

fn open_as(
    engine: &snob_engine::Engine,
    viewer: Pk,
    stop: Option<CancelToken>,
    progress: Option<Arc<dyn host::Progress>>,
) -> Result<(Pk, Acting), Unread> {
    let paths = engine.paths();
    let quiet = host::Front::quiet();
    let front = host::Front {
        progress: progress.unwrap_or(quiet.progress),
        ask: quiet.ask,
        notices: host::current_notices(),
        cancel: stop,
    };
    let account = found_as(paths, viewer, engine.account(&Who::Pk(viewer)))?;
    account
        .begin(front, WhenHeld::Refuse)
        .map(|app| (viewer, app))
        .map_err(|failure| said_as(paths, viewer, &failure.doc, failure.error()))
}

fn found_as(
    paths: &AppPaths,
    viewer: Pk,
    found: Result<snob_engine::Account, Failure>,
) -> Result<snob_engine::Account, Unread> {
    found.map_err(|failure| {
        if failure.doc.reason == Some(Reason::NoSuchAccount) {
            tracing::info!("the account the view acts as is no longer here");
            Unread::NoSession
        } else {
            said_as(paths, viewer, &failure.doc, failure.error())
        }
    })
}

fn unread(paths: &AppPaths, viewer: Pk, error: &anyhow::Error) -> Unread {
    said_as(paths, viewer, &Failure::read(error), error)
}

fn said_as(paths: &AppPaths, viewer: Pk, doc: &ErrorDoc, error: &anyhow::Error) -> Unread {
    match (doc.code, doc.reason) {
        (_, Some(Reason::NoSuchAccount | Reason::AccountMoved)) => Unread::Nobody,
        (_, Some(Reason::BlocksViewer)) => Unread::BlocksYou,
        (_, Some(Reason::WalkedElsewhere)) => Unread::Elsewhere,
        (Outcome::NoSession, _) => Unread::NoSession,
        (Outcome::RateLimited | Outcome::Challenge, _) => {
            Unread::Paused(doc.cooldown_until.or_else(|| paused(paths, viewer)))
        }
        (Outcome::Interrupted, reason) if reason != Some(Reason::BudgetWait) => {
            tracing::debug!("a read was stopped before it answered");
            Unread::Failed(String::new())
        }
        _ => Unread::Failed(log::failed(error)),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use snob_core::EpochMs;
    use snob_engine::foundations::exit::ExitError;
    use snob_engine::foundations::ig::IgError;

    use super::*;

    const ME: Pk = Pk::new(42);

    fn paths() -> (tempfile::TempDir, AppPaths) {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        paths.ensure_dirs().unwrap();
        (root, paths)
    }

    fn said(paths: &AppPaths, error: impl Into<anyhow::Error>) -> Unread {
        unread(paths, ME, &error.into())
    }

    #[test]
    fn a_name_nobody_goes_by_is_nobody() {
        let (_root, paths) = paths();
        let missing = IgError::NotFound {
            what: Some("gone".into()),
        };
        assert_eq!(
            said(&paths, anyhow::Error::from(missing).context("reading gone")),
            Unread::Nobody
        );
    }

    #[test]
    fn a_name_another_account_took_since_is_nobody_by_that_name() {
        let (_root, paths) = paths();
        let moved = ExitError::new(Outcome::Error, "the name answers to another account")
            .with_reason("account_moved");
        assert_eq!(said(&paths, moved), Unread::Nobody);
    }

    #[test]
    fn a_dead_or_missing_session_is_no_session() {
        let (_root, paths) = paths();
        assert_eq!(said(&paths, IgError::SessionExpired), Unread::NoSession);
        assert_eq!(said(&paths, IgError::SignedOutHere), Unread::NoSession);
        let none = ExitError::new(Outcome::NoSession, "no account is signed in");
        assert_eq!(said(&paths, none), Unread::NoSession);
    }

    #[test]
    fn a_refusal_in_a_cooldown_is_a_pause_until_it_lifts() {
        let (_root, paths) = paths();
        let until = EpochMs::new(1_900_000_000_000);
        let refused = ExitError::new(Outcome::RateLimited, "paused").with_cooldown_until(until);
        assert_eq!(
            said(&paths, refused),
            Unread::Paused(Some(until.to_epoch()))
        );
        let backstop = IgError::InCooldown { until_ms: until };
        assert_eq!(
            said(&paths, backstop),
            Unread::Paused(Some(until.to_epoch()))
        );
    }

    #[test]
    fn a_push_back_just_answered_is_a_pause_until_the_budget_lifts_it() {
        let (_root, paths) = paths();
        snob_engine::session::budget::start_cooldown_for_test(
            &paths.account(ME),
            "rate_limit",
            Duration::from_secs(3600),
        )
        .unwrap();
        let lifts = paused(&paths, ME);
        assert!(lifts.is_some(), "the budget holds the cooldown");
        assert_eq!(said(&paths, IgError::RateLimited), Unread::Paused(lifts));
    }

    #[test]
    fn a_challenge_with_no_cooldown_known_is_a_pause_of_no_end() {
        let (_root, paths) = paths();
        assert_eq!(
            said(&paths, IgError::Challenge { url: None }),
            Unread::Paused(None)
        );
    }

    #[test]
    fn a_read_the_person_stopped_is_not_logged_as_a_failure() {
        let (_root, paths) = paths();
        assert_eq!(
            said(&paths, IgError::Canceled),
            Unread::Failed(String::new())
        );
        let stopped = Failure::interrupted();
        assert_eq!(
            said_as(&paths, ME, &stopped.doc, stopped.error()),
            Unread::Failed(String::new())
        );
        let waited = IgError::WaitTooLong {
            wait: Duration::from_secs(9),
            limit: Duration::from_secs(1),
        };
        let Unread::Failed(code) = said(&paths, waited) else {
            panic!("a wait past the limit is a failure");
        };
        assert!(!code.is_empty());
    }

    #[test]
    fn the_viewers_account_gone_from_the_registry_is_no_session() {
        let (_root, paths) = paths();
        let gone = || {
            Failure::of(
                ExitError::new(Outcome::Error, "no account 42 is signed in here")
                    .with_reason("no_such_account")
                    .into(),
            )
        };
        assert_eq!(gone().reason(), Some(Reason::NoSuchAccount));
        assert_eq!(
            found_as(&paths, ME, Err(gone())).err(),
            Some(Unread::NoSession)
        );
        let read = gone();
        assert_eq!(said_as(&paths, ME, &read.doc, read.error()), Unread::Nobody);
    }

    #[test]
    fn a_lookup_refused_for_another_cause_is_a_failure_not_no_session() {
        let (_root, paths) = paths();
        let unreadable = Failure::of(anyhow::anyhow!("accounts.toml could not be read"));
        assert_eq!(unreadable.reason(), None);
        let Some(Unread::Failed(code)) = found_as(&paths, ME, Err(unreadable)).err() else {
            panic!("not a failure");
        };
        assert!(!code.contains("accounts.toml"), "{code}");
        let signed_out =
            Failure::of(ExitError::new(Outcome::NoSession, "no account is signed in").into());
        assert_eq!(
            found_as(&paths, ME, Err(signed_out)).err(),
            Some(Unread::NoSession)
        );
    }

    #[test]
    fn a_list_another_snob_is_walking_is_said_as_that() {
        let (_root, paths) = paths();
        let busy = ExitError::new(
            Outcome::Error,
            "another snob is walking this followers list right now",
        )
        .with_reason("walked_elsewhere");
        assert_eq!(said(&paths, busy), Unread::Elsewhere);
    }

    #[test]
    fn anything_else_is_failed_under_the_code_it_was_logged_as_never_its_words() {
        let (_root, paths) = paths();
        let Unread::Failed(code) = said(&paths, anyhow::anyhow!("the disk is full")) else {
            panic!("not a failure");
        };
        assert!(!code.is_empty());
        assert!(!code.contains("disk"), "{code}");
    }
}
