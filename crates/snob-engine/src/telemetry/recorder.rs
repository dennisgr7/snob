//! One process's recorder: events are stamped and queued in memory by
//! whoever records them, and one thread, `snob-telemetry`, writes them in
//! batches into the telemetry file (`store::telemetry`), opened at the first
//! write and never before. An answer's structure is held once until the
//! write, and files fetched are summed into one `Fetches` a purpose.
//!
//! **Recording never blocks and never fails**: a push under a short lock. A
//! queue that is full drops its oldest normal events and says how many
//! (`Event::Dropped`). A write that fails drops its batch; a data directory
//! that is gone (a purge) is never made again. The setting is read again at
//! every write, so turning it off stops a running app or server within
//! seconds. What a panic or a native crash of another process left in the
//! directory is written at this process's first write.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use snob_core::EpochMs;
use snob_core::clock::now_ms;
use snob_core::telemetry::{
    Event, EventKind, FetchPurpose, Grade, OfferAfter, Op, Process, Record, Role, ShapeId,
    Skeleton, SourceId, worth_offering,
};

use super::setting;
use crate::platform::system::crash;
use crate::platform::system::sync::lock;
use crate::store::fs_security;
use crate::store::paths::AppPaths;
use crate::store::telemetry::Telemetry;

/// How long an event waits in memory before it is written: one append to
/// the file's log every 2 s while something happens, none while nothing
/// does, and what a native crash can lose.
pub const FLUSH_EVERY: Duration = Duration::from_secs(2);

/// How many events queued are written at once rather than waited for: a
/// walk's burst or a fast scroll is one transaction of some 64 KB.
pub const FLUSH_AT: usize = 256;

/// The most events held in memory, about 1 MB: sixteen writes' worth, which
/// a file busy for its whole 5 s timeout at the fastest pace does not fill.
pub const QUEUE_AT_MOST: usize = 4_096;

/// How many of the last events a panic's record carries: what led to it.
pub const TAIL: usize = 64;

/// The most answers' structures held in memory between two writes, each
/// once however often met: a write every 2 s meets a handful. One past it
/// is not kept; the event naming it still is.
pub const SHAPES_QUEUED_AT_MOST: usize = 256;

/// The longest a process leaving waits for its last write: a busy file must
/// not hold a person's prompt.
pub const FINISH_WAIT: Duration = Duration::from_millis(500);

/// The longest a purge waits for the file to be let go of, which Windows
/// needs before it removes the directory.
const STOP_WAIT: Duration = Duration::from_secs(2);

/// What a panic leaves for the next process (`telemetry/crash-*.json`).
const CRASH_PREFIX: &str = "crash-";

/// Where a native crash's event is placed in its run: last, since the
/// process ended there, and the handler cannot read the run's count.
const CRASHED_SEQ: u32 = u32::MAX;

/// The events waiting to be written, and how many were dropped since the
/// last write.
#[derive(Debug, Default)]
pub(super) struct Queue {
    records: VecDeque<Record>,
    dropped: u32,
    /// The structures of the answers met since the last write, once each.
    shapes: HashMap<ShapeId, Met>,
    /// The files fetched since the last write, summed per purpose.
    fetches: BTreeMap<FetchPurpose, Fetches>,
}

/// An answer's structure met since the last write: the call it answered,
/// when it was last met, and how often.
#[derive(Debug)]
pub(super) struct Met {
    op: Op,
    skeleton: Skeleton,
    last: EpochMs,
    times: u32,
}

/// Files fetched for one purpose since the last write.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fetches {
    count: u16,
    failed: u16,
    bytes: u64,
    ms: u32,
}

impl Queue {
    /// Adds `record`, dropping the oldest normal event (or, with none, the
    /// oldest) when full. Whether it was empty before, and how long it is.
    fn push(&mut self, record: Record, at_most: usize) -> (bool, usize) {
        let was_empty = self.records.is_empty();
        if self.records.len() >= at_most {
            let oldest_normal = self
                .records
                .iter()
                .position(|kept| kept.event.grade() == Grade::Normal)
                .unwrap_or(0);
            self.records.remove(oldest_normal);
            self.dropped = self.dropped.saturating_add(1);
        }
        self.records.push_back(record);
        (was_empty, self.records.len())
    }

