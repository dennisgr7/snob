//! One thing a process recorded ([`Event`]), stamped ([`Record`]), and how
//! much it weighs ([`Event::grade`], [`worth_offering`]).

use super::anon::anonymous;
use super::closed::closed;
use super::machine::Machine;
use super::names::{
    AppAction, Case, CliCommand, CliFlag, ErrorClass, FlowEvent, McpArg, McpTool, Op, Screen,
};
use super::skeleton::ShapeId;
use crate::EpochMs;
use crate::doc::error::Reason;
use crate::outcome::Outcome;

anonymous! {
    /// An event as it is kept: when, which run of a process (a random number
    /// made at its start, renumbered from 1 in every export), and its place
    /// in that run.
    pub struct Record {
        pub at: EpochMs,
        pub run: u64,
        pub seq: u32,
        pub event: Event,
    }
}

anonymous! {
    /// One thing a process recorded. `ms` is how long it took.
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum Event {
        // Every process.
        Started { process: Process, version: Version, machine: Machine },
        Ended { outcome: Outcome, ms: u32 },
        /// The queue overflowed and dropped this many.
        Dropped { events: u32 },
        Setting { on: bool },
        // The engine.
        UseCase {
            case: Case,
            by: By,
            outcome: Outcome,
            reason: Option<Reason>,
            error: Option<ErrorClass>,
            ms: u32,
        },
        Asked { case: Case, about: About, answer: YesAnswer },
        Request {
            op: Op,
            via: Via,
            status: u16,
            ms: Option<u32>,
            bytes: u32,
            page: Option<u16>,
            error: Option<ErrorClass>,
            reaction: Option<Reaction>,
            pushed_back: bool,
            body: BodyKind,
            shape: Option<ShapeId>,
        },
        Undecoded { op: Op, shape: Option<ShapeId> },
        Waited { why: WaitWhy, ms: u32 },
        Cooldown { cause: ErrorClass, hours: u16 },
        Fetches { purpose: FetchPurpose, count: u16, failed: u16, bytes: u64, ms: u32 },
        Browser {
            what: BrowserEvent,
            browser: Option<BrowserKind>,
            major: Option<u16>,
            ms: Option<u32>,
        },
        Ffmpeg { what: FfmpegEvent, major: Option<u16>, minor: Option<u16> },
        Job { what: JobEvent, outcome: Option<Outcome> },
        Monitor { what: MonitorEvent, outcome: Option<Outcome>, attempt: Option<u16> },
        Update { what: UpdateEvent },
        Failed { error: Option<ErrorClass>, outcome: Outcome, reason: Option<Reason> },
        Panicked { file: SourceId, line: u32 },
        Crashed { code: u32, in_snob: bool, offset: Option<u64> },
        // The command line.
        Cli {
            command: CliCommand,
            flags: Vec<CliFlag>,
            tty: Tty,
            outcome: Outcome,
            ms: u32,
        },
        // The MCP server.
        Tool {
            tool: McpTool,
            args: Vec<McpArg>,
            unknown_args: u8,
            transport: McpTransport,
            outcome: ToolOutcome,
            ms: u32,
        },
        Yes { tool: McpTool, asked: YesVia, answer: YesAnswer },
        Limit { which: McpLimit },
        // The app.
        Screen { screen: Screen },
        Flow { event: FlowEvent },
        Action { action: AppAction, how: How },
        Scrolled { screen: Screen, pages: u16, down: bool },
        Window { what: WindowEvent },
        Display { count: u8, scale_pct: u16, refresh_hz: u16 },
        Gpu { vendor: GpuVendor, model: Option<u16>, software: bool },
        Frames {
            label: FrameLabel,
            frames: u32,
            mean_ms: u16,
            p95_ms: u16,
            worst_ms: u16,
            hz: u16,
        },
        Reel { what: ReelEvent },
        ReelPlayed {
            start: StartKind,
            start_ms: u32,
            watched_ms: u32,
            frames: u32,
            late: u32,
            worst_ms: u16,
            stalls: u16,
            underruns: u32,
            loops: u16,
            muted: bool,
            ended: ReelEnd,
        },
        Player { what: PlayerProblem },
        Offer { after: OfferAfter, answer: OfferAnswer },
        Exported { depth: Depth, events: u32 },
    }
}

