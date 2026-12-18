//! A backend that answers what a test told it to, at once or when the test
//! lets it: for the tests that drive the views with no engine under them.
//! What it was asked is kept, so a test reads back that a screen called what
//! it should and nothing else. **Only a `testing` build has it.**

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use snob_core::flags::{Build, Flags};
use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;
use snob_engine::platform::system::sync;
use tokio::sync::oneshot;

use super::{
    Account, Answer, Automation, Browsers, Cost, Going, Highlight, Listed, Narrow, Next,
    NotStarted, Run, ScanProgress, ScanRow, ScanSet, SignIn, Storage, Tiles,
};
use crate::state::flow::{Method, Named, Update};
use crate::state::prefs::{Appearance, Placement};
use crate::state::profile::{Side, Tab};

mod auth;
mod automations;
mod feed;
mod mcp;
pub mod posts;
mod profile;
pub mod reels;
mod scans;
mod storage;
pub mod stories;
mod telemetry;

pub use profile::{REEL_HIDDEN_LIKES, REEL_NO_PICTURE, profile_of};

/// What the backend was asked, in order. **Never the session ID itself**:
/// only that one was handed over, and whether it was the one expected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Load,
    SignInWith {
        expected: bool,
    },
    SignInInAWindow {
        renewing: Option<Pk>,
    },
    SignOut(Pk),
    SwitchTo(Pk),
    PausedUntil,
    CheckForUpdate,
    LookForUpdate,
    FetchUpdate,
    SetDetailed(bool),
    RememberMethod(Option<Method>),
    RememberWindow,
    RememberAppearance(Appearance),
    DiagnosticReport,
    CrashShown,
    Storage,
    ClearCache(Option<Pk>),
    ForgetHistory(Option<Pk>),
    RememberIntroduced(Pk),
    RememberFiltersOpen(bool),
    RememberReelsMuted(bool),
    RememberStoriesAdvance(bool),
    RunDueAutomations,
    StartWithSystem(bool),
    RememberKeepsInTray(bool),
    RememberIncognito(bool),
    RememberQuietAutomation(String, bool),
    TellOfRuns(bool),
    RememberOfferedStartWithSystem,
    Profile(Pk),
    /// A follow of an account, by its pk, or its unfollow.
    Follow(Pk, bool),
    Tiles(Pk, Tab),
    /// A page past the first, by its number: the second is 2.
    MoreTiles(Pk, Tab, u32),
    /// The names known that begin with what was typed.
    KnownAccounts(String),
    /// The small pictures of these rows of a list.
    Pictures(Vec<Pk>),
    FullPicture(Pk),
    PictureBytes(Pk),
    SavePicture(Pk),
    List(Pk, Side),
    Automations,
    SaveAutomation(Automation),
    RemoveAutomation(String),
    NewAutomationId,
    AutomationRuns(String),
    RunsLookedAt,
    AutomationLibrary(String),
    RunAutomation(String),
    ScanCost(Pk),
    StartScan(Pk),
    ScanGoing,
    /// Where the scan of this job id is.
    ScanProgress(String),
    StopScan(String),
    ScanKept(Pk),
    ScanSet(Pk, ScanSet, Option<Narrow>),
    Scans,
    McpSettings,
    ChangeMcp(super::McpChange),
    McpClientConfig(super::McpClient),
    McpKey,
    NewMcpKey {
        replace: bool,
    },
    RevokeMcpKey,
    McpGrants,
    /// Allowing the request of this id; the code typed is never kept.
    AllowMcpClient(String),
    DenyMcpClient(String),
    /// Ending the grant of this id, or every one.
    RevokeMcpGrants(Option<String>),
    Telemetry,
    TurnTelemetry(bool),
    ForgetRecorded,
    Recorded(u32),
    ExportRecorded(snob_core::telemetry::Depth, PathBuf),
    RememberDiagnosticsLevel(snob_core::telemetry::Depth),
    NoticeDue,
    NoticeShown,
    OfferDue,
    OfferShown,
    OfferDismissed,
    /// Saved before a session ends, with where the window was when one was
    /// open.
    SaveBeforeShutdown {
        window: bool,
    },
    PrepareShutdown,
    /// Home's stories tray.
    StoriesTray,
    /// A page of Home's feed, by its number: the first is 1.
    HomeFeed(u32),
    /// A like of a post of the feed, by its code, or its undo.
    LikeFeedPost(String, bool),
    /// A save of a post of the feed (Instagram's bookmark), by its code, or
    /// its undo.
    SaveFeedPost(String, bool),
    /// A repost of a post of the feed, by its code, or its undo.
    RepostFeedPost(String, bool),
    /// A copy of a post of the feed kept, by its code.
    KeepFeedPost(String),
}

