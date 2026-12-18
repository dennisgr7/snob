//! What a view asks for and is answered with, apart from who answers: the
//! engine ([`engine`]), linked in process, or in the test build a script
//! ([`scripted`]) that answers what a test told it to.
//!
//! **Every call answers later, through a channel** ([`Answer`]): none of
//! them reads a file, the keyring or the network on the window's thread.
//! **No call takes a path or a credential a view made up**: an account is
//! named by its pk, and the one secret that crosses is the session ID a
//! person pasted, on its way to the engine. The one kind of address a view
//! hands back is a small picture as a list or a comment named it
//! ([`Person::picture_from`], [`reels::CommentItem::picture_from`]), which
//! the engine fetches from the CDN alone.
//!
//! **A scan is a job of the command line's beside the app**
//! (`snob_engine::jobs::scan`): asked about from what is stored before its
//! question ([`ScansBackend::scan_cost`]), started only after its yes, and read
//! from its files while it goes. What it kept is crossed and filtered by the
//! engine ([`ScansBackend::scan_kept`], [`ScansBackend::scan_set`]), never here.

use std::path::PathBuf;

use snob_core::flags::Flags;
use snob_core::secret::Secret;
use snob_core::{Epoch, Pk};
use snob_engine::accounts::login::Failure;
use snob_engine::api::CancelToken;
use snob_engine::local::disk::{Size, Volume};
use snob_engine::local::storage::Kind;
use tokio::sync::{mpsc, oneshot, watch};

use self::feed::FeedUnread;
use crate::state::flow::{Found, Method, Named, Update};
use crate::state::prefs::{Appearance, Placement};
use crate::state::profile::{Side, Tab};
use crate::state::updates::Looked;

pub use snob_core::automation::{Automation, Problem};
pub use snob_core::doc::automations::{Going as RunGoing, Kept, KeptKind, Library};
pub use snob_core::doc::mcp::{
    AgentKind, ChatYes, McpClient, McpClientConfig, McpGrantAsked, McpGrants, McpSettings,
};
pub use snob_core::doc::telemetry::{Exported, Recorded, Telemetry};
pub use snob_core::filters::Narrow;
pub use snob_core::sets::ScanSet;
pub use snob_engine::agents::mcp_server::Change as McpChange;
pub use snob_engine::automation::AutomationRun as Run;
pub use snob_engine::automation::automations::Next;

pub mod engine;
pub mod feed;
pub mod posts;
pub mod reels;
#[cfg(feature = "testing")]
pub mod scripted;
pub mod stories;

/// What a call is answered through. A sender dropped without answering
/// reads as the call having failed.
pub type Answer<T> = oneshot::Receiver<T>;

/// An account signed in on this computer, or one the account in use knows
/// ([`ProfileBackend::known_accounts`]), as a view shows it. Every string was made
/// printable where it was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub named: Named,
    pub full_name: Option<String>,
    pub biography: Option<String>,
    /// Its small picture on disk, when one is kept.
    pub picture: Option<PathBuf>,
    /// When that picture was written: a new one in the same place is told
    /// from the one already drawn by it.
    pub picture_kept_at: Option<std::time::SystemTime>,
    /// The account the app acts as.
    pub active: bool,
}

/// What the app found when it started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub found: Found,
    /// Every account signed in here, the one in use first.
    pub accounts: Vec<Account>,
    /// The report of a crash nobody has been shown yet.
    pub crash: Option<String>,
    /// The method chosen shortly before a restart for an update.
    pub resume: Option<Method>,
    /// The accounts that went past the automations' introduction.
    pub introduced: Vec<Pk>,
    /// Whether a scan's results were last shown with their filters open:
    /// never which subfilter (`state::filters`).
    pub filters_open: bool,
    /// Whether the Reels section starts muted (`state::prefs`).
    pub reels_muted: bool,
    /// Whether the story viewer goes on to the next story by itself
    /// (`state::prefs`).
    pub stories_advance: bool,
    /// The engine's development flags, read again: which sections are
    /// offered (`Flow::follow_flags`).
    pub flags: Flags,
}

/// When the session of the account in use is asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCheck {
    /// The person just opened the window: the account's browser is started
    /// now, behind what is shown, rather than at the first profile, list or
    /// reel, which then waited some seconds for it. **The document the
    /// browser loads to be ready is the check**, so where requests leave
    /// from a browser it is asked at every opening and costs Instagram what
    /// the first read would have: its home page, once, and nothing when the
    /// browser is still up. Left alone, the browser closes as any other
    /// (`snob_engine::browser::IDLE`).
    Opening,
    /// Any other time, the app left open: once a day at most.
    Later,
}

/// What a check of the session found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionChecked {
    /// Instagram no longer takes the session of this account.
    Expired(Named),
    /// Instagram took it, asked through the account's browser: that browser
    /// is up.
    BrowserAnswered,
    /// No browser answered: nothing was sent (a pause, nobody signed in, a
    /// session found to work lately), it was sent without a browser, or it
    /// could not be asked about, the browser not starting included.
    NoBrowserAnswer,
}

/// The browsers a pasted session can be said to come from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Browsers {
    /// Each one installed that snob can use, by the engine's name for it, in
    /// its order of preference.
    pub found: Vec<String>,
    /// The one chosen the last time, when it is still installed.
    pub last: Option<String>,
}

/// What snob keeps on this computer, measured from its files' sizes alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Storage {
    /// The disk snob's data directory is on, when the system said.
    pub disk: Option<Volume>,
    /// What each kind weighs, every account's included, in
    /// [`Kind::ALL`]'s order.
    pub kinds: Vec<(Kind, Size)>,
    /// What each account with a directory here holds, signed in or not: the
    /// one in use first, then the others signed in, then the rest.
    pub accounts: Vec<AccountStorage>,
}