    fn take(&mut self) -> (Vec<Record>, u32) {
        let dropped = std::mem::take(&mut self.dropped);
        (self.records.drain(..).collect(), dropped)
    }

    /// Keeps `skeleton`, the structure of an answer to `op` met at `at`,
    /// once however often it is met before the next write.
    fn met(&mut self, op: Op, skeleton: Skeleton, at: EpochMs) {
        let id = skeleton.id();
        if let Some(met) = self.shapes.get_mut(&id) {
            met.last = at;
            met.times = met.times.saturating_add(1);
        } else if self.shapes.len() < SHAPES_QUEUED_AT_MOST {
            self.shapes.insert(
                id,
                Met {
                    op,
                    skeleton,
                    last: at,
                    times: 1,
                },
            );
        }
    }

    /// Adds a file fetched for `purpose` to its sum. Whether nothing was
    /// waiting to be written before.
    fn fetched(&mut self, purpose: FetchPurpose, bytes: u64, ms: u32, ok: bool) -> bool {
        let was_empty = self.records.is_empty() && self.fetches.is_empty();
        let sum = self.fetches.entry(purpose).or_default();
        sum.count = sum.count.saturating_add(1);
        sum.failed = sum.failed.saturating_add(u16::from(!ok));
        sum.bytes = sum.bytes.saturating_add(bytes);
        sum.ms = sum.ms.saturating_add(ms);
        was_empty
    }

    /// The structures met and the files fetched since the last write.
    fn take_the_rest(&mut self) -> (Vec<Met>, Vec<(FetchPurpose, Fetches)>) {
        (
            self.shapes.drain().map(|(_, met)| met).collect(),
            std::mem::take(&mut self.fetches).into_iter().collect(),
        )
    }
}

/// What the writer is woken for.
enum Wake {
    /// Something was queued: write within [`FLUSH_EVERY`].
    Queued,
    /// Write now.
    Now,
    /// Write now, and say when it is done.
    Flush(mpsc::SyncSender<()>),
    /// Write nothing more, let go of the file, and say so.
    Stop(mpsc::SyncSender<()>),
    /// Drop what is queued, let go of the file, remove it, and say how that
    /// went: in this thread, so no write of this process holds the file
    /// open while it goes, which Windows refuses.
    Forget(mpsc::SyncSender<std::io::Result<()>>),
}

/// What the recorder and its writer share.
struct Inner {
    paths: AppPaths,
    role: Role,
    run: u64,
    seq: AtomicU32,
    began: Instant,
    on: AtomicBool,
    stopped: AtomicBool,
    off_by_env: bool,
    queue: Mutex<Queue>,
    tail: Mutex<VecDeque<Record>>,
    /// The setting file as last read: its stamp, and whether it said on.
    seen: Mutex<(Option<Stamp>, bool)>,
    /// Counts each offer raised, for a front that watches for one.
    offers: tokio::sync::watch::Sender<u64>,
}

pub struct Recorder {
    inner: Arc<Inner>,
    wake: Option<mpsc::Sender<Wake>>,
    writer: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Whether the process said it ends: `Ended` is recorded once.
    finished: AtomicBool,
    /// Where the last error recorded as `Failed` lives: the same error told
    /// again as it goes up is one failure.
    last_failed: AtomicUsize,
    /// The kinds of what is recorded once a process, recorded already.
    once: Mutex<Vec<EventKind>>,
}

