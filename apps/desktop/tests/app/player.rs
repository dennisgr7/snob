//! The Reels player driven against the simulated audio sink and scripted
//! streams (and against a real `ffmpeg` clip when `ffmpeg` is on the machine):
//! audio-clock pacing with latency, mute writing silence while the clock moves,
//! wall-clock fallback when no audio device exists, pre-starting the next reel
//! and keeping the one before started, looping on one clock, pausing and
//! letting go after 30 s then resuming at the paused frame, resizing while keeping old frames until the new first frame
//! arrives, and reopening sound on a device change and on a stream error.
//! And what it counts of how each reel played: handed over once, with its
//! stalls, late frames and the sound's underruns.

#![cfg(feature = "testing")]

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use gpui_kit::{Context, IntoElement, Render, TestAppContext, Window, div};
use snob_desktop::player::{
    AudioStream, Config, Ended, FfmpegOpener, FfmpegReel, FrameReader, LOOP_LEAD, MediaOpener,
    OpenRequest, OpenedPair, OpenedVideo, Played, Player, PlayerEvent, PresentedFrame,
    RELEASE_AFTER, RESIZE_SETTLE, ReelMeta, STALL_AFTER, StartKind, render_image,
};
use snob_desktop::system::audio::SimulatedAudio;
use snob_desktop::ui::frames;
use snob_engine::platform::ffmpeg::Ffmpeg;
use snob_engine::platform::ffmpeg::play::{FrameRate, Layout, Picture, Source, When};
use tokio::sync::mpsc::UnboundedReceiver;

/// Gate used by the resize test to hold the new video stream's first frame
/// while verifying old frames continue presenting uninterrupted.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    notify: Condvar,
}

impl Gate {
    fn wait(&self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        while !*open {
            open = self
                .notify
                .wait(open)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn release(&self) {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        *open = true;
        self.notify.notify_all();
    }
}

struct ScriptedVideo {
    picture: Picture,
    next: u64,
    end: u64,
    gate: Option<Arc<Gate>>,
    live_counter: Arc<AtomicUsize>,
}

impl ScriptedVideo {
    fn new(
        width: u32,
        height: u32,
        rate: FrameRate,
        from: u64,
        end: u64,
        gate: Option<Arc<Gate>>,
        live_counter: Arc<AtomicUsize>,
    ) -> Self {
        live_counter.fetch_add(1, Ordering::SeqCst);
        Self {
            picture: Picture {
                width,
                height,
                layout: Layout::I420,
                rate,
            },
            next: from,
            end,
            gate,
            live_counter,
        }
    }
}

impl Drop for ScriptedVideo {
    fn drop(&mut self) {
        self.live_counter.fetch_sub(1, Ordering::SeqCst);
    }
}

impl FrameReader for ScriptedVideo {
    fn picture(&self) -> Picture {
        self.picture
    }

    fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        if let Some(gate) = self.gate.take() {
            gate.wait();
        }
        if self.next >= self.end {
            return Ok(None);
        }
        let needed = self.picture.frame_bytes();
        buf.resize(needed, 0);
        let luma = (self.picture.width * self.picture.height) as usize;
        // Encode frame index in luma so frames are distinguishable.
        let y = 16u8.saturating_add(((self.next * 7) % 200) as u8);
        buf[..luma].fill(y);
        buf[luma..].fill(128);
        let idx = self.next;
        self.next += 1;
        Ok(Some(idx))
    }
}

/// Generates a non-zero stereo `f32le` audio stream of `total_frames` stereo
/// sample frames.
struct ScriptedAudioReader {
    remaining_bytes: usize,
    live_counter: Arc<AtomicUsize>,
}

impl ScriptedAudioReader {
    fn new(total_frames: u64, live_counter: Arc<AtomicUsize>) -> Self {
        live_counter.fetch_add(1, Ordering::SeqCst);
        Self {
            remaining_bytes: (total_frames as usize) * 2 * 4,
            live_counter,
        }
    }
}

impl Drop for ScriptedAudioReader {
    fn drop(&mut self) {
        self.live_counter.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Read for ScriptedAudioReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining_bytes == 0 {
            return Ok(0);
        }
        let take = (buf.len().min(self.remaining_bytes) / 4) * 4;
        if take == 0 {
            return Ok(0);
        }
        let sample = 0.25f32.to_le_bytes();
        for chunk in buf[..take].as_chunks_mut::<4>().0 {
            *chunk = sample;
        }
        self.remaining_bytes -= take;
        Ok(take)
    }
}

#[derive(Debug, Clone)]
struct RecordedOpen {
    kind: &'static str,
    reel: u64,
    from: u64,
    decode: Option<(u32, u32)>,
    when: Option<When>,
    rate: Option<u32>,
}

struct ScriptedOpener {
    reels: Mutex<HashMap<u64, ReelMeta>>,
    audio_durations: Mutex<HashMap<u64, Duration>>,
    opens: Mutex<Vec<RecordedOpen>>,
    live_videos: Arc<AtomicUsize>,
    live_audios: Arc<AtomicUsize>,
    resize_gate: Mutex<Option<Arc<Gate>>>,
}

impl ScriptedOpener {
    fn new(reels: impl IntoIterator<Item = (u64, ReelMeta)>) -> Arc<Self> {
        Arc::new(Self {
            reels: Mutex::new(reels.into_iter().collect()),
            audio_durations: Mutex::new(HashMap::new()),
            opens: Mutex::new(Vec::new()),
            live_videos: Arc::new(AtomicUsize::new(0)),
            live_audios: Arc::new(AtomicUsize::new(0)),
            resize_gate: Mutex::new(None),
        })
    }

