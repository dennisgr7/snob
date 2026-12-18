//! The engine, answering the views: what `snob login`, `snob logout` and
//! `snob account use` do, called in process (`snob_engine`), on the app's
//! runtime and never on the window's thread.
//!
//! **Nothing here is a second way to do what a command does.** A sign-in is
//! `snob_engine::login`, a sign-out `snob_engine::logout`, the account in use
//! the registry's; what this module adds is which of them to call and how to
//! say what came back to a screen.
//!
//! **A profile page is what `snob profile` reads, less the stories**
//! (`api::content::ProfilePage`), which keeps the profile, its highlights and
//! the pictures it draws in the cache a page is drawn from at once next
//! time, and a tab's first
//! page once the tab is shown (`posts::first_page`, kept the same way). A
//! post's thumbnail already kept is not downloaded again. Its lists are
//! `engine::list`, the yes for another account's given in the app before it is
//! called. Its largest picture is `snob pfp`'s, from where the last profile
//! read named it, kept in the cache (`profile::largest`). Pictures
//! come from the CDN into the account's cache (`cache::Keeper`), never from
//! Instagram's API. A tab reads on a page at a time from the cursor the engine
//! handed out (`posts::page_after`), which stays here: a view holds only its
//! id. A list is shown first from what was stored (`cache`, `--offline`'s
//! answer), and the names typed in a form are suggested from the account's
//! database (`cache::known_named`): neither sends anything.
//!
//! **The story viewer reads what it shows and nothing ahead of it**
//! (`stories`): one `api::media::StoryViewer` for what an account has up or
//! for a highlight and those beside it in the tray the page already holds,
//! an item's files through `api::media::Fetch` once it is the one shown,
//! kept in a scratch folder emptied as the viewer closes, and a copy through
//! `api::media::KeepStory` and the three downloads. **None of it marks a
//! story as seen.**
//!
//! **The post viewer reads a post as the app opens one** (`posts`): one
//! `api::content::PostViewer` for the post and its first page of comments,
//! one for each page after and each thread of replies asked for, and the
//! files of the item shown through `api::media::Fetch`, kept in a scratch
//! folder emptied as the viewer closes. **None of it likes, comments,
//! marks anything as seen or reports a play.**
//!
//! **A scan is `snob scan` as a job** (`api::jobs::JobStart`), started
//! through the `snob` beside the app after the app's question, its cost the
//! dry run's (`api::lists::DryRun`) and its progress read from the job's
//! files (`api::jobs::JobShow`).
//! What it stored is the engine's pair of one moment, read through the pairs
//! the engine last crossed (`api::lists::StoredScan`), its sets and counts
//! crossed and filtered there (`Scanned::set`, `tallies`), none of it sending
//! anything; Home's scans are `api::history::Scans`, the same pairs with the
//! same counts.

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

/// The name the other files of this backend still give it.
type Engine = EngineBackend;

/// The views' backend on the engine of one data directory (`open`), and
/// the runtime that engine runs on.
pub struct EngineBackend {
    engine: snob_engine::Engine,
    runtime: Arc<Runtime>,
    paths: AppPaths,
    secrets: SecretStore,
    detail: log::Detail,
    files: Arc<log::Files>,
    /// What the system is, for a diagnostic report.
    about: String,
    /// Where the tabs handed to the views read on.
    cursors: Arc<Mutex<profile::Cursors>>,
    /// Where Home's feed reads on: the cursor Instagram handed out, by the
    /// account in use it was handed to.
    feed_cursors: Arc<Mutex<profile::Cursors<String, Pk>>>,
    /// The Reels section's backend: feed, scratch files, play reports, opener.
    reels: Arc<reels::EngineReels>,
    /// The story viewer's backend: its reads, its scratch files, its opener.
    stories: Arc<stories::EngineStories>,
    /// The post viewer's backend: its reads, its scratch files, its opener.
    posts: Arc<posts::EnginePosts>,
    /// When the `snob` beside the app was last looked for and not found
    /// ([`SNOB_LOOKED_EVERY`]).
    snob_looked: Arc<Mutex<Option<std::time::Instant>>>,
    /// Ensures engine teardown and telemetry finish run at most once.
    shutdown: Arc<tokio::sync::OnceCell<()>>,
    /// One save before a shutdown at a time: one asked again waits for the
    /// one before.
    saving: Arc<tokio::sync::Mutex<()>>,
    /// How many browsers are listed, whichever machine a test's pictures
    /// are taken on.
    #[cfg(feature = "testing")]
    listed: Option<usize>,
    /// Whether what is kept is said the same on every run, for pictures.
    #[cfg(feature = "testing")]
    fixed_storage: bool,
    /// Whether Home's tray and feed are answered with the invented ones of
    /// `feed::invented`.
    #[cfg(feature = "testing")]
    feed_fixtures: bool,
}

/// The kinds of scratch directory this process keeps: Home's pictures, and
/// what the post viewer, the Reels section and the stories viewer play.
const SCRATCH: [&str; 4] = ["home", "posts", "reels", "viewer"];