type Held = Box<dyn FnOnce() + Send>;

struct State {
    accounts: Vec<Account>,
    expired: Option<Named>,
    /// The account whose session the next check finds dead.
    dies: Option<Named>,
    /// How many times the session was asked about.
    session_checks: usize,
    browser_starts: usize,
    browser_answers: bool,
    crash: Option<String>,
    /// The session ID a paste is expected to carry.
    session_id: String,
    browsers: Browsers,
    /// The browser the last paste was said to come from.
    sent_as: Option<String>,
    sign_in: SignIn,
    /// The code every sign-out fails under, when it does.
    sign_out_fails: Option<String>,
    update: Update,
    /// The update checks left unanswered, kept so they stay that way.
    stalled: Option<Vec<oneshot::Sender<Update>>>,
    /// What a check the person asks for answers, when not what `update` says.
    looked: Option<crate::state::updates::Looked>,
    /// The person's checks left unanswered with them.
    stalled_looks: Vec<oneshot::Sender<crate::state::updates::Looked>>,
    /// The progress a fetch reports before it answers, and whether it ends
    /// ready.
    fetch: (Vec<Option<u8>>, bool),
    paused_until: Option<Epoch>,
    detailed_until: Option<Epoch>,
    resume: Option<Method>,
    placed: Option<Placement>,
    asked: Vec<Asked>,
    /// Whether answers wait for [`Scripted::release`].
    holding: bool,
    /// Whether clearing and forgetting do.
    holding_work: bool,
    /// Whether what was stored of a list does.
    holding_kept: bool,
    /// Whether a list's walk does, alone.
    holding_lists: bool,
    /// Whether Home's stories tray does, alone.
    holding_tray: bool,
    held: Vec<Held>,
    /// The token of the window login in flight, to see it stopped.
    window: Option<CancelToken>,
    storage: Storage,
    /// Whether forgetting finds a job of every account running.
    busy: bool,
    /// The accounts remembered as past the automations' introduction.
    introduced: Vec<Pk>,
    /// Whether a scan's results' filters were left open.
    filters_open: bool,
    /// Whether the Reels section starts muted.
    reels_muted: bool,
    /// Whether the story viewer goes on by itself.
    stories_advance: bool,
    /// The engine's flags, which a load answers.
    flags: Flags,
    /// Whether the app starts with the system.
    starts_with_system: bool,
    /// Whether closing the window leaves the app in the notification area.
    keeps_in_tray: bool,
    /// Whether the app is incognito.
    incognito: bool,
    /// Whether starting with the system was offered after a first
    /// automation.
    offered_start_with_system: bool,
    /// Whether a scheduler is said to run the automations.
    scheduler_alive: bool,
    /// Scripted Reels backend shared with views.
    reels: Arc<reels::ScriptedReels>,
    /// Scripted story viewer shared with views.
    stories: Arc<stories::ScriptedStories>,
    posts: Arc<posts::ScriptedPosts>,
    /// How many accounts each list holds; the people are invented.
    list_size: usize,
    /// The account whose profile answers as kept from the viewer.
    private: Option<Pk>,
    /// How the viewer stands with an account a follow changed, or a test
    /// set: following, and asked to.
    follows: HashMap<Pk, (bool, bool)>,
    /// Why a follow or an unfollow is refused, when it is.
    follow_refused: Option<super::feed::FeedUnread>,
    /// The highlights and first pages answered, which the cache keeps.
    kept_trays: HashMap<Pk, Vec<Highlight>>,
    kept_tiles: HashMap<(Pk, Tab), Tiles>,
    /// How many pages the posts tab has past its first: none unless a test
    /// says so.
    more_pages: u32,
    /// How many of the next pages past the first fail.
    more_fails: u32,
    /// Until when the next pages say they rest before they are read.
    rests_until: Option<Epoch>,
    /// Each cursor handed out, by its id: whose tab and which page it leads
    /// to.
    cursors: HashMap<u64, (Pk, Tab, u32)>,
    cursors_made: u64,
    /// The token of the last page past the first asked for.
    more_stop: Option<CancelToken>,
    /// The token of the last list's walk asked for.
    list_stop: Option<CancelToken>,
    /// The accounts a name typed is suggested from.
    known: Vec<Account>,
    /// The lists answered, and those a test said were stored before.
    kept_lists: HashMap<(Pk, Side), Listed>,
    /// The pictures a row's is downloaded as, by its pk.
    pictures: HashMap<Pk, PathBuf>,
    /// The picture every highlight read has as its cover, when a test says.
    highlight_cover: Option<PathBuf>,
    /// The thumbnail every post of a tab's first page has, when a test says.
    thumbnail: Option<PathBuf>,
    /// The automations kept, in the order they were kept.
    automations: Vec<Automation>,
    runs: Vec<Run>,
    /// What "Run now" puts in the history, newest first, as the engine
    /// would once the run begins.
    started_runs: Vec<Run>,
    next_run: Next,
    /// What each run going says it reads, by the run.
    runs_going: HashMap<i64, crate::backend::RunGoing>,
    /// The automations whose runs no notification tells of.
    quiet_automations: Vec<String>,
    /// When the app is said to have been open last.
    last_open: Option<Epoch>,
    ids_made: u32,
    /// Whether every save of an automation fails.
    save_fails: bool,
    /// Which secrets each webhook of an automation has in the keyring.
    webhook_secrets: HashMap<(String, u32), crate::backend::WebhookSecrets>,
    /// What each automation kept of its runs.
    libraries: HashMap<String, crate::backend::Library>,
    /// What a scan of each account costs, when not the default.
    scan_costs: HashMap<Pk, Cost>,
    /// The scans stored, by whose they are.
    kept_scans: HashMap<Pk, scans::KeptScan>,
    /// Where a scan of each account is said to be, a step per
    /// [`Scripted::release`]; the last one stays.
    scan_steps: HashMap<Pk, Vec<ScanProgress>>,
    /// Why the next scans are not started, when they are not.
    start_fails: Option<NotStarted>,
    /// The job the account in use has going.
    going: Going,
    /// Whether a scan started stops if the app is closed.
    scan_ends_with_the_app: bool,
    scans_made: u64,
    /// The scans asked to stop, by their job ids: each ends stopped where
    /// it was, and the steps scripted stay for the next.
    stopped_scans: Vec<String>,
    /// What Home is answered, when a test says; else the scans stored.
    scan_rows: Option<Vec<ScanRow>>,
    /// How many of the next reads of a scan's job fail.
    scan_reads_failing: u32,
    /// The MCP server's settings as kept.
    mcp: snob_engine::agents::mcp_server::Stored,
    /// Whether there is an MCP key.
    mcp_key: bool,
    /// Whether Claude Code is given no command: its path holds what a shell
    /// would read.
    mcp_no_command: bool,
    /// The clients allowed over OAuth and those asking.
    mcp_grants: snob_core::doc::mcp::McpGrants,
    /// The code each request asking shows, by its id.
    mcp_codes: Vec<(String, String)>,
    /// How many times what is kept of OAuth changed.
    mcp_grants_changes: u64,
    /// What the app recorded, in order, while it records.
    recorded: Vec<snob_core::telemetry::Event>,
    /// Whether the setting records, and which variable in the environment
    /// says not, if one does.
    telemetry_on: bool,
    telemetry_env_off: Option<snob_core::doc::telemetry::OffSource>,
    /// How much the diagnostic data written to a file holds.
    diagnostics: snob_core::telemetry::Depth,
    /// Whether the app has yet to say that snob records.
    notice_due: bool,
    /// Whether every export fails.
    export_fails: bool,
    /// The export waiting to be offered, and whether the app offered it.
    offer: Option<snob_core::telemetry::OfferAfter>,
    offer_shown: bool,
    /// A new value each time an offer is raised.
    offers: tokio::sync::watch::Sender<u64>,
    /// What Home's tray and feed answer.
    feed: feed::FeedScript,
}