    fn set_meta(&self, reel: u64, meta: ReelMeta) {
        self.reels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(reel, meta);
    }

    fn set_audio_duration(&self, reel: u64, duration: Duration) {
        self.audio_durations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(reel, duration);
    }

    fn audio_duration(&self, reel: u64, fallback: Duration) -> Duration {
        self.audio_durations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&reel)
            .copied()
            .unwrap_or(fallback)
    }

    fn set_resize_gate(&self, gate: Arc<Gate>) {
        *self
            .resize_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(gate);
    }

    fn opens(&self) -> Vec<RecordedOpen> {
        self.opens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn live_streams(&self) -> (usize, usize) {
        (
            self.live_videos.load(Ordering::SeqCst),
            self.live_audios.load(Ordering::SeqCst),
        )
    }

    fn end_frame(meta: ReelMeta) -> u64 {
        (meta.duration.as_secs_f64() * meta.rate.per_second()).round() as u64
    }
}

impl MediaOpener for ScriptedOpener {
    fn meta(&self, reel: u64) -> Option<ReelMeta> {
        self.reels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&reel)
            .copied()
    }

    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
        let meta = self
            .meta(req.reel)
            .ok_or_else(|| anyhow!("missing reel {}", req.reel))?;
        self.opens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(RecordedOpen {
                kind: "pair",
                reel: req.reel,
                from: req.from,
                decode: Some(req.decode),
                when: Some(req.when),
                rate: req.sound,
            });
        let end = Self::end_frame(meta);
        let video = OpenedVideo::from_reader(
            Box::new(ScriptedVideo::new(
                req.decode.0,
                req.decode.1,
                meta.rate,
                req.from,
                end,
                None,
                Arc::clone(&self.live_videos),
            )),
            meta.bt709,
        );
        let start_secs = meta.rate.seconds_at(req.from);
        let audio_dur = self.audio_duration(req.reel, meta.duration);
        let remaining = (audio_dur.as_secs_f64() - start_secs).max(0.0);
        let audio = req.sound.map(|rate| {
            let frames = (remaining * f64::from(rate)).round() as u64;
            AudioStream::from_reader(
                rate,
                Box::new(ScriptedAudioReader::new(
                    frames,
                    Arc::clone(&self.live_audios),
                )),
            )
        });
        Ok(OpenedPair { video, audio, meta })
    }

    fn open_video(
        &self,
        reel: u64,
        from: u64,
        decode: (u32, u32),
        when: When,
    ) -> Result<OpenedVideo> {
        let meta = self
            .meta(reel)
            .ok_or_else(|| anyhow!("missing reel {reel}"))?;
        self.opens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(RecordedOpen {
                kind: "video",
                reel,
                from,
                decode: Some(decode),
                when: Some(when),
                rate: None,
            });
        let gate = self
            .resize_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let end = Self::end_frame(meta);
        Ok(OpenedVideo::from_reader(
            Box::new(ScriptedVideo::new(
                decode.0,
                decode.1,
                meta.rate,
                from,
                end,
                gate,
                Arc::clone(&self.live_videos),
            )),
            meta.bt709,
        ))
    }

    fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
        let meta = self
            .meta(reel)
            .ok_or_else(|| anyhow!("missing reel {reel}"))?;
        self.opens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(RecordedOpen {
                kind: "audio",
                reel,
                from,
                decode: None,
                when: None,
                rate: Some(rate),
            });
        let start_secs = meta.rate.seconds_at(from);
        let remaining = (meta.duration.as_secs_f64() - start_secs).max(0.0);
        let frames = (remaining * f64::from(rate)).round() as u64;
        Ok(AudioStream::from_reader(
            rate,
            Box::new(ScriptedAudioReader::new(
                frames,
                Arc::clone(&self.live_audios),
            )),
        ))
    }
}

fn meta(width: u32, height: u32, fps: u32, duration: Duration) -> ReelMeta {
    ReelMeta {
        width,
        height,
        rate: FrameRate::new(fps, 1).unwrap(),
        duration,
        bt709: true,
    }
}

fn recv_event(rx: &mut UnboundedReceiver<PlayerEvent>, timeout: Duration) -> Option<PlayerEvent> {
    let deadline = Instant::now() + timeout;
    loop {
        match rx.try_recv() {
            Ok(ev) => return Some(ev),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                if Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return None,
        }
    }
}

fn wait_frame(
    rx: &mut UnboundedReceiver<PlayerEvent>,
    timeout: Duration,
    mut predicate: impl FnMut(&PresentedFrame) -> bool,
) -> Option<PresentedFrame> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(PlayerEvent::Frame(frame)) =
            recv_event(rx, deadline.saturating_duration_since(Instant::now()))
            && predicate(&frame)
        {
            return Some(frame);
        }
    }
    None
}

#[test]
fn defaults_match_the_measured_specification_constants() {
    assert_eq!(LOOP_LEAD, Duration::from_millis(2500));
    assert_eq!(RESIZE_SETTLE, Duration::from_millis(500));
    assert_eq!(RELEASE_AFTER, Duration::from_secs(30));
    let defaults = Config::default();
    assert!(defaults.muted, "every reel starts muted");
    assert_eq!(defaults.release_after, RELEASE_AFTER);
    assert_eq!(defaults.resize_settle, RESIZE_SETTLE);
    assert_eq!(defaults.loop_lead, LOOP_LEAD);
}