closed! {
    /// Which kind of [`Event`] it is: the `kind` its JSON carries.
    pub enum EventKind {
        Started = "started",
        Ended = "ended",
        Dropped = "dropped",
        Setting = "setting",
        UseCase = "use_case",
        Asked = "asked",
        Request = "request",
        Undecoded = "undecoded",
        Waited = "waited",
        Cooldown = "cooldown",
        Fetches = "fetches",
        Browser = "browser",
        Ffmpeg = "ffmpeg",
        Job = "job",
        Monitor = "monitor",
        Update = "update",
        Failed = "failed",
        Panicked = "panicked",
        Crashed = "crashed",
        Cli = "cli",
        Tool = "tool",
        Yes = "yes",
        Limit = "limit",
        Screen = "screen",
        Flow = "flow",
        Action = "action",
        Scrolled = "scrolled",
        Window = "window",
        Display = "display",
        Gpu = "gpu",
        Frames = "frames",
        Reel = "reel",
        ReelPlayed = "reel_played",
        Player = "player",
        Offer = "offer",
        Exported = "exported",
    }
}

closed! {
    /// How much an event weighs: a failure is flushed at once and may raise
    /// the offer to export.
    pub enum Grade {
        Normal = "normal",
        Performance = "performance",
        Failure = "failure",
        Crash = "crash",
    }
}

impl Event {
    pub fn kind(&self) -> EventKind {
        match self {
            Event::Started { .. } => EventKind::Started,
            Event::Ended { .. } => EventKind::Ended,
            Event::Dropped { .. } => EventKind::Dropped,
            Event::Setting { .. } => EventKind::Setting,
            Event::UseCase { .. } => EventKind::UseCase,
            Event::Asked { .. } => EventKind::Asked,
            Event::Request { .. } => EventKind::Request,
            Event::Undecoded { .. } => EventKind::Undecoded,
            Event::Waited { .. } => EventKind::Waited,
            Event::Cooldown { .. } => EventKind::Cooldown,
            Event::Fetches { .. } => EventKind::Fetches,
            Event::Browser { .. } => EventKind::Browser,
            Event::Ffmpeg { .. } => EventKind::Ffmpeg,
            Event::Job { .. } => EventKind::Job,
            Event::Monitor { .. } => EventKind::Monitor,
            Event::Update { .. } => EventKind::Update,
            Event::Failed { .. } => EventKind::Failed,
            Event::Panicked { .. } => EventKind::Panicked,
            Event::Crashed { .. } => EventKind::Crashed,
            Event::Cli { .. } => EventKind::Cli,
            Event::Tool { .. } => EventKind::Tool,
            Event::Yes { .. } => EventKind::Yes,
            Event::Limit { .. } => EventKind::Limit,
            Event::Screen { .. } => EventKind::Screen,
            Event::Flow { .. } => EventKind::Flow,
            Event::Action { .. } => EventKind::Action,
            Event::Scrolled { .. } => EventKind::Scrolled,
            Event::Window { .. } => EventKind::Window,
            Event::Display { .. } => EventKind::Display,
            Event::Gpu { .. } => EventKind::Gpu,
            Event::Frames { .. } => EventKind::Frames,
            Event::Reel { .. } => EventKind::Reel,
            Event::ReelPlayed { .. } => EventKind::ReelPlayed,
            Event::Player { .. } => EventKind::Player,
            Event::Offer { .. } => EventKind::Offer,
            Event::Exported { .. } => EventKind::Exported,
        }
    }

