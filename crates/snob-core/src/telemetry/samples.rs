//! One record of every kind of event, fully populated, for the tests of
//! whatever writes, reads or shows them.

use super::*;
use crate::EpochMs;
use crate::doc::error::Reason;
use crate::outcome::Outcome;

/// A machine with every field set.
pub fn machine() -> Machine {
    Machine {
        os: Os::Linux,
        os_major: 6,
        os_minor: 18,
        os_build: 60,
        distro: Distro::Debian,
        arch: Arch::Arm64,
        cores: 4,
        ram: Ram::To8,
        container: false,
        seat: Seat::Seen,
        lang: Tag::of("es").unwrap_or(Tag::UNKNOWN),
        region: Tag::of("ES").unwrap_or(Tag::UNKNOWN),
    }
}

/// One event of each kind, in the order [`EventKind::ALL`] lists them.
pub fn events() -> Vec<Event> {
    vec![
        Event::Started {
            process: Process {
                front: Front::Cli,
                role: Role::Command,
            },
            version: Version {
                major: 0,
                minor: 40,
                patch: 1,
                pre: false,
            },
            machine: machine(),
        },
        Event::Ended {
            outcome: Outcome::Ok,
            ms: 812,
        },
        Event::Dropped { events: 12 },
        Event::Setting { on: false },
        Event::UseCase {
            case: Case::List,
            by: By::Cli,
            outcome: Outcome::Error,
            reason: Some(Reason::ConsentRequired),
            error: Some(ErrorClass::Decode),
            ms: 2_315,
        },
        Event::Asked {
            case: Case::Follow,
            about: About::Write,
            answer: YesAnswer::Given,
        },
        Event::Request {
            op: Op::Followers,
            via: Via::Browser,
            status: 200,
            ms: Some(640),
            bytes: 48_211,
            page: Some(3),
            error: None,
            reaction: Some(Reaction::Retry),
            pushed_back: false,
            body: BodyKind::Json,
            shape: Some(ShapeId::new(0x1234_5678_9abc_def0)),
        },
        Event::Undecoded {
            op: Op::ProfilePage,
            shape: Some(ShapeId::new(7)),
        },
        Event::Waited {
            why: WaitWhy::Pace,
            ms: 4_000,
        },
        Event::Cooldown {
            cause: ErrorClass::RateLimited,
            hours: 24,
        },
        Event::Fetches {
            purpose: FetchPurpose::Story,
            count: 9,
            failed: 1,
            bytes: 12_582_912,
            ms: 3_400,
        },
        Event::Browser {
            what: BrowserEvent::Launched,
            browser: Some(BrowserKind::Chromium),
            major: Some(143),
            ms: Some(1_250),
        },
        Event::Ffmpeg {
            what: FfmpegEvent::Found,
            major: Some(7),
            minor: Some(1),
        },
        Event::Job {
            what: JobEvent::Finished,
            outcome: Some(Outcome::Ok),
        },
        Event::Monitor {
            what: MonitorEvent::DeliveryFailed,
            outcome: Some(Outcome::Error),
            attempt: Some(2),
        },
        Event::Update {
            what: UpdateEvent::Staged,
        },
        Event::Failed {
            error: Some(ErrorClass::Unexpected),
            outcome: Outcome::Error,
            reason: None,
        },
        Event::Panicked {
            file: SourceId::of("crates/snob-engine/src/engine.rs"),
            line: 120,
        },
        Event::Crashed {
            code: 11,
            in_snob: true,
            offset: Some(0x4_2a10),
        },
        Event::Cli {
            command: CliCommand::Unfollowers,
            flags: vec![CliFlag::Json, CliFlag::Offline],
            tty: Tty {
                stdin: true,
                stdout: false,
                stderr: true,
            },
            outcome: Outcome::Ok,
            ms: 95,
        },
        Event::Tool {
            tool: McpTool::List,
            args: vec![McpArg::List, McpArg::Limit],
            unknown_args: 1,
            transport: McpTransport::Stdio,
            outcome: ToolOutcome::Asked,
            ms: 30,
        },
        Event::Yes {
            tool: McpTool::Follow,
            asked: YesVia::Elicitation,
            answer: YesAnswer::Declined,
        },
        Event::Limit {
            which: McpLimit::WritesADay,
        },
        Event::Screen {
            screen: Screen::Reels,
        },
        Event::Flow {
            event: FlowEvent::OpenProfile,
        },
        Event::Action {
            action: AppAction::ReelsToggleLike,
            how: How::Key,
        },
        Event::Scrolled {
            screen: Screen::People,
            pages: 4,
            down: true,
        },
        Event::Window {
            what: WindowEvent::Resized,
        },
        Event::Display {
            count: 2,
            scale_pct: 150,
            refresh_hz: 60,
        },
        Event::Gpu {
            vendor: GpuVendor::Broadcom,
            model: Some(3),
            software: false,
        },
        Event::Frames {
            label: FrameLabel::Reels,
            frames: 1_800,
            mean_ms: 16,
            p95_ms: 18,
            worst_ms: 41,
            hz: 60,
        },
        Event::Reel {
            what: ReelEvent::Shown,
        },
        Event::ReelPlayed {
            start: StartKind::Ready,
            start_ms: 85,
            watched_ms: 14_200,
            frames: 426,
            late: 3,
            worst_ms: 48,
            stalls: 1,
            underruns: 0,
            loops: 1,
            muted: false,
            ended: ReelEnd::Next,
        },
        Event::Player {
            what: PlayerProblem::AudioReopened,
        },
        Event::Offer {
            after: OfferAfter::Failure,
            answer: OfferAnswer::Shown,
        },
        Event::Exported {
            depth: Depth::Failures,
            events: 1_204,
        },
    ]
}

/// [`events`], stamped as one run would record them.
pub fn records() -> Vec<Record> {
    events()
        .into_iter()
        .enumerate()
        .map(|(seq, event)| Record {
            at: EpochMs::new(1_764_547_200_000 + seq as i64 * 250),
            run: 0x5eed_0000_0000_0001,
            seq: seq as u32,
            event,
        })
        .collect()
}