impl Recorder {
    /// A recorder for `process`, writing under `paths`, with its writer
    /// thread started, and its `Started` recorded when it records at all.
    pub fn start(paths: &AppPaths, process: Process, off_by_env: bool) -> Self {
        let on_by_file = setting::stored(paths).is_ok_and(|stored| stored.enabled);
        let stamp = stamp_of(&setting::file(paths));
        let inner = Arc::new(Inner {
            paths: paths.clone(),
            role: process.role,
            run: run_number(),
            seq: AtomicU32::new(0),
            began: Instant::now(),
            on: AtomicBool::new(!off_by_env && on_by_file),
            stopped: AtomicBool::new(false),
            off_by_env,
            queue: Mutex::new(Queue::default()),
            tail: Mutex::new(VecDeque::with_capacity(TAIL)),
            seen: Mutex::new((Some(stamp), on_by_file)),
            offers: tokio::sync::watch::Sender::new(0),
        });
        let (wake, woken) = mpsc::channel();
        let writer = {
            let inner = Arc::clone(&inner);
            std::thread::Builder::new()
                .name("snob-telemetry".into())
                .spawn(move || write_until_stopped(&inner, &woken))
                .map_err(|e| tracing::debug!(error = %e, "the telemetry writer did not start"))
                .ok()
        };
        let recorder = Self {
            inner,
            wake: writer.as_ref().map(|_| wake),
            writer: Mutex::new(writer),
            finished: AtomicBool::new(false),
            last_failed: AtomicUsize::new(0),
            once: Mutex::new(Vec::new()),
        };
        recorder.record(Event::Started {
            process,
            version: super::version(),
            machine: crate::platform::system::machine::machine(),
        });
        recorder
    }

    /// Where it writes.
    pub fn paths(&self) -> AppPaths {
        self.inner.paths.clone()
    }

    /// Whether it writes under `paths`.
    pub fn records_into(&self, paths: &AppPaths) -> bool {
        self.inner.paths.telemetry_dir() == paths.telemetry_dir()
    }

    /// The number of this process's run, which a native crash's record
    /// carries.
    pub fn run(&self) -> u64 {
        self.inner.run
    }

    /// What the process was started as.
    pub fn role(&self) -> Role {
        self.inner.role
    }

    pub fn enabled(&self) -> bool {
        self.inner.on.load(Ordering::Relaxed) && !self.inner.stopped.load(Ordering::Relaxed)
    }

    /// How long ago it started.
    pub fn age(&self) -> Duration {
        self.inner.began.elapsed()
    }

    /// Stamps and queues `event`; nothing when off.
    pub fn record(&self, event: Event) {
        if !self.enabled() {
            return;
        }
        let record = self.inner.stamp(event);
        let urgent = record.event.grade() >= Grade::Failure;
        {
            let mut tail = lock(&self.inner.tail);
            if tail.len() >= TAIL {
                tail.pop_front();
            }
            tail.push_back(record.clone());
        }
        let (was_empty, len) = lock(&self.inner.queue).push(record, QUEUE_AT_MOST);
        if urgent || len >= FLUSH_AT {
            self.wake(Wake::Now);
        } else if was_empty {
            self.wake(Wake::Queued);
        }
    }

    /// [`Self::record`], keeping `shape`, the structure of the answer the
    /// event names, to be written once beside it.
    pub fn record_shaped(&self, event: Event, shape: Option<(Op, Skeleton)>) {
        if !self.enabled() {
            return;
        }
        if let Some((op, skeleton)) = shape {
            lock(&self.inner.queue).met(op, skeleton, now_ms());
        }
        self.record(event);
    }

    /// Adds a file fetched for `purpose` to what the next write records as
    /// one `Fetches`: never one event a file.
    pub fn fetched(&self, purpose: FetchPurpose, bytes: u64, ms: u32, ok: bool) {
        if !self.enabled() {
            return;
        }
        if lock(&self.inner.queue).fetched(purpose, bytes, ms, ok) {
            self.wake(Wake::Queued);
        }
    }

    /// Writes what is queued and waits for it, at most `within`.
    pub fn flush(&self, within: Duration) {
        let (done, wait) = mpsc::sync_channel(1);
        if self.wake(Wake::Flush(done)) {
            let _ = wait.recv_timeout(within);
        }
    }

    /// Whether the error at `address` is not the one last recorded as
    /// failed, and is now.
    pub fn failed_anew(&self, address: usize) -> bool {
        self.last_failed.swap(address, Ordering::Relaxed) != address
    }

