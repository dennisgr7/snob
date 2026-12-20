pub mod notice;
pub mod offer;
pub(crate) mod read;
mod recorder;
pub(crate) mod requests;
pub mod setting;

use std::sync::OnceLock;
use std::time::Duration;

use snob_core::doc::error::Reason;
use snob_core::outcome::Outcome;
use snob_core::telemetry::{
    About, By, Case, ErrorClass, Event, Front, Process, Record, Role, Version, YesAnswer,
};
use snob_ig::error::IgError;

use crate::store::paths::AppPaths;
use crate::store::telemetry::Telemetry;
use recorder::Recorder;
pub use recorder::{
    FINISH_WAIT, FLUSH_AT, FLUSH_EVERY, QUEUE_AT_MOST, SHAPES_QUEUED_AT_MOST, TAIL,
};
pub use requests::SKELETON_AT_MOST;

pub const EMBEDDED: Process = Process {
    front: Front::Other,
    role: Role::Embedded,
};

static RECORDER: OnceLock<Recorder> = OnceLock::new();

pub fn begin(paths: &AppPaths, process: Process) {
    let mut began = false;
    let off_by_env = setting::off_by_env();
    let recorder = RECORDER.get_or_init(|| {
        began = true;
        Recorder::start(paths, process, off_by_env)
    });
    if began {
        if !off_by_env {
            crate::platform::system::crash::install(&paths.telemetry_dir(), recorder.run(), armed);
        }
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if let (Some(recorder), Some(at)) = (RECORDER.get(), info.location()) {
                recorder.panicked(at.file(), at.line());
            }
            if cfg!(panic = "abort") {
                crate::platform::system::crash::forgo();
            }
            previous(info);
        }));
    }
}

fn armed() -> bool {
    RECORDER.get().is_some_and(Recorder::enabled)
}

pub fn record(event: Event) {
    if let Some(recorder) = RECORDER.get() {
        recorder.record(event);
    }
}

pub fn failed(error: &anyhow::Error) {
    let Some(recorder) = RECORDER.get().filter(|recorder| recorder.enabled()) else {
        return;
    };
    let address = std::ptr::from_ref::<dyn std::error::Error + Send + Sync>(&**error)
        .cast::<()>()
        .addr();
    if !recorder.failed_anew(address) {
        return;
    }
    let doc = crate::foundations::exit::Failure::read(error);
    record(Event::Failed {
        error: class_of(error),
        outcome: doc.code,
        reason: doc.reason,
    });
}

pub fn finish(outcome: Outcome) {
    if let Some(recorder) = RECORDER.get()
        && recorder.finishing()
    {
        recorder.record(Event::Ended {
            outcome,
            ms: millis(recorder.age()),
        });
        recorder.flush(FINISH_WAIT);
    }
}

pub fn flush(within: Duration) {
    if let Some(recorder) = RECORDER.get() {
        recorder.flush(within);
    }
}

pub fn reread() -> bool {
    RECORDER.get().is_some_and(Recorder::reread)
}

pub fn forget(paths: &AppPaths) -> std::io::Result<()> {
    match RECORDER.get() {
        Some(recorder) if recorder.records_into(paths) => recorder.forget(),
        _ => crate::store::telemetry::forget(paths),
    }
}

pub fn worth_offering(error: &anyhow::Error) -> bool {
    let doc = crate::foundations::exit::Failure::read(error);
    snob_core::telemetry::worth_offering(doc.code, doc.reason, class_of(error))
}

pub fn stop() {
    if let Some(recorder) = RECORDER.get() {
        recorder.stop();
    }
}

pub(crate) fn recording_into() -> Option<AppPaths> {
    RECORDER.get().map(Recorder::paths)
}

pub(crate) fn first(kind: snob_core::telemetry::EventKind) -> bool {
    RECORDER
        .get()
        .is_some_and(|recorder| recorder.enabled() && recorder.first(kind))
}

pub fn enabled() -> bool {
    RECORDER.get().is_some_and(Recorder::enabled)
}

pub fn recorded(paths: &AppPaths, n: u32) -> anyhow::Result<Vec<Record>> {
    let Some(store) = Telemetry::open_existing(paths)? else {
        return Ok(Vec::new());
    };
    Ok(store
        .newest(n)?
        .into_iter()
        .map(|kept| kept.record)
        .collect())
}

pub fn recorded_shapes(
    paths: &AppPaths,
) -> anyhow::Result<
    Vec<(
        Option<snob_core::telemetry::Op>,
        snob_core::telemetry::Skeleton,
        u64,
    )>,
> {
    let Some(store) = Telemetry::open_existing(paths)? else {
        return Ok(Vec::new());
    };
    Ok(store
        .shapes()?
        .into_iter()
        .map(|kept| (kept.op, kept.skeleton, kept.times))
        .collect())
}

pub(crate) fn use_case(
    name: &str,
    agent: bool,
    outcome: Outcome,
    reason: Option<Reason>,
    error: Option<&anyhow::Error>,
    took: Duration,
) {
    let Some(case) = Case::parse(name) else {
        return;
    };
    if !enabled() {
        return;
    }
    record(Event::UseCase {
        case,
        by: by(agent),
        outcome,
        reason,
        error: error.and_then(class_of),
        ms: millis(took),
    });
}

pub(crate) fn asked(name: &str, about: About, answer: YesAnswer) {
    if let Some(case) = Case::parse(name) {
        record(Event::Asked {
            case,
            about,
            answer,
        });
    }
}

fn by(agent: bool) -> By {
    if agent {
        return By::Mcp;
    }
    match RECORDER.get().map(Recorder::role) {
        Some(Role::Command) => By::Cli,
        Some(Role::App) => By::App,
        Some(Role::Mcp | Role::McpHttp) => By::Mcp,
        Some(role) if recorder::unattended(role) => By::Unattended,
        _ => By::Other,
    }
}

pub(crate) fn class_of(error: &anyhow::Error) -> Option<ErrorClass> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<IgError>())
        .map(IgError::class)
}

fn version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version {
        major: 0,
        minor: 0,
        patch: 0,
        pre: true,
    })
}

pub(crate) fn millis(took: Duration) -> u32 {
    u32::try_from(took.as_millis()).unwrap_or(u32::MAX)
}

pub(crate) fn offers() -> tokio::sync::watch::Receiver<u64> {
    match RECORDER.get() {
        Some(recorder) => recorder.offers(),
        None => tokio::sync::watch::Sender::new(0).subscribe(),
    }
}
