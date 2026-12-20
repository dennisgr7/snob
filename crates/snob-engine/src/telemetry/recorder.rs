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

pub const FLUSH_EVERY: Duration = Duration::from_secs(2);

pub const FLUSH_AT: usize = 256;

pub const QUEUE_AT_MOST: usize = 4_096;

pub const TAIL: usize = 64;

pub const SHAPES_QUEUED_AT_MOST: usize = 256;

pub const FINISH_WAIT: Duration = Duration::from_millis(500);

pub const WAL_CHECKPOINT_BYTES: u64 = 512 * 1024;

const IDLE_CLOSE_AFTER: Duration = Duration::from_secs(30);

const STOP_WAIT: Duration = Duration::from_secs(2);

const CRASH_PREFIX: &str = "crash-";

const CRASHED_SEQ: u32 = u32::MAX;

#[derive(Debug, Default)]
pub(super) struct Queue {
    records: VecDeque<Record>,
    dropped: u32,
    shapes: HashMap<ShapeId, Met>,
    fetches: BTreeMap<FetchPurpose, Fetches>,
}

#[derive(Debug)]
pub(super) struct Met {
    op: Op,
    skeleton: Skeleton,
    last: EpochMs,
    times: u32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fetches {
    count: u16,
    failed: u16,
    bytes: u64,
    ms: u32,
}

impl Queue {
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

    fn fetched(&mut self, purpose: FetchPurpose, bytes: u64, ms: u32, ok: bool) -> bool {
        let was_empty = self.records.is_empty() && self.fetches.is_empty();
        let sum = self.fetches.entry(purpose).or_default();
        sum.count = sum.count.saturating_add(1);
        sum.failed = sum.failed.saturating_add(u16::from(!ok));
        sum.bytes = sum.bytes.saturating_add(bytes);
        sum.ms = sum.ms.saturating_add(ms);
        was_empty
    }

    fn take_the_rest(&mut self) -> (Vec<Met>, Vec<(FetchPurpose, Fetches)>) {
        (
            self.shapes.drain().map(|(_, met)| met).collect(),
            std::mem::take(&mut self.fetches).into_iter().collect(),
        )
    }
}

enum Wake {
    Queued,
    Now,
    Flush(mpsc::SyncSender<()>),
    Stop(mpsc::SyncSender<()>),
    Forget(mpsc::SyncSender<std::io::Result<()>>),
}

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
    seen: Mutex<(Option<Stamp>, bool)>,
    offers: tokio::sync::watch::Sender<u64>,
}

pub struct Recorder {
    inner: Arc<Inner>,
    wake: Option<mpsc::Sender<Wake>>,
    writer: Mutex<Option<std::thread::JoinHandle<()>>>,
    finished: AtomicBool,
    last_failed: AtomicUsize,
    once: Mutex<Vec<EventKind>>,
}

impl Recorder {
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

    pub fn paths(&self) -> AppPaths {
        self.inner.paths.clone()
    }

    pub fn records_into(&self, paths: &AppPaths) -> bool {
        self.inner.paths.telemetry_dir() == paths.telemetry_dir()
    }

    pub fn run(&self) -> u64 {
        self.inner.run
    }

    pub fn role(&self) -> Role {
        self.inner.role
    }

    pub fn enabled(&self) -> bool {
        self.inner.on.load(Ordering::Relaxed) && !self.inner.stopped.load(Ordering::Relaxed)
    }

    pub fn age(&self) -> Duration {
        self.inner.began.elapsed()
    }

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

    pub fn record_shaped(&self, event: Event, shape: Option<(Op, Skeleton)>) {
        if !self.enabled() {
            return;
        }
        if let Some((op, skeleton)) = shape {
            lock(&self.inner.queue).met(op, skeleton, now_ms());
        }
        self.record(event);
    }

    pub fn fetched(&self, purpose: FetchPurpose, bytes: u64, ms: u32, ok: bool) {
        if !self.enabled() {
            return;
        }
        if lock(&self.inner.queue).fetched(purpose, bytes, ms, ok) {
            self.wake(Wake::Queued);
        }
    }

