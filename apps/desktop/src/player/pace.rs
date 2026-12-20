use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use gpui_kit::RenderImage;
use snob_engine::platform::ffmpeg::play::When;
use snob_engine::platform::system::sync::lock;
use tokio::sync::mpsc::UnboundedSender;

use super::clock::{AudioSink, WallClock};
use super::fit_decode_size;
use super::read::{
    AudioReader, DecodedFrame, MediaOpener, OpenRequest, Pair, ReelMeta, VideoReader, recycle_bgra,
};
use crate::system::audio::{Audio, Output, StreamInfo};

pub const SLACK: f64 = 0.002;

pub const LOOP_LEAD: Duration = Duration::from_millis(2500);

pub const RESIZE_SETTLE: Duration = Duration::from_millis(500);

const RESIZE_LEAD: f64 = 0.15;

pub const NEIGHBORS_AFTER: Duration = Duration::from_millis(300);

pub const RELEASE_AFTER: Duration = Duration::from_secs(30);

const DEFAULT_DEVICE_POLL: Duration = Duration::from_millis(250);

const NO_DEVICE_POLL: Duration = Duration::from_secs(5);

const OUTPUT_SILENT_AFTER: Duration = Duration::from_millis(500);

pub const STALL_AFTER: Duration = Duration::from_millis(250);

const UNMUTED_FIRST_WAIT_CAP: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartKind {
    Ready,
    Spawned,
    Waited,
    Cold,
    Loop,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Next,
    Previous,
    Left,
    Failed,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Played {
    pub reel: u64,
    pub start: StartKind,
    pub start_ms: u32,
    pub watched_ms: u32,
    pub frames: u32,
    pub late: u32,
    pub skipped: u32,
    pub worst_ms: u16,
    pub stalls: u16,
    pub underruns: u32,
    pub loops: u16,
    pub muted: bool,
    pub ended: Ended,
}

struct Tally {
    reel: u64,
    start: StartKind,
    asked: Instant,
    first: Option<Instant>,
    watching: Option<Instant>,
    watched: Duration,
    frames: u32,
    late: u32,
    skipped: u32,
    worst: Duration,
    last_shown: Option<Instant>,
    last_index: Option<u64>,
    starved: Option<(Instant, bool)>,
    stalls: u16,
    underruns: u64,
    underruns_from: u64,
    muted: bool,
}

impl Tally {
    fn new(reel: u64, start: StartKind, asked: Instant, muted: bool, underruns: u64) -> Self {
        Self {
            reel,
            start,
            asked,
            first: None,
            watching: None,
            watched: Duration::ZERO,
            frames: 0,
            late: 0,
            skipped: 0,
            worst: Duration::ZERO,
            last_shown: None,
            last_index: None,
            starved: None,
            stalls: 0,
            underruns: 0,
            underruns_from: underruns,
            muted,
        }
    }

    fn shown(&mut self, index: u64, late: bool, skipped: u32, paused: bool, now: Instant) {
        self.frames = self.frames.saturating_add(1);
        self.late = self
            .late
            .saturating_add(skipped)
            .saturating_add(u32::from(late));
        self.skipped = self.skipped.saturating_add(skipped);
        if let Some(last) = self.last_shown {
            self.worst = self.worst.max(now.saturating_duration_since(last));
        }
        if self.first.is_none() {
            self.first = Some(now);
        }
        if self.watching.is_none() && !paused {
            self.watching = Some(now);
        }
        self.last_shown = Some(now);
        self.last_index = Some(index);
        self.starved = None;
    }

    fn starving(&mut self, now: Instant) {
        match &mut self.starved {
            None => self.starved = Some((now, false)),
            Some((since, counted)) => {
                if !*counted && now.saturating_duration_since(*since) >= STALL_AFTER {
                    *counted = true;
                    self.stalls = self.stalls.saturating_add(1);
                }
            }
        }
    }

    fn paused(&mut self, now: Instant) {
        if let Some(since) = self.watching.take() {
            self.watched += now.saturating_duration_since(since);
        }
        self.last_shown = None;
        self.starved = None;
    }

    fn resumed(&mut self, now: Instant) {
        if self.first.is_some() && self.watching.is_none() {
            self.watching = Some(now);
        }
    }

    fn ended(mut self, loops: u32, ended: Ended, now: Instant) -> Played {
        self.paused(now);
        let ms = |took: Duration| u32::try_from(took.as_millis()).unwrap_or(u32::MAX);
        Played {
            reel: self.reel,
            start: self.start,
            start_ms: ms(self
                .first
                .unwrap_or(now)
                .saturating_duration_since(self.asked)),
            watched_ms: ms(self.watched),
            frames: self.frames,
            late: self.late,
            skipped: self.skipped,
            worst_ms: u16::try_from(self.worst.as_millis()).unwrap_or(u16::MAX),
            stalls: self.stalls,
            underruns: u32::try_from(self.underruns).unwrap_or(u32::MAX),
            loops: u16::try_from(loops).unwrap_or(u16::MAX),
            muted: self.muted,
            ended,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Config {
    pub column: (u32, u32),
    pub muted: bool,
    pub loops: bool,
    pub release_after: Duration,
    pub resize_settle: Duration,
    pub loop_lead: Duration,
    pub device_poll: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            column: (540, 960),
            muted: true,
            loops: true,
            release_after: RELEASE_AFTER,
            resize_settle: RESIZE_SETTLE,
            loop_lead: LOOP_LEAD,
            device_poll: DEFAULT_DEVICE_POLL,
        }
    }
}

pub enum Command {
    Play { reel: u64, next: Option<u64> },
    Prestart(Option<u64>),
    Behind(Option<u64>),
    SetPaused(bool),
    SetMuted(bool),
    SetLoops(bool),
    Resize { column: (u32, u32) },
    Close(Ended),
    Stop,
    Shutdown(Sender<()>),
}

pub struct PresentedFrame {
    pub reel: u64,
    pub index: u64,
    pub first: bool,
    pub time: f64,
    pub width: u32,
    pub height: u32,
    pub kind: StartKind,
    pub loop_no: u32,
    pub image: Arc<RenderImage>,
}

pub enum PlayerEvent {
    Frame(PresentedFrame),
    Peek { reel: u64, image: Arc<RenderImage> },
    State { paused: bool, muted: bool },
    Released { reel: u64, at_frame: u64 },
    AudioReopened { rate: Option<u32> },
    AudioFailed,
    Silent,
    Failed { reel: u64, message: String },
    Played(Played),
    Ended { reel: u64 },
}

pub struct HighResTimer {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

// SAFETY: a Windows waitable timer handle has no thread affinity and is owned
// exclusively by one `HighResTimer` on the pacing thread.
#[cfg(windows)]
unsafe impl Send for HighResTimer {}

impl Default for HighResTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl HighResTimer {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, TIMER_ALL_ACCESS,
            };
            // SAFETY: creates an unnamed high-resolution timer owned by this struct.
            let handle = unsafe {
                CreateWaitableTimerExW(
                    std::ptr::null(),
                    std::ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            Self { handle }
        }
        #[cfg(not(windows))]
        {
            Self {}
        }
    }

    pub fn sleep(&self, duration: Duration) {
        if duration.is_zero() {
            return;
        }
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                INFINITE, SetWaitableTimer, WaitForSingleObject,
            };
            if self.handle.is_null() {
                std::thread::sleep(duration);
                return;
            }
            let due: i64 = -((duration.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64);
            // SAFETY: relative due time on a timer handle this struct owns.
            unsafe {
                if SetWaitableTimer(self.handle, &due, 0, None, std::ptr::null(), 0) != 0 {
                    WaitForSingleObject(self.handle, INFINITE);
                } else {
                    std::thread::sleep(duration);
                }
            }
        }
        #[cfg(not(windows))]
        {
            std::thread::sleep(duration);
        }
    }
}

#[cfg(windows)]
impl Drop for HighResTimer {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: owned handle closed once.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.handle) };
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SpawnKind {
    Next,
    Loop,
}

#[derive(Clone, Copy)]
struct SpawnWant {
    kind: SpawnKind,
    req: OpenRequest,
}

#[derive(Clone, Copy, Default)]
struct Wanted {
    current: Option<u64>,
    next: Option<u64>,
}

impl Wanted {
    fn wants(&self, kind: SpawnKind, reel: u64) -> bool {
        let reel = Some(reel);
        reel == self.current
            || match kind {
                SpawnKind::Next => reel == self.next,
                SpawnKind::Loop => false,
            }
    }
}

enum ReapItem {
    Pair(Pair),
    Video(VideoReader),
    Audio(AudioReader),
}

impl ReapItem {
    fn reap(self) {
        match self {
            Self::Pair(pair) => drop(pair),
            Self::Video(video) => drop(video),
            Self::Audio(audio) => drop(audio),
        }
    }
}

struct PendingResize {
    reel: u64,
    meta: ReelMeta,
    decode: (u32, u32),
    video: Option<VideoReader>,
    ready_rx: Option<Receiver<anyhow::Result<VideoReader>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub fn spawn(
    config: Config,
    opener: Arc<dyn MediaOpener>,
    audio: Arc<dyn Audio>,
    events: UnboundedSender<PlayerEvent>,
) -> Sender<Command> {
    let (tx, rx) = channel();
    std::thread::Builder::new()
        .name("player-pace".into())
        .spawn(move || {
            crate::system::media::init_thread();
            Pacer::new(config, opener, audio, rx, events).run();
        })
        .expect("player pacing thread starts");
    tx
}

struct Pacer {
    config: Config,
    opener: Arc<dyn MediaOpener>,
    audio: Arc<dyn Audio>,
    cmds: Receiver<Command>,
    events: UnboundedSender<PlayerEvent>,
    timer: HighResTimer,

    output: Option<Box<dyn Output>>,
    sink: Option<Arc<AudioSink>>,
    last_device_check: Instant,
    heard: (u64, Instant),
    silent: bool,

    column: (u32, u32),
    pending_column: Option<((u32, u32), Instant)>,
    muted: bool,
    paused: bool,
    paused_since: Option<Instant>,
    released: Option<(u64, u64)>,

    current_reel: Option<u64>,
    next_reel: Option<u64>,
    cur: Option<Pair>,
    loop_next: Option<Pair>,
    next_pair: Option<Pair>,
    next_asked: Option<u64>,
    peeked: Option<u64>,
    neighbors_at: Option<Instant>,
    loop_wanted: bool,
    loops: bool,
    ended: bool,
    stopped: bool,
    resize: Option<PendingResize>,
    software_only: bool,