    pub fn grade(&self) -> Grade {
        match self {
            Event::Panicked { .. } | Event::Crashed { .. } => Grade::Crash,
            Event::Failed { .. } | Event::Undecoded { .. } => Grade::Failure,
            Event::UseCase {
                outcome,
                reason,
                error,
                ..
            } if worth_offering(*outcome, *reason, *error) => Grade::Failure,
            Event::Request { error, .. } if worth_offering(Outcome::Ok, None, *error) => {
                Grade::Failure
            }
            Event::Player {
                what: PlayerProblem::AudioFailed | PlayerProblem::DecodeFailed,
            } => Grade::Failure,
            Event::Waited { .. }
            | Event::Frames { .. }
            | Event::ReelPlayed { .. }
            | Event::Player { .. } => Grade::Performance,
            _ => Grade::Normal,
        }
    }
}

/// Numbers each run of `records` from 1, in the order its first record
/// comes: the random number a process made at its start is never shown or
/// handed over, and nothing links two lists of records.
pub fn renumber_runs(records: &mut [Record]) {
    let mut seen = std::collections::HashMap::new();
    for record in records {
        let next = seen.len() as u64 + 1;
        record.run = *seen.entry(record.run).or_insert(next);
    }
}

/// Whether what came to `outcome`, for `reason`, with `error`, is worth
/// offering the person an export for.
///
/// An error with no reason is: a refusal with a reason is a rule working.
/// So is an error class that says snob misread Instagram or its browser,
/// whatever the outcome. Never no session, a cooldown, an interruption, a
/// decline, or a push-back: those are Instagram or the person, not snob.
pub fn worth_offering(outcome: Outcome, reason: Option<Reason>, error: Option<ErrorClass>) -> bool {
    match error {
        Some(
            ErrorClass::Decode
            | ErrorClass::Unexpected
            | ErrorClass::QueryRefused
            | ErrorClass::Browser
            | ErrorClass::PageNotReady
            | ErrorClass::MutationNotFound
            | ErrorClass::TooLarge,
        ) => return true,
        Some(
            ErrorClass::SessionExpired
            | ErrorClass::SignedOutHere
            | ErrorClass::Challenge
            | ErrorClass::Checkpoint
            | ErrorClass::RateLimited
            | ErrorClass::InCooldown
            | ErrorClass::FeedbackRequired
            | ErrorClass::Budget
            | ErrorClass::WaitTooLong
            | ErrorClass::Canceled
            | ErrorClass::NoBrowser
            | ErrorClass::BrowserOnly
            | ErrorClass::Login,
        ) => return false,
        _ => {}
    }
    outcome == Outcome::Error && reason.is_none()
}

anonymous! {
    /// Which process recorded it: its front, and what it was started as.
    pub struct Process {
        pub front: Front,
        pub role: Role,
    }
}

closed! {
    pub enum Front {
        Cli = "cli",
        Mcp = "mcp",
        App = "app",
        Other = "other",
    }
}

closed! {
    pub enum Role {
        Command = "command",
        Mcp = "mcp",
        McpHttp = "mcp_http",
        App = "app",
        BrowserOwner = "browser_owner",
        JobStart = "job_start",
        JobRun = "job_run",
        Walk = "walk",
        Watch = "watch",
        WatchOnce = "watch_once",
        AutomationRun = "automation_run",
        UpdateFetch = "update_fetch",
        UpdateApply = "update_apply",
        Embedded = "embedded",
    }
}

anonymous! {
    /// snob's version.
    pub struct Version {
        pub major: u16,
        pub minor: u16,
        pub patch: u16,
        /// A pre-release (`-rc.1`), whatever it says.
        pub pre: bool,
    }
}

impl Version {
    /// `major.minor.patch`, with anything after a `-` or `+` read as a
    /// pre-release and not kept.
    pub fn parse(text: &str) -> Option<Version> {
        let (numbers, pre) = match text.find(['-', '+']) {
            Some(at) => (&text[..at], text[at..].starts_with('-')),
            None => (text, false),
        };
        let mut parts = numbers.split('.').map(|part| part.parse::<u16>().ok());
        let version = Version {
            major: parts.next()??,
            minor: parts.next()??,
            patch: parts.next()??,
            pre,
        };
        parts.next().is_none().then_some(version)
    }
}