/// What one account with a directory here holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStorage {
    pub pk: Pk,
    pub username: Option<String>,
    /// Whether a session of it is signed in here; one that is not left its
    /// files behind.
    pub signed_in: bool,
    /// Its history: its database (lists, captures, the monitor's work and
    /// what paces it), and its jobs and their results.
    pub history: Size,
    /// Its views' cache.
    pub cache: Size,
}

/// What clearing the cache freed, and whether all of it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cleared {
    pub freed: Size,
    pub whole: bool,
}

/// What forgetting history freed, and of how many accounts it was not
/// forgotten.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Forgotten {
    pub freed: Size,
    /// Accounts left alone because a job or a run of theirs was going.
    pub busy: usize,
    /// Accounts the disk or the database refused, logged.
    pub failed: usize,
}

/// How a sign-in ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignIn {
    /// The session is stored and its account is the one in use.
    Done(Account),
    /// The person closed the login window, or canceled.
    GaveUp,
    Failed {
        why: Failure,
        /// The code the failure was logged under.
        id: String,
        /// Until when Instagram asked the account to wait, when it did.
        until: Option<Epoch>,
    },
}

/// Accounts, sessions, sign-in, sign-out and pause state.
pub trait AuthBackend: Send + Sync + 'static {
    /// What is on this computer: read from files alone, nothing sent.
    fn load(&self) -> Answer<Loaded>;

    /// The browsers installed that a session can be sent as. Nothing is
    /// sent: each is asked its version, on this computer.
    fn browsers(&self) -> Answer<Browsers>;

    /// Signs in with a pasted session ID, as the browser called `browser`:
    /// the one the session was copied from, **which its requests are sent
    /// as from then on, that browser's later versions included**
    /// (`snob_engine::browser::refresh_user_agent`). With none named, as
    /// the first one found.
    fn sign_in_with(&self, session_id: Secret, browser: Option<String>) -> Answer<SignIn>;

    /// Signs in through a window of snob's own browser, as `renewing` when
    /// that account's session expired. `stop` closes the window and ends it
    /// as given up.
    fn sign_in_in_a_window(&self, renewing: Option<Pk>, stop: CancelToken) -> Answer<SignIn>;

    /// Signs `pk` out of this computer, and answers with the accounts left;
    /// or, when nothing was signed out because what runs for it could not
    /// be stopped, with the code that was logged.
    fn sign_out(&self, pk: Pk) -> Answer<Result<Vec<Account>, String>>;

    /// Makes `pk` the account in use, and answers with the accounts.
    fn switch_to(&self, pk: Pk) -> Answer<Vec<Account>>;

    /// Until when Instagram asked the account in use to wait, when it did.
    /// Read from its budget; nothing is sent.
    fn paused_until(&self) -> Answer<Option<Epoch>>;

    /// Whether Instagram still takes the session of the account in use.
    /// **Asked of Instagram once a day at most, and never during a pause**.
    /// **At the window's opening it also starts the account's browser**
    /// ([`SessionCheck::Opening`]), which is up only when the answer says
    /// it answered.
    fn expired_session(&self, check: SessionCheck) -> Answer<SessionChecked>;

    /// Remembers the method chosen before a restart for an update, or with
    /// `None` forgets it.
    fn remember_method(&self, method: Option<Method>);
}