#[test]
fn pacing_advances_frames_on_the_audio_clock_and_mute_writes_zeros_while_clock_moves() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(25));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(2)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener, Arc::new(sink.clone()));
    player.play(1, None);

    let first = wait_frame(&mut events, Duration::from_secs(3), |f| f.first).expect("first frame");
    assert_eq!(first.reel, 1);
    assert_eq!(first.index, 0);
    assert_eq!(first.kind, StartKind::Cold);
    assert_eq!((first.width, first.height), (32, 64));

    let later =
        wait_frame(&mut events, Duration::from_secs(3), |f| f.index >= 4).expect("later frame");
    assert!(!later.first);
    assert!(sink.frames_played() > 0, "audio sink kept running");
    assert_eq!(sink.nonzero_samples(), 0, "muted writes zeros");

    // Unmuting lets samples through without stopping playback.
    player.set_muted(false);
    let after_unmute = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.index > later.index + 3
    })
    .expect("frames continue after unmute");
    assert!(after_unmute.index > later.index);
    assert!(
        sink.nonzero_samples() > 0,
        "unmuted writes real audio samples"
    );

    player.shutdown();
}

#[test]
fn unmuted_first_frame_waits_for_the_streams_reported_output_latency() {
    let latency = Duration::from_millis(80);
    let sink = SimulatedAudio::new(48_000, latency);
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(2)))]);
    let config = Config {
        column: (32, 64),
        muted: false,
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener, Arc::new(sink));
    let started = Instant::now();
    player.play(1, None);

    let first = wait_frame(&mut events, Duration::from_secs(3), |f| f.first).expect("first frame");
    let elapsed = started.elapsed();
    assert_eq!(first.index, 0);
    // Held back by the 80 ms reported latency (allowing a small scheduling margin).
    assert!(
        elapsed >= Duration::from_millis(60),
        "unmuted first frame arrived too early: {elapsed:?} < {latency:?}"
    );

    player.shutdown();
}

#[test]
fn wall_clock_takes_over_when_no_audio_device_exists() {
    let sink = SimulatedAudio::unavailable();
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_millis(400)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        loop_lead: Duration::from_millis(200),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink));
    player.play(1, None);

    let first = wait_frame(&mut events, Duration::from_secs(3), |f| f.first).expect("first frame");
    assert_eq!(first.index, 0);
    let looped = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.loop_no == 1 && f.index == 0
    })
    .expect("wall clock looped");
    assert_eq!(looped.kind, StartKind::Loop);
    assert!(
        opener.opens().iter().all(|o| o.rate.is_none()),
        "no audio opened when no device exists"
    );

    player.shutdown();
}

#[test]
fn prestarted_next_reel_switches_with_ready_start_kind() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(20));
    let opener = ScriptedOpener::new([
        (1, meta(32, 64, 30, Duration::from_secs(3))),
        (2, meta(32, 64, 30, Duration::from_secs(3))),
    ]);
    let config = Config {
        column: (32, 64),
        muted: true,
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink));
    player.play(1, Some(2));

    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 1 && f.first
    })
    .expect("reel 1 first frame");

    // Wait until the spawner has pre-started reel 2 with `When::Ahead` and
    // decoded its first frame.
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if opener
            .opens()
            .iter()
            .any(|o| o.kind == "pair" && o.reel == 2 && o.when == Some(When::Ahead))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    // Give the reader thread a moment to decode frame 0 of reel 2.
    std::thread::sleep(Duration::from_millis(40));

    player.play(2, None);
    let second = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 2 && f.first
    })
    .expect("reel 2 first frame");
    assert_eq!(second.kind, StartKind::Ready);

    player.shutdown();
}

#[test]
fn the_reel_behind_is_kept_started_so_a_step_back_plays_it_ready() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(20));
    let opener = ScriptedOpener::new([
        (1, meta(32, 64, 30, Duration::from_secs(3))),
        (2, meta(32, 64, 30, Duration::from_secs(3))),
    ]);
    let config = Config {
        column: (32, 64),
        muted: true,
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink));
    player.play(1, None);
    wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 1 && f.first
    })
    .expect("reel 1 first frame");
    player.play(2, None);
    player.keep_behind(Some(1));
    wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 2 && f.first
    })
    .expect("reel 2 first frame");

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if opener
            .opens()
            .iter()
            .any(|o| o.kind == "pair" && o.reel == 1 && o.when == Some(When::Ahead))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(40));

    player.play(1, None);
    let back = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 1 && f.first
    })
    .expect("reel 1 again");
    assert_eq!(back.kind, StartKind::Ready);
    assert_eq!(back.index, 0, "it plays again from its first frame");

    player.shutdown();
}

#[test]
fn loop_restarts_at_frame_zero_on_one_clock_with_loop_lead() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(20));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_millis(400)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        loop_lead: Duration::from_millis(250),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink));
    player.play(1, None);

    let looped = wait_frame(&mut events, Duration::from_secs(4), |f| {
        f.loop_no == 1 && f.index == 0
    })
    .expect("loop frame 0");
    assert_eq!(looped.kind, StartKind::Loop);
    assert!(looped.first);

    assert!(
        opener
            .opens()
            .iter()
            .any(|o| o.kind == "pair" && o.reel == 1 && o.from == 0 && o.when == Some(When::Ahead)),
        "loop pair was pre-started ahead of the end: {:?}",
        opener.opens()
    );

    player.shutdown();
}