    pending: Option<DecodedFrame>,
    video_done: bool,
    shown_any: bool,
    audio_pending: bool,
    audio_attached_at: Option<Instant>,
    start_kind: StartKind,
    loop_no: u32,
    wall: WallClock,
    tally: Option<Tally>,

    want_tx: Option<Sender<SpawnWant>>,
    wanted: Arc<std::sync::Mutex<Wanted>>,
    spawned: Receiver<(SpawnKind, u64, anyhow::Result<Pair>)>,
    reap: Option<Sender<ReapItem>>,
    spawner: Option<std::thread::JoinHandle<()>>,
    reaper: Option<std::thread::JoinHandle<()>>,
}

impl Pacer {
    fn new(
        config: Config,
        opener: Arc<dyn MediaOpener>,
        audio: Arc<dyn Audio>,
        cmds: Receiver<Command>,
        events: UnboundedSender<PlayerEvent>,
    ) -> Self {
        let (want_tx, want_rx) = channel::<SpawnWant>();
        let (done_tx, spawned) = channel::<(SpawnKind, u64, anyhow::Result<Pair>)>();
        let wanted = Arc::new(std::sync::Mutex::new(Wanted::default()));
        let spawner = {
            let opener = Arc::clone(&opener);
            let wanted = Arc::clone(&wanted);
            std::thread::Builder::new()
                .name("player-spawner".into())
                .spawn(move || {
                    crate::system::media::init_thread();
                    while let Ok(first) = want_rx.recv() {
                        let mut latest: [Option<SpawnWant>; 2] = [None, None];
                        let slot = |k: SpawnKind| match k {
                            SpawnKind::Next => 0,
                            SpawnKind::Loop => 1,
                        };
                        latest[slot(first.kind)] = Some(first);
                        while let Ok(more) = want_rx.try_recv() {
                            latest[slot(more.kind)] = Some(more);
                        }
                        for want in latest.into_iter().flatten() {
                            let res = if lock(&wanted).wants(want.kind, want.req.reel) {
                                Pair::start_keeping(&*opener, want.req, true)
                            } else {
                                Err(anyhow::anyhow!("no longer wanted"))
                            };
                            if done_tx.send((want.kind, want.req.reel, res)).is_err() {
                                return;
                            }
                        }
                    }
                })
                .ok()
        };

        let (reap, reap_rx) = channel::<ReapItem>();
        let reaper = std::thread::Builder::new()
            .name("player-reaper".into())
            .spawn(move || {
                while let Ok(item) = reap_rx.recv() {
                    item.reap();
                }
            })
            .ok();

        let mut pacer = Self {
            config,
            opener,
            audio,
            cmds,
            events,
            timer: HighResTimer::new(),
            output: None,
            sink: None,
            last_device_check: Instant::now(),
            heard: (0, Instant::now()),
            silent: false,
            column: config.column,
            pending_column: None,
            muted: config.muted,
            paused: false,
            paused_since: None,
            released: None,
            current_reel: None,
            next_reel: None,
            cur: None,
            loop_next: None,
            next_pair: None,
            peeked: None,
            next_asked: None,
            neighbors_at: None,
            loop_wanted: false,
            loops: config.loops,
            ended: false,
            stopped: false,
            resize: None,
            software_only: false,
            pending: None,
            video_done: false,
            shown_any: false,
            audio_pending: false,
            audio_attached_at: None,
            start_kind: StartKind::Cold,
            loop_no: 0,
            wall: WallClock::reset(0.0),
            tally: None,
            want_tx: Some(want_tx),
            wanted,
            spawned,
            reap: Some(reap),
            spawner,
            reaper,
        };
        pacer.open_audio_stream();
        pacer
    }

    fn publish_wanted(&self) {
        *lock(&self.wanted) = Wanted {
            current: self.current_reel,
            next: self.next_reel,
        };
    }

    fn send_reap(&self, item: ReapItem) {
        if let Some(reap) = &self.reap {
            let _ = reap.send(item);
        } else {
            item.reap();
        }
    }

    fn open_audio_stream(&mut self) -> Option<u32> {
        self.count_underruns();
        if let Some(tally) = self.tally.as_mut() {
            tally.underruns_from = 0;
        }
        self.output = None;
        self.sink = None;
        let placeholder = AudioSink::new(48_000, self.muted);
        let sink_slot: Arc<std::sync::Mutex<Option<Arc<AudioSink>>>> =
            Arc::new(std::sync::Mutex::new(None));
        let fill_slot = Arc::clone(&sink_slot);
        let err_slot = Arc::clone(&sink_slot);
        let early_err = Arc::clone(&placeholder);
        let output = self.audio.open(
            Box::new(move |buf, moment| {
                let maybe = lock(&fill_slot).clone();
                if let Some(sink) = maybe {
                    sink.fill(buf, moment);
                } else {
                    buf.fill(0.0);
                }
            }),
            Box::new(move |err| {
                tracing::warn!(error = %err, "audio output stream failed");
                let maybe = lock(&err_slot).clone();
                if let Some(sink) = maybe {
                    sink.mark_errored();
                } else {
                    early_err.mark_errored();
                }
            }),
        )?;
        let rate = output.info().rate;
        let sink = AudioSink::new(rate, self.muted);
        if placeholder.errored() {
            sink.mark_errored();
        }
        *lock(&sink_slot) = Some(Arc::clone(&sink));
        self.output = Some(output);
        self.sink = Some(sink);
        self.silent = false;
        self.heard = (0, Instant::now());
        self.sync_output();
        Some(rate)
    }

    fn sync_output(&self) {
        let Some(output) = &self.output else {
            return;
        };
        if self.muted || self.paused || self.stopped || self.current_reel.is_none() {
            output.pause();
        } else {
            output.play();
        }
    }

    fn current_rate(&self) -> Option<u32> {
        self.output
            .as_ref()
            .filter(|_| !self.silent)
            .map(|o| o.info().rate)
    }

    fn sound_rate(&self) -> Option<u32> {
        (!self.muted).then(|| self.current_rate()).flatten()
    }

    fn listen_from_now(&mut self) {
        let calls = self.sink.as_ref().map_or(0, |s| s.callbacks());
        self.heard = (calls, Instant::now());
    }

    fn check_output_heard(&mut self) {
        if self.muted || self.paused || self.stopped || self.current_reel.is_none() {
            return;
        }
        let Some(sink) = self.sink.clone() else {
            return;
        };
        let now = Instant::now();
        let calls = sink.callbacks();
        if calls != self.heard.0 {
            self.heard = (calls, now);
            if self.silent {
                tracing::info!("the sound output asks again: reels play with sound");
                let at = self.clock(now);
                self.silent = false;
                let rate = self.sound_rate();
                self.sound_from(at, now, None, rate);
            }
            return;
        }
        if self.silent || now.duration_since(self.heard.1) < OUTPUT_SILENT_AFTER {
            return;
        }
        tracing::warn!("the sound output asks for nothing: reels play on without sound");
        self.count_underruns();
        let at = self.clock(now);
        self.silent = true;
        sink.set_track(None);
        sink.queue(None);
        for pair in [self.next_pair.take(), self.loop_next.take()]
            .into_iter()
            .flatten()
        {
            self.send_reap(ReapItem::Pair(pair));
        }
        if let Some(cur) = self.cur.as_mut()
            && let Some(old) = cur.replace_audio(None, at)
        {
            self.send_reap(ReapItem::Audio(old));
        }
        self.wall = if self.shown_any {
            WallClock::running(at, now)
        } else {
            WallClock::reset(at)
        };
        self.audio_pending = false;
        self.next_asked = None;
        self.loop_wanted = true;
        self.want_next();
        let _ = self.events.send(PlayerEvent::Silent);
    }

    fn current_info(&self) -> Option<&StreamInfo> {
        self.output.as_ref().map(|o| o.info())
    }

    fn run(mut self) {
        loop {
            let mut batch = Vec::new();
            let mut last_play = None;
            loop {
                match self.cmds.try_recv() {
                    Ok(Command::Shutdown(ack)) => {
                        for cmd in batch.drain(..) {
                            if let Command::Close(ended) = cmd {
                                self.close(ended);
                            }
                        }
                        self.shutdown();
                        let _ = ack.send(());
                        return;
                    }
                    Ok(cmd) => {
                        if matches!(cmd, Command::Play { .. }) {
                            last_play = Some(batch.len());
                        }
                        batch.push(cmd);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.shutdown();
                        return;
                    }
                }
            }
            while let Ok((kind, reel, res)) = self.spawned.try_recv() {
                self.adopt(kind, reel, res);
            }
            self.peek_next();
            for (idx, cmd) in batch.into_iter().enumerate() {
                match cmd {
                    Command::Play { reel, next } if last_play == Some(idx) => {
                        self.play_reel(reel, next);
                    }
                    Command::Play { .. } => {}
                    other => self.handle_command(other),
                }
            }
            if last_play.is_none() {
                self.start_neighbors_once_settled();
            }

            if self.current_reel.is_none() {
                match self.cmds.recv_timeout(Duration::from_millis(50)) {
                    Ok(Command::Shutdown(ack)) => {
                        self.shutdown();
                        let _ = ack.send(());
                        return;
                    }
                    Ok(Command::Play { reel, next }) => self.play_reel(reel, next),
                    Ok(cmd) => self.handle_command(cmd),
                    Err(_) => {}
                }
                continue;
            }

            if self.paused {
                let wait = match self.paused_since {
                    Some(since) if self.cur.is_some() => self
                        .config
                        .release_after
                        .saturating_sub(since.elapsed())
                        .min(Duration::from_millis(50)),
                    _ => Duration::from_millis(50),
                };
                match self.cmds.recv_timeout(wait.max(Duration::from_millis(1))) {
                    Ok(Command::Shutdown(ack)) => {
                        self.shutdown();
                        let _ = ack.send(());
                        return;
                    }
                    Ok(Command::Play { reel, next }) => self.play_reel(reel, next),
                    Ok(cmd) => self.handle_command(cmd),
                    Err(_) => {}
                }
                if self.paused
                    && self.cur.is_some()
                    && self
                        .paused_since
                        .is_some_and(|s| s.elapsed() >= self.config.release_after)
                {
                    self.release();
                }
                continue;
            }

            self.check_pending_resize();
            self.check_output_heard();
            self.check_audio_output();
            if self.cur.is_some() {
                self.step();
            } else {
                self.timer.sleep(Duration::from_millis(5));
            }
        }
    }