/// Profiles, highlights, post tabs, profile pictures and known accounts.
pub trait ProfileBackend: Send + Sync + 'static {
    /// What `viewer`, the account the view acts as, was last shown of
    /// `who`, at once: **read from its cache, nothing sent**
    /// (`snob_engine::cache`). None when nothing is kept, or when `viewer` is
    /// no longer the one in use.
    ///
    /// **Every call here that acts as an account takes `viewer`**, the one
    /// the view believes it acts as, and is refused (`Unread::NoSession`, or
    /// nothing) when that is no longer the account in use: the view then
    /// reads again who is signed in, and nothing is read, sent or shown as
    /// somebody else.
    fn profile_kept(&self, who: Named, viewer: Pk) -> Answer<Option<Profile>>;

    /// `who`'s profile read now: the profile, and its highlights' tray when
    /// it says it has some. **No story is read**: the profile says whether
    /// one is up, and that is all a page shows of it.
    fn profile(&self, who: Named, viewer: Pk) -> Answer<Result<Profile, Unread>>;

    /// The first page of `who`'s `tab`, its small pictures on disk: one
    /// request, asked once the tab is shown. A post's picture already kept
    /// is not downloaded again.
    fn tiles(&self, who: Named, tab: Tab, viewer: Pk) -> Answer<Result<Tiles, Unread>>;

    /// The first page of `who`'s `tab` `viewer` was last shown, at once:
    /// **read from its cache, nothing sent**. None when nothing is kept.
    fn tiles_kept(&self, who: Named, tab: Tab, viewer: Pk) -> Answer<Option<Tiles>>;

    /// The page of `who`'s `tab` that `after` points at, handed out by the
    /// page before ([`Tiles::next`]): **one request, a step after the page
    /// before and past any rest the account's sitting owes**
    /// (`snob_engine::posts::page_after`), until `stop`. `resting` says
    /// until when it rests, and `None` once it no longer does. **A page
    /// that failed leaves `after` where it was**, to be asked again from;
    /// one that came hands out the cursor after it, and `after` is spent.
    /// A cursor is read once at a time, and only as `viewer`, the account
    /// in use it was handed out to: a signing in or out and a change of
    /// account let go of every cursor. One not held reads nothing and is
    /// answered [`Unread::Failed`] with no code, as a page stopped is.
    fn more_tiles(
        &self,
        who: Named,
        tab: Tab,
        after: Cursor,
        viewer: Pk,
        resting: watch::Sender<Option<Epoch>>,
        stop: CancelToken,
    ) -> Answer<Result<Tiles, Unread>>;

    /// The accounts the account in use already knows whose username begins
    /// with `typed`, at most `limit`, each with the small picture the cache
    /// keeps: **read from its database, nothing sent**
    /// (`snob_engine::cache::known_named`).
    fn known_accounts(&self, typed: String, limit: usize) -> Answer<Vec<Account>>;

    /// The small pictures of `wanted`, rows a list shows, each by its pk and
    /// the address its list answered ([`Person::picture_from`]): **the one
    /// the cache keeps at once, else one download from the CDN, never from
    /// the API**, a few at a time and at most a small picture's weight each
    /// (`cache::Keeper::fetch_picture`), until `stop`. Each is told on
    /// `came` as it is on disk, `true` when it was downloaded now; one that
    /// could not be fetched is not told. **At most [`MOST_PICTURES`] rows a
    /// call**: those past them are not looked at, to be asked again.
    fn pictures(
        &self,
        wanted: Vec<(Pk, String)>,
        viewer: Pk,
        came: mpsc::UnboundedSender<(Pk, PathBuf, bool)>,
        stop: CancelToken,
    ) -> Answer<()>;

    /// `who`'s picture at the largest size its profile names, on disk:
    /// fetched from the CDN once, for the viewer, from where the last read
    /// of its profile named it, an app started since included. None when
    /// there is none.
    fn full_picture(&self, who: Named, viewer: Pk) -> Answer<Option<PathBuf>>;

    /// The bytes of the largest picture of `who` on disk, for the clipboard.
    fn picture_bytes(&self, who: Named, viewer: Pk) -> Answer<Option<Vec<u8>>>;

    /// Copies the largest picture of `who` on disk into `folder`, **the
    /// system's downloads or one the person chose**, under a name of its
    /// own that replaces nothing, and answers the file made.
    fn save_picture(&self, who: Named, viewer: Pk, folder: PathBuf) -> Answer<Option<PathBuf>>;

    /// Follows `who` when `wanted`, else unfollows it, which also withdraws
    /// a request it has not answered: **the person's press, one read of the
    /// profile and one write** (`snob_engine::api::writes::Follow`). How the
    /// viewer stands with it now, as Instagram answered; a write the bucket
    /// would hold past half a minute is not sent ([`FeedUnread::Later`]).
    fn follow(&self, who: Named, wanted: bool, viewer: Pk) -> Answer<Result<Standing, FeedUnread>>;
}

/// How the viewer stands with an account after a follow or an unfollow:
/// none where the answer did not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub following: Option<bool>,
    pub requested: Option<bool>,
}

/// Lists, scan jobs, stored scan crossings and scan rows.
pub trait ScansBackend: Send + Sync + 'static {
    /// What was stored of `owner`'s `side` list, at once: the engine's list
    /// served from storage (`cache`, the command line's `--offline`),
    /// **nothing sent**, so it may be asked before the question another
    /// account's list needs. None when nothing whole is stored, or when
    /// `viewer`, the account the view acts as, is no longer the one in use.
    ///
    /// **Every call here that acts as an account takes `viewer`**, as
    /// [`ProfileBackend::profile_kept`] says.
    fn list_kept(&self, owner: Named, side: Side, viewer: Pk) -> Answer<Option<Listed>>;

    /// Reads `owner`'s `side` list as `viewer`, telling `walked` what is
    /// read as each page comes, until `stop`. **Another account's only after
    /// the person said yes** (`state::profile::asks_first`): the view asks,
    /// and this is the engine's list with that yes given in advance. **Refused
    /// as `NoSession` when `viewer`, the account the view asked as, is no
    /// longer the one in use here**: the view reads again who is signed in.
    fn list(
        &self,
        owner: Named,
        side: Side,
        viewer: Pk,
        walked: watch::Sender<Walked>,
        stop: CancelToken,
    ) -> Answer<Result<Listed, Unread>>;

    /// What scanning `owner`'s two lists would cost, as `viewer`, the
    /// account in use: `snob scan --dry-run`'s estimate, **from what is
    /// stored and the session, nothing sent**, so it is answered in a pause
    /// too. Refused as `NoSession` when `viewer` is no longer the one in use.
    fn scan_cost(&self, owner: Named, viewer: Pk) -> Answer<Result<Cost, Unread>>;

    /// Starts a scan of `owner`'s two lists as a job of `viewer`, the account
    /// in use, through the `snob` beside the app. **Only after the app's
    /// question, asked as `viewer`, was answered yes**: another account's is
    /// started with that yes given. Refused as `NoSession` when `viewer` is
    /// no longer the one in use.
    fn start_scan(&self, owner: Named, viewer: Pk) -> Answer<Result<Scanning, NotStarted>>;

    /// The job of `viewer`, the account in use, that is going, if one is: a
    /// scan, or another walk and the lists it reads. **From the job's files
    /// alone.** Nothing when `viewer` is no longer the one in use.
    fn scan_going(&self, viewer: Pk) -> Answer<Going>;

    /// Where `scan` is, read from its job's files; None once its job is
    /// gone. **An error is a read that failed this time**, which says
    /// nothing of how the scan goes: never that it ended.
    fn scan_progress(&self, scan: Scanning) -> Answer<Result<Option<ScanProgress>, Unread>>;

    /// Asks `scan`'s job to stop, by its file: what it read is kept. False
    /// when it was over already.
    fn stop_scan(&self, scan: Scanning) -> Answer<bool>;

    /// The scan of `owner` stored, as `viewer`, the account in use: **the newest pair
    /// of whole captures of one moment** (`api::lists::StoredScan`, beside
    /// its row of `api::history::Scans`), its counts
    /// under each subfilter, who of the account in use's following follow
    /// it, and why a later scan did not finish. Nothing sent. None when
    /// neither list was ever read whole, or when `viewer` is no longer the
    /// one in use.
    fn scan_kept(&self, owner: Named, viewer: Pk) -> Answer<Option<Scan>>;

    /// The rows of `set` of `owner`'s stored scan under `narrow`, crossed and
    /// filtered by the engine (`Scanned::set`) out of the pair it last
    /// crossed (`cross::Crossings`), as `viewer`. Nothing sent.
    /// None without a pair of one moment, or when `viewer` is no longer the
    /// one in use.
    fn scan_set(
        &self,
        owner: Named,
        set: ScanSet,
        narrow: Option<Narrow>,
        viewer: Pk,
    ) -> Answer<Option<Listed>>;

    /// Whether a `snob` is beside the app to run a scan's job
    /// (`front::snob_beside_the_app`): found when the app started, or since.
    /// Asked on every frame that draws a scan's button, so it reads nothing
    /// itself.
    fn has_snob(&self) -> bool;

    /// Every account whose lists are stored, as a scan, as `viewer`, the
    /// account in use: **its own first**, then the newest (`api::history::Scans`),
    /// with the same counts its profile shows. Nothing sent, and nothing
    /// answered when `viewer` is no longer the one in use.
    fn scans(&self, viewer: Pk) -> Answer<Vec<ScanRow>>;

    /// Remembers whether a scan's results' filters are open, for the next
    /// results shown: **never which subfilter**.
    fn remember_filters_open(&self, open: bool);
}