#[test]
fn paused_draws_nothing_lets_go_after_release_timeout_and_resumes_at_that_frame() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(5)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        release_after: Duration::from_millis(120),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink));
    player.play(1, None);

    let before_pause =
        wait_frame(&mut events, Duration::from_secs(3), |f| f.index >= 4).expect("frames playing");
    player.set_paused(true);

    // Wait for State { paused: true }, then verify zero frames arrive while
    // paused until Released arrives.
    let mut paused_confirmed = false;
    let mut released_frame = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        match recv_event(&mut events, Duration::from_millis(50)) {
            Some(PlayerEvent::State { paused: true, .. }) => paused_confirmed = true,
            Some(PlayerEvent::Frame(f)) if paused_confirmed => {
                panic!("paused player must draw nothing, got frame {}", f.index);
            }
            Some(PlayerEvent::Released { reel, at_frame }) => {
                assert_eq!(reel, 1);
                released_frame = Some(at_frame);
                break;
            }
            _ => {}
        }
    }
    let at_frame = released_frame.expect("player let go after release_after");
    assert!(
        at_frame >= before_pause.index.saturating_sub(1),
        "released at {at_frame}, played up to {}",
        before_pause.index
    );

    // Streams should have been dropped by the reaper.
    let drop_deadline = Instant::now() + Duration::from_secs(2);
    while opener.live_streams() != (0, 0) && Instant::now() < drop_deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        opener.live_streams(),
        (0, 0),
        "all video and audio streams let go when released"
    );

    // Resume: must restart at `at_frame` with `StartKind::Resume` and `When::Now`.
    player.set_paused(false);
    let resumed = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.kind == StartKind::Resume
    })
    .expect("resumed frame");
    assert!(
        resumed.index >= at_frame,
        "resumed at {}, expected >= {at_frame}",
        resumed.index
    );
    assert!(
        opener
            .opens()
            .iter()
            .any(|o| o.kind == "pair" && o.from == at_frame && o.when == Some(When::Now)),
        "resume opened from frame {at_frame} with When::Now: {:?}",
        opener.opens()
    );

    player.shutdown();
}

#[test]
fn resize_keeps_old_frames_until_the_new_videos_first_frame_arrives() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(5)))]);
    let gate = Arc::new(Gate::default());
    opener.set_resize_gate(Arc::clone(&gate));
    let config = Config {
        column: (32, 64),
        muted: true,
        resize_settle: Duration::from_millis(60),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink));
    player.play(1, None);

    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| {
        (f.width, f.height) == (32, 64)
    })
    .expect("initial 32x64 frame");

    // Request resize to 16x32; wait past settle until `open_video` is called.
    player.resize((16, 32));
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if opener
            .opens()
            .iter()
            .any(|o| o.kind == "video" && o.decode == Some((16, 32)))
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        opener
            .opens()
            .iter()
            .any(|o| o.kind == "video" && o.decode == Some((16, 32))),
        "resize started a video-only restart"
    );
    assert!(
        !opener.opens().iter().any(|o| o.kind == "audio"),
        "resize must never restart audio"
    );

    // While the new video is still decoding its first frame (behind the gate),
    // the player MUST keep delivering old 32x64 frames.
    let mut kept_old = 0;
    let hold_until = Instant::now() + Duration::from_millis(180);
    while Instant::now() < hold_until {
        if let Some(PlayerEvent::Frame(f)) = recv_event(&mut events, Duration::from_millis(40)) {
            assert_eq!(
                (f.width, f.height),
                (32, 64),
                "old frames stay until new first frame arrives"
            );
            kept_old += 1;
        }
    }
    assert!(
        kept_old >= 2,
        "expected old frames to keep presenting while new video decoded, got {kept_old}"
    );

    // Release the gate: the new first frame arrives and seamlessly replaces the old size.
    gate.release();
    let resized = wait_frame(&mut events, Duration::from_secs(3), |f| {
        (f.width, f.height) == (16, 32)
    })
    .expect("new 16x32 frame");
    assert_eq!((resized.width, resized.height), (16, 32));
    assert!(
        !opener.opens().iter().any(|o| o.kind == "audio"),
        "audio stayed untouched across resize"
    );

    player.shutdown();
}

#[test]
fn growing_the_column_upgrades_to_a_larger_source_track() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(5)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        resize_settle: Duration::from_millis(40),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink));
    player.play(1, None);

    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| {
        (f.width, f.height) == (32, 64)
    })
    .expect("initial 32x64 frame");

    // A larger DASH track is prepared for the wider column before resize fires.
    opener.set_meta(1, meta(64, 128, 30, Duration::from_secs(5)));
    player.resize((64, 128));

    let upgraded = wait_frame(&mut events, Duration::from_secs(2), |f| {
        (f.width, f.height) == (64, 128)
    })
    .expect("growing column must switch to the newly prepared 64x128 track");
    assert_eq!((upgraded.width, upgraded.height), (64, 128));
    assert!(
        !opener.opens().iter().any(|o| o.kind == "audio"),
        "audio stayed untouched across track upgrade"
    );

    player.shutdown();
}

#[test]
fn device_change_reopens_the_stream_and_restarts_audio_at_the_new_rate() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(5)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        device_poll: Duration::from_millis(15),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink.clone()));
    player.play(1, None);

    let before =
        wait_frame(&mut events, Duration::from_secs(3), |f| f.index >= 3).expect("playing");
    assert_eq!(sink.opened_count(), 1);

    // Switch default output device to 44.1 kHz.
    sink.change_device(Some(44_100));

    let mut reopened = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(PlayerEvent::AudioReopened { rate }) =
            recv_event(&mut events, Duration::from_millis(50))
        {
            reopened = Some(rate);
            break;
        }
    }
    assert_eq!(reopened, Some(Some(44_100)));
    assert!(sink.opened_count() >= 2);
    assert!(
        opener
            .opens()
            .iter()
            .any(|o| o.kind == "audio" && o.rate == Some(44_100)),
        "audio restarted at 44100 Hz: {:?}",
        opener.opens()
    );

    // Frames continue advancing smoothly after the device switch.
    let after = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.index > before.index + 2
    })
    .expect("frames keep advancing after device switch");
    assert!(after.index > before.index);

    player.shutdown();
}