    fn handle_command(&mut self, cmd: Command) {
        match cmd {
            Command::Prestart(next) => {
                self.next_reel = next;
                if self.neighbors_at.is_none() {
                    self.want_next();
                }
            }
            Command::Behind(_) => {}
            Command::SetPaused(paused) => self.set_paused(paused),
            Command::SetMuted(muted) => self.set_muted(muted),
            Command::SetLoops(loops) => self.set_loops(loops),
            Command::Resize { column } => {
                if column != self.column && self.pending_column.map(|(c, _)| c) != Some(column) {
                    self.pending_column = Some((column, Instant::now()));
                } else if column == self.column {
                    self.pending_column = None;
                }
            }
            Command::Close(ended) => self.close(ended),
            Command::Stop => self.stop(),
            Command::Play { .. } | Command::Shutdown(_) => {}
        }
        self.publish_wanted();
    }

    fn set_muted(&mut self, muted: bool) {
        if self.muted == muted {
            return;
        }
        let now = Instant::now();
        let at = self.clock(now);
        self.muted = muted;
        if !muted {
            if let Some(tally) = self.tally.as_mut() {
                tally.muted = false;
            }
            if let Some(sink) = &self.sink {
                sink.set_muted(false);
            }
            self.sync_output();
            if !self.paused && !self.stopped && self.current_reel.is_some() {
                self.listen_from_now();
            }
            if self.cur.as_ref().is_some_and(|c| c.audio.is_none()) {
                if !self.shown_any {
                    self.audio_pending = true;
                }
                let rate = self.sound_rate();
                self.sound_from(at, now, None, rate);
            }
        } else {
            self.sync_output();
            if let Some(sink) = &self.sink {
                sink.set_muted(true);
                sink.set_track(None);
                sink.queue(None);
            }
            if let Some(cur) = self.cur.as_mut() {
                if let Some(old) = cur.replace_audio(None, at) {
                    self.send_reap(ReapItem::Audio(old));
                }
                self.wall = if self.paused || !self.shown_any {
                    WallClock::reset(at)
                } else {
                    WallClock::running(at, now)
                };
                self.audio_pending = false;
                self.audio_attached_at = None;
            }
            if let Some(next) = self.next_pair.as_mut()
                && let Some(old) = next.replace_audio(None, 0.0)
            {
                self.send_reap(ReapItem::Audio(old));
            }
            if let Some(loop_next) = self.loop_next.as_mut()
                && let Some(old) = loop_next.replace_audio(None, 0.0)
            {
                self.send_reap(ReapItem::Audio(old));
            }
        }
        let _ = self.events.send(PlayerEvent::State {
            paused: self.paused,
            muted: self.muted,
        });
    }

    fn set_loops(&mut self, loops: bool) {
        if self.loops == loops {
            return;
        }
        self.loops = loops;
        if loops {
            self.loop_wanted = true;
            if std::mem::take(&mut self.ended) {
                if !self.paused
                    && let Some(tally) = self.tally.as_mut()
                {
                    tally.resumed(Instant::now());
                }
                if self.cur.is_none() {
                    self.released = None;
                    self.do_loop();
                }
            }
        } else if let Some(pair) = self.loop_next.take() {
            if let Some(sink) = &self.sink {
                sink.queue(None);
            }
            self.send_reap(ReapItem::Pair(pair));
        }
    }

    fn end(&mut self) {
        let Some(reel) = self.current_reel else {
            return;
        };
        self.ended = true;
        self.cancel_resize();
        if let Some(tally) = self.tally.as_mut() {
            tally.paused(Instant::now());
        }
        let _ = self.events.send(PlayerEvent::Ended { reel });
    }

    fn count_underruns(&mut self) {
        let (Some(tally), Some(sink)) = (self.tally.as_mut(), self.sink.as_ref()) else {
            return;
        };
        let now = sink.underruns();
        tally.underruns += now.saturating_sub(tally.underruns_from);
        tally.underruns_from = now;
    }

    fn close(&mut self, ended: Ended) {
        self.count_underruns();
        if let Some(tally) = self.tally.take() {
            let played = tally.ended(self.loop_no, ended, Instant::now());
            let _ = self.events.send(PlayerEvent::Played(played));
        }
    }

    fn stop(&mut self) {
        self.close(Ended::Closed);
        self.cancel_resize();
        for pair in [
            self.cur.take(),
            self.next_pair.take(),
            self.loop_next.take(),
        ]
        .into_iter()
        .flatten()
        {
            self.send_reap(ReapItem::Pair(pair));
        }
        if let Some(sink) = &self.sink {
            sink.set_track(None);
        }
        self.stopped = true;
        self.current_reel = None;
        self.sync_output();
        self.next_reel = None;
        self.next_asked = None;
        self.neighbors_at = None;
        self.released = None;
        if let Some(frame) = self.pending.take() {
            recycle_bgra(frame.bgra);
        }
        self.ended = false;
    }

    fn decode_for(&self, reel: u64) -> (u32, u32) {
        match self.opener.meta(reel) {
            Some(meta) => fit_decode_size(self.column, (meta.width, meta.height)),
            None => self.column,
        }
    }

    fn fits(&self, pair: &Pair) -> bool {
        let meta = self.opener.meta(pair.reel).unwrap_or(pair.meta);
        let want_size = fit_decode_size(self.column, (meta.width, meta.height));
        let rate_ok = match self.sound_rate() {
            Some(rate) => pair.audio_rate() == Some(rate),
            None => pair.audio.is_none(),
        };
        let decoder_ok = !(self.software_only && pair.when == When::Ahead);
        pair.decode_size() == want_size && rate_ok && decoder_ok
    }

    fn ahead(&self) -> When {
        if self.software_only {
            When::Now
        } else {
            When::Ahead
        }
    }

    fn play_reel(&mut self, reel: u64, next: Option<u64>) {
        let asked = Instant::now();
        self.close(Ended::Closed);
        let was_idle = self.current_reel.is_none();
        self.current_reel = Some(reel);
        self.next_reel = next;
        self.publish_wanted();
        self.neighbors_at = None;
        self.released = None;
        self.loop_no = 0;
        self.cancel_resize();

        if let Some(old_loop) = self.loop_next.take() {
            self.send_reap(ReapItem::Pair(old_loop));
        }

        let stopped = std::mem::take(&mut self.stopped);
        let was_paused = self.paused;
        if self.paused || stopped {
            self.paused = false;
            self.paused_since = None;
        }
        self.sync_output();
        if !self.muted && (was_idle || was_paused || stopped) {
            self.listen_from_now();
        }

        let mut got_by_waiting = false;
        let started = |pacer: &Self| pacer.next_pair.as_ref().is_some_and(|p| p.reel == reel);
        let spawning = |pacer: &Self| pacer.next_asked == Some(reel);
        if !started(self) && spawning(self) {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !started(self) && Instant::now() < deadline {
                match self.spawned.recv_timeout(Duration::from_millis(20)) {
                    Ok((SpawnKind::Next, _, Ok(pair))) if pair.reel == reel && self.fits(&pair) => {
                        self.next_asked = None;
                        self.next_pair = Some(pair);
                        got_by_waiting = true;
                    }
                    Ok((kind, spawned_reel, res)) => {
                        self.adopt(kind, spawned_reel, res);
                        got_by_waiting = started(self);
                    }
                    Err(_) => {}
                }
                if !spawning(self) {
                    break;
                }
            }
        }

        let ready = match self.next_pair.take() {
            Some(p) if p.reel == reel && self.fits(&p) => Some(p),
            Some(p) => {
                self.send_reap(ReapItem::Pair(p));
                None
            }
            None => None,
        };

        let (pair, kind) = match ready {
            Some(pair) => {
                let kind = if got_by_waiting {
                    StartKind::Waited
                } else if pair.video.first_ready.get().is_some() {
                    StartKind::Ready
                } else {
                    StartKind::Spawned
                };
                (pair, kind)
            }
            None => {
                let req = OpenRequest {
                    reel,
                    from: 0,
                    decode: self.decode_for(reel),
                    when: When::Now,
                    sound: self.sound_rate(),
                };
                match Pair::start(&*self.opener, req) {
                    Ok(pair) => (pair, StartKind::Cold),
                    Err(err) => {
                        if let Some(old) = self.cur.take() {
                            self.send_reap(ReapItem::Pair(old));
                        }
                        let _ = self.events.send(PlayerEvent::Failed {
                            reel,
                            message: err.to_string(),
                        });
                        return;
                    }
                }
            }
        };

        self.start_kind = kind;
        self.make_current(pair);
        let underruns = self.sink.as_ref().map_or(0, |sink| sink.underruns());
        self.tally = Some(Tally::new(reel, kind, asked, self.muted, underruns));
        self.neighbors_at = Some(Instant::now() + NEIGHBORS_AFTER);
        let _ = self.events.send(PlayerEvent::State {
            paused: self.paused,
            muted: self.muted,
        });
    }

    fn make_current(&mut self, pair: Pair) {
        self.wall = WallClock::reset(pair.audio_start);
        let track = pair.audio.as_ref().map(|audio| audio.track.id);
        self.audio_pending = false;
        self.audio_attached_at = None;
        if let Some(sink) = &self.sink
            && sink.current_id() != track
        {
            sink.set_track(None);
            self.audio_pending = track.is_some();
        }
        if let Some(old) = self.cur.replace(pair) {
            self.send_reap(ReapItem::Pair(old));
        }
        if let Some(frame) = self.pending.take() {
            recycle_bgra(frame.bgra);
        }
        self.video_done = false;
        self.shown_any = false;
        self.loop_wanted = true;
        self.ended = false;
    }

    fn start_neighbors_once_settled(&mut self) {
        if self.neighbors_at.is_some_and(|at| Instant::now() >= at) {
            self.neighbors_at = None;
            self.want_next();
        }
    }

    fn want_next(&mut self) {
        let Some(next) = self.next_reel else { return };
        if self
            .next_pair
            .as_ref()
            .is_some_and(|p| p.reel == next && self.fits(p))
        {
            return;
        }
        if self.next_asked == Some(next) {
            return;
        }
        self.next_asked = Some(next);
        let req = OpenRequest {
            reel: next,
            from: 0,
            decode: self.decode_for(next),
            when: self.ahead(),
            sound: self.sound_rate(),
        };
        self.publish_wanted();
        if let Some(want_tx) = &self.want_tx {
            let _ = want_tx.send(SpawnWant {
                kind: SpawnKind::Next,
                req,
            });
        }
    }