/// Automations, schedules, problems, history and on-demand runs.
/// Which of a webhook's secrets the keyring keeps: never the secrets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WebhookSecrets {
    pub token: bool,
    pub signing_key: bool,
}

/// What was typed into a webhook's secret fields.
#[derive(Debug, Clone, Default)]
pub struct TypedWebhookSecrets {
    pub token: Option<snob_core::secret::Secret>,
    pub signing_key: Option<snob_core::secret::Secret>,
    /// Both taken out of the keyring.
    pub forget: bool,
}

pub trait AutomationsBackend: Send + Sync + 'static {
    /// Every automation, `watch.toml`'s first (`snob_engine::automations`).
    /// Read from files: nothing is sent.
    fn automations(&self) -> Answer<Vec<Automation>>;

    /// What keeps `automation` from running among the others: its own
    /// problems and its clashes with every other one.
    fn automation_problems(&self, automation: Automation) -> Answer<Vec<Problem>>;

    /// Keeps `automation`, finished or not, or says it could not be kept.
    fn save_automation(&self, automation: Automation) -> Answer<Result<(), NotKept>>;

    /// Removes the automation `id`, its history and its webhooks' secrets:
    /// never `watch.toml`'s.
    fn remove_automation(&self, id: String) -> Answer<bool>;

    /// Whether this computer shows the notifications of "Notify me".
    fn notifications_available(&self) -> bool;

    /// Which of the token and the signing key the keyring keeps for the
    /// webhook `node` of the automation `id`.
    fn webhook_secrets(&self, id: String, node: u32) -> Answer<WebhookSecrets>;

    /// Keeps in the keyring what was typed for the webhook `node` of the
    /// automation `id`: a secret typed replaces the one kept, one left
    /// empty keeps it, and one `forget`ten goes.
    fn keep_webhook_secrets(
        &self,
        id: String,
        node: u32,
        typed: TypedWebhookSecrets,
    ) -> Answer<Result<(), NotKept>>;

    /// An id no automation has.
    fn new_automation_id(&self) -> Answer<String>;

    /// The newest runs of the automation `id`, the newest first.
    fn automation_runs(&self, id: String) -> Answer<Vec<Run>>;

    /// Every automation with its newest run: **what the app reads on a clock
    /// to tell of the runs** (`ui::notices`), which is nobody's act and is
    /// recorded as none.
    fn runs_looked_at(&self) -> Answer<Vec<(Automation, Option<Run>)>>;

    /// What the automation `id` kept of its runs, the newest first; none
    /// when it cannot be read.
    fn automation_library(&self, id: String) -> Answer<Option<Library>>;

    /// When `automation` is next due, from its schedules and its last run.
    fn next_automation_run(&self, automation: Automation) -> Answer<Next>;

    /// Starts a run of the automation `id` at once, as `snob watch once
    /// --automation <id>`: the answer is whether it started, or why not.
    fn run_automation(&self, id: String) -> Answer<Result<(), RunRefused>>;

    /// Remembers that `pk` went past the automations' introduction, which
    /// is not shown to it again.
    fn remember_introduced(&self, pk: Pk);

    /// Runs what is due of every schedule, as a timer would (`snob watch
    /// once --when-due`): what the app does every 15 minutes while it runs,
    /// its window open or not. Nothing in a test build.
    fn run_due_automations(&self);

    /// Whether the app starts with the person's sign-in, hidden in the
    /// notification area (`api::app::Settings`): read from the system.
    fn starts_with_system(&self) -> Answer<bool>;

    /// Turns starting with the system on or off: the answer is whether the
    /// system took it.
    fn start_with_system(&self, on: bool) -> Answer<bool>;

    /// Whether closing the window leaves the app running in the
    /// notification area.
    fn keeps_in_tray(&self) -> Answer<bool>;

    /// Remembers whether closing the window leaves the app running.
    fn remember_keeps_in_tray(&self, on: bool);

    /// Whether the app keeps what its person looks at to itself
    /// (`api::app::Settings`): on unless turned off.
    fn incognito(&self) -> Answer<bool>;

    /// Remembers whether the app is incognito.
    fn remember_incognito(&self, on: bool);

    /// Whether starting with the system was already offered after a first
    /// automation was saved: it is offered once.
    fn offered_start_with_system(&self) -> Answer<bool>;

    /// Remembers that it was offered.
    fn remember_offered_start_with_system(&self);

    /// Whether anything runs the automations on their schedules now: a
    /// timer, `snob watch`, or this app, asked within 30 minutes.
    fn scheduler_alive(&self) -> Answer<bool>;

    /// What the run `run` reads now and how far it is, when it goes and
    /// says: read from what the run writes down, nothing sent.
    fn run_going(&self, run: i64) -> Answer<Option<RunGoing>>;

    /// The automations whose runs no notification tells of, by their ids.
    fn quiet_automations(&self) -> Answer<Vec<String>>;

    /// Remembers whether the runs of the automation `id` are told.
    fn remember_quiet_automation(&self, id: String, quiet: bool);

    /// Says the app is `open` and tells of the runs itself, so a run shows
    /// no notification of its own beside the app's, or that it leaves.
    /// Answers with when it was last open before this, if ever.
    fn tell_of_runs(&self, open: bool) -> Answer<Option<Epoch>>;
}

