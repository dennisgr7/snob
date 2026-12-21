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

pub type Answer<T> = oneshot::Receiver<T>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub named: Named,
    pub full_name: Option<String>,
    pub biography: Option<String>,
    pub picture: Option<PathBuf>,
    pub picture_kept_at: Option<std::time::SystemTime>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub found: Found,
    pub accounts: Vec<Account>,
    pub crash: Option<String>,
    pub resume: Option<Method>,
    pub introduced: Vec<Pk>,
    pub filters_open: bool,
    pub reels_muted: bool,
    pub stories_advance: bool,
    pub flags: Flags,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCheck {
    Opening,
    Later,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionChecked {
    Expired(Named),
    BrowserAnswered,
    NoBrowserAnswer,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Browsers {
    pub found: Vec<String>,
    pub last: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Storage {
    pub disk: Option<Volume>,
    pub kinds: Vec<(Kind, Size)>,
    pub accounts: Vec<AccountStorage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStorage {
    pub pk: Pk,
    pub username: Option<String>,
    pub signed_in: bool,
    pub history: Size,
    pub cache: Size,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cleared {
    pub freed: Size,
    pub whole: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Forgotten {
    pub freed: Size,
    pub busy: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignIn {
    Done(Account),
    GaveUp,
    Failed {
        why: Failure,
        id: String,
        until: Option<Epoch>,
    },
}

pub trait AuthBackend: Send + Sync + 'static {
    fn load(&self) -> Answer<Loaded>;

    fn browsers(&self) -> Answer<Browsers>;

    fn sign_in_with(&self, session_id: Secret, browser: Option<String>) -> Answer<SignIn>;

    fn sign_in_in_a_window(&self, renewing: Option<Pk>, stop: CancelToken) -> Answer<SignIn>;

    fn sign_out(&self, pk: Pk) -> Answer<Result<Vec<Account>, String>>;

    fn switch_to(&self, pk: Pk) -> Answer<Vec<Account>>;

    fn paused_until(&self) -> Answer<Option<Epoch>>;

    fn expired_session(&self, check: SessionCheck) -> Answer<SessionChecked>;

    fn remember_method(&self, method: Option<Method>);
}

pub trait ProfileBackend: Send + Sync + 'static {
    fn profile_kept(&self, who: Named, viewer: Pk) -> Answer<Option<Profile>>;

    fn profile(&self, who: Named, viewer: Pk) -> Answer<Result<Profile, Unread>>;

    fn tiles(&self, who: Named, tab: Tab, viewer: Pk) -> Answer<Result<Tiles, Unread>>;

    fn tiles_kept(&self, who: Named, tab: Tab, viewer: Pk) -> Answer<Option<Tiles>>;

    fn more_tiles(
        &self,
        who: Named,
        tab: Tab,
        after: Cursor,
        viewer: Pk,
        resting: watch::Sender<Option<Epoch>>,
        stop: CancelToken,
    ) -> Answer<Result<Tiles, Unread>>;

    fn known_accounts(&self, typed: String, limit: usize) -> Answer<Vec<Account>>;

    fn pictures(
        &self,
        wanted: Vec<(Pk, String)>,
        viewer: Pk,
        came: mpsc::UnboundedSender<(Pk, PathBuf, bool)>,
        stop: CancelToken,
    ) -> Answer<()>;

    fn full_picture(&self, who: Named, viewer: Pk) -> Answer<Option<PathBuf>>;

    fn picture_bytes(&self, who: Named, viewer: Pk) -> Answer<Option<Vec<u8>>>;

    fn save_picture(&self, who: Named, viewer: Pk, folder: PathBuf) -> Answer<Option<PathBuf>>;

    fn follow(&self, who: Named, wanted: bool, viewer: Pk) -> Answer<Result<Standing, FeedUnread>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub following: Option<bool>,
    pub requested: Option<bool>,
}

pub trait ScansBackend: Send + Sync + 'static {
    fn list_kept(&self, owner: Named, side: Side, viewer: Pk) -> Answer<Option<Listed>>;

    fn list(
        &self,
        owner: Named,
        side: Side,
        viewer: Pk,
        walked: watch::Sender<Walked>,
        stop: CancelToken,
    ) -> Answer<Result<Listed, Unread>>;

    fn scan_cost(&self, owner: Named, viewer: Pk) -> Answer<Result<Cost, Unread>>;

    fn start_scan(&self, owner: Named, viewer: Pk) -> Answer<Result<Scanning, NotStarted>>;

    fn scan_going(&self, viewer: Pk) -> Answer<Going>;

    fn scan_progress(&self, scan: Scanning) -> Answer<Result<Option<ScanProgress>, Unread>>;

    fn stop_scan(&self, scan: Scanning) -> Answer<bool>;

    fn scan_kept(&self, owner: Named, viewer: Pk) -> Answer<Option<Scan>>;

    fn scan_set(
        &self,
        owner: Named,
        set: ScanSet,
        narrow: Option<Narrow>,
        viewer: Pk,
    ) -> Answer<Option<Listed>>;

    fn has_snob(&self) -> bool;

    fn scans(&self, viewer: Pk) -> Answer<Vec<ScanRow>>;

    fn remember_filters_open(&self, open: bool);

    fn asks_before_own_scan(&self) -> Answer<bool>;

    fn remember_asks_before_own_scan(&self, ask: bool);
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WebhookSecrets {
    pub token: bool,
    pub signing_key: bool,
}

#[derive(Debug, Clone, Default)]
pub struct TypedWebhookSecrets {
    pub token: Option<snob_core::secret::Secret>,
    pub signing_key: Option<snob_core::secret::Secret>,
    pub forget: bool,
}

pub trait AutomationsBackend: Send + Sync + 'static {
    fn automations(&self) -> Answer<Option<Vec<Automation>>>;

    fn automation_problems(&self, automation: Automation) -> Answer<Vec<Problem>>;

    fn save_automation(&self, automation: Automation) -> Answer<Result<(), NotKept>>;

    fn remove_automation(&self, id: String) -> Answer<bool>;

    fn notifications_available(&self) -> bool;

    fn webhook_secrets(&self, id: String, node: u32) -> Answer<WebhookSecrets>;

    fn keep_webhook_secrets(
        &self,
        id: String,
        node: u32,
        typed: TypedWebhookSecrets,
    ) -> Answer<Result<(), NotKept>>;

    fn new_automation_id(&self) -> Answer<String>;

    fn automation_runs(&self, id: String) -> Answer<Vec<Run>>;

    fn runs_looked_at(&self) -> Answer<Vec<(Automation, Option<Run>)>>;

    fn automation_library(&self, id: String) -> Answer<Option<Library>>;

    fn next_automation_run(&self, automation: Automation) -> Answer<Next>;

    fn run_automation(&self, id: String) -> Answer<Result<(), RunRefused>>;

    fn remember_introduced(&self, pk: Pk);

    fn run_due_automations(&self);

    fn starts_with_system(&self) -> Answer<bool>;

    fn start_with_system(&self, on: bool) -> Answer<bool>;

    fn keeps_in_tray(&self) -> Answer<bool>;

    fn remember_keeps_in_tray(&self, on: bool);

    fn incognito(&self) -> Answer<bool>;

    fn remember_incognito(&self, on: bool);

    fn offered_start_with_system(&self) -> Answer<bool>;

    fn remember_offered_start_with_system(&self);

    fn scheduler_alive(&self) -> Answer<bool>;

    fn run_going(&self, run: i64) -> Answer<Option<RunGoing>>;

    fn quiet_automations(&self) -> Answer<Vec<String>>;

    fn remember_quiet_automation(&self, id: String, quiet: bool);

    fn tell_of_runs(&self, open: bool) -> Answer<Option<Epoch>>;
}

pub trait StorageBackend: Send + Sync + 'static {
    fn storage(&self) -> Answer<Storage>;

    fn clear_cache(&self, only: Option<Pk>) -> Answer<Cleared>;

    fn forget_history(&self, only: Option<Pk>) -> Answer<Forgotten>;

    fn remember_window(&self, placement: Placement);

    fn remember_appearance(&self, appearance: Appearance);

    fn check_for_update(&self) -> Answer<Update>;

    fn look_for_update(&self) -> Answer<Looked>;

    fn fetch_update(&self, progress: watch::Sender<Option<u8>>) -> Answer<bool>;

    fn version(&self) -> String;

    fn detailed_until(&self) -> Option<Epoch>;

    fn set_detailed(&self, on: bool);

    fn logs_dir(&self) -> PathBuf;

    fn diagnostic_report(&self) -> Answer<String>;

    fn crash_shown(&self);

    fn save_before_shutdown(&self, placement: Option<Placement>) -> Answer<()>;

    fn prepare_shutdown(&self) -> Answer<()>;
}

pub trait ReelsBackend: Send + Sync + 'static {
    fn reels(&self) -> std::sync::Arc<dyn reels::Reels>;

    fn remember_reels_muted(&self, muted: bool);
}

pub trait StoriesBackend: Send + Sync + 'static {
    fn stories(&self) -> std::sync::Arc<dyn stories::Stories>;

    fn remember_stories_advance(&self, on: bool);
}

pub trait PostsBackend: Send + Sync + 'static {
    fn posts(&self) -> std::sync::Arc<dyn posts::Posts>;
}