/// Where a panic happened, without its path: FNV-1a of the source file's
/// path from its last `crates/`, `apps/` or `library/` on (or from the
/// directory above its last `src/`), with `/` separators. The owner's tool
/// hashes the repository's files to turn it back; no path is kept, and the
/// part of a path that could name this machine is never hashed.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub struct SourceId(u32);

impl SourceId {
    /// The source file `file` names, as a panic's location gives it.
    pub fn of(file: &str) -> SourceId {
        let file = file.replace('\\', "/");
        let from = ["crates/", "apps/", "library/"]
            .iter()
            .filter_map(|root| {
                file.rfind(root)
                    .filter(|&at| at == 0 || file[..at].ends_with('/'))
            })
            .max()
            .or_else(|| {
                let src = file.rfind("/src/")?;
                Some(file[..src].rfind('/').map_or(0, |slash| slash + 1))
            });
        match from {
            Some(at) => SourceId(fnv1a(&file.as_bytes()[at..])),
            None if file.starts_with("src/") => SourceId(fnv1a(file.as_bytes())),
            None => SourceId(0),
        }
    }

    pub const fn get(self) -> u32 {
        self.0
    }
}

/// FNV-1a, 32 bits.
fn fnv1a(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811c_9dc5, |hash: u32, &byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

anonymous! {
    /// Which of the standard streams were terminals.
    pub struct Tty {
        pub stdin: bool,
        pub stdout: bool,
        pub stderr: bool,
    }
}

closed! {
    /// Who a use case was run for.
    pub enum By {
        Cli = "cli",
        Mcp = "mcp",
        App = "app",
        Unattended = "unattended",
        Other = "other",
    }
}

closed! {
    /// What a yes was asked for.
    pub enum About {
        Consent = "consent",
        Write = "write",
        Spend = "spend",
        Download = "download",
        Other = "other",
        Walk = "walk",
        Likers = "likers",
        SignOut = "sign_out",
        Accounts = "accounts",
        Automation = "automation",
        Settings = "settings",
    }
}

closed! {
    pub enum Reaction {
        Retry = "retry",
        Cooldown = "cooldown",
        Abort = "abort",
    }
}

closed! {
    /// Where a request left from (`budget::Via`).
    pub enum Via {
        Browser = "browser",
        Direct = "direct",
    }
}

closed! {
    /// What an answer's body was, never what it said.
    pub enum BodyKind {
        Json = "json",
        Html = "html",
        Empty = "empty",
        TooLarge = "too_large",
        NotText = "not_text",
    }
}

closed! {
    pub enum WaitWhy {
        Pace = "pace",
        Person = "person",
        Budget = "budget",
        Cooldown = "cooldown",
        Other = "other",
    }
}

closed! {
    /// What files were fetched for.
    pub enum FetchPurpose {
        Picture = "picture",
        Story = "story",
        Highlight = "highlight",
        Post = "post",
        Reel = "reel",
        Other = "other",
    }
}

closed! {
    pub enum BrowserEvent {
        OwnerStarted = "owner_started",
        Found = "found",
        Missing = "missing",
        Launched = "launched",
        Failed = "failed",
        TabLost = "tab_lost",
        PushBack = "push_back",
        CookiesWritten = "cookies_written",
    }
}

closed! {
    pub enum BrowserKind {
        Chrome = "chrome",
        Chromium = "chromium",
        Edge = "edge",
        Brave = "brave",
        Other = "other",
    }
}

closed! {
    pub enum FfmpegEvent {
        Found = "found",
        Missing = "missing",
        Failed = "failed",
    }
}

closed! {
    pub enum JobEvent {
        Started = "started",
        Finished = "finished",
        Canceled = "canceled",
        Killed = "killed",
    }
}

closed! {
    pub enum MonitorEvent {
        Tick = "tick",
        RunStarted = "run_started",
        RunEnded = "run_ended",
        Late = "late",
        Delivered = "delivered",
        DeliveryFailed = "delivery_failed",
    }
}

closed! {
    pub enum UpdateEvent {
        Checked = "checked",
        UpToDate = "up_to_date",
        Staged = "staged",
        Applied = "applied",
        Failed = "failed",
    }
}

closed! {
    pub enum McpTransport {
        Stdio = "stdio",
        Http = "http",
    }
}

closed! {
    /// What a tool call came to.
    pub enum ToolOutcome {
        Ok = "ok",
        Asked = "asked",
        Refused = "refused",
        Failed = "failed",
        UnknownTool = "unknown_tool",
        InvalidArguments = "invalid_arguments",
        Busy = "busy",
        Canceled = "canceled",
        Upgraded = "upgraded",
    }
}

closed! {
    /// How a yes was asked.
    pub enum YesVia {
        Form = "form",
        Elicitation = "elicitation",
        Chat = "chat",
        Card = "card",
        Terminal = "terminal",
        App = "app",
    }
}

closed! {
    pub enum YesAnswer {
        Given = "given",
        Declined = "declined",
        Pending = "pending",
        NotForThisCall = "not_for_this_call",
        NobodyToAsk = "nobody_to_ask",
        Used = "used",
        Expired = "expired",
        /// The call was canceled, or the server stopped, while it was asked.
        Canceled = "canceled",
        /// Too many answers were outstanding to take one more.
        Crowded = "crowded",
    }
}

closed! {
    /// Which of the MCP server's limits refused a call.
    pub enum McpLimit {
        Calls = "calls",
        Spending = "spending",
        Writes = "writes",
        Rate = "rate",
        WritesADay = "writes_a_day",
    }
}

closed! {
    /// How a control was reached.
    pub enum How {
        Click = "click",
        Key = "key",
        Wheel = "wheel",
        Palette = "palette",
        Menu = "menu",
        Unknown = "unknown",
    }
}

closed! {
    pub enum WindowEvent {
        Opened = "opened",
        Closed = "closed",
        Focused = "focused",
        Unfocused = "unfocused",
        Resized = "resized",
        Minimized = "minimized",
        Maximized = "maximized",
        Fullscreen = "fullscreen",
    }
}

closed! {
    /// What the frames measured were drawing.
    pub enum FrameLabel {
        Reels = "reels",
        Scroll = "scroll",
        Resize = "resize",
        Other = "other",
    }
}

closed! {
    /// The GPU's maker, read off its name; the name is not kept.
    pub enum GpuVendor {
        Nvidia = "nvidia",
        Amd = "amd",
        Intel = "intel",
        Apple = "apple",
        Qualcomm = "qualcomm",
        Arm = "arm",
        Broadcom = "broadcom",
        Imagination = "imagination",
        Microsoft = "microsoft",
        Mesa = "mesa",
        Other = "other",
        Unknown = "unknown",
    }
}

closed! {
    pub enum ReelEvent {
        Shown = "shown",
        Failed = "failed",
        Retried = "retried",
        Liked = "liked",
        Unliked = "unliked",
        CommentsOpened = "comments_opened",
        Saved = "saved",
        LinkCopied = "link_copied",
        EndOfFeed = "end_of_feed",
    }
}

closed! {
    /// How the player started a reel (the player's `StartKind`).
    pub enum StartKind {
        Ready = "ready",
        Spawned = "spawned",
        Waited = "waited",
        Cold = "cold",
        Loop = "loop",
        Resume = "resume",
    }
}

closed! {
    /// How a reel stopped being the one shown.
    pub enum ReelEnd {
        Next = "next",
        Previous = "previous",
        Left = "left",
        Failed = "failed",
        Closed = "closed",
    }
}

closed! {
    pub enum PlayerProblem {
        AudioFailed = "audio_failed",
        AudioReopened = "audio_reopened",
        AudioSilent = "audio_silent",
        DecodeFailed = "decode_failed",
        Released = "released",
    }
}

closed! {
    /// What an offer to export came after.
    pub enum OfferAfter {
        Failure = "failure",
        Crash = "crash",
        Unattended = "unattended",
    }
}

closed! {
    pub enum OfferAnswer {
        Shown = "shown",
        Exported = "exported",
        Dismissed = "dismissed",
    }
}

closed! {
    /// How much an export holds.
    pub enum Depth {
        Stats = "stats",
        Failures = "failures",
        Full = "full",
    }
}