/// Local storage, preferences, updates, logging and diagnostic reports.
pub trait StorageBackend: Send + Sync + 'static {
    /// What snob keeps on this computer. **From metadata only**: no
    /// database is opened.
    fn storage(&self) -> Answer<Storage>;

    /// Removes the cache of `only`, or with `None` of every account here,
    /// and nothing else (`snob_engine::storage::clear_cache`): what a view
    /// showed at once, which its requests fetch again.
    fn clear_cache(&self, only: Option<Pk>) -> Answer<Cleared>;

    /// Forgets the history of `only`, or with `None` of every account with
    /// a directory here (`snob_engine::storage::forget_history`): its lists,
    /// captures, the monitor's work, its jobs and its cache. **Never its
    /// session, its browser, nor what paces it.** An account with a job or
    /// a run going is left alone and counted.
    fn forget_history(&self, only: Option<Pk>) -> Answer<Forgotten>;

    /// Remembers where the window is, to open there the next time.
    fn remember_window(&self, placement: Placement);

    /// Remembers the theme and the language chosen, for the next start.
    fn remember_appearance(&self, appearance: Appearance);

    /// Whether a newer version is out.
    fn check_for_update(&self) -> Answer<Update>;

    /// Asks again, for the person who pressed for it, whether a newer
    /// version is out: GitHub is asked even with automatic updates off.
    /// A copy snob replaces itself is offered the install whatever they are
    /// ([`Looked::Ready`]), the press being consent to that version alone;
    /// a version any other copy does not install is still said
    /// ([`Looked::ByItsManager`]). A check nobody answered and a copy that
    /// asks for none are told apart.
    fn look_for_update(&self) -> Answer<Looked>;

    /// Fetches the newer version, saying how far it has come as a whole
    /// number from 0 to 100 when the size is known, and answers whether it
    /// is ready to restart into.
    fn fetch_update(&self, progress: watch::Sender<Option<u8>>) -> Answer<bool>;

    /// This copy's version, as snob's releases are numbered: the one a
    /// newer version is compared with.
    fn version(&self) -> String;

    /// The log's switch for the detailed level: until when it is on.
    fn detailed_until(&self) -> Option<Epoch>;

    /// Turns the log's detailed level on, for a day, or off.
    fn set_detailed(&self, on: bool);

    /// Where the log is kept.
    fn logs_dir(&self) -> PathBuf;

    /// The diagnostic report: recent log lines with accounts made anonymous,
    /// and what the system is.
    fn diagnostic_report(&self) -> Answer<String>;

    /// Marks the crash report [`Loaded::crash`] carried as shown.
    fn crash_shown(&self);

    /// Saves what a session ending must not lose, the app staying as it
    /// is: where the window is when one is open, what the browsers kept of
    /// each session, and what is recorded of the app's use. Safe to ask
    /// again, since an end of a session can be called off and come back.
    fn save_before_shutdown(&self, placement: Option<Placement>) -> Answer<()>;

    /// Closes the engine (writing back rotated cookies) and records the
    /// end of the app, once, as the app leaves: nothing runs on the engine
    /// after it.
    fn prepare_shutdown(&self) -> Answer<()>;
}

/// The Reels section and its persisted preferences.
pub trait ReelsBackend: Send + Sync + 'static {
    /// The Reels section's backend.
    fn reels(&self) -> std::sync::Arc<dyn reels::Reels>;

    /// Remembers whether the Reels section is muted across visits and restarts.
    fn remember_reels_muted(&self, muted: bool);
}

/// The story viewer and what it remembers.
pub trait StoriesBackend: Send + Sync + 'static {
    /// The story viewer's backend.
    fn stories(&self) -> std::sync::Arc<dyn stories::Stories>;

    /// Remembers whether the viewer goes on to the next story by itself.
    fn remember_stories_advance(&self, on: bool);
}

/// The post viewer.
pub trait PostsBackend: Send + Sync + 'static {
    /// The post viewer's backend.
    fn posts(&self) -> std::sync::Arc<dyn posts::Posts>;
}