impl State {
    /// The account in use: the active one, else the first.
    fn viewer(&self) -> Pk {
        self.accounts
            .iter()
            .find(|account| account.active)
            .or_else(|| self.accounts.first())
            .map_or(Pk::new(0), |account| account.named.pk)
    }
}

/// The scripted backend. Clones are the same backend.
#[derive(Clone)]
pub struct Scripted(Arc<Mutex<State>>);

/// An account a script signs in.
pub fn account(pk: u64, username: &str, active: bool) -> Account {
    Account {
        named: Named {
            pk: pk.into(),
            username: Some(username.to_string()),
        },
        full_name: Some(format!("Invented {username}")),
        biography: Some(format!("the invented bio of {username}")),
        picture: None,
        picture_kept_at: None,
        active,
    }
}

impl Scripted {
    /// A backend with `accounts` signed in, the active one first.
    pub fn with(accounts: Vec<Account>) -> Self {
        Self(Arc::new(Mutex::new(State {
            accounts,
            expired: None,
            dies: None,
            session_checks: 0,
            browser_starts: 0,
            browser_answers: true,
            crash: None,
            session_id: "42%3AAbCdEfGhIjKl%3A20".to_string(),
            browsers: Browsers {
                found: vec!["Chrome".to_string()],
                last: None,
            },
            sent_as: None,
            sign_in: SignIn::Done(account(42, "me", true)),
            sign_out_fails: None,
            update: Update::None,
            stalled: None,
            looked: None,
            stalled_looks: Vec::new(),
            fetch: (vec![Some(0), Some(50), Some(100)], true),
            paused_until: None,
            detailed_until: None,
            resume: None,
            placed: None,
            asked: Vec::new(),
            holding: false,
            holding_work: false,
            holding_kept: false,
            holding_lists: false,
            holding_tray: false,
            held: Vec::new(),
            window: None,
            storage: Storage::default(),
            busy: false,
            introduced: Vec::new(),
            filters_open: false,
            reels_muted: true,
            stories_advance: true,
            flags: Flags::shipped(Build::Development),
            starts_with_system: false,
            keeps_in_tray: true,
            incognito: true,
            offered_start_with_system: false,
            scheduler_alive: false,
            reels: Arc::new(reels::ScriptedReels::default()),
            stories: Arc::new(stories::ScriptedStories::default()),
            posts: Arc::new(posts::ScriptedPosts::default()),
            list_size: 30,
            private: None,
            follows: HashMap::new(),
            follow_refused: None,
            kept_trays: HashMap::new(),
            kept_tiles: HashMap::new(),
            more_pages: 0,
            more_fails: 0,
            rests_until: None,
            cursors: HashMap::new(),
            cursors_made: 0,
            more_stop: None,
            list_stop: None,
            known: Vec::new(),
            kept_lists: HashMap::new(),
            pictures: HashMap::new(),
            highlight_cover: None,
            thumbnail: None,
            automations: Vec::new(),
            runs: Vec::new(),
            started_runs: Vec::new(),
            next_run: Next::Never,
            runs_going: HashMap::new(),
            quiet_automations: Vec::new(),
            last_open: None,
            ids_made: 0,
            save_fails: false,
            webhook_secrets: HashMap::new(),
            libraries: HashMap::new(),
            scan_costs: HashMap::new(),
            kept_scans: HashMap::new(),
            scan_steps: HashMap::new(),
            start_fails: None,
            going: Going::Nothing,
            scan_ends_with_the_app: false,
            scans_made: 0,
            stopped_scans: Vec::new(),
            scan_rows: None,
            scan_reads_failing: 0,
            mcp: snob_engine::agents::mcp_server::Stored::default(),
            mcp_key: false,
            mcp_no_command: false,
            mcp_grants: snob_core::doc::mcp::McpGrants::default(),
            mcp_codes: Vec::new(),
            mcp_grants_changes: 0,
            recorded: Vec::new(),
            telemetry_on: true,
            telemetry_env_off: None,
            diagnostics: snob_core::telemetry::Depth::Stats,
            notice_due: false,
            export_fails: false,
            offer: None,
            offer_shown: false,
            offers: tokio::sync::watch::Sender::new(0),
            feed: feed::FeedScript::default(),
        })))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        sync::lock(&self.0)
    }

