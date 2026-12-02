//! What snob records of its own use, kept on this computer and sent nowhere
//! (docs/engine.md, "Telemetry"): one recorder a process, begun by the host
//! or by `Engine::open`, whichever comes first, writing values of
//! `snob_core::telemetry` and nothing else into a file of its own.
//!
//! **A host calls [`begin`], [`record`] and [`finish`]** with values of
//! `snob_core::telemetry`; mapping a front's own words to them is the
//! front's. The recorder is the process's, not the engine's: a panic, a
//! failure logged, the browsers' owner and the updater record with no
//! engine open.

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

/// A process with no word of its own for what it is: a host that has not
/// said, which `EngineConfig::new` takes.
pub const EMBEDDED: Process = Process {
    front: Front::Other,
    role: Role::Embedded,
};

/// The process's recorder, begun by the first of a host's start and
/// `Engine::open`.
static RECORDER: OnceLock<Recorder> = OnceLock::new();

/// Begins recording for this process as `process`, under `paths`: the first
/// call wins, and later ones change nothing. Reads the setting and the
/// environment, records `Started`, and from now on keeps a panic's record
/// and, unless the environment turns recording off for good, a native
/// crash's (`platform::system::crash`).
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
            // The abort that follows is this panic's, recorded already.
            if cfg!(panic = "abort") {
                crate::platform::system::crash::forgo();
            }
            previous(info);
        }));
    }
}

/// Whether a native crash now leaves its record: while the process records.
/// Called in a signal handler, so it only loads atomics.
fn armed() -> bool {
    RECORDER.get().is_some_and(Recorder::enabled)
}

/// Records `event`. Never blocks and never fails; nothing when off or
/// before [`begin`].
pub fn record(event: Event) {
    if let Some(recorder) = RECORDER.get() {
        recorder.record(event);
    }
}

/// Records that `error` failed what was being done (`platform::log::failed`
/// says it): its class, outcome and reason, never its words. Written at
/// once, and offered for export when it is worth it.
///
/// **The same error told again as it goes up** (a monitor's run, then the
/// process that ran it) is one failure: told twice in a row, it is recorded
/// once.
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

/// Records that the process ends with `outcome`, and waits at most
/// [`FINISH_WAIT`] for what is queued to be written. Once a process: a
/// second call records nothing.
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

/// Writes what is queued now, and waits for it at most `within`: before
/// what was recorded is read back.
pub fn flush(within: Duration) {
    if let Some(recorder) = RECORDER.get() {
        recorder.flush(within);
    }
}

/// Reads the setting again now: a process that started with it off records
/// once it is turned on, and one turned off stops at once. Whether it
/// records.
pub fn reread() -> bool {
    RECORDER.get().is_some_and(Recorder::reread)
}

/// Removes everything recorded under `paths`, and what this process has
/// not written yet. The file is let go of first, which Windows needs before
/// it removes it. Recording goes on when it is on.
pub fn forget(paths: &AppPaths) -> std::io::Result<()> {
    match RECORDER.get() {
        Some(recorder) if recorder.records_into(paths) => recorder.forget(),
        _ => crate::store::telemetry::forget(paths),
    }
}

/// Whether `error`, which a process ends with, is worth offering an export
/// for (`worth_offering`): an error with no reason, or a class that says
/// snob misread Instagram or its browser.
pub fn worth_offering(error: &anyhow::Error) -> bool {
    let doc = crate::foundations::exit::Failure::read(error);
    snob_core::telemetry::worth_offering(doc.code, doc.reason, class_of(error))
}

/// Records nothing more in this process, ever, and lets go of the file:
/// before a purge removes the data directory, so leaving does not make it
/// again.
pub fn stop() {
    if let Some(recorder) = RECORDER.get() {
        recorder.stop();
    }
}

/// Where this process records, once begun.
pub(crate) fn recording_into() -> Option<AppPaths> {
    RECORDER.get().map(Recorder::paths)
}

/// Whether this process records, and has yet to record what it records of
/// `kind` once a process (an ffmpeg found): from now on it has.
pub(crate) fn first(kind: snob_core::telemetry::EventKind) -> bool {
    RECORDER
        .get()
        .is_some_and(|recorder| recorder.enabled() && recorder.first(kind))
}

/// Whether this process records.
pub fn enabled() -> bool {
    RECORDER.get().is_some_and(Recorder::enabled)
}

/// The newest `n` events kept here, in the order they were recorded:
/// nothing when nothing is.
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

/// The structures of the answers kept here, the most recently met first:
/// the call each answered, when the build knows it, the structure, and how
/// often it was met. Nothing when nothing is kept.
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

/// What a use case named `name` came to, run for an agent or a person, in
/// `took`. Nothing for a name the vocabulary does not have.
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

/// How the yes a use case named `name` needed was settled.
pub(crate) fn asked(name: &str, about: About, answer: YesAnswer) {
    if let Some(case) = Case::parse(name) {
        record(Event::Asked {
            case,
            about,
            answer,
        });
    }
}

/// Who a call was run for: an agent, or whoever this process is run by.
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

/// The class of the Instagram error in `error`'s chain, if there is one.
pub(crate) fn class_of(error: &anyhow::Error) -> Option<ErrorClass> {
    error
        .chain()
        .find_map(|cause| cause.downcast_ref::<IgError>())
        .map(IgError::class)
}

/// snob's version, as this build says it.
fn version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version {
        major: 0,
        minor: 0,
        patch: 0,
        pre: true,
    })
}

/// `took` in whole milliseconds, the most a `u32` holds past 49 days.
pub(crate) fn millis(took: Duration) -> u32 {
    u32::try_from(took.as_millis()).unwrap_or(u32::MAX)
}

/// A front's watch on the offers raised in this process: a new value each
/// time one is. One that never changes before [`begin`].
pub(crate) fn offers() -> tokio::sync::watch::Receiver<u64> {
    match RECORDER.get() {
        Some(recorder) => recorder.offers(),
        None => tokio::sync::watch::Sender::new(0).subscribe(),
    }
}