/// Who answers the views: the full set of domain backends composed together.
/// The MCP server's settings (`snob_engine::api::mcp`): what every `snob mcp`
/// started on this computer takes, changed here as `snob mcp settings`
/// changes them, a client's configuration, and the key, **for the clipboard
/// alone**: never logged, shown or written by the app.
pub trait McpBackend: Send + Sync + 'static {
    /// The settings as kept, and the key's state; `None` when they could not
    /// be read.
    fn mcp_settings(&self) -> Answer<Option<McpSettings>>;

    /// Changes them, answering them as kept after, or that they were not.
    fn change_mcp(&self, change: McpChange) -> Answer<Result<McpSettings, NotKept>>;

    /// What `client` adds to its configuration to start a server that takes
    /// them; `None` when it could not be made (no `snob` beside the app).
    fn mcp_client_config(&self, client: McpClient) -> Answer<Option<McpClientConfig>>;

    /// The key; `None` when there is none to copy.
    fn mcp_key(&self) -> Answer<Option<Secret>>;

    /// Makes a key and keeps it in the keyring, in place of the one there
    /// with `replace`: the key made, for the clipboard alone, or that it was
    /// not made.
    fn new_mcp_key(&self, replace: bool) -> Answer<Result<Secret, NotKept>>;

    /// Removes the key from the keyring, or says it was not.
    fn revoke_mcp_key(&self) -> Answer<Result<(), NotKept>>;

    /// The clients allowed over OAuth (`snob mcp --listen --oauth`) and those
    /// asking to be (`api::mcp::Grants`); `None` when they could not be read.
    fn mcp_grants(&self) -> Answer<Option<McpGrants>>;

    /// When what is kept of OAuth last changed, `None` while nothing is:
    /// looked at every few seconds to hear a client asking, **reading
    /// nothing else**, so the grants are read (and their reading recorded)
    /// only when there is something new.
    fn mcp_grants_changed(&self) -> Option<std::time::SystemTime>;

    /// Allows the request `id` with the code its page shows, which the
    /// person typed; that it was not, when the code is not that request's,
    /// it ended, or the file could not be written.
    fn allow_mcp_client(&self, id: String, code: String) -> Answer<Result<McpGrantAsked, NotKept>>;

    /// Refuses the request `id`.
    fn deny_mcp_client(&self, id: String) -> Answer<Result<(), NotKept>>;

    /// Ends the grant `id`, or every one with `None`.
    fn revoke_mcp_grants(&self, id: Option<String>) -> Answer<Result<(), NotKept>>;
}

/// What snob records of its own use (`snob_engine::telemetry`,
/// `api::telemetry`): **an event is a value of `snob_core::telemetry`, which
/// holds no name, path or free text**, pushed onto the process's recorder
/// without waiting; seen, switched, forgotten and exported as
/// `snob telemetry` does; and the notice and the export offered once on
/// this front.
pub trait TelemetryBackend: Send + Sync + 'static {
    /// Records `event`; nothing when recording is off.
    fn record(&self, event: snob_core::telemetry::Event);

    /// Whether snob records, why not, and how much is kept; `None` when it
    /// could not be read.
    fn telemetry(&self) -> Answer<Option<Telemetry>>;

    /// Turns recording on or off, answering as [`Self::telemetry`] after.
    fn turn_telemetry(&self, on: bool) -> Answer<Option<Telemetry>>;

    /// Removes everything recorded, answering as [`Self::telemetry`] after.
    fn forget_recorded(&self) -> Answer<Option<Telemetry>>;

    /// The newest `last` events recorded, oldest first.
    fn recorded(&self, last: u32) -> Answer<Option<Recorded>>;

    /// Writes what was recorded at `depth` into `folder`, under a name of
    /// the engine's own, never over a file: the file, or that it was not.
    fn export_recorded(
        &self,
        depth: snob_core::telemetry::Depth,
        folder: PathBuf,
    ) -> Answer<Result<Exported, NotKept>>;

    /// How much the diagnostic data written to a file holds, as the person
    /// chose in the app: counts at least ([`Depth::Stats`], the default).
    ///
    /// [`Depth::Stats`]: snob_core::telemetry::Depth::Stats
    fn diagnostics_level(&self) -> Answer<snob_core::telemetry::Depth>;

    /// Remembers how much the diagnostic data written to a file holds.
    fn remember_diagnostics_level(&self, depth: snob_core::telemetry::Depth);

    /// Whether the app has yet to say that snob records how it runs.
    fn notice_due(&self) -> Answer<bool>;

    /// The app said it: never again.
    fn notice_shown(&self);

    /// The export waiting to be offered here, after what; none when there
    /// is none or the app offered it already.
    fn offer_due(&self) -> Answer<Option<snob_core::telemetry::OfferAfter>>;

    /// The app offered it: not here again.
    fn offer_shown(&self);

    /// The person said "Not now": it is offered nowhere again.
    fn offer_dismissed(&self);

    /// A new value each time this process raises an offer.
    fn offers(&self) -> watch::Receiver<u64>;
}

pub trait Backend:
    AuthBackend
    + ProfileBackend
    + ScansBackend
    + AutomationsBackend
    + StorageBackend
    + ReelsBackend
    + StoriesBackend
    + PostsBackend
    + McpBackend
    + TelemetryBackend
    + feed::FeedBackend
{
}

impl<
    T: AuthBackend
        + ProfileBackend
        + ScansBackend
        + AutomationsBackend
        + StorageBackend
        + ReelsBackend
        + StoriesBackend
        + PostsBackend
        + McpBackend
        + TelemetryBackend
        + feed::FeedBackend,
> Backend for T
{
}

/// What a scan would cost, as the engine's estimate says it
/// (`actions::lists::estimate::Estimate`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cost {
    /// The most accounts it reads.
    pub accounts: u64,
    /// The fewest and the most seconds of reading, the day's waits left out.
    pub seconds: (u64, u64),
    /// What is left of the day's accounts now.
    pub accounts_left: u64,
    /// It would wait for the day's accounts.
    pub pauses: bool,
    /// About how many times it waits for them: the day's accounts are a
    /// rolling 24 hours.
    pub day_waits: u64,
    /// A list of unknown size is in it, whose first page alone is counted.
    pub unknown: bool,
    /// Each list it would read, as it reads them.
    pub lists: Vec<ListCost>,
    /// Until when Instagram asked the account to wait, when it did.
    pub held_until: Option<Epoch>,
    /// Seconds left of a rest the sitting owes already.
    pub rest_owed: u64,
}