#[test]
fn stream_error_reopens_the_audio_stream_instead_of_staying_on_the_wall_clock() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(5)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        device_poll: Duration::from_secs(60),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink.clone()));
    player.play(1, None);

    let before =
        wait_frame(&mut events, Duration::from_secs(3), |f| f.index >= 3).expect("playing");
    assert_eq!(sink.opened_count(), 1);

    // Inject a stream error (even with a 60 s device poll interval, the error
    // triggers immediate reopening).
    sink.fail_stream();

    let mut reopened = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(PlayerEvent::AudioReopened { rate }) =
            recv_event(&mut events, Duration::from_millis(50))
        {
            reopened = Some(rate);
            break;
        }
    }
    assert_eq!(reopened, Some(Some(48_000)));
    assert!(sink.opened_count() >= 2);
    assert!(
        opener
            .opens()
            .iter()
            .any(|o| o.kind == "audio" && o.rate == Some(48_000)),
        "audio stream reopened at 48000 Hz after error: {:?}",
        opener.opens()
    );

    let after = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.index > before.index + 2
    })
    .expect("frames keep advancing after stream error");
    assert!(after.index > before.index);

    player.shutdown();
}

/// A tiny test view that calls `ui::frames::present` and records whether
/// `ui::frames::asked` reported the window as asked on its next render.
struct PresentProbe {
    saw_asked: Arc<AtomicBool>,
}

impl Render for PresentProbe {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        if frames::asked(window) {
            self.saw_asked.store(true, Ordering::SeqCst);
        }
        div()
    }
}

#[gpui_kit::test]
fn presenting_a_video_frame_notes_the_window_as_asked_and_drops_the_previous_image(
    cx: &mut TestAppContext,
) {
    let saw_asked = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&saw_asked);
    let (view, cx) = cx.add_window_view(move |_, _| PresentProbe { saw_asked: flag });
    let first = render_image(2, 2, vec![128; 2 * 2 * 4]).unwrap();
    cx.update(|window, cx| {
        view.update(cx, |_, cx| {
            frames::present(window, Some(first), cx);
        });
    });
    cx.run_until_parked();
    assert!(
        saw_asked.load(Ordering::SeqCst),
        "frames::present must note the window as asked so FrameMeter measures video runs"
    );
}