    fn want_loop(&mut self) {
        let Some(reel) = self.current_reel else {
            return;
        };
        if let Some(old) = self.loop_next.take() {
            self.send_reap(ReapItem::Pair(old));
        }
        let req = OpenRequest {
            reel,
            from: 0,
            decode: self.decode_for(reel),
            when: self.ahead(),
            sound: self.sound_rate(),
        };
        self.publish_wanted();
        if let Some(want_tx) = &self.want_tx {
            let _ = want_tx.send(SpawnWant {
                kind: SpawnKind::Loop,
                req,
            });
        }
    }

    fn peek_next(&mut self) {
        let Some(pair) = self.next_pair.as_ref() else {
            return;
        };
        if self.peeked == Some(pair.id) || self.next_reel != Some(pair.reel) {
            return;
        }
        let Some(frame) = lock(&pair.video.first_frame).take() else {
            return;
        };
        self.peeked = Some(pair.id);
        if let Some(image) = super::render_image(frame.width, frame.height, frame.bgra) {
            let _ = self.events.send(PlayerEvent::Peek {
                reel: pair.reel,
                image,
            });
        }
    }

    fn adopt(&mut self, kind: SpawnKind, reel: u64, res: anyhow::Result<Pair>) {
        let Ok(pair) = res else {
            if kind == SpawnKind::Next && self.next_asked == Some(reel) {
                self.next_asked = None;
            }
            return;
        };
        let fits = self.fits(&pair) && self.released.is_none();
        match kind {
            SpawnKind::Loop
                if fits && self.current_reel == Some(pair.reel) && self.loop_next.is_none() =>
            {
                if let Some(sink) = &self.sink {
                    sink.queue(pair.track());
                }
                self.loop_next = Some(pair);
            }
            SpawnKind::Next if fits && self.next_reel == Some(pair.reel) => {
                self.next_asked = None;
                if let Some(old) = self.next_pair.replace(pair) {
                    self.send_reap(ReapItem::Pair(old));
                }
            }
            _ => {
                if kind == SpawnKind::Next && self.next_asked == Some(pair.reel) {
                    self.next_asked = None;
                }
                self.send_reap(ReapItem::Pair(pair));
            }
        }
    }

    fn use_audio_clock(&self) -> bool {
        self.sink.is_some() && self.cur.as_ref().is_some_and(|c| c.audio.is_some())
    }

    fn clock(&self, now: Instant) -> f64 {
        let Some(cur) = self.cur.as_ref() else {
            return 0.0;
        };
        if self.use_audio_clock() {
            let sink = self.sink.as_ref().expect("audio sink");
            let track = cur.audio.as_ref().expect("audio reader");
            cur.audio_start + sink.clock(track.track.id, now).unwrap_or(0.0)
        } else {
            self.wall.position(now)
        }
    }

    fn loop_due(&self, clock: f64, now: Instant) -> bool {
        let Some(cur) = self.cur.as_ref() else {
            return false;
        };
        if self.use_audio_clock() {
            if self.audio_pending {
                return false;
            }
            let sink = self.sink.as_ref().expect("audio sink");
            let audio = cur.audio.as_ref().expect("audio reader");
            let track = &audio.track;
            let moved_on = sink.playing(now).is_some_and(|id| id != track.id);
            let handed_all =
                (track.total_frames > 0 && track.consumed() >= track.total_frames) || track.ended();
            let played_out = handed_all
                && !sink.has_queued()
                && sink.current_id() == Some(track.id)
                && clock - cur.audio_start
                    >= track.consumed() as f64 / f64::from(sink.rate) - 0.001;
            moved_on || played_out
        } else {
            let dur = cur.meta.duration.as_secs_f64();
            dur > 0.0 && clock >= dur
        }
    }

    fn do_loop(&mut self) {
        let Some(reel) = self.current_reel else {
            return;
        };
        self.cancel_resize();
        let next = match self.loop_next.take() {
            Some(p) if p.reel == reel && self.fits(&p) => p,
            other => {
                if let Some(old) = other {
                    self.send_reap(ReapItem::Pair(old));
                }
                let req = OpenRequest {
                    reel,
                    from: 0,
                    decode: self.decode_for(reel),
                    when: When::Now,
                    sound: self.sound_rate(),
                };
                match Pair::start(&*self.opener, req) {
                    Ok(p) => p,
                    Err(_) => return,
                }
            }
        };
        self.loop_no += 1;
        self.start_kind = StartKind::Loop;
        self.make_current(next);
    }

    fn step(&mut self) {
        if self.ended {
            self.timer.sleep(Duration::from_millis(5));
            return;
        }
        self.poll_resize_video();
        let now = Instant::now();
        let clock = self.clock(now);
        if self.loop_due(clock, now) {
            if self.loops {
                self.do_loop();
            } else {
                self.end();
            }
            return;
        }
        let (rate, duration, cur_track, from_the_start) = {
            let cur = self.cur.as_ref().expect("active pair");
            if self.pending.is_none() && !self.video_done {
                match cur.video.frames.try_recv() {
                    Ok(frame) => self.pending = Some(frame),
                    Err(TryRecvError::Empty) => {}
                    Err(TryRecvError::Disconnected) => self.video_done = true,
                }
            }
            (
                cur.meta.rate,
                cur.meta.duration.as_secs_f64(),
                cur.track(),
                cur.start_frame == 0,
            )
        };
        if self.video_done && !self.shown_any && self.pending.is_none() && from_the_start {
            self.no_picture();
            return;
        }
        let fps = rate.per_second();
        if self.pending.is_none()
            && !self.video_done
            && self.shown_any
            && let Some(tally) = self.tally.as_mut()
            && let Some(last) = tally.last_index
        {
            let due = rate.seconds_at(last + 1);
            if clock >= due && due < duration {
                tally.starving(now);
            }
        }

        if self.loop_wanted
            && self.loops
            && self.shown_any
            && duration > 0.0
            && clock >= (duration - self.config.loop_lead.as_secs_f64()).max(0.0)
        {
            self.loop_wanted = false;
            self.want_loop();
        }

        if let Some(frame) = &self.pending {
            if !self.shown_any {
                if self.audio_pending {
                    self.audio_pending = false;
                    if let (Some(sink), Some(track)) = (&self.sink, cur_track.clone()) {
                        sink.set_track(Some(track));
                        self.audio_attached_at = Some(now);
                    }
                }
                let hold_for_sound = !self.muted
                    && self.use_audio_clock()
                    && cur_track.as_ref().is_some_and(|t| {
                        self.sink
                            .as_ref()
                            .is_some_and(|s| s.clock(t.id, now).is_none())
                    })
                    && self
                        .audio_attached_at
                        .is_some_and(|at| at.elapsed() < UNMUTED_FIRST_WAIT_CAP);
                if hold_for_sound {
                    self.timer.sleep(Duration::from_millis(1));
                    return;
                }
                let frame = self.pending.take().expect("pending frame");
                self.count_shown(frame.index, false, 0, now);
                self.present(frame, now);
                return;
            }

            let due = rate.seconds_at(frame.index);
            if clock >= due - SLACK {
                let mut frame = self.pending.take().expect("pending frame");
                let mut skipped = 0;
                if clock - rate.seconds_at(frame.index) > 1.5 / fps {
                    let cur = self.cur.as_ref().expect("active pair");
                    while let Ok(newer) = cur.video.frames.try_recv() {
                        recycle_bgra(frame.bgra);
                        frame = newer;
                        skipped += 1;
                        if clock - rate.seconds_at(frame.index) <= 1.5 / fps {
                            break;
                        }
                    }
                }
                let late = clock - rate.seconds_at(frame.index) > 1.0 / fps;
                self.count_shown(frame.index, late, skipped, now);
                self.present(frame, now);
                return;
            }

            let wait = (due - SLACK - clock).clamp(0.0, 0.010);
            self.timer.sleep(Duration::from_secs_f64(wait));
            return;
        }
        self.timer.sleep(Duration::from_millis(1));
    }

    fn no_picture(&mut self) {
        let Some(old) = self.cur.take() else {
            return;
        };
        let reel = old.reel;
        let again = old.when == When::Ahead && !self.software_only;
        self.send_reap(ReapItem::Pair(old));
        if again {
            self.software_only = true;
            for pair in [self.next_pair.take(), self.loop_next.take()]
                .into_iter()
                .flatten()
            {
                self.send_reap(ReapItem::Pair(pair));
            }
            self.next_asked = None;
            let req = OpenRequest {
                reel,
                from: 0,
                decode: self.decode_for(reel),
                when: When::Now,
                sound: self.sound_rate(),
            };
            if let Ok(pair) = Pair::start(&*self.opener, req) {
                self.make_current(pair);
                self.want_next();
                return;
            }
        }
        self.close(Ended::Failed);
        let _ = self.events.send(PlayerEvent::Failed {
            reel,
            message: "the video gave no picture".into(),
        });
    }

    fn count_shown(&mut self, index: u64, late: bool, skipped: u32, now: Instant) {
        let paused = self.paused;
        if let Some(tally) = self.tally.as_mut() {
            tally.shown(index, late, skipped, paused, now);
        }
    }

    fn present(&mut self, frame: DecodedFrame, now: Instant) {
        let cur = self.cur.as_ref().expect("active pair");
        let first = !self.shown_any;
        if first && !self.use_audio_clock() {
            self.wall.start(now);
        }
        self.shown_any = true;
        let time = cur.meta.rate.seconds_at(frame.index);
        let Some(image) = super::render_image(frame.width, frame.height, frame.bgra) else {
            return;
        };
        let _ = self.events.send(PlayerEvent::Frame(PresentedFrame {
            reel: cur.reel,
            index: frame.index,
            first,
            time,
            width: frame.width,
            height: frame.height,
            kind: self.start_kind,
            loop_no: self.loop_no,
            image,
        }));
    }