/// What a scan would do of one list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListCost {
    pub side: Side,
    pub fate: Fate,
    pub size: Option<u64>,
    /// Longer than one walk reads ([`most_in_one_walk`]): it would end short,
    /// and a scan of it could not be crossed.
    pub too_long: bool,
}

/// What a scan does of one list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    /// Read recently: read again only if its counter moved.
    ReadIfMoved,
    Read,
    /// Never read here, so how long it is is not known.
    SizeUnknown,
    /// Another snob is reading it.
    Elsewhere,
}

/// The most accounts one walk of a list reads: snob's own cap on pages
/// (`pager::HARD_PAGE_CAP`), not Instagram's.
pub fn most_in_one_walk() -> u64 {
    u64::from(snob_engine::foundations::pager::HARD_PAGE_CAP)
        * u64::from(snob_engine::foundations::pace::ACCOUNTS_PER_PAGE)
}

/// A scan going, as a job of `viewer`'s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scanning {
    /// Its job, by the id the backend handed out: a view hands it back.
    pub id: String,
    /// The account the job is of.
    pub viewer: Pk,
    /// Whose lists it reads.
    pub owner: Named,
    /// It stops if the app is closed (Windows kept it in the app's job).
    pub ends_with_the_app: bool,
}

/// The job of the account in use that is going.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Going {
    Scan(Scanning),
    /// Another walk: whose lists, when known, and which.
    Walk {
        owner_pk: Option<Pk>,
        sides: Vec<Side>,
    },
    Nothing,
}

/// Where a scan is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanProgress {
    /// The list being read.
    pub reading: Option<Side>,
    /// How many of its accounts were read, and of how many it holds.
    pub read: u64,
    pub of: Option<u64>,
    /// Until when it rests as a person would.
    pub resting_until: Option<Epoch>,
    /// Until when it waits for the day's accounts.
    pub day_until: Option<Epoch>,
    /// About how long it has left, the fewest and the most seconds.
    pub left: Option<(u64, u64)>,
    /// The lists it is done with.
    pub done: Vec<Side>,
    /// How it ended, once it has.
    pub ended: Option<ScanEnd>,
}

/// How a scan ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanEnd {
    /// Both lists whole, of one moment.
    Whole,
    /// As `Whole`, and neither list was read: their counters had not moved.
    Unchanged,
    /// Asked to stop: what was read is kept.
    Stopped,
    /// A list ended short, and why.
    Short { side: Side, why: Short },
    /// The two lists were read at different moments.
    Apart,
    /// Anything else, under its exit number.
    Failed(i32),
}

/// Why a list of a scan ended short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Short {
    /// Instagram shows only part of it.
    Limited,
    /// It ended short of what Instagram counts.
    Truncated,
    /// Instagram pushed back: nothing is read until then.
    PushBack {
        until: Option<Epoch>,
    },
    /// Another snob was reading it, until then at the latest.
    Elsewhere {
        until: Option<Epoch>,
    },
    Network,
    /// The session no longer works.
    Session,
    /// It was asked to stop.
    Stopped,
}

/// A change the engine refused or could not keep, which the page says in
/// its own words: **the engine's sentence goes to the log**, never on screen
/// as it is written, in English inside an app that may speak another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotKept;

/// Why a run of an automation was not started, which the page says in
/// its own words: **the engine's reason is never shown as it is written**.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunRefused {
    /// It cannot run as it stands: what keeps it is said on its page.
    CannotRun,
    /// No `snob` is beside the app to run it.
    NoSnob,
    /// A test build starts none.
    TestBuild,
    /// Anything else, which the log says.
    Failed,
}

/// Why no scan was started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotStarted {
    /// Another job of the account is going: a scan of this account, when it
    /// is one.
    Busy(Option<Named>),
    /// Another snob reads one of the lists, until then at the latest.
    Elsewhere(Option<Epoch>),
    /// Instagram asked the account to wait, until then.
    Held(Option<Epoch>),
    /// No `snob` is beside the app to run it.
    NoSnob,
    /// Private, and the account in use does not follow it.
    Hidden,
    NoSession,
    /// This app's own read of one of the lists did not end when told to
    /// stop: **a scan never starts beside it**.
    ReadingHere,
    /// Anything else, under its exit number.
    Failed(i32),
}

/// A scan's counts under one subfilter, or none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub followers: u64,
    pub following: u64,
    pub friends: u64,
    pub fans: u64,
    pub unfollowers: u64,
    /// Who of the account in use's following follow the account; None when
    /// that is not shown ([`Mutuals`]).
    pub followed_by: Option<u64>,
}

/// Whether a stored scan's lists can be crossed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crossable {
    /// A pair of one moment.
    Yes,
    /// Both read whole, but at different moments.
    Apart,
    /// This list was never read whole.
    Missing(Side),
}

/// Who of the account in use's following follow the account scanned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mutuals {
    /// It is the account in use: that is its friends.
    Own,
    Shown,
    /// Its following stored is older than a day.
    Stale,
    /// Its following was never read whole.
    Nothing,
}

/// An account's scan as it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    /// When its newer list was read.
    pub taken_at: Epoch,
    /// How many followers and following were read.
    pub read: (u64, u64),
    /// Its counts with no subfilter, then under each, in `Narrow::ALL`'s
    /// order; none unless it can be crossed.
    pub tallies: Vec<(Option<Narrow>, Tally)>,
    pub crossable: Crossable,
    pub followed_by: Mutuals,
    /// A scan after it that did not finish: which list, when, and why.
    pub unfinished: Option<(Side, Epoch, Short)>,
}

impl Scan {
    /// Its counts under `narrow`, or with none.
    pub fn tally(&self, narrow: Option<Narrow>) -> Option<&Tally> {
        self.tallies
            .iter()
            .find(|(of, _)| *of == narrow)
            .map(|(_, tally)| tally)
    }
}