    /// Whether this process has yet to record what is recorded of `kind`
    /// once a process, and from now on has.
    pub fn first(&self, kind: EventKind) -> bool {
        let mut once = lock(&self.once);
        if once.contains(&kind) {
            return false;
        }
        once.push(kind);
        true
    }

    /// Whether this is the first time the process says it ends.
    pub fn finishing(&self) -> bool {
        !self.finished.swap(true, Ordering::Relaxed)
    }

    /// Reads the setting again now rather than at the next write: what
    /// turns on a process that started with it off. Whether it records.
    pub fn reread(&self) -> bool {
        lock(&self.inner.seen).0 = None;
        self.inner.still_on()
    }

    /// Drops what is queued, lets go of the file and removes everything
    /// recorded. Recording goes on, into a file made again at the next write.
    pub fn forget(&self) -> std::io::Result<()> {
        let (done, wait) = mpsc::sync_channel(1);
        if self.inner.stopped.load(Ordering::Relaxed) || !self.wake(Wake::Forget(done)) {
            return crate::store::telemetry::forget(&self.inner.paths);
        }
        match wait.recv_timeout(STOP_WAIT) {
            Ok(forgotten) => forgotten,
            // The writer went, stopped, with the request unread: nothing
            // holds the file.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                crate::store::telemetry::forget(&self.inner.paths)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the telemetry file was not let go of in time",
            )),
        }
    }

    /// Records nothing more, ever, and lets go of the file.
    pub fn stop(&self) {
        self.inner.stopped.store(true, Ordering::Relaxed);
        let (done, wait) = mpsc::sync_channel(1);
        if self.wake(Wake::Stop(done)) {
            let _ = wait.recv_timeout(STOP_WAIT);
        }
    }

    pub fn offers(&self) -> tokio::sync::watch::Receiver<u64> {
        self.inner.offers.subscribe()
    }

    /// Leaves a panic's record, with the events before it, for the next
    /// process to write: this one may not live to.
    pub fn panicked(&self, file: &str, line: u32) {
        if !self.enabled() {
            return;
        }
        let record = self.inner.stamp(Event::Panicked {
            file: SourceId::of(file),
            line,
        });
        // `try_lock`: the panic may have happened while it was held.
        let tail = self
            .inner
            .tail
            .try_lock()
            .map(|tail| tail.iter().cloned().collect())
            .unwrap_or_default();
        let left = Left { record, tail };
        let dir = self.inner.paths.telemetry_dir();
        let Ok(true) = fs_security::create_private_inside(&dir) else {
            return;
        };
        let name = format!(
            "{CRASH_PREFIX}{}-{}.json",
            left.record.at.get(),
            std::process::id()
        );
        if let Ok(text) = serde_json::to_vec(&left) {
            let _ = fs_security::write_new_private(&dir.join(name), &text);
        }
    }

    fn wake(&self, wake: Wake) -> bool {
        self.wake
            .as_ref()
            .is_some_and(|sender| sender.send(wake).is_ok())
    }
}

impl Drop for Recorder {
    /// Writes what is queued and ends the writer: the process's recorder is
    /// never dropped, a test's is.
    fn drop(&mut self) {
        drop(self.wake.take());
        if let Some(writer) = lock(&self.writer).take() {
            let _ = writer.join();
        }
    }
}

impl Inner {
    fn stamp(&self, event: Event) -> Record {
        Record {
            at: now_ms(),
            run: self.run,
            seq: self.seq.fetch_add(1, Ordering::Relaxed),
            event,
        }
    }

    /// Whether the setting still says on, read again when its file changed:
    /// one `stat` a write.
    fn still_on(&self) -> bool {
        if self.off_by_env || self.stopped.load(Ordering::Relaxed) {
            return false;
        }
        let stamp = stamp_of(&setting::file(&self.paths));
        let mut seen = lock(&self.seen);
        if seen.0 != Some(stamp) {
            *seen = (
                Some(stamp),
                setting::stored(&self.paths).is_ok_and(|stored| stored.enabled),
            );
        }
        self.on.store(seen.1, Ordering::Relaxed);
        seen.1
    }
}