    fn set_paused(&mut self, paused: bool) {
        if paused == self.paused {
            return;
        }
        let now = Instant::now();
        if self.cur.is_some() {
            let at = self.clock(now);
            if paused {
                self.wall = WallClock::reset(at);
            } else if !self.use_audio_clock() && self.shown_any {
                self.wall.start(now);
            }
        }
        self.paused = paused;
        self.paused_since = paused.then_some(now);
        if let Some(tally) = self.tally.as_mut() {
            if paused {
                tally.paused(now);
            } else {
                tally.resumed(now);
            }
        }
        self.sync_output();
        if !paused && !self.muted {
            self.listen_from_now();
        }
        if !paused && let Some((reel, at_frame)) = self.released.take() {
            if self.ended {
                self.want_next();
            } else {
                self.check_pending_resize();
                self.resume_released(reel, at_frame);
            }
        }
        let _ = self.events.send(PlayerEvent::State {
            paused: self.paused,
            muted: self.muted,
        });
    }

    fn release(&mut self) {
        let Some(reel) = self.current_reel else {
            return;
        };
        let at = self.wall.position(Instant::now());
        let at_frame = self
            .cur
            .as_ref()
            .map(|c| (at * c.meta.rate.per_second()).floor().max(0.0) as u64)
            .unwrap_or(0);
        self.cancel_resize();
        for pair in [
            self.cur.take(),
            self.next_pair.take(),
            self.loop_next.take(),
        ]
        .into_iter()
        .flatten()
        {
            self.send_reap(ReapItem::Pair(pair));
        }
        if let Some(sink) = &self.sink {
            sink.set_track(None);
        }
        self.next_asked = None;
        if let Some(frame) = self.pending.take() {
            recycle_bgra(frame.bgra);
        }
        self.released = Some((reel, at_frame));
        let _ = self.events.send(PlayerEvent::Released { reel, at_frame });
    }

    fn resume_released(&mut self, reel: u64, at_frame: u64) {
        let req = OpenRequest {
            reel,
            from: at_frame,
            decode: self.decode_for(reel),
            when: When::Now,
            sound: self.sound_rate(),
        };
        match Pair::start(&*self.opener, req) {
            Ok(pair) => {
                self.start_kind = StartKind::Resume;
                self.make_current(pair);
                self.want_next();
            }
            Err(err) => {
                self.close(Ended::Failed);
                let _ = self.events.send(PlayerEvent::Failed {
                    reel,
                    message: err.to_string(),
                });
            }
        }
    }

    fn cancel_resize(&mut self) {
        if let Some(resize) = self.resize.take()
            && let Some(video) = resize.video
        {
            self.send_reap(ReapItem::Video(video));
        }
    }

    fn check_pending_resize(&mut self) {
        let Some((new_col, changed_at)) = self.pending_column else {
            return;
        };
        if changed_at.elapsed() < self.config.resize_settle {
            return;
        }
        self.pending_column = None;
        if new_col == self.column {
            return;
        }
        self.column = new_col;

        if let Some(next) = self.next_pair.take() {
            if self.fits(&next) {
                self.next_pair = Some(next);
            } else {
                self.send_reap(ReapItem::Pair(next));
            }
        }
        if let Some(loop_next) = self.loop_next.take() {
            if self.fits(&loop_next) {
                self.loop_next = Some(loop_next);
            } else {
                if let Some(sink) = &self.sink {
                    sink.queue(None);
                }
                self.send_reap(ReapItem::Pair(loop_next));
                self.loop_wanted = true;
            }
        }
        self.want_next();

        let now = Instant::now();
        let clock = self.clock(now);
        let Some(cur) = self.cur.as_ref() else {
            return;
        };
        let meta = self.opener.meta(cur.reel).unwrap_or(cur.meta);
        let want = fit_decode_size(self.column, (meta.width, meta.height));
        if cur.decode_size() == want {
            return;
        }
        let target_secs = if self.shown_any {
            clock + RESIZE_LEAD
        } else {
            cur.audio_start
        };
        let dur = meta.duration.as_secs_f64();
        if dur > 0.0 && target_secs >= dur - 0.1 {
            return;
        }
        let start_frame = (target_secs * meta.rate.per_second()).floor().max(0.0) as u64;
        let reel = cur.reel;
        self.cancel_resize();

        let opener = Arc::clone(&self.opener);
        let (tx, rx) = channel();
        let thread = std::thread::Builder::new()
            .name("player-resize".into())
            .spawn(move || {
                crate::system::media::init_thread();
                let opened = opener
                    .open_video(reel, start_frame, want, When::Now)
                    .and_then(VideoReader::spawn);
                let _ = tx.send(opened);
            })
            .ok();
        self.resize = Some(PendingResize {
            reel,
            meta,
            decode: want,
            video: None,
            ready_rx: Some(rx),
            thread,
        });
    }

    fn poll_resize_video(&mut self) {
        let Some(resize) = self.resize.as_mut() else {
            return;
        };
        if resize.video.is_none()
            && let Some(rx) = &resize.ready_rx
        {
            match rx.try_recv() {
                Ok(Ok(video)) => {
                    resize.video = Some(video);
                    resize.ready_rx = None;
                }
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    self.resize = None;
                    return;
                }
                Err(TryRecvError::Empty) => return,
            }
        }
        let Some(video) = resize.video.as_ref() else {
            return;
        };
        match video.frames.try_recv() {
            Ok(first_frame) => {
                let resize = self.resize.take().expect("resize present");
                let new_video = resize.video.expect("video present");
                let still_matches = self.cur.as_ref().is_some_and(|c| {
                    let meta = self.opener.meta(c.reel).unwrap_or(c.meta);
                    c.reel == resize.reel
                        && fit_decode_size(self.column, (meta.width, meta.height)) == resize.decode
                });
                if still_matches {
                    let cur = self.cur.as_mut().unwrap();
                    cur.meta = resize.meta;
                    let old_video = cur.replace_video(new_video);
                    self.send_reap(ReapItem::Video(old_video));
                    if let Some(prev) = self.pending.replace(first_frame) {
                        recycle_bgra(prev.bgra);
                    }
                    self.video_done = false;
                } else {
                    recycle_bgra(first_frame.bgra);
                    self.send_reap(ReapItem::Video(new_video));
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.cancel_resize();
            }
        }
    }

    fn check_audio_output(&mut self) {
        let errored = self.sink.as_ref().is_some_and(|s| s.errored());
        let every = if self.output.is_some() {
            self.config.device_poll
        } else {
            self.config.device_poll.max(NO_DEVICE_POLL)
        };
        let should_poll = self.last_device_check.elapsed() >= every;
        if !errored && !should_poll {
            return;
        }
        self.last_device_check = Instant::now();
        let changed = self.audio.device_changed(self.current_info());
        if !errored && !changed {
            return;
        }

        let now = Instant::now();
        let at = self.clock(now);
        let old_rate = self.sound_rate();
        self.open_audio_stream();
        let new_rate = self.sound_rate();
        self.sound_from(at, now, old_rate, new_rate);
    }

    fn sound_from(&mut self, at: f64, now: Instant, old_rate: Option<u32>, new_rate: Option<u32>) {
        if old_rate != new_rate {
            if let Some(next) = self.next_pair.take() {
                self.send_reap(ReapItem::Pair(next));
            }
            if let Some(loop_next) = self.loop_next.take() {
                self.send_reap(ReapItem::Pair(loop_next));
            }
            self.next_asked = None;
            self.loop_wanted = true;
            self.want_next();
        }

        if let Some(rate) = new_rate {
            self.sync_output();
            if let Some(cur) = self.cur.as_mut() {
                let from = (at * cur.meta.rate.per_second()).floor().max(0.0) as u64;
                let start_secs = cur.meta.rate.seconds_at(from);
                match self
                    .opener
                    .open_audio(cur.reel, from, rate)
                    .and_then(AudioReader::spawn)
                {
                    Ok(reader) => {
                        let track = Arc::clone(&reader.track);
                        let old = cur.replace_audio(Some(reader), start_secs);
                        if let Some(old) = old {
                            self.send_reap(ReapItem::Audio(old));
                        }
                        if self.shown_any || !self.audio_pending {
                            if let Some(sink) = &self.sink {
                                sink.set_track(Some(track));
                                if let Some(loop_next) = &self.loop_next {
                                    sink.queue(loop_next.track());
                                }
                            }
                            self.audio_pending = false;
                            self.audio_attached_at = Some(now);
                        }
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "the reel's sound failed to start again");
                        let _ = self.events.send(PlayerEvent::AudioFailed);
                        let old = cur.replace_audio(None, start_secs);
                        if let Some(old) = old {
                            self.send_reap(ReapItem::Audio(old));
                        }
                        self.wall = if self.paused || !self.shown_any {
                            WallClock::reset(at)
                        } else {
                            WallClock::running(at, now)
                        };
                    }
                }
            }
        } else {
            if let Some(cur) = self.cur.as_mut() {
                let old = cur.replace_audio(None, at);
                if let Some(old) = old {
                    self.send_reap(ReapItem::Audio(old));
                }
            }
            self.wall = if self.paused || !self.shown_any {
                WallClock::reset(at)
            } else {
                WallClock::running(at, now)
            };
        }

        let _ = self
            .events
            .send(PlayerEvent::AudioReopened { rate: new_rate });
    }