/// Where this process keeps its scratch files of `kind`, one of [`SCRATCH`].
fn scratch_dir(paths: &AppPaths, kind: &str) -> std::path::PathBuf {
    debug_assert!(SCRATCH.contains(&kind));
    paths
        .stories_root()
        .join(format!("{kind}-{}", std::process::id()))
}

impl EngineBackend {
    /// Changes what the app remembers between runs (`Prefs`): a small file
    /// replaced off the window's thread, and nobody waits for it.
    fn remember(&self, change: impl FnOnce(&mut Prefs) + Send + 'static) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            Prefs::change(&paths, change);
        }));
    }

    /// The backend on `engine`, which `runtime` runs.
    pub fn new(
        engine: snob_engine::Engine,
        runtime: Arc<Runtime>,
        log: (log::Detail, Arc<log::Files>),
        about: String,
    ) -> Self {
        let (paths, secrets) = (engine.paths().clone(), engine.secrets().clone());
        // What a run that was killed left of its scratch files: nothing else
        // removes them, and a process id is used again.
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

    /// The engine this backend acts on.
    pub fn engine(&self) -> &snob_engine::Engine {
        &self.engine
    }

    /// Uses deterministic synthetic video frames and silence instead of
    /// spawning `ffmpeg`, for visual and behavior harness runs.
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

    /// Lists `count` browsers, whatever is installed: the first ones found,
    /// then the others snob knows by name. **Only the list**: a session is
    /// still sent as a browser that is installed, or not at all.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn listing_browsers(mut self, count: usize) -> Self {
        self.listed = Some(count);
        self
    }

    /// Says the same sizes on every run, whatever is on disk, the same
    /// moment for when every list was read, one version of snob, and as many
    /// events recorded since one moment, so a picture of them is the same on
    /// every machine and after every release.
    /// **Only what is shown**: clearing the cache still removes it.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn fixing_storage(mut self) -> Self {
        self.fixed_storage = true;
        self
    }

    /// Answers Home's tray and feed with the invented ones of
    /// `feed::invented`, which the engine cannot read yet: **nothing of them
    /// is sent**, and a like or a copy of one is still refused.
    #[cfg(feature = "testing")]
    #[must_use]
    pub fn feed_fixtures(mut self) -> Self {
        self.feed_fixtures = true;
        self
    }

    /// The version of snob the settings say with `fixing_storage`.
    fn fixed_version(&self) -> Option<&'static str> {
        #[cfg(feature = "testing")]
        if self.fixed_storage {
            return Some("1.2.3");
        }
        None
    }

    /// When every list is said to have been read with `fixing_storage`.
    fn fixed_scan(&self) -> Option<Epoch> {
        #[cfg(feature = "testing")]
        if self.fixed_storage {
            return Some(Epoch::new(1_790_000_000));
        }
        None
    }
}

/// Where the engine's notices for the person go in the app, which has no
/// standard error: its log, at the level they are said at.
struct ToTheLog;

impl host::Notices for ToTheLog {
    fn info(&self, line: &str) {
        tracing::info!(notice = line, "the engine said");
    }

    fn warn(&self, line: &str) {
        tracing::warn!(notice = line, "the engine warned");
    }
}

/// Opens the engine of `paths` for the app, once, before anything reads who
/// is signed in, as the command line's start does: its notices go to the
/// log, the single-account layout moves under its account, every client
/// from now on sends from the browsers (the owner `helper` starts, else
/// this process's own), so a walk is priced as it will be sent
/// (`a_client_would_use_a_page`), and somebody waits. **Before there is a
/// window**, on the calling thread. A layout that does not move is said in
/// the log and left as it is, and the app starts all the same; an engine
/// that does not open is said in the log too, since the app has no
/// standard error to say it on.
pub fn open(
    runtime: &Runtime,
    paths: AppPaths,
    secrets: SecretStore,
    helper: Option<Helper>,
) -> anyhow::Result<snob_engine::Engine> {
    open_finding(runtime, paths, secrets, helper, None)
}