    /// Changes what the backend answers from now on.
    pub fn script(&self, change: impl FnOnce(&mut Script<'_>)) {
        let mut state = self.state();
        change(&mut Script(&mut state));
    }

    /// What it was asked so far.
    pub fn asked(&self) -> Vec<Asked> {
        self.state().asked.clone()
    }

    /// From now on an answer waits until [`Self::release`]: what a screen
    /// shows while it waits can then be looked at.
    pub fn hold(&self) {
        self.state().holding = true;
    }

    /// From now on clearing the cache, forgetting history, the end of a
    /// list's walk, a page past a tab's first, a list's pictures, a scan's
    /// cost and its start wait until [`Self::release`]; everything else is
    /// answered.
    pub fn hold_the_work(&self) {
        self.state().holding_work = true;
    }

    /// From now on what was stored of a list waits until [`Self::release`].
    pub fn hold_the_kept_lists(&self) {
        self.state().holding_kept = true;
    }

    /// From now on a list's walk alone waits until [`Self::release`]: the
    /// app's own read of a list goes on while everything else answers.
    pub fn hold_the_lists(&self) {
        self.state().holding_lists = true;
    }

    /// From now on Home's stories tray alone waits until [`Self::release`].
    pub fn hold_the_tray(&self) {
        self.state().holding_tray = true;
    }

    /// Lets every answer held go, and stops holding; a scan scripted to go
    /// ([`Script::scan_goes`]) goes one step on.
    pub fn release(&self) {
        let held = {
            let mut state = self.state();
            state.holding = false;
            state.holding_work = false;
            state.holding_kept = false;
            state.holding_lists = false;
            state.holding_tray = false;
            for steps in state.scan_steps.values_mut() {
                if steps.len() > 1 {
                    steps.remove(0);
                }
            }
            std::mem::take(&mut state.held)
        };
        for answer in held {
            answer();
        }
    }

    fn answer<T: Send + 'static>(
        &self,
        asked: Asked,
        value: impl FnOnce(&mut State) -> T + Send + 'static,
    ) -> Answer<T> {
        let (answer, answered) = oneshot::channel();
        let backend = self.clone();
        let send = move || {
            let value = value(&mut backend.state());
            let _ = answer.send(value);
        };
        let held: Option<Held> = {
            let mut state = self.state();
            let work = matches!(
                asked,
                Asked::ClearCache(_)
                    | Asked::ForgetHistory(_)
                    | Asked::List(..)
                    | Asked::MoreTiles(..)
                    | Asked::HomeFeed(2..)
                    | Asked::Pictures(_)
                    | Asked::ScanCost(_)
                    | Asked::StartScan(_)
            );
            let list = matches!(asked, Asked::List(..));
            let tray = matches!(asked, Asked::StoriesTray);
            state.asked.push(asked);
            if state.holding
                || (state.holding_work && work)
                || (state.holding_lists && list)
                || (state.holding_tray && tray)
            {
                state.held.push(Box::new(send));
                None
            } else {
                Some(Box::new(send))
            }
        };
        if let Some(send) = held {
            send();
        }
        answered
    }
}