fn quiet_command(program: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW so a test never flashes a console window.
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

/// A real clip's sound, read to its end once, is opened again with no
/// process behind it, the same samples from the start and from a later
/// frame as an ffmpeg of its own gives. Skips when no `ffmpeg` is found.
#[test]
fn a_real_sound_read_to_its_end_is_opened_again_without_a_process() {
    use std::io::Read as _;

    let Some(ffmpeg) = Ffmpeg::find(None) else {
        eprintln!("skipped: no ffmpeg on this machine");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (video, audio) = real_clip(&ffmpeg, dir.path());
    let reel = || FfmpegReel {
        source: Source {
            video: video.clone(),
            audio: audio.clone(),
            width: 64,
            height: 96,
            rate: FrameRate::new(30, 1).unwrap(),
        },
        duration: Duration::from_millis(500),
        bt709: false,
    };
    let whole = |mut stream: AudioStream| {
        let mut read = Vec::new();
        stream.reader.read_to_end(&mut read).unwrap();
        read
    };
    let request = OpenRequest {
        reel: 1,
        from: 0,
        decode: (64, 96),
        when: When::Now,
        sound: Some(48_000),
    };

    let opener = FfmpegOpener::new(ffmpeg.clone(), [(1, reel())]);
    let first = opener.open_pair(request).unwrap().audio.unwrap();
    assert!(first.guard.is_some(), "an ffmpeg decodes it the first time");
    let decoded = whole(first);
    assert!(decoded.len() > 48_000 * 8 / 4, "{} bytes", decoded.len());

    let again = opener.open_pair(request).unwrap().audio.unwrap();
    assert!(again.guard.is_none(), "no process the second time");
    assert_eq!(whole(again), decoded);

    // From frame 6, 0.2 s in: what an ffmpeg of its own cuts there.
    let later = opener.open_audio(1, 6, 48_000).unwrap();
    assert!(later.guard.is_none());
    let fresh = FfmpegOpener::new(ffmpeg, [(1, reel())])
        .open_audio(1, 6, 48_000)
        .unwrap();
    assert!(fresh.guard.is_some());
    assert_eq!(whole(later), whole(fresh));
}

/// A half-second clip made with `ffmpeg`: its video and its sound.
fn real_clip(ffmpeg: &Ffmpeg, dir: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let video = dir.join("video.mp4");
    let audio = dir.join("audio.m4a");
    for args in [
        vec![
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=gray:s=64x96:r=30:d=0.5",
            "-c:v",
            "mpeg4",
            "-q:v",
            "2",
            "-pix_fmt",
            "yuv420p",
            "-an",
            video.to_str().unwrap(),
        ],
        vec![
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=0.5",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-vn",
            audio.to_str().unwrap(),
        ],
    ] {
        let out = quiet_command(ffmpeg.path())
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "ffmpeg clip generation failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    (video, audio)
}

/// Plays a real clip made at test time through `FfmpegOpener` and `Player`,
/// looping once. Skips cleanly when no `ffmpeg` is found on the machine.
#[test]
fn real_ffmpeg_clip_plays_and_loops_through_the_player_when_ffmpeg_is_found() {
    let Some(ffmpeg) = Ffmpeg::find(None) else {
        eprintln!("skipped: no ffmpeg on this machine");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let (video, audio) = real_clip(&ffmpeg, dir.path());

    let opener = Arc::new(FfmpegOpener::new(
        ffmpeg,
        [(
            1,
            FfmpegReel {
                source: Source {
                    video,
                    audio,
                    width: 64,
                    height: 96,
                    rate: FrameRate::new(30, 1).unwrap(),
                },
                duration: Duration::from_millis(500),
                bt709: false,
            },
        )],
    ));
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(20));
    let config = Config {
        column: (64, 96),
        muted: false,
        loop_lead: Duration::from_millis(350),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener, Arc::new(sink.clone()));
    player.play(1, None);

    let first = wait_frame(&mut events, Duration::from_secs(10), |f| f.first)
        .expect("real ffmpeg first frame");
    assert_eq!((first.width, first.height), (64, 96));
    assert_eq!(first.index, 0);
    let bytes = first.image.as_bytes(0).expect("BGRA bytes");
    assert_eq!(bytes.len(), 64 * 96 * 4);
    // Mid-gray (128) in BGRA with alpha 255.
    let pixels = bytes.as_chunks::<4>().0;
    let mean_b: f64 = pixels.iter().map(|p| f64::from(p[0])).sum::<f64>() / (64.0 * 96.0);
    assert!(
        (mean_b - 128.0).abs() < 12.0,
        "expected mid gray, got {mean_b}"
    );
    assert!(pixels.iter().all(|p| p[3] == 255));

    let looped = wait_frame(&mut events, Duration::from_secs(10), |f| {
        f.loop_no == 1 && f.index == 0
    })
    .expect("real ffmpeg clip looped cleanly");
    assert_eq!(looped.kind, StartKind::Loop);
    assert!(sink.nonzero_samples() > 0, "real ffmpeg audio played");

    player.shutdown();
}

#[test]
fn a_stream_error_reopens_audio_from_the_current_position_not_frame_zero() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(5)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        device_poll: Duration::from_secs(60),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener.clone(), Arc::new(sink.clone()));
    player.play(1, None);

    let before =
        wait_frame(&mut events, Duration::from_secs(3), |f| f.index >= 8).expect("reached frame 8");
    sink.fail_stream();

    let mut reopened = None;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(PlayerEvent::AudioReopened { rate }) =
            recv_event(&mut events, Duration::from_millis(50))
        {
            reopened = Some(rate);
            break;
        }
    }
    assert_eq!(reopened, Some(Some(48_000)));
    let audio_open = opener
        .opens()
        .into_iter()
        .find(|o| o.kind == "audio")
        .expect("audio reopened");
    assert!(
        audio_open.from >= before.index.saturating_sub(2) && audio_open.from > 0,
        "stream error must reopen audio near frame {}, not from {}",
        before.index,
        audio_open.from
    );

    // Also when the device disappears on error, the wall clock must continue
    // from the current position instead of rewinding to 0.
    let before_unplug = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.index >= before.index + 4
    })
    .expect("advanced after reopen");
    sink.change_device(None);
    sink.fail_stream();
    let mut went_wall = false;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(PlayerEvent::AudioReopened { rate: None }) =
            recv_event(&mut events, Duration::from_millis(50))
        {
            went_wall = true;
            break;
        }
    }
    assert!(went_wall, "transferred to wall clock when device gone");
    let started_wait = Instant::now();
    let after_unplug = wait_frame(&mut events, Duration::from_millis(250), |f| {
        f.index > before_unplug.index
    })
    .expect("wall clock continued without rewinding to frame 0");
    assert!(
        started_wait.elapsed() < Duration::from_millis(250),
        "frame {} arrived promptly",
        after_unplug.index
    );

    player.shutdown();
}

#[test]
fn an_unequal_pair_plays_to_the_end_of_the_longer_audio_track_before_looping() {
    // Models D.2.10: audio track longer than the declared video duration
    // (200 ms video, 420 ms audio). The player must loop at the end of the
    // audio track rather than truncating it at 200 ms.
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_millis(200)))]);
    opener.set_audio_duration(1, Duration::from_millis(420));
    let config = Config {
        column: (32, 64),
        muted: false,
        loop_lead: Duration::from_millis(150),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener, Arc::new(sink.clone()));
    player.play(1, None);

    let first_at = Instant::now();
    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| f.first).expect("first frame");
    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.loop_no == 1 && f.index == 0
    })
    .expect("looped");
    let elapsed = first_at.elapsed();
    assert!(
        elapsed >= Duration::from_millis(360),
        "looped after only {elapsed:?}; truncated the 420 ms audio track at 200 ms"
    );

    player.shutdown();
}

#[test]
fn a_pause_sent_immediately_after_play_is_not_overwritten_by_reordering() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let opener = ScriptedOpener::new([
        (1, meta(32, 64, 30, Duration::from_secs(5))),
        (2, meta(32, 64, 30, Duration::from_secs(5))),
    ]);
    let config = Config {
        column: (32, 64),
        muted: true,
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener, Arc::new(sink));
    player.play(1, None);
    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 1 && f.index >= 2
    })
    .expect("reel 1 playing");

    // Queue Play(2) then SetPaused(true) back-to-back in one pacing tick.
    player.play(2, None);
    player.set_paused(true);

    let mut last_paused = None;
    let deadline = Instant::now() + Duration::from_millis(250);
    while Instant::now() < deadline {
        if let Some(PlayerEvent::State { paused, .. }) =
            recv_event(&mut events, Duration::from_millis(30))
        {
            last_paused = Some(paused);
        }
    }
    assert_eq!(
        last_paused,
        Some(true),
        "SetPaused(true) sent after Play must leave the player paused"
    );

    player.shutdown();
}