    pub fn flush(&self, within: Duration) {
        let (done, wait) = mpsc::sync_channel(1);
        if self.wake(Wake::Flush(done)) {
            let _ = wait.recv_timeout(within);
        }
    }

    pub fn failed_anew(&self, address: usize) -> bool {
        self.last_failed.swap(address, Ordering::Relaxed) != address
    }

    pub fn first(&self, kind: EventKind) -> bool {
        let mut once = lock(&self.once);
        if once.contains(&kind) {
            return false;
        }
        once.push(kind);
        true
    }

    pub fn finishing(&self) -> bool {
        !self.finished.swap(true, Ordering::Relaxed)
    }

    pub fn reread(&self) -> bool {
        lock(&self.inner.seen).0 = None;
        self.inner.still_on()
    }

    pub fn forget(&self) -> std::io::Result<()> {
        let (done, wait) = mpsc::sync_channel(1);
        if self.inner.stopped.load(Ordering::Relaxed) || !self.wake(Wake::Forget(done)) {
            return crate::store::telemetry::forget(&self.inner.paths);
        }
        match wait.recv_timeout(STOP_WAIT) {
            Ok(forgotten) => forgotten,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                crate::store::telemetry::forget(&self.inner.paths)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the telemetry file was not let go of in time",
            )),
        }
    }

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

    pub fn panicked(&self, file: &str, line: u32) {
        if !self.enabled() {
            return;
        }
        let record = self.inner.stamp(Event::Panicked {
            file: SourceId::of(file),
            line,
        });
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

#[derive(Serialize, Deserialize)]
struct Left {
    record: Record,
    tail: Vec<Record>,
}

fn write_until_stopped(inner: &Inner, woken: &mpsc::Receiver<Wake>) {
    let mut writer = Writer {
        store: None,
        adopted: false,
    };
    let mut due: Option<Instant> = None;
    loop {
        let wake = match due {
            None if writer.store.is_some() => match woken.recv_timeout(IDLE_CLOSE_AFTER) {
                Ok(wake) => Some(wake),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    writer.release(&inner.paths);
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => None,
            },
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
                writer.release(&inner.paths);
                due = None;
                let _ = done.send(());
            }
            Some(Wake::Stop(done)) => {
                drop(std::mem::take(&mut *lock(&inner.queue)));
                writer.release(&inner.paths);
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
                writer.release(&inner.paths);
                return;
            }
        }
    }
}

struct Writer {
    store: Option<Telemetry>,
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
        if wal_len(&inner.paths) >= WAL_CHECKPOINT_BYTES {
            self.release(&inner.paths);
        }
    }

    fn release(&mut self, paths: &AppPaths) {
        self.store = None;
        checkpoint_wal(paths);
    }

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

pub(super) fn unattended(role: Role) -> bool {
    !matches!(role, Role::Command | Role::App | Role::Embedded)
}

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

type Stamp = (Option<SystemTime>, u64);

fn wal_path(paths: &AppPaths) -> PathBuf {
    let mut name = crate::store::telemetry::file(paths).into_os_string();
    name.push("-wal");
    name.into()
}

fn wal_len(paths: &AppPaths) -> u64 {
    std::fs::metadata(wal_path(paths)).map_or(0, |meta| meta.len())
}

fn checkpoint_wal(paths: &AppPaths) {
    if wal_len(paths) == 0 {
        return;
    }
    let path = crate::store::telemetry::file(paths);
    if !path.exists() {
        return;
    }
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE;
    let Ok(conn) = rusqlite::Connection::open_with_flags(&path, flags) else {
        return;
    };
    let _ = conn.busy_timeout(Duration::from_millis(500));
    if let Err(e) = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)") {
        tracing::debug!(error = %e, "the telemetry log was not checkpointed");
    }
}

fn stamp_of(file: &Path) -> Stamp {
    match std::fs::metadata(file) {
        Ok(meta) => (meta.modified().ok(), meta.len()),
        Err(_) => (None, 0),
    }
}

fn run_number() -> u64 {
    let mut bytes = [0u8; 8];
    match crate::platform::system::random::fill_random(&mut bytes) {
        Ok(()) => u64::from_le_bytes(bytes),
        Err(_) => fastrand::u64(..),
    }
}

#[cfg(test)]
mod tests;