/// What a test may change about a scripted backend.
pub struct Script<'a>(&'a mut State);

#[cfg(test)]
mod tests {
    use snob_core::secret::Secret;
    use snob_engine::accounts::login::Failure;
    use tokio::sync::watch;

    use super::*;
    use crate::backend::{
        AuthBackend, Cursor, Mutuals, ProfileBackend, ScanEnd, ScansBackend, StorageBackend, Tally,
        Tiles, Unread, Walked,
    };
    use crate::state::flow::Found;

    #[test]
    fn it_answers_what_it_was_told_to_and_remembers_what_it_was_asked() {
        let backend = Scripted::with(Vec::new());
        assert_eq!(backend.load().blocking_recv().unwrap().found, Found::Nobody);

        backend.script(|script| {
            script.sign_in(SignIn::Failed {
                why: Failure::Rejected,
                id: "7K2Q-9FMX".into(),
                until: None,
            });
        });
        let failed = backend
            .sign_in_with(Secret::new("not the one".to_string()), None)
            .blocking_recv()
            .unwrap();
        assert!(matches!(failed, SignIn::Failed { .. }));

        backend.script(|script| {
            script.sign_in(SignIn::Done(account(42, "me", true)));
        });
        let done = backend
            .sign_in_with(Secret::new("42%3AAbCdEfGhIjKl%3A20".to_string()), None)
            .blocking_recv()
            .unwrap();
        assert_eq!(done, SignIn::Done(account(42, "me", true)));
        assert_eq!(
            backend.load().blocking_recv().unwrap().found,
            Found::SignedIn(account(42, "me", true).named)
        );

        assert_eq!(
            backend.asked(),
            [
                Asked::Load,
                Asked::SignInWith { expected: false },
                Asked::SignInWith { expected: true },
                Asked::Load,
            ]
        );
    }