/// What a panic leaves in a file.
#[derive(Serialize, Deserialize)]
struct Left {
    record: Record,
    tail: Vec<Record>,
}

/// The writer: waits to be woken, writes, and goes when stopped or when the
/// recorder is dropped.
fn write_until_stopped(inner: &Inner, woken: &mpsc::Receiver<Wake>) {
    let mut writer = Writer {
        store: None,
        adopted: false,
    };
    let mut due: Option<Instant> = None;
    loop {
        let wake = match due {
            None => woken.recv().ok(),
            Some(due) => match woken.recv_timeout(due.saturating_duration_since(Instant::now())) {
                Ok(wake) => Some(wake),
                Err(mpsc::RecvTimeoutError::Timeout) => Some(Wake::Now),
                Err(mpsc::RecvTimeoutError::Disconnected) => None,
            },
        };
        match wake {
            Some(Wake::Queued) => {
                due.get_or_insert_with(|| Instant::now() + FLUSH_EVERY);
            }
            Some(Wake::Now) => {
                writer.flush(inner);
                due = None;
            }
            Some(Wake::Flush(done)) => {
                writer.flush(inner);
                due = None;
                let _ = done.send(());
            }
            Some(Wake::Stop(done)) => {
                drop(std::mem::take(&mut *lock(&inner.queue)));
                writer.store = None;
                let _ = done.send(());
                return;
            }
            Some(Wake::Forget(done)) => {
                drop(std::mem::take(&mut *lock(&inner.queue)));
                lock(&inner.tail).clear();
                writer.store = None;
                due = None;
                let _ = done.send(crate::store::telemetry::forget(&inner.paths));
            }
            None => {
                writer.flush(inner);
                return;
            }
        }
    }
}

struct Writer {
    store: Option<Telemetry>,
    /// Whether what a panic left was looked for.
    adopted: bool,
}

impl Writer {
    fn flush(&mut self, inner: &Inner) {
        let (mut batch, dropped, met, fetches) = {
            let mut queue = lock(&inner.queue);
            let (batch, dropped) = queue.take();
            let (met, fetches) = queue.take_the_rest();
            (batch, dropped, met, fetches)
        };
        if dropped > 0 {
            batch.push(inner.stamp(Event::Dropped { events: dropped }));
        }
        for (purpose, sum) in fetches {
            batch.push(inner.stamp(Event::Fetches {
                purpose,
                count: sum.count,
                failed: sum.failed,
                bytes: sum.bytes,
                ms: sum.ms,
            }));
        }
        if batch.is_empty() {
            return;
        }
        if !inner.still_on() {
            self.store = None;
            return;
        }
        if !self.open(&inner.paths) {
            return;
        }
        let Some(store) = self.store.as_mut() else {
            return;
        };
        if let Err(e) = store.write(&batch) {
            tracing::debug!(error = %e, "what was recorded could not be written");
            self.store = None;
            return;
        }
        for met in met {
            if let Err(e) = store.shape(met.op, &met.skeleton, met.last, met.times) {
                tracing::debug!(error = %e, "an answer's structure could not be written");
            }
        }
        if let Some((after, at)) = offer_of(&batch, inner.role)
            && super::offer::raise(store, after, at)
        {
            inner.offers.send_modify(|raised| *raised += 1);
        }
        if !self.adopted {
            self.adopted = true;
            if adopt_crashes(store, &inner.paths.telemetry_dir()) {
                inner.offers.send_modify(|raised| *raised += 1);
            }
        }
        if let Err(e) = store.sweep(now_ms()) {
            tracing::debug!(error = %e, "the telemetry file was not swept");
        }
    }