#[test]
fn a_failed_prestart_does_not_stall_switching_to_that_reel() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    // Reel 99 is missing from the opener, so pre-starting it fails.
    let opener = ScriptedOpener::new([(1, meta(32, 64, 30, Duration::from_secs(5)))]);
    let config = Config {
        column: (32, 64),
        muted: true,
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener, Arc::new(sink));
    player.play(1, Some(99));
    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 1 && f.first
    })
    .expect("reel 1 started");
    // Give the spawner a moment to fail pre-starting reel 99.
    std::thread::sleep(Duration::from_millis(60));

    let switched = Instant::now();
    player.play(99, None);
    let mut saw_failed = false;
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        if let Some(PlayerEvent::Failed { reel: 99, .. }) =
            recv_event(&mut events, Duration::from_millis(30))
        {
            saw_failed = true;
            break;
        }
    }
    assert!(
        saw_failed && switched.elapsed() < Duration::from_secs(1),
        "switching to a failed pre-start must report failure promptly, took {:?}",
        switched.elapsed()
    );

    player.shutdown();
}

#[test]
fn shutdown_waits_for_every_stream_and_reaped_pair_to_be_dropped_before_returning() {
    struct SlowDropGuard {
        live: Arc<AtomicUsize>,
    }
    impl Drop for SlowDropGuard {
        fn drop(&mut self) {
            std::thread::sleep(Duration::from_millis(40));
            self.live.fetch_sub(1, Ordering::SeqCst);
        }
    }

    struct SlowDropOpener {
        inner: Arc<ScriptedOpener>,
        live_guards: Arc<AtomicUsize>,
    }

    impl MediaOpener for SlowDropOpener {
        fn meta(&self, reel: u64) -> Option<ReelMeta> {
            self.inner.meta(reel)
        }

        fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
            let mut pair = self.inner.open_pair(req)?;
            self.live_guards.fetch_add(1, Ordering::SeqCst);
            pair.video.guard = Some(Box::new(SlowDropGuard {
                live: Arc::clone(&self.live_guards),
            }));
            if let Some(audio) = pair.audio.as_mut() {
                self.live_guards.fetch_add(1, Ordering::SeqCst);
                audio.guard = Some(Box::new(SlowDropGuard {
                    live: Arc::clone(&self.live_guards),
                }));
            }
            Ok(pair)
        }

        fn open_video(
            &self,
            reel: u64,
            from: u64,
            decode: (u32, u32),
            when: When,
        ) -> Result<OpenedVideo> {
            self.inner.open_video(reel, from, decode, when)
        }

        fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
            self.inner.open_audio(reel, from, rate)
        }
    }

    let sink = SimulatedAudio::new(48_000, Duration::from_millis(15));
    let inner = ScriptedOpener::new([
        (1, meta(32, 64, 30, Duration::from_secs(5))),
        (2, meta(32, 64, 30, Duration::from_secs(5))),
    ]);
    let live_guards = Arc::new(AtomicUsize::new(0));
    let opener = Arc::new(SlowDropOpener {
        inner,
        live_guards: Arc::clone(&live_guards),
    });
    let config = Config {
        column: (32, 64),
        muted: true,
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener, Arc::new(sink));
    player.play(1, Some(2));
    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 1 && f.first
    })
    .expect("reel 1 started");
    // Switching to reel 2 sends reel 1's pair to the background reaper thread.
    player.play(2, Some(1));
    let _ = wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 2 && f.first
    })
    .expect("reel 2 started");

    player.shutdown();
    assert_eq!(
        live_guards.load(Ordering::SeqCst),
        0,
        "every backing process guard (including reaped pairs) must be dropped before shutdown returns"
    );
}

/// The next [`Played`] on `rx` within `timeout`.
fn wait_played(rx: &mut UnboundedReceiver<PlayerEvent>, timeout: Duration) -> Option<Played> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(PlayerEvent::Played(played)) =
            recv_event(rx, deadline.saturating_duration_since(Instant::now()))
        {
            return Some(played);
        }
    }
    None
}

/// Every [`Played`] left on `rx` once the player has stopped.
fn played_left(rx: &mut UnboundedReceiver<PlayerEvent>) -> Vec<Played> {
    let mut left = Vec::new();
    while let Ok(event) = rx.try_recv() {
        if let PlayerEvent::Played(played) = event {
            left.push(played);
        }
    }
    left
}

/// Frames at 30 a second that stop coming for `hitch` once, at frame `at`.
struct Hitching {
    picture: Picture,
    next: u64,
    at: u64,
    hitch: Duration,
}

impl FrameReader for Hitching {
    fn picture(&self) -> Picture {
        self.picture
    }

    fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        if self.next >= 90 {
            return Ok(None);
        }
        if self.next == self.at {
            std::thread::sleep(self.hitch);
        }
        buf.resize(self.picture.frame_bytes(), 128);
        self.next += 1;
        Ok(Some(self.next - 1))
    }
}

/// Silence of three seconds that stops coming for `hitch` once, a tenth of
/// a second in.
struct HitchingSound {
    left: usize,
    hitch: Option<(usize, Duration)>,
}

impl Read for HitchingSound {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some((after, hitch)) = self.hitch
            && self.left <= after
        {
            std::thread::sleep(hitch);
            self.hitch = None;
        }
        let take = buf.len().min(self.left).min(4096) / 8 * 8;
        buf[..take].fill(0);
        self.left -= take;
        Ok(take)
    }
}