/// One account's scan, as Home lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRow {
    pub owner: Named,
    /// It is the account in use.
    pub own: bool,
    pub taken_at: Option<Epoch>,
    /// Its counts, when its lists can be crossed.
    pub counts: Option<Tally>,
    /// Who came and went of each list since the scan before, gained then
    /// lost; None with no scan before.
    pub changes: Option<Vec<(Side, u64, u64)>>,
    /// Its lists were read at different moments.
    pub apart: bool,
    /// This list of it was never read whole.
    pub missing: Option<Side>,
    /// A scan after it did not finish.
    pub unfinished: bool,
}

/// An account's profile, as its page shows it. Every string was made
/// printable where it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Its pk, and its username as Instagram spells it.
    pub named: Named,
    pub full_name: Option<String>,
    pub biography: Option<String>,
    pub external_url: Option<String>,
    pub category: Option<String>,
    pub is_private: bool,
    pub is_verified: bool,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub posts: Option<u64>,
    /// A story is up, as the profile says: **nothing of it is read** until
    /// its viewer opens (`stories`).
    pub story_up: bool,
    /// Its small picture on disk, when one is kept.
    pub picture: Option<PathBuf>,
    pub highlights: Vec<Highlight>,
    /// Whether the viewer may see its posts, lists and highlights: not
    /// known until it is read.
    pub visible: Option<bool>,
    /// How the viewer and the account stand, for another's.
    pub you_follow: Option<bool>,
    pub follows_you: Option<bool>,
    /// The viewer asked to follow it and it has not answered: known from a
    /// read alone.
    pub you_requested: Option<bool>,
    /// Read now, rather than what was kept from an earlier read.
    pub read: bool,
}

/// One highlight under a bio: its title and its cover on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    pub id: String,
    pub title: String,
    pub cover: Option<PathBuf>,
}

/// What a post is, as its tile marks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKind {
    Photo,
    Video,
    Reel,
    /// A carousel, and how many items it holds.
    Carousel(usize),
}

/// One post as a grid or a list shows it, from afar: what its tab's page
/// said of it. Opened, it is read again whole (`backend::posts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    /// As its address carries it.
    pub code: String,
    pub kind: TileKind,
    /// Its small picture on disk, when it came.
    pub thumb: Option<PathBuf>,
    /// The first line of its caption.
    pub caption: Option<String>,
    /// Whose it is, on a tab of other accounts' posts.
    pub owner: Option<String>,
    pub taken_at: Option<Epoch>,
    /// None under hidden counts.
    pub likes: Option<u64>,
    pub comments: Option<u64>,
    /// A video's plays, or its views where Instagram counts views instead.
    pub plays: Option<u64>,
    pub pinned: bool,
    /// Instagram labels it as made or changed with AI: the method its label
    /// names (`snob_core::model::post::Post::ai_label`).
    pub ai_label: Option<String>,
}

/// A page of a tab.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tiles {
    pub tiles: Vec<Tile>,
    /// There are more past it.
    pub more: bool,
    /// Where the page after it is read from ([`ProfileBackend::more_tiles`]):
    /// none past the tab's end, past the most pages a visit reads, or on a
    /// page kept from before.
    pub next: Option<Cursor>,
}

/// How many rows' small pictures one [`ProfileBackend::pictures`] call looks at:
/// the rows a list's window shows at twice the text size and more, and a
/// few around them.
pub const MOST_PICTURES: usize = 48;

/// Where a tab reads on, as the backend handed it out: **a view holds it and
/// hands it back, and never makes one**. What it stands for (the cursor
/// Instagram handed out, the pages read, the tab's navigation) stays with
/// the backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cursor(u64);

/// Why something was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// Private, and the viewer does not follow it.
    Hidden,
    /// Instagram asked for a pause, until then when it said.
    Paused(Option<Epoch>),
    /// No account is signed in, or its session stopped working.
    NoSession,
    /// The account answers to nobody by that name.
    Nobody,
    /// The account blocks the viewer: anybody signed out is shown it.
    BlocksYou,
    /// Another snob is walking the list right now (`walked_elsewhere`).
    Elsewhere,
    /// Anything else, under the code it was logged as.
    Failed(String),
}

/// One account of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub named: Named,
    pub full_name: Option<String>,
    pub is_private: bool,
    pub is_verified: bool,
    /// Its small picture on disk, when the cache keeps one.
    pub picture: Option<PathBuf>,
    /// Where its small picture is on the CDN, as the list answered it:
    /// what [`ProfileBackend::pictures`] is asked for. None for an account that
    /// keeps Instagram's default picture, which draws its initial.
    pub picture_from: Option<String>,
    /// Whether the account in use follows it, as the walk read it, with its
    /// own follows and unfollows through snob since; None when not known.
    pub you_follow: Option<bool>,
    /// Whether the account in use asked to follow it and is not answered
    /// yet, known with [`Person::you_follow`] or not at all.
    pub you_requested: Option<bool>,
}

/// A list as far as it is read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walked {
    pub people: Vec<Person>,
    /// How many the account says it holds, once known.
    pub expected: Option<u64>,
}

/// A list once it is read, whole or as far as it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub people: Vec<Person>,
    /// It is the whole list.
    pub whole: bool,
    /// When the walk it is the answer of ended, read now or stored.
    pub taken_at: Epoch,
    /// Instagram said it shows only part of the list, which is then not
    /// whole.
    pub limited: Option<crate::state::people::Limited>,
}

/// An answer already known.
pub fn answered<T>(value: T) -> Answer<T> {
    let (answer, answered) = oneshot::channel();
    // The receiver is right here.
    let _ = answer.send(value);
    answered
}