    fn shutdown(&mut self) {
        self.close(Ended::Closed);
        self.want_tx = None;
        if let Some(spawner) = self.spawner.take() {
            let _ = spawner.join();
        }
        while let Ok((_, _, res)) = self.spawned.try_recv() {
            drop(res);
        }
        if let Some(mut resize) = self.resize.take() {
            drop(resize.ready_rx.take());
            drop(resize.video.take());
            if let Some(thread) = resize.thread.take() {
                let _ = thread.join();
            }
        }
        if let Some(sink) = &self.sink {
            sink.set_track(None);
        }
        if let Some(output) = &self.output {
            output.pause();
        }
        self.output = None;
        self.sink = None;
        self.cur = None;
        self.loop_next = None;
        self.next_pair = None;
        if let Some(frame) = self.pending.take() {
            recycle_bgra(frame.bgra);
        }
        self.reap = None;
        if let Some(reaper) = self.reaper.take() {
            let _ = reaper.join();
        }
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use crate::player::read::{AudioStream, FrameReader, OpenedPair, OpenedVideo, ReelMeta};
    use crate::system::audio::SimulatedAudio;
    use snob_engine::platform::ffmpeg::play::{FrameRate, Layout, Picture};

    struct DummyVideo {
        picture: Picture,
        sent: bool,
    }

    impl FrameReader for DummyVideo {
        fn picture(&self) -> Picture {
            self.picture
        }

        fn read_into(&mut self, buf: &mut Vec<u8>) -> std::io::Result<Option<u64>> {
            if self.sent {
                return Ok(None);
            }
            self.sent = true;
            buf.resize(self.picture.frame_bytes(), 128);
            Ok(Some(0))
        }
    }

    struct DummyOpener;

    impl MediaOpener for DummyOpener {
        fn meta(&self, _: u64) -> Option<ReelMeta> {
            Some(ReelMeta {
                width: 16,
                height: 16,
                rate: FrameRate::new(30, 1).unwrap(),
                duration: Duration::from_secs(1),
                bt709: true,
            })
        }

        fn open_pair(&self, req: OpenRequest) -> anyhow::Result<OpenedPair> {
            let meta = self.meta(req.reel).unwrap();
            let picture = Picture {
                width: 16,
                height: 16,
                layout: Layout::I420,
                rate: meta.rate,
            };
            Ok(OpenedPair {
                video: OpenedVideo::from_reader(
                    Box::new(DummyVideo {
                        picture,
                        sent: false,
                    }),
                    true,
                ),
                audio: req.sound.map(|rate| {
                    AudioStream::from_reader(rate, Box::new(std::io::Cursor::new(vec![0u8; 4096])))
                }),
                meta,
            })
        }

        fn open_video(
            &self,
            reel: u64,
            _: u64,
            _: (u32, u32),
            _: When,
        ) -> anyhow::Result<OpenedVideo> {
            let picture = Picture {
                width: 16,
                height: 16,
                layout: Layout::I420,
                rate: self.meta(reel).unwrap().rate,
            };
            Ok(OpenedVideo::from_reader(
                Box::new(DummyVideo {
                    picture,
                    sent: false,
                }),
                true,
            ))
        }

        fn open_audio(&self, _: u64, _: u64, rate: u32) -> anyhow::Result<AudioStream> {
            Ok(AudioStream::from_reader(
                rate,
                Box::new(std::io::Cursor::new(vec![0u8; 4096])),
            ))
        }
    }

    #[test]
    fn reopening_audio_at_the_same_rate_keeps_the_queued_loop_track_seamless() {
        let audio = SimulatedAudio::manual(48_000, Duration::from_millis(10));
        let (_cmd_tx, cmd_rx) = channel();
        let (ev_tx, _ev_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut pacer = Pacer::new(
            Config {
                column: (16, 16),
                muted: false,
                device_poll: Duration::from_secs(60),
                ..Config::default()
            },
            Arc::new(DummyOpener),
            Arc::new(audio.clone()),
            cmd_rx,
            ev_tx,
        );
        pacer.play_reel(1, None);
        pacer.shown_any = true;
        pacer.audio_pending = false;

        let loop_pair = Pair::start(
            &DummyOpener,
            OpenRequest {
                reel: 1,
                from: 0,
                decode: (16, 16),
                when: When::Ahead,
                sound: Some(48_000),
            },
        )
        .unwrap();
        pacer.adopt(SpawnKind::Loop, 1, Ok(loop_pair));
        assert!(pacer.sink.as_ref().unwrap().has_queued());

        audio.fail_stream();
        pacer.check_audio_output();
        assert!(
            pacer.sink.as_ref().unwrap().has_queued(),
            "reopening at the same sample rate dropped the queued loop track"
        );
        pacer.shutdown();
    }

    struct TenSeconds;

    struct Frames {
        picture: Picture,
        next: u64,
        total: u64,
    }

    impl FrameReader for Frames {
        fn picture(&self) -> Picture {
            self.picture
        }

        fn read_into(&mut self, buf: &mut Vec<u8>) -> std::io::Result<Option<u64>> {
            if self.next >= self.total {
                return Ok(None);
            }
            buf.resize(self.picture.frame_bytes(), 128);
            self.next += 1;
            Ok(Some(self.next - 1))
        }
    }

    impl TenSeconds {
        fn video(from: u64) -> OpenedVideo {
            let picture = Picture {
                width: 16,
                height: 16,
                layout: Layout::I420,
                rate: FrameRate::new(30, 1).unwrap(),
            };
            OpenedVideo::from_reader(
                Box::new(Frames {
                    picture,
                    next: from,
                    total: 300,
                }),
                true,
            )
        }

        fn audio(rate: u32, from: u64) -> AudioStream {
            use std::io::Read as _;
            let frames = (10.0 - from as f64 / 30.0) * f64::from(rate);
            let bytes = (frames.max(0.0) as u64) * 8;
            AudioStream::from_reader(rate, Box::new(std::io::repeat(0).take(bytes)))
        }
    }

    impl MediaOpener for TenSeconds {
        fn meta(&self, _: u64) -> Option<ReelMeta> {
            Some(ReelMeta {
                width: 16,
                height: 16,
                rate: FrameRate::new(30, 1).unwrap(),
                duration: Duration::from_secs(10),
                bt709: true,
            })
        }

        fn open_pair(&self, req: OpenRequest) -> anyhow::Result<OpenedPair> {
            Ok(OpenedPair {
                video: Self::video(req.from),
                audio: req.sound.map(|rate| Self::audio(rate, req.from)),
                meta: self.meta(req.reel).unwrap(),
            })
        }

        fn open_video(
            &self,
            _: u64,
            from: u64,
            _: (u32, u32),
            _: When,
        ) -> anyhow::Result<OpenedVideo> {
            Ok(Self::video(from))
        }

        fn open_audio(&self, _: u64, from: u64, rate: u32) -> anyhow::Result<AudioStream> {
            Ok(Self::audio(rate, from))
        }
    }

    fn last_frames(
        audio: &SimulatedAudio,
        during: Duration,
        meanwhile: impl FnOnce(),
        after: Duration,
    ) -> (u64, u64) {
        let (events, mut shown) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                muted: false,
                ..Config::default()
            },
            Arc::new(TenSeconds),
            Arc::new(audio.clone()),
            events,
        );
        cmds.send(Command::Play {
            reel: 1,
            next: None,
        })
        .unwrap();
        let mut last = 0;
        let mut play_for = |how_long: Duration| {
            let until = Instant::now() + how_long;
            while Instant::now() < until {
                match shown.try_recv() {
                    Ok(PlayerEvent::Frame(frame)) => last = last.max(frame.index),
                    Ok(_) => {}
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            last
        };
        let first = play_for(during);
        meanwhile();
        let then = play_for(after);
        let (ack, done) = channel();
        cmds.send(Command::Shutdown(ack)).unwrap();
        done.recv_timeout(Duration::from_secs(5)).unwrap();
        (first, then)
    }

    #[test]
    fn a_reel_plays_on_the_wall_clock_where_there_is_no_sound_device() {
        let audio = SimulatedAudio::unavailable();
        let (shown, _) = last_frames(&audio, Duration::from_millis(1500), || {}, Duration::ZERO);
        assert!(shown >= 10, "only frames up to {shown} were shown");
        assert_eq!(audio.opened_count(), 0);
        assert!(
            audio.device_checks() <= 1,
            "with no device, {} looks for one in 1.5 s",
            audio.device_checks()
        );
    }

    #[test]
    fn a_reel_plays_on_silently_where_the_sound_device_never_asks_for_sound() {
        let audio = SimulatedAudio::manual(48_000, Duration::from_millis(10));
        let (shown, _) = last_frames(&audio, Duration::from_millis(2000), || {}, Duration::ZERO);
        assert_eq!(audio.opened_count(), 1);
        assert!(shown >= 10, "only frames up to {shown} were shown");
    }

    #[test]
    fn a_silent_sound_device_that_asks_again_plays_the_sound_on_the_stream_that_asks() {
        let audio = SimulatedAudio::manual(48_000, Duration::from_millis(10));
        let (before, after) = last_frames(
            &audio,
            Duration::from_millis(1000),
            || {
                audio.pump_once(480, Instant::now());
            },
            Duration::from_millis(1500),
        );
        assert_eq!(audio.opened_count(), 1, "the device was opened again");
        assert!(after > before, "the reel stopped at frame {before}");
    }

    #[test]
    fn a_tally_sums_what_it_was_told_and_leaves_pauses_out() {
        let asked = Instant::now();
        let at = |ms: u64| asked + Duration::from_millis(ms);
        let mut tally = Tally::new(7, StartKind::Ready, asked, true, 5);
        tally.shown(0, false, 0, false, at(40));
        tally.shown(1, false, 0, false, at(73));
        tally.shown(4, true, 2, false, at(200));
        tally.paused(at(300));
        tally.resumed(at(1300));
        tally.shown(5, false, 0, false, at(1333));
        tally.underruns = 3;
        let played = tally.ended(2, Ended::Next, at(1400));
        assert_eq!(
            played,
            Played {
                reel: 7,
                start: StartKind::Ready,
                start_ms: 40,
                watched_ms: 360,
                frames: 4,
                late: 3,
                skipped: 2,
                worst_ms: 127,
                stalls: 0,
                underruns: 3,
                loops: 2,
                muted: true,
                ended: Ended::Next,
            },
            "the wait across the pause is no frame's"
        );
    }

    #[test]
    fn a_stall_is_counted_once_however_long_it_lasts_and_not_at_all_when_short() {
        let asked = Instant::now();
        let at = |ms: u64| asked + Duration::from_millis(ms);
        let mut tally = Tally::new(7, StartKind::Cold, asked, true, 0);
        tally.shown(0, false, 0, false, at(0));
        tally.starving(at(40));
        tally.starving(at(40 + 200));
        tally.shown(1, true, 0, false, at(250));
        assert_eq!(tally.stalls, 0);
        tally.starving(at(300));
        for ms in (300..2000).step_by(10) {
            tally.starving(at(ms));
        }
        assert_eq!(tally.stalls, 1);
        tally.shown(2, true, 0, false, at(2000));
        tally.starving(at(2040));
        tally.starving(at(2040 + 250));
        assert_eq!(tally.stalls, 2);
        let played = tally.ended(0, Ended::Left, at(2300));
        assert_eq!((played.stalls, played.ended), (2, Ended::Left));
        assert_eq!(played.start_ms, 0);
    }

    #[test]
    fn a_play_that_never_showed_a_frame_says_how_long_it_waited() {
        let asked = Instant::now();
        let tally = Tally::new(7, StartKind::Cold, asked, false, 0);
        let played = tally.ended(0, Ended::Next, asked + Duration::from_millis(900));
        assert_eq!(
            (played.frames, played.start_ms, played.watched_ms),
            (0, 900, 0)
        );
    }

    #[test]
    fn a_sound_device_slow_to_wake_each_time_is_never_opened_again() {
        let audio = SimulatedAudio::manual(48_000, Duration::from_millis(10));
        let (before, after) = last_frames(
            &audio,
            Duration::from_millis(800),
            || {
                for _ in 0..3 {
                    audio.pump_once(480, Instant::now());
                    std::thread::sleep(OUTPUT_SILENT_AFTER + Duration::from_millis(200));
                }
            },
            Duration::from_millis(1000),
        );
        assert_eq!(audio.opened_count(), 1, "the device was opened again");
        assert!(after > before, "the reel stopped at frame {before}");
    }

    struct Decoders {
        ahead_works: bool,
        now_works: bool,
        ahead_takes: Duration,
        asked: std::sync::Mutex<Vec<(u64, When)>>,
    }

    impl Decoders {
        fn new(ahead_works: bool, now_works: bool) -> Arc<Self> {
            Arc::new(Self {
                ahead_works,
                now_works,
                ahead_takes: Duration::ZERO,
                asked: std::sync::Mutex::new(Vec::new()),
            })
        }

        fn slow_ahead(takes: Duration) -> Arc<Self> {
            Arc::new(Self {
                ahead_works: true,
                now_works: true,
                ahead_takes: takes,
                asked: std::sync::Mutex::new(Vec::new()),
            })
        }
    }

    impl MediaOpener for Decoders {
        fn meta(&self, reel: u64) -> Option<ReelMeta> {
            TenSeconds.meta(reel)
        }

        fn open_pair(&self, req: OpenRequest) -> anyhow::Result<OpenedPair> {
            lock(&self.asked).push((req.reel, req.when));
            if req.when == When::Ahead {
                std::thread::sleep(self.ahead_takes);
            }
            let works = match req.when {
                When::Ahead => self.ahead_works,
                When::Now => self.now_works,
            };
            let from = if works { req.from } else { 300 };
            Ok(OpenedPair {
                video: TenSeconds::video(from),
                audio: None,
                meta: self.meta(req.reel).unwrap(),
            })
        }

        fn open_video(
            &self,
            reel: u64,
            from: u64,
            decode: (u32, u32),
            when: When,
        ) -> anyhow::Result<OpenedVideo> {
            TenSeconds.open_video(reel, from, decode, when)
        }

        fn open_audio(&self, reel: u64, from: u64, rate: u32) -> anyhow::Result<AudioStream> {
            TenSeconds.open_audio(reel, from, rate)
        }
    }

    fn wait_for<T>(
        events: &mut tokio::sync::mpsc::UnboundedReceiver<PlayerEvent>,
        within: Duration,
        mut wanted: impl FnMut(PlayerEvent) -> Option<T>,
    ) -> Option<T> {
        let until = Instant::now() + within;
        while Instant::now() < until {
            match events.try_recv() {
                Ok(event) => {
                    if let Some(found) = wanted(event) {
                        return Some(found);
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        None
    }

    fn frame_of(reel: u64) -> impl FnMut(PlayerEvent) -> Option<u64> {
        move |event| match event {
            PlayerEvent::Frame(frame) if frame.reel == reel => Some(frame.index),
            PlayerEvent::Failed { reel, message } => panic!("reel {reel} failed: {message}"),
            _ => None,
        }
    }

    fn stop(cmds: &Sender<Command>) {
        let (ack, done) = channel();
        cmds.send(Command::Shutdown(ack)).unwrap();
        done.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn a_pair_started_ahead_that_gives_no_frame_plays_in_software_and_none_is_started_so_again() {
        let decoders = Decoders::new(false, true);
        let (events, mut shown) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                ..Config::default()
            },
            Arc::clone(&decoders) as Arc<dyn MediaOpener>,
            Arc::new(SimulatedAudio::unavailable()),
            events,
        );
        let play = |reel: u64| {
            cmds.send(Command::Play {
                reel,
                next: Some(reel + 1),
            })
            .unwrap();
        };
        play(1);
        wait_for(&mut shown, Duration::from_secs(3), frame_of(1)).expect("reel 1 plays");
        let ahead = Instant::now() + Duration::from_secs(3);
        while !lock(&decoders.asked).contains(&(2, When::Ahead)) {
            assert!(Instant::now() < ahead, "reel 2 was never started ahead");
            std::thread::sleep(Duration::from_millis(5));
        }
        play(2);
        wait_for(&mut shown, Duration::from_secs(3), frame_of(2)).expect("reel 2 plays");
        play(3);
        wait_for(&mut shown, Duration::from_secs(3), frame_of(3)).expect("reel 3 plays");
        stop(&cmds);

        let asked = lock(&decoders.asked).clone();
        assert!(
            asked.contains(&(2, When::Now)),
            "reel 2 was not started again in software: {asked:?}"
        );
        assert!(asked.contains(&(3, When::Now)), "{asked:?}");
        assert!(
            !asked
                .iter()
                .any(|(reel, when)| *reel > 3 && *when == When::Ahead),
            "a pair was started ahead on the decoder that gave nothing: {asked:?}"
        );
    }

    #[test]
    fn the_reels_beside_one_passed_by_are_not_started() {
        let decoders = Decoders::new(true, true);
        let (events, mut shown) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                ..Config::default()
            },
            Arc::clone(&decoders) as Arc<dyn MediaOpener>,
            Arc::new(SimulatedAudio::unavailable()),
            events,
        );
        for reel in 1..=4u64 {
            let next = Some(reel + 1);
            cmds.send(Command::Play { reel, next }).unwrap();
            cmds.send(Command::Behind((reel > 1).then(|| reel - 1)))
                .unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        wait_for(&mut shown, Duration::from_secs(3), frame_of(4)).expect("reel 4 plays");
        let settled = Instant::now() + Duration::from_secs(3);
        let beside = |asked: &[(u64, When)]| asked.contains(&(5, When::Ahead));
        while !beside(&lock(&decoders.asked)) {
            assert!(
                Instant::now() < settled,
                "the reel after reel 4 was never started: {:?}",
                lock(&decoders.asked)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        stop(&cmds);

        let asked = lock(&decoders.asked).clone();
        assert!(
            !asked
                .iter()
                .any(|(reel, when)| *reel < 5 && *when == When::Ahead),
            "a reel passed by had the one after it started: {asked:?}"
        );
        assert!(
            asked.iter().filter(|(reel, _)| *reel == 3).count() <= 1,
            "the reel behind was pre-spawned again: {asked:?}"
        );
        assert!(
            asked.len() <= 5,
            "four plays at most and one ahead: {asked:?}"
        );
    }

    #[test]
    fn the_reel_before_one_left_is_not_started_once_its_turn_comes() {
        let decoders = Decoders::slow_ahead(Duration::from_millis(400));
        let (events, mut shown) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                ..Config::default()
            },
            Arc::clone(&decoders) as Arc<dyn MediaOpener>,
            Arc::new(SimulatedAudio::unavailable()),
            events,
        );
        cmds.send(Command::Play {
            reel: 5,
            next: Some(6),
        })
        .unwrap();
        cmds.send(Command::Behind(Some(4))).unwrap();
        wait_for(&mut shown, Duration::from_secs(3), frame_of(5)).expect("reel 5 plays");
        let ahead = Instant::now() + Duration::from_secs(3);
        while !lock(&decoders.asked).contains(&(6, When::Ahead)) {
            assert!(Instant::now() < ahead, "reel 6 was never started ahead");
            std::thread::sleep(Duration::from_millis(5));
        }
        cmds.send(Command::Play {
            reel: 7,
            next: Some(8),
        })
        .unwrap();
        cmds.send(Command::Behind(Some(6))).unwrap();
        wait_for(&mut shown, Duration::from_secs(3), frame_of(7)).expect("reel 7 plays");
        std::thread::sleep(Duration::from_millis(600));
        stop(&cmds);

        let asked = lock(&decoders.asked).clone();
        assert!(
            !asked.iter().any(|(reel, _)| *reel == 4),
            "the reel before one left was started: {asked:?}"
        );
    }

    struct OneSecond;

    impl OneSecond {
        fn video(from: u64) -> OpenedVideo {
            let picture = Picture {
                width: 16,
                height: 16,
                layout: Layout::I420,
                rate: FrameRate::new(30, 1).unwrap(),
            };
            OpenedVideo::from_reader(
                Box::new(Frames {
                    picture,
                    next: from,
                    total: 30,
                }),
                true,
            )
        }
    }

    impl MediaOpener for OneSecond {
        fn meta(&self, _: u64) -> Option<ReelMeta> {
            Some(ReelMeta {
                duration: Duration::from_secs(1),
                ..TenSeconds.meta(0).unwrap()
            })
        }

        fn open_pair(&self, req: OpenRequest) -> anyhow::Result<OpenedPair> {
            Ok(OpenedPair {
                video: Self::video(req.from),
                audio: None,
                meta: self.meta(req.reel).unwrap(),
            })
        }

        fn open_video(
            &self,
            _: u64,
            from: u64,
            _: (u32, u32),
            _: When,
        ) -> anyhow::Result<OpenedVideo> {
            Ok(Self::video(from))
        }

        fn open_audio(&self, _: u64, _: u64, _: u32) -> anyhow::Result<AudioStream> {
            anyhow::bail!("a second with no sound")
        }
    }

    fn told_until(
        events: &mut tokio::sync::mpsc::UnboundedReceiver<PlayerEvent>,
        mut until: impl FnMut(&PlayerEvent) -> bool,
    ) -> Option<(Vec<(u64, u32)>, usize)> {
        let (mut frames, mut ends) = (Vec::new(), 0);
        wait_for(events, Duration::from_secs(5), |event| {
            let found = until(&event);
            match event {
                PlayerEvent::Frame(frame) => frames.push((frame.index, frame.loop_no)),
                PlayerEvent::Ended { .. } => ends += 1,
                PlayerEvent::Failed { reel, message } => panic!("reel {reel} failed: {message}"),
                _ => {}
            }
            found.then_some(())
        })
        .map(|()| (frames, ends))
    }

    #[test]
    fn a_reel_told_not_to_play_again_ends_once_at_its_end_and_plays_again_when_told_to() {
        let (events, mut told) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                loops: false,
                ..Config::default()
            },
            Arc::new(OneSecond),
            Arc::new(SimulatedAudio::unavailable()),
            events,
        );
        cmds.send(Command::Play {
            reel: 1,
            next: None,
        })
        .unwrap();
        let ended = |event: &PlayerEvent| matches!(event, PlayerEvent::Ended { reel: 1 });
        let (frames, ends) = told_until(&mut told, ended).expect("the reel ends");
        assert_eq!(ends, 1);
        assert!(
            frames.iter().all(|(_, loop_no)| *loop_no == 0),
            "{frames:?}"
        );
        let last = frames.iter().map(|(index, _)| *index).max();
        assert!(last >= Some(25), "it ended at frame {last:?}");

        let more = wait_for(&mut told, Duration::from_millis(500), |event| match event {
            PlayerEvent::Frame(frame) => Some(format!("frame {}", frame.index)),
            PlayerEvent::Ended { .. } => Some("a second end".to_string()),
            _ => None,
        });
        assert_eq!(more, None);

        cmds.send(Command::SetLoops(true)).unwrap();
        let again = |event: &PlayerEvent| matches!(event, PlayerEvent::Frame(frame) if frame.loop_no == 1 && frame.first);
        let (frames, ends) = told_until(&mut told, again).expect("it plays again");
        assert_eq!(ends, 0);
        assert_eq!(frames.last(), Some(&(0, 1)), "{frames:?}");
        cmds.send(Command::SetLoops(false)).unwrap();
        let (frames, ends) = told_until(&mut told, ended).expect("it ends again");
        assert_eq!(ends, 1);
        assert!(
            frames.iter().all(|(_, loop_no)| *loop_no == 1),
            "{frames:?}"
        );
        stop(&cmds);
    }

    #[test]
    fn a_reel_that_plays_again_never_says_it_ended_and_one_told_so_midway_does() {
        let (events, mut told) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                ..Config::default()
            },
            Arc::new(OneSecond),
            Arc::new(SimulatedAudio::unavailable()),
            events,
        );
        cmds.send(Command::Play {
            reel: 1,
            next: None,
        })
        .unwrap();
        let again =
            |event: &PlayerEvent| matches!(event, PlayerEvent::Frame(frame) if frame.loop_no == 1);
        let (frames, ends) = told_until(&mut told, again).expect("it plays again");
        assert_eq!(ends, 0, "a reel that plays again has no end");
        assert_eq!(frames.last(), Some(&(0, 1)), "{frames:?}");

        cmds.send(Command::SetLoops(false)).unwrap();
        let ended = |event: &PlayerEvent| matches!(event, PlayerEvent::Ended { reel: 1 });
        let (frames, ends) = told_until(&mut told, ended).expect("the reel ends");
        assert_eq!(ends, 1);
        assert!(
            frames.iter().all(|(_, loop_no)| *loop_no == 1),
            "another loop began: {frames:?}"
        );

        cmds.send(Command::Close(Ended::Next)).unwrap();
        let played = wait_for(&mut told, Duration::from_secs(5), |event| match event {
            PlayerEvent::Played(played) => Some(played),
            _ => None,
        })
        .expect("how it played");
        assert_eq!((played.reel, played.loops), (1, 1));
        stop(&cmds);
    }