/// Reel 1's picture stops coming for 600 ms at frame 10; reel 2's sound
/// stops coming for 800 ms a tenth of a second in.
struct Hitches;

impl Hitches {
    fn picture(decode: (u32, u32)) -> Picture {
        Picture {
            width: decode.0,
            height: decode.1,
            layout: Layout::I420,
            rate: FrameRate::new(30, 1).unwrap(),
        }
    }
}

impl MediaOpener for Hitches {
    fn meta(&self, _: u64) -> Option<ReelMeta> {
        Some(meta(32, 64, 30, Duration::from_secs(3)))
    }

    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
        let video = Hitching {
            picture: Self::picture(req.decode),
            next: req.from,
            at: if req.reel == 1 { 10 } else { u64::MAX },
            hitch: Duration::from_millis(600),
        };
        let audio = req.sound.map(|rate| {
            let bytes = rate as usize * 3 * 8;
            let hitch = (req.reel == 2)
                .then(|| (bytes - rate as usize * 8 / 10, Duration::from_millis(800)));
            AudioStream::from_reader(rate, Box::new(HitchingSound { left: bytes, hitch }))
        });
        Ok(OpenedPair {
            video: OpenedVideo::from_reader(Box::new(video), true),
            audio,
            meta: meta(32, 64, 30, Duration::from_secs(3)),
        })
    }

    fn open_video(&self, reel: u64, from: u64, decode: (u32, u32), _: When) -> Result<OpenedVideo> {
        let video = Hitching {
            picture: Self::picture(decode),
            next: from,
            at: if reel == 1 { 10 } else { u64::MAX },
            hitch: Duration::from_millis(600),
        };
        Ok(OpenedVideo::from_reader(Box::new(video), true))
    }

    fn open_audio(&self, _: u64, _: u64, rate: u32) -> Result<AudioStream> {
        Ok(AudioStream::from_reader(
            rate,
            Box::new(HitchingSound {
                left: rate as usize * 3 * 8,
                hitch: None,
            }),
        ))
    }
}

#[test]
fn a_stall_and_an_underrun_are_counted() {
    assert_eq!(STALL_AFTER, Duration::from_millis(250));
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(20));
    let config = Config {
        column: (32, 64),
        muted: true,
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, Arc::new(Hitches), Arc::new(sink));

    player.play(1, None);
    wait_frame(&mut events, Duration::from_secs(5), |f| {
        f.reel == 1 && f.index >= 40
    })
    .expect("reel 1 played past its hitch");
    player.close(Ended::Next);
    let first = wait_played(&mut events, Duration::from_secs(3)).expect("reel 1's play");
    assert_eq!(first.reel, 1);
    assert!(first.stalls >= 1, "{first:?}");
    assert!(
        first.late >= 1,
        "frames after the stall came late: {first:?}"
    );
    assert!(first.worst_ms >= 400, "{first:?}");
    assert_eq!(first.ended, Ended::Next);

    player.play(2, None);
    wait_frame(&mut events, Duration::from_secs(5), |f| {
        f.reel == 2 && f.index >= 30
    })
    .expect("reel 2 played past its sound's hitch");
    player.close(Ended::Next);
    let second = wait_played(&mut events, Duration::from_secs(3)).expect("reel 2's play");
    assert_eq!(second.reel, 2);
    assert!(second.underruns >= 1, "{second:?}");
    assert!(second.muted);

    player.shutdown();
    assert!(
        played_left(&mut events).is_empty(),
        "a play closed is handed over once"
    );
}

#[test]
fn a_play_is_handed_over_once_with_how_it_started_and_ended() {
    let sink = SimulatedAudio::new(48_000, Duration::from_millis(20));
    let opener = ScriptedOpener::new([
        (1, meta(32, 64, 30, Duration::from_millis(500))),
        (2, meta(32, 64, 30, Duration::from_secs(3))),
    ]);
    let config = Config {
        column: (32, 64),
        muted: true,
        loop_lead: Duration::from_millis(250),
        ..Config::default()
    };
    let (player, mut events) = Player::start(config, opener, Arc::new(sink));
    let asked = Instant::now();
    player.play(1, None);
    wait_frame(&mut events, Duration::from_secs(4), |f| {
        f.reel == 1 && f.loop_no == 1
    })
    .expect("reel 1 looped");
    player.set_muted(false);
    player.close(Ended::Previous);
    player.close(Ended::Next);
    let first = wait_played(&mut events, Duration::from_secs(3)).expect("reel 1's play");
    assert_eq!(first.start, StartKind::Cold);
    assert_eq!(
        first.ended,
        Ended::Previous,
        "the first close is the one said"
    );
    assert!(first.loops >= 1, "{first:?}");
    assert!(!first.muted, "unmuted while it played");
    // Every frame of the first loop was shown, or skipped for being late
    // where a loaded machine kept the player from it.
    assert!(first.frames + first.skipped >= 15, "{first:?}");
    assert!(
        u128::from(first.start_ms) <= asked.elapsed().as_millis(),
        "{first:?}"
    );
    assert!(first.watched_ms >= 400, "{first:?}");

    player.play(2, None);
    wait_frame(&mut events, Duration::from_secs(3), |f| {
        f.reel == 2 && f.first
    })
    .expect("reel 2 shown");
    player.set_paused(true);
    std::thread::sleep(Duration::from_millis(300));
    player.shutdown();
    let left = played_left(&mut events);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].reel, 2);
    assert_eq!(
        left[0].ended,
        Ended::Closed,
        "a play still shown when the player stops"
    );
    assert!(
        left[0].watched_ms < 300,
        "a pause is left out of what was watched: {:?}",
        left[0]
    );
}