/// [`open`], with where the helper is looked for again when there is none
/// (`front::find_helper`).
pub fn open_finding(
    runtime: &Runtime,
    paths: AppPaths,
    secrets: SecretStore,
    helper: Option<Helper>,
    find_helper: Option<snob_engine::FindHelper>,
) -> anyhow::Result<snob_engine::Engine> {
    // One root for both tries: the process adopts the first open's, and
    // closing the engine must cancel that one.
    let stop = CancelToken::default();
    let config = |layout| EngineConfig {
        helper: helper.clone(),
        find_helper: find_helper.clone(),
        // Without a helper the engine sends from a browser of this
        // process's own, and still from none under `SNOB_NO_BROWSER`.
        transport: Transport::from_env(),
        layout,
        attended: true,
        limits: OpenConfig::default(),
        notices: Arc::new(ToTheLog),
        stop: stop.clone(),
        process: crate::state::telemetry::APP,
        // The one host whose engine may say what its person looked at
        // (`snob_engine::looked`).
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

/// What moving the single-account layout did, said in the log where a
/// terminal would tell the person.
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

/// What `U`, run as nobody, answered; `None` once its failure is logged
/// with what `failed`.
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

/// Every account signed in here, the one in use first, and the registered
/// active account (even when signed out), read through `api::accounts::Accounts`
/// without reading the system keyring or sending anything.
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

/// Whether a job of `pk`'s is queued or running: a scan, or an automation's
/// run. One whose jobs cannot be read is taken for busy.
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

/// Whether a run of any automation goes now. One that cannot be told is
/// taken to.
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

/// Closes the browser of every account signed in here but the one in use:
/// **the app reads as one account at a time**, and a browser is some 550 MB
/// kept for five minutes after its last request (measured on Windows,
/// December 2026: nine processes an account). **Not one with a job going**,
/// which reads through it between its pauses, **and none while an automation
/// runs**, which reads as the accounts its steps name. An automation of
/// another account starts that account's browser when it runs, as any
/// request does.
async fn only_the_browser_in_use(engine: &snob_engine::Engine) {
    for pk in not_in_use(engine).await {
        tracing::debug!(account = %pk, "letting go of the browser of an account not in use");
        engine.let_go_of_the_browser(pk).await;
    }
}

/// The accounts signed in here whose browser [`only_the_browser_in_use`]
/// closes.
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

/// Every account signed in here, the one in use first.
async fn signed_in(engine: &snob_engine::Engine) -> Vec<Account> {
    accounts_here(engine).await.0
}

/// Until when the account `pk` may send nothing, from its budget: read, and
/// nothing written.
fn paused(paths: &AppPaths, pk: Pk) -> Option<Epoch> {
    snob_engine::session::budget::paused_until(paths, pk)
}

/// The account the views act as: the one in use, **only while it is signed
/// in here**. One signed out by another process is nobody, never the
/// account the engine would repair the pointer to (`signed_in_accounts`):
/// the views still believe they act as the first until they read again
/// who is signed in.
fn in_use(paths: &AppPaths) -> Option<Pk> {
    account::load_registry(paths)
        .ok()?
        .active
        .filter(|pk| paths.account(*pk).anybody_signed_in())
}

/// `viewer`, the account a view believes it acts as, when it is still the
/// one in use here. **Anybody else is refused**: a view asks whether a list
/// needs a yes from its own idea of the viewer (`state::profile::asks_first`),
/// so a call acting as another account could walk somebody's lists with no
/// question. The view reads again who is signed in.
fn acting_as(paths: &AppPaths, viewer: Pk) -> Option<Pk> {
    let now = in_use(paths);
    if now != Some(viewer) {
        tracing::info!("the account in use is not the one the view acts as");
        return None;
    }
    now
}

/// The engine, opened as `viewer`, the account the view believes it acts
/// as, saying nothing and asking nobody: `stop` ends what it does.
/// **Refused when `viewer` is no longer the one in use** ([`acting_as`]),
/// and in a pause, before anything is sent. There is no way to open it as
/// whoever the account pointer names: a view always says whom it acts as.
fn opened_as(
    engine: &snob_engine::Engine,
    viewer: Pk,
    stop: Option<CancelToken>,
    progress: Option<Arc<dyn host::Progress>>,
) -> Result<(Pk, Acting), Unread> {
    let viewer = acting_as(engine.paths(), viewer).ok_or(Unread::NoSession)?;
    open_as(engine, viewer, stop, progress)
}

/// [`opened_as`] once `viewer` was found to be the account in use.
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

/// The account the view acts as, as the engine found it. **Its own account
/// gone from the registry is no session** (signed out meanwhile), never a
/// name nobody goes by; any other refusal is said as [`said_as`] says it,
/// an unreadable registry logged under its code.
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

/// What a failed read is said as: its code logged, never its words.
fn unread(paths: &AppPaths, viewer: Pk, error: &anyhow::Error) -> Unread {
    said_as(paths, viewer, &Failure::read(error), error)
}

/// [`unread`] of the engine's reading of `error`, by its kind and reason. A
/// pause with no end in the failure itself (a push-back just answered) ends
/// when the account's budget says.
///
/// **A read the person stopped is not a failure**: leaving a screen stops
/// what it was reading, and that is neither an error in the log nor one
/// recorded, so it carries no code, as every other stopped read does. A wait
/// past the limit ends the same way (`Outcome::Interrupted`) and is still one.
fn said_as(paths: &AppPaths, viewer: Pk, doc: &ErrorDoc, error: &anyhow::Error) -> Unread {
    match (doc.code, doc.reason) {
        // A name that now answers to another account is nobody by that name,
        // as the view words it.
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

    /// A data directory of its own, with no account's budget in it.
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

    /// A read stopped by the person leaving is said with no code, which is
    /// what nothing logged as a failure carries; a wait past its limit ends
    /// the same way and is logged under one.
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

    /// The engine refuses a pk no longer in the registry as `Engine::resolve`
    /// does (`no_such_account`), which for the view's own account is no
    /// session, not a name nobody goes by; the same failure out of a read
    /// stays nobody.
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

    /// A lookup refused for another cause than the account gone (an
    /// unreadable `accounts.toml`) is a failure logged under its code, not
    /// a session gone.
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

    /// Another snob walking the list is said as that, not as a failure.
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