pub trait McpBackend: Send + Sync + 'static {
    fn mcp_settings(&self) -> Answer<Option<McpSettings>>;

    fn change_mcp(&self, change: McpChange) -> Answer<Result<McpSettings, NotKept>>;

    fn mcp_client_config(&self, client: McpClient) -> Answer<Option<McpClientConfig>>;

    fn mcp_key(&self) -> Answer<Option<Secret>>;

    fn new_mcp_key(&self, replace: bool) -> Answer<Result<Secret, NotKept>>;

    fn revoke_mcp_key(&self) -> Answer<Result<(), NotKept>>;

    fn mcp_grants(&self) -> Answer<Option<McpGrants>>;

    fn mcp_grants_changed(&self) -> Option<std::time::SystemTime>;

    fn allow_mcp_client(&self, id: String, code: String) -> Answer<Result<McpGrantAsked, NotKept>>;

    fn deny_mcp_client(&self, id: String) -> Answer<Result<(), NotKept>>;

    fn revoke_mcp_grants(&self, id: Option<String>) -> Answer<Result<(), NotKept>>;
}

pub trait TelemetryBackend: Send + Sync + 'static {
    fn record(&self, event: snob_core::telemetry::Event);

    fn telemetry(&self) -> Answer<Option<Telemetry>>;

    fn turn_telemetry(&self, on: bool) -> Answer<Option<Telemetry>>;

    fn forget_recorded(&self) -> Answer<Option<Telemetry>>;

    fn recorded(&self, last: u32) -> Answer<Option<Recorded>>;

    fn export_recorded(
        &self,
        depth: snob_core::telemetry::Depth,
        folder: PathBuf,
    ) -> Answer<Result<Exported, NotKept>>;

    fn diagnostics_level(&self) -> Answer<snob_core::telemetry::Depth>;

    fn remember_diagnostics_level(&self, depth: snob_core::telemetry::Depth);

    fn notice_due(&self) -> Answer<bool>;

    fn notice_shown(&self);

    fn offer_due(&self) -> Answer<Option<snob_core::telemetry::OfferAfter>>;

    fn offer_shown(&self);

    fn offer_dismissed(&self);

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cost {
    pub accounts: u64,
    pub seconds: (u64, u64),
    pub accounts_left: u64,
    pub pauses: bool,
    pub day_waits: u64,
    pub unknown: bool,
    pub lists: Vec<ListCost>,
    pub held_until: Option<Epoch>,
    pub rest_owed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListCost {
    pub side: Side,
    pub fate: Fate,
    pub size: Option<u64>,
    pub too_long: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    ReadIfMoved,
    Read,
    SizeUnknown,
    Elsewhere,
}

pub fn most_in_one_walk() -> u64 {
    u64::from(snob_engine::foundations::pager::HARD_PAGE_CAP)
        * u64::from(snob_engine::foundations::pace::ACCOUNTS_PER_PAGE)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scanning {
    pub id: String,
    pub viewer: Pk,
    pub owner: Named,
    pub ends_with_the_app: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Going {
    Scan(Scanning),
    Walk {
        owner_pk: Option<Pk>,
        sides: Vec<Side>,
    },
    Nothing,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanProgress {
    pub reading: Option<Side>,
    pub read: u64,
    pub of: Option<u64>,
    pub resting_until: Option<Epoch>,
    pub day_until: Option<Epoch>,
    pub left: Option<(u64, u64)>,
    pub done: Vec<Side>,
    pub ended: Option<ScanEnd>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanEnd {
    Whole,
    Unchanged,
    Stopped,
    Short { side: Side, why: Short },
    Apart,
    Failed(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Short {
    Limited,
    Truncated,
    PushBack { until: Option<Epoch> },
    Elsewhere { until: Option<Epoch> },
    Network,
    Session,
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotKept;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunRefused {
    CannotRun,
    NoSnob,
    TestBuild,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotStarted {
    Busy(Option<Named>),
    Elsewhere(Option<Epoch>),
    Held(Option<Epoch>),
    NoSnob,
    Hidden,
    NoSession,
    ReadingHere,
    Failed(i32),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub followers: u64,
    pub following: u64,
    pub friends: u64,
    pub fans: u64,
    pub unfollowers: u64,
    pub followed_by: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Crossable {
    Yes,
    Apart,
    Missing(Side),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mutuals {
    Own,
    Shown,
    Stale,
    Nothing,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scan {
    pub taken_at: Epoch,
    pub read: (u64, u64),
    pub tallies: Vec<(Option<Narrow>, Tally)>,
    pub crossable: Crossable,
    pub followed_by: Mutuals,
    pub unfinished: Option<(Side, Epoch, Short)>,
}

impl Scan {
    pub fn tally(&self, narrow: Option<Narrow>) -> Option<&Tally> {
        self.tallies
            .iter()
            .find(|(of, _)| *of == narrow)
            .map(|(_, tally)| tally)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moves {
    pub gained: Vec<Person>,
    pub lost: Vec<Person>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRow {
    pub owner: Named,
    pub own: bool,
    pub taken_at: Option<Epoch>,
    pub counts: Option<Tally>,
    pub changes: Option<Vec<(Side, u64, u64)>>,
    pub moves: Option<[Moves; 2]>,
    pub apart: bool,
    pub missing: Option<Side>,
    pub unfinished: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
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
    pub story_up: bool,
    pub picture: Option<PathBuf>,
    pub highlights: Vec<Highlight>,
    pub visible: Option<bool>,
    pub you_follow: Option<bool>,
    pub follows_you: Option<bool>,
    pub you_requested: Option<bool>,
    pub read: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    pub id: String,
    pub title: String,
    pub cover: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKind {
    Photo,
    Video,
    Reel,
    Carousel(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    pub code: String,
    pub kind: TileKind,
    pub thumb: Option<PathBuf>,
    pub caption: Option<String>,
    pub owner: Option<String>,
    pub taken_at: Option<Epoch>,
    pub likes: Option<u64>,
    pub comments: Option<u64>,
    pub plays: Option<u64>,
    pub pinned: bool,
    pub ai_label: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tiles {
    pub tiles: Vec<Tile>,
    pub more: bool,
    pub next: Option<Cursor>,
}

pub const MOST_PICTURES: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cursor(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    Hidden,
    Paused(Option<Epoch>),
    NoSession,
    Nobody,
    BlocksYou,
    Elsewhere,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub named: Named,
    pub full_name: Option<String>,
    pub is_private: bool,
    pub is_verified: bool,
    pub picture: Option<PathBuf>,
    pub picture_from: Option<String>,
    pub you_follow: Option<bool>,
    pub you_requested: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Walked {
    pub people: Vec<Person>,
    pub expected: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub people: Vec<Person>,
    pub whole: bool,
    pub taken_at: Epoch,
    pub limited: Option<crate::state::people::Limited>,
}

pub fn answered<T>(value: T) -> Answer<T> {
    let (answer, answered) = oneshot::channel();
    let _ = answer.send(value);
    answered
}