    struct OneSounds;

    impl MediaOpener for OneSounds {
        fn meta(&self, reel: u64) -> Option<ReelMeta> {
            TenSeconds.meta(reel)
        }

        fn open_pair(&self, req: OpenRequest) -> anyhow::Result<OpenedPair> {
            let audio = match (req.reel, req.sound) {
                (1, Some(rate)) => Some(self.open_audio(req.reel, req.from, rate)?),
                _ => None,
            };
            Ok(OpenedPair {
                video: TenSeconds::video(req.from),
                audio,
                meta: self.meta(req.reel).unwrap(),
            })
        }

        fn open_video(
            &self,
            reel: u64,
            from: u64,
            decode: (u32, u32),
            when: When,
        ) -> anyhow::Result<OpenedVideo> {
            TenSeconds.open_video(reel, from, decode, when)
        }

        fn open_audio(&self, _: u64, _: u64, rate: u32) -> anyhow::Result<AudioStream> {
            use std::io::Read as _;
            let bytes = 10 * u64::from(rate) * 8;
            Ok(AudioStream::from_reader(
                rate,
                Box::new(std::io::repeat(0x3e).take(bytes)),
            ))
        }
    }

    fn one_sounding() -> (
        Sender<Command>,
        tokio::sync::mpsc::UnboundedReceiver<PlayerEvent>,
        SimulatedAudio,
    ) {
        let audio = SimulatedAudio::new(48_000, Duration::from_millis(10));
        let (events, mut told) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                muted: false,
                ..Config::default()
            },
            Arc::new(OneSounds),
            Arc::new(audio.clone()),
            events,
        );
        cmds.send(Command::Play {
            reel: 1,
            next: None,
        })
        .unwrap();
        wait_for(&mut told, Duration::from_secs(3), frame_of(1)).expect("reel 1 plays");
        let heard = Instant::now() + Duration::from_secs(3);
        while audio.nonzero_samples() == 0 {
            assert!(Instant::now() < heard, "reel 1 was never heard");
            std::thread::sleep(Duration::from_millis(5));
        }
        (cmds, told, audio)
    }

    fn heard_from_now(audio: &SimulatedAudio) -> u64 {
        std::thread::sleep(Duration::from_millis(100));
        let before = audio.nonzero_samples();
        std::thread::sleep(Duration::from_millis(400));
        audio.nonzero_samples() - before
    }

    #[test]
    fn a_reel_with_no_sound_plays_without_the_sound_of_the_one_before() {
        let (cmds, mut told, audio) = one_sounding();
        cmds.send(Command::Play {
            reel: 2,
            next: None,
        })
        .unwrap();
        wait_for(&mut told, Duration::from_secs(3), frame_of(2)).expect("reel 2 plays");
        assert_eq!(heard_from_now(&audio), 0, "reel 1 is still heard");
        stop(&cmds);
    }

    #[test]
    fn a_reel_stopped_is_neither_shown_nor_heard_until_one_is_played() {
        let (cmds, mut told, audio) = one_sounding();
        cmds.send(Command::Close(Ended::Next)).unwrap();
        cmds.send(Command::Stop).unwrap();
        let played = wait_for(&mut told, Duration::from_secs(3), |event| match event {
            PlayerEvent::Played(played) => Some(played),
            _ => None,
        })
        .expect("how it played");
        assert_eq!((played.reel, played.ended), (1, Ended::Next));
        assert_eq!(heard_from_now(&audio), 0, "reel 1 is still heard");
        let asked = audio.frames_played();
        let more = wait_for(&mut told, Duration::from_millis(300), |event| match event {
            PlayerEvent::Frame(frame) => Some(format!("frame {}", frame.index)),
            PlayerEvent::Played(played) => Some(format!("reel {} played twice", played.reel)),
            _ => None,
        });
        assert_eq!(more, None);
        assert_eq!(
            audio.frames_played(),
            asked,
            "the device is asked for silence while nothing plays"
        );

        cmds.send(Command::Play {
            reel: 1,
            next: None,
        })
        .unwrap();
        let first = wait_for(&mut told, Duration::from_secs(3), frame_of(1));
        assert_eq!(first, Some(0), "it plays again from its start");
        assert!(heard_from_now(&audio) > 0, "reel 1 is not heard again");

        cmds.send(Command::SetPaused(true)).unwrap();
        cmds.send(Command::Stop).unwrap();
        cmds.send(Command::Play {
            reel: 1,
            next: None,
        })
        .unwrap();
        wait_for(&mut told, Duration::from_secs(3), frame_of(1)).expect("it plays");
        cmds.send(Command::SetPaused(true)).unwrap();
        cmds.send(Command::SetPaused(false)).unwrap();
        assert!(heard_from_now(&audio) > 0, "it is silent after a pause");
        stop(&cmds);
    }

    #[test]
    fn a_reel_no_decoder_gives_a_frame_of_says_it_failed() {
        let (events, mut shown) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                ..Config::default()
            },
            Decoders::new(false, false),
            Arc::new(SimulatedAudio::unavailable()),
            events,
        );
        cmds.send(Command::Play {
            reel: 1,
            next: None,
        })
        .unwrap();
        let failed = wait_for(&mut shown, Duration::from_secs(3), |event| match event {
            PlayerEvent::Failed { reel, .. } => Some(reel),
            PlayerEvent::Frame(frame) => panic!("frame {} of a reel with none", frame.index),
            _ => None,
        });
        assert_eq!(failed, Some(1));
        stop(&cmds);
    }

    #[test]
    fn muted_skips_audio_and_pauses_output_until_unmuted() {
        let audio = SimulatedAudio::new(48_000, Duration::from_millis(10));
        let (events, mut told) = tokio::sync::mpsc::unbounded_channel();
        let cmds = spawn(
            Config {
                column: (16, 16),
                muted: true,
                ..Config::default()
            },
            Arc::new(OneSounds),
            Arc::new(audio.clone()),
            events,
        );
        cmds.send(Command::Play {
            reel: 1,
            next: None,
        })
        .unwrap();
        let reached = wait_for(&mut told, Duration::from_secs(3), |event| match event {
            PlayerEvent::Frame(frame) if frame.reel == 1 && frame.index >= 4 => Some(frame.index),
            _ => None,
        })
        .expect("muted reel advances on wall clock");
        assert!(reached >= 4);
        assert_eq!(audio.frames_played(), 0, "output stays paused while muted");
        assert_eq!(audio.nonzero_samples(), 0);

        cmds.send(Command::SetMuted(false)).unwrap();
        let heard = Instant::now() + Duration::from_secs(3);
        while audio.nonzero_samples() == 0 {
            assert!(Instant::now() < heard, "audio did not start after unmute");
            std::thread::sleep(Duration::from_millis(5));
        }
        let after_unmute = wait_for(&mut told, Duration::from_secs(3), |event| match event {
            PlayerEvent::Frame(frame) if frame.reel == 1 && frame.index > reached + 2 => {
                Some(frame.index)
            }
            _ => None,
        })
        .expect("frames keep advancing after unmute");
        assert!(after_unmute > reached);

        cmds.send(Command::SetMuted(true)).unwrap();
        assert_eq!(
            heard_from_now(&audio),
            0,
            "muting pauses audio output again"
        );
        stop(&cmds);
    }
}