    #[test]
    fn an_answer_held_arrives_only_once_it_is_let_go() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        backend.hold();
        let mut answer = backend.check_for_update();
        assert!(answer.try_recv().is_err(), "still held");
        backend.release();
        assert_eq!(answer.try_recv().unwrap(), Update::None);
    }

    #[test]
    fn a_window_login_stopped_ends_as_given_up() {
        let backend = Scripted::with(Vec::new());
        backend.hold();
        let stop = CancelToken::default();
        let mut answer = backend.sign_in_in_a_window(None, stop.clone());
        stop.cancel();
        assert!(backend.window_was_stopped());
        backend.release();
        assert_eq!(answer.try_recv().unwrap(), SignIn::GaveUp);
    }

    fn someone() -> Named {
        Named {
            pk: 9001.into(),
            username: Some("someone".into()),
        }
    }

    fn more(backend: &Scripted, after: Cursor) -> Result<Tiles, Unread> {
        let (resting, _) = watch::channel(None);
        backend
            .more_tiles(
                someone(),
                Tab::Posts,
                after,
                Pk::new(42),
                resting,
                CancelToken::default(),
            )
            .blocking_recv()
            .unwrap()
    }

    #[test]
    fn a_scripted_scan_s_sets_hold_its_crossings_and_its_counts() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        backend.script(|script| {
            script.scanned(
                9001,
                Tally {
                    followers: 0,
                    following: 0,
                    friends: 4,
                    fans: 7,
                    unfollowers: 3,
                    followed_by: Some(2),
                },
            );
        });
        let kept = backend
            .scan_kept(someone(), Pk::new(42))
            .blocking_recv()
            .unwrap()
            .unwrap();
        let all = *kept.tally(None).unwrap();
        assert_eq!((all.followers, all.following), (11, 7));
        assert_eq!(kept.followed_by, Mutuals::Shown);
        let set = |set, narrow| {
            backend
                .scan_set(someone(), set, narrow, Pk::new(42))
                .blocking_recv()
                .unwrap()
                .unwrap()
                .people
        };
        let (followers, following) = (set(ScanSet::Followers, None), set(ScanSet::Following, None));
        for fan in set(ScanSet::Fans, None) {
            assert!(followers.contains(&fan) && !following.contains(&fan));
        }
        assert_eq!(set(ScanSet::Fans, None).len(), 7);
        assert_eq!(set(ScanSet::FollowedBy, None).len(), 2);
        let private = set(ScanSet::Followers, Some(Narrow::Private));
        assert_eq!(
            private.len() as u64,
            kept.tally(Some(Narrow::Private)).unwrap().followers,
            "a subfilter's rows are as many as its count"
        );
        assert!(private.iter().all(|person| person.is_private));
        assert!(backend.has_snob());
        backend.script(|script| {
            script.no_snob();
        });
        assert!(!backend.has_snob());
        assert_eq!(
            backend
                .start_scan(someone(), Pk::new(42))
                .blocking_recv()
                .unwrap(),
            Err(NotStarted::NoSnob)
        );
    }

    #[test]
    fn a_scripted_scan_goes_a_step_a_release_and_a_stop_ends_it_where_it_was() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        let step = |read| ScanProgress {
            reading: Some(Side::Followers),
            read,
            of: Some(30),
            ..ScanProgress::default()
        };
        backend.script(|script| {
            script.scan_goes(9001, vec![step(0), step(12)]);
        });
        let started = backend
            .start_scan(someone(), Pk::new(42))
            .blocking_recv()
            .unwrap()
            .unwrap();
        assert_eq!(started.viewer, Pk::new(42));
        assert_eq!(
            backend.scan_going(Pk::new(42)).blocking_recv().unwrap(),
            Going::Scan(started.clone())
        );
        let progress = || {
            backend
                .scan_progress(started.clone())
                .blocking_recv()
                .unwrap()
                .unwrap()
        };
        assert_eq!(progress(), Some(step(0)));
        backend.release();
        assert_eq!(progress(), Some(step(12)));

        assert!(backend.stop_scan(started.clone()).blocking_recv().unwrap());
        let stopped = progress().expect("its end is said");
        assert_eq!(stopped.ended, Some(ScanEnd::Stopped));
        assert_eq!((stopped.reading, stopped.read), (None, 12), "where it was");
        assert_eq!(
            backend.scan_going(Pk::new(42)).blocking_recv().unwrap(),
            Going::Nothing
        );
        assert!(!backend.stop_scan(started).blocking_recv().unwrap(), "over");

        let next = backend
            .start_scan(someone(), Pk::new(42))
            .blocking_recv()
            .unwrap()
            .unwrap();
        assert_eq!(
            backend.scan_progress(next).blocking_recv().unwrap(),
            Ok(Some(step(12))),
            "the next goes on as scripted"
        );
    }

    #[test]
    fn a_first_page_hands_out_no_cursor_unless_a_test_says_there_are_more() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        let first = backend
            .tiles(someone(), Tab::Posts, Pk::new(42))
            .blocking_recv()
            .unwrap();
        assert_eq!(first.unwrap().next, None);
    }

    #[test]
    fn pages_past_the_first_come_from_each_cursor_and_a_failed_one_keeps_it() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        backend.script(|script| {
            script.more_pages(2).more_fails(1);
        });
        let first = backend
            .tiles(someone(), Tab::Posts, Pk::new(42))
            .blocking_recv()
            .unwrap();
        let after = first.unwrap().next.expect("a second page");

        assert!(more(&backend, after).is_err(), "the page fails once");
        let second = more(&backend, after).expect("asked again from the same place");
        assert_eq!(second.tiles[0].code, "C12invented");
        let third = more(&backend, second.next.expect("a third page")).unwrap();
        assert_eq!(third.tiles[11].code, "C35invented");
        assert_eq!(third.next, None, "the tab has ended");
        assert!(more(&backend, after).is_err(), "a cursor is spent once");

        let pages: Vec<u32> = backend
            .asked()
            .into_iter()
            .filter_map(|asked| match asked {
                Asked::MoreTiles(_, _, page) => Some(page),
                _ => None,
            })
            .collect();
        assert_eq!(pages, [2, 2, 3, 0]);
    }

    #[test]
    fn a_list_read_whole_is_kept_and_answered_with_nothing_asked() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        let me = account(42, "me", true).named;
        assert_eq!(
            backend
                .list_kept(me.clone(), Side::Followers, me.pk)
                .blocking_recv()
                .unwrap(),
            None
        );
        let (walked, _) = watch::channel(Walked::default());
        let read = backend
            .list(
                me.clone(),
                Side::Followers,
                me.pk,
                walked,
                CancelToken::default(),
            )
            .blocking_recv()
            .unwrap()
            .unwrap();
        let asked = backend.asked();

        let kept = backend
            .list_kept(me.clone(), Side::Followers, me.pk)
            .blocking_recv()
            .unwrap()
            .expect("kept");
        assert_eq!(kept.people, read.people);
        assert_eq!(kept.taken_at, read.taken_at);
        assert_eq!(backend.asked(), asked, "nothing more was asked");
    }

    #[test]
    fn known_accounts_are_the_ones_whose_name_begins_with_what_was_typed() {
        let backend = Scripted::with(vec![account(42, "me", true)]);
        backend.script(|script| {
            script.known(vec![
                account(1, "anna", false),
                account(2, "Annabel", false),
                account(3, "bob", false),
            ]);
        });
        let named = |typed: &str, limit: usize| -> Vec<String> {
            backend
                .known_accounts(typed.to_string(), limit)
                .blocking_recv()
                .unwrap()
                .into_iter()
                .filter_map(|account| account.named.username)
                .collect()
        };
        assert_eq!(named("@ann", 6), ["anna", "Annabel"]);
        assert_eq!(named("ANN", 1), ["anna"]);
        assert!(named("", 6).is_empty());
    }

    #[test]
    fn signing_out_and_switching_keep_one_account_in_use() {
        let backend = Scripted::with(vec![
            account(42, "me", true),
            account(9001, "someone", false),
        ]);
        let switched = backend.switch_to(9001.into()).blocking_recv().unwrap();
        assert_eq!(switched[0], account(9001, "someone", true));
        assert!(!switched[1].active);

        let left = backend.sign_out(9001.into()).blocking_recv().unwrap();
        assert_eq!(left, Ok(vec![account(42, "me", true)]));
    }
}