    /// Opens the file when it is not, and again when it was removed under
    /// the connection. Whether it is open: not when the data directory is
    /// gone.
    fn open(&mut self, paths: &AppPaths) -> bool {
        if self.store.is_some() && !crate::store::telemetry::file(paths).exists() {
            self.store = None;
        }
        if self.store.is_none() {
            self.store = match Telemetry::open(paths) {
                Ok(store) => store,
                Err(e) => {
                    tracing::debug!(error = %e, "the telemetry file did not open");
                    None
                }
            };
        }
        self.store.is_some()
    }
}

/// The export `batch` raises, if any, and when what raised it was
/// recorded: a crash, or a failure worth one, said as unattended when
/// nobody was there to see it.
fn offer_of(batch: &[Record], role: Role) -> Option<(OfferAfter, EpochMs)> {
    let mut offer = None;
    for record in batch {
        let worth = match &record.event {
            Event::Panicked { .. } | Event::Crashed { .. } => {
                return Some((OfferAfter::Crash, record.at));
            }
            Event::Failed {
                error,
                outcome,
                reason,
            } => worth_offering(*outcome, *reason, *error),
            event => event.grade() == Grade::Failure,
        };
        if worth {
            let after = if unattended(role) {
                OfferAfter::Unattended
            } else {
                OfferAfter::Failure
            };
            offer = Some((after, record.at));
        }
    }
    offer
}

/// Whether nobody watches a process of `role` as it runs.
pub(super) fn unattended(role: Role) -> bool {
    !matches!(role, Role::Command | Role::App | Role::Embedded)
}

/// Writes what panics and native crashes left in `dir` and removes their
/// files. Whether any was found.
fn adopt_crashes(store: &mut Telemetry, dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let left: Vec<(PathBuf, bool)> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter_map(|path| {
            let name = path.file_name().and_then(|name| name.to_str())?;
            if name.starts_with(CRASH_PREFIX) && name.ends_with(".json") {
                Some((path, false))
            } else if crash::is_left(name) {
                Some((path, true))
            } else {
                None
            }
        })
        .collect();
    let mut found = None;
    for (file, native) in left {
        let read = if native {
            native_crash(&file).map(|record| vec![record])
        } else {
            std::fs::read(&file)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Left>(&bytes).ok())
                .map(|Left { record, mut tail }| {
                    tail.push(record);
                    tail
                })
        };
        if let Some(records) = read {
            let at = records.last().map(|record| record.at);
            if let Err(e) = store.write(&records) {
                tracing::debug!(error = %e, "a crash's record could not be written");
                continue;
            }
            found = found.max(at);
        }
        let _ = std::fs::remove_file(&file);
    }
    if let Some(at) = found {
        super::offer::raise(store, OfferAfter::Crash, at);
    }
    found.is_some()
}

/// The event a native crash's record in `file` says: the last of its run,
/// at the moment it happened (now, when it did not say).
fn native_crash(file: &Path) -> Option<Record> {
    let mut bytes = Vec::with_capacity(crash::SIZE);
    std::io::Read::read_to_end(
        &mut std::io::Read::take(std::fs::File::open(file).ok()?, crash::SIZE as u64 + 1),
        &mut bytes,
    )
    .ok()?;
    let left = crash::Left::read(&bytes)?;
    Some(Record {
        at: if left.at_ms > 0 {
            EpochMs::new(left.at_ms)
        } else {
            now_ms()
        },
        run: left.run,
        seq: CRASHED_SEQ,
        event: Event::Crashed {
            code: left.code,
            in_snob: left.offset.is_some(),
            offset: left.offset,
        },
    })
}

/// A file's modification time and length: what tells it changed.
type Stamp = (Option<SystemTime>, u64);

/// The setting file's stamp.
fn stamp_of(file: &Path) -> Stamp {
    match std::fs::metadata(file) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(_) => (None, 0),
    }
}

/// A random number for this run, which nothing else links to.
fn run_number() -> u64 {
    let mut bytes = [0u8; 8];
    match crate::platform::system::random::fill_random(&mut bytes) {
        Ok(()) => u64::from_le_bytes(bytes),
        Err(_) => fastrand::u64(..),
    }
}

#[cfg(test)]
mod tests;
