//! Playback clock for the Reels player: driven by the audio output device's
//! reported playback timestamp (`Moment::plays_at`) so picture stays aligned
//! with what is actually heard out of the speakers, and falling back to a
//! wall clock when no audio output device exists.
//!
//! Mute writes silence to the output buffer while still consuming samples
//! from the active track so the clock advances uninterrupted.

use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::system::audio::Moment;

static NEXT_TRACK: AtomicU64 = AtomicU64::new(1);

/// Enough callbacks kept to span the output device's latency many times over.
const SEGMENTS_KEPT: usize = 32;

/// Decoded interleaved stereo `f32` samples of one audio stream, bounded by a
/// ring buffer that applies backpressure to the reader thread.
pub struct AudioTrack {
    pub id: u64,
    /// Expected stereo frames in this track, or `0` when unknown.
    pub total_frames: u64,
    capacity: usize,
    ring: Mutex<Ring>,
    space: Condvar,
    consumed: AtomicU64,
    closed: AtomicBool,
}

struct Ring {
    buf: VecDeque<f32>,
    eof: bool,
}

impl AudioTrack {
    /// Creates a track whose ring holds one second of stereo audio at `rate`.
    pub fn new(rate: u32, total_frames: u64) -> Arc<Self> {
        let capacity = 2 * usize::try_from(rate.max(8_000)).unwrap_or(48_000);
        Arc::new(Self {
            id: NEXT_TRACK.fetch_add(1, Ordering::Relaxed),
            total_frames,
            capacity,
            ring: Mutex::new(Ring {
                buf: VecDeque::with_capacity(capacity),
                eof: false,
            }),
            space: Condvar::new(),
            consumed: AtomicU64::new(0),
            closed: AtomicBool::new(false),
        })
    }

    /// Reads interleaved stereo `f32` little-endian bytes from `reader` into
    /// the ring until EOF or [`close`](Self::close).
    pub fn fill_from(self: &Arc<Self>, mut reader: impl Read) {
        let mut bytes = [0u8; 16 * 1024];
        let mut carry = Vec::with_capacity(16 * 1024 + 4);
        let mut samples = Vec::with_capacity(4 * 1024);
        loop {
            if self.closed.load(Ordering::Relaxed) {
                return;
            }
            let read = match reader.read(&mut bytes) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            carry.extend_from_slice(&bytes[..read]);
            // Read whole interleaved stereo frames (2 x f32 = 8 bytes) so the
            // ring never holds an orphan mono sample at EOF.
            let whole = (carry.len() / 8) * 8;
            samples.clear();
            let (chunks, _) = carry[..whole].as_chunks::<4>();
            for &chunk in chunks {
                samples.push(f32::from_le_bytes(chunk));
            }
            carry.drain(..whole);
            if !self.push_samples(&samples) {
                return;
            }
        }
        self.mark_eof();
    }

    /// Pushes interleaved stereo `f32` samples, blocking while the ring is
    /// full. Returns `false` if closed while waiting.
    pub fn push_samples(&self, samples: &[f32]) -> bool {
        let mut at = 0;
        while at < samples.len() {
            let mut ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
            while ring.buf.len() >= self.capacity && !self.closed.load(Ordering::Relaxed) {
                ring = self
                    .space
                    .wait(ring)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if self.closed.load(Ordering::Relaxed) {
                return false;
            }
            let room = self.capacity - ring.buf.len();
            let take = room.min(samples.len() - at);
            ring.buf.extend(&samples[at..at + take]);
            at += take;
        }
        true
    }

    /// Marks the end of the underlying audio stream.
    pub fn mark_eof(&self) {
        let mut ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
        ring.eof = true;
    }

    /// Wakes any blocked reader and stops further filling.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let _ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
        self.space.notify_all();
    }

    /// Stereo frames consumed by the output callback so far.
    pub fn consumed(&self) -> u64 {
        self.consumed.load(Ordering::Relaxed)
    }

    /// Whether every stereo frame has been read and pulled by the output callback.
    pub fn ended(&self) -> bool {
        let ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
        ring.eof && ring.buf.len() < 2
    }
}

/// One callback's slice of a track and when its first sample will be heard.
#[derive(Debug, Clone, Copy)]
struct Segment {
    track: u64,
    before: u64,
    after: u64,
    plays_at: Instant,
}

/// Shared state between the audio callback thread and the player's pacing
/// thread: pulls samples from the active track (seamlessly handing off to a
/// queued loop track in the same callback), writes silence when muted while
/// keeping the clock running, and computes the latency-compensated playback
/// position.
pub struct AudioSink {
    pub rate: u32,
    current: Mutex<Option<Arc<AudioTrack>>>,
    queued: Mutex<Option<Arc<AudioTrack>>>,
    muted: AtomicBool,
    errored: AtomicBool,
    segments: Mutex<VecDeque<Segment>>,
    switches: AtomicU64,
    underruns: AtomicU64,
}

impl AudioSink {
    pub fn new(rate: u32, muted: bool) -> Arc<Self> {
        Arc::new(Self {
            rate: rate.max(1),
            current: Mutex::new(None),
            queued: Mutex::new(None),
            muted: AtomicBool::new(muted),
            errored: AtomicBool::new(false),
            segments: Mutex::new(VecDeque::with_capacity(SEGMENTS_KEPT)),
            switches: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
        })
    }

    /// Cuts to `track` immediately, clearing any queued track and old
    /// segments.
    pub fn set_track(&self, track: Option<Arc<AudioTrack>>) {
        *self.queued.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = track;
        self.segments
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    /// Queues `track` to begin seamlessly in the same callback the moment
    /// the current track finishes (looping with no gap).
    pub fn queue(&self, track: Option<Arc<AudioTrack>>) {
        *self.queued.lock().unwrap_or_else(PoisonError::into_inner) = track;
    }

    pub fn has_queued(&self) -> bool {
        self.queued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    pub fn current_id(&self) -> Option<u64> {
        self.current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(|t| t.id)
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    pub fn muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn mark_errored(&self) {
        self.errored.store(true, Ordering::SeqCst);
    }

    pub fn errored(&self) -> bool {
        self.errored.load(Ordering::SeqCst)
    }

    pub fn switches(&self) -> u64 {
        self.switches.load(Ordering::Relaxed)
    }

    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    /// Fills `out` (interleaved stereo `f32`) for `moment`.
    pub fn fill(&self, out: &mut [f32], moment: Moment) {
        let frames = out.len() / 2;
        let muted = self.muted.load(Ordering::Relaxed);
        let mut cur = self
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let mut offset = 0usize;
        let mut handed: [Option<Segment>; 2] = [None, None];
        let mut handed_len = 0usize;

        while offset < frames {
            let Some(track) = cur.clone() else { break };
            let before = track.consumed();
            let left = if track.total_frames > 0 {
                usize::try_from(track.total_frames.saturating_sub(before)).unwrap_or(usize::MAX)
            } else {
                usize::MAX
            };
            let (taken, drained) = {
                let mut ring = track.ring.lock().unwrap_or_else(PoisonError::into_inner);
                let avail_frames = ring.buf.len() / 2;
                let n = (frames - offset).min(avail_frames).min(left);
                if muted {
                    ring.buf.drain(..n * 2);
                    out[offset * 2..(offset + n) * 2].fill(0.0);
                } else {
                    for dst in &mut out[offset * 2..(offset + n) * 2] {
                        *dst = ring.buf.pop_front().unwrap_or(0.0);
                    }
                }
                let drained = ring.eof && ring.buf.len() < 2;
                (n, drained)
            };
            track.space.notify_all();
            track.consumed.fetch_add(taken as u64, Ordering::Relaxed);

            if taken > 0 {
                let seg = Segment {
                    track: track.id,
                    before,
                    after: before + taken as u64,
                    plays_at: moment.plays_at
                        + Duration::from_secs_f64(offset as f64 / f64::from(self.rate)),
                };
                if handed_len < handed.len() {
                    handed[handed_len] = Some(seg);
                    handed_len += 1;
                }
            }

            offset += taken;
            let finished =
                (track.total_frames > 0 && before + taken as u64 >= track.total_frames) || drained;
            if offset < frames && finished {
                let next = self
                    .queued
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                if let Some(next) = next {
                    *self.current.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(Arc::clone(&next));
                    self.switches.fetch_add(1, Ordering::Relaxed);
                    cur = Some(next);
                    continue;
                }
            }
            if offset < frames && !finished {
                self.underruns.fetch_add(1, Ordering::Relaxed);
            }
            break;
        }

        if offset < frames {
            out[offset * 2..].fill(0.0);
        }

        if handed_len > 0 {
            let mut segs = self.segments.lock().unwrap_or_else(PoisonError::into_inner);
            for seg in handed.into_iter().flatten() {
                if segs.len() == SEGMENTS_KEPT {
                    segs.pop_front();
                }
                segs.push_back(seg);
            }
        }
    }

    /// Seconds into `track_id` currently playing out of the device at `now`,
    /// accounting for the reported output latency. Returns `None` until the
    /// first handed-over sample reaches its `plays_at` timestamp.
    pub fn clock(&self, track_id: u64, now: Instant) -> Option<f64> {
        let seg = {
            let segs = self.segments.lock().unwrap_or_else(PoisonError::into_inner);
            segs.iter()
                .rev()
                .find(|s| s.track == track_id && s.plays_at <= now)
                .copied()?
        };
        let rate = f64::from(self.rate);
        let elapsed = now.saturating_duration_since(seg.plays_at).as_secs_f64();
        Some(((seg.before as f64 / rate) + elapsed).min(seg.after as f64 / rate))
    }

    /// The track id currently being heard at `now`, if any segment has
    /// reached its playback timestamp.
    pub fn playing(&self, now: Instant) -> Option<u64> {
        let segs = self.segments.lock().unwrap_or_else(PoisonError::into_inner);
        segs.iter()
            .rev()
            .find(|s| s.plays_at <= now)
            .map(|s| s.track)
    }
}

/// Monotonic wall-clock fallback used when no audio output device exists.
#[derive(Debug, Clone, Copy, Default)]
pub struct WallClock {
    base: f64,
    since: Option<Instant>,
}

impl WallClock {
    pub fn reset(base: f64) -> Self {
        Self { base, since: None }
    }

    pub fn running(base: f64, at: Instant) -> Self {
        Self {
            base,
            since: Some(at),
        }
    }

    pub fn position(&self, now: Instant) -> f64 {
        self.base
            + self
                .since
                .map_or(0.0, |s| now.saturating_duration_since(s).as_secs_f64())
    }

    pub fn start(&mut self, now: Instant) {
        if self.since.is_none() {
            self.since = Some(now);
        }
    }

    pub fn pause(&mut self, now: Instant) {
        self.base = self.position(now);
        self.since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_clock_accounts_for_output_latency_and_never_runs_ahead() {
        let sink = AudioSink::new(48_000, false);
        let track = AudioTrack::new(48_000, 48_000);
        // Push 100 ms of stereo audio (4800 frames = 9600 floats).
        track.push_samples(&vec![0.5f32; 9_600]);
        sink.set_track(Some(Arc::clone(&track)));

        let t0 = Instant::now();
        let latency = Duration::from_millis(32);
        let mut buf = vec![0.0f32; 960 * 2]; // 20 ms callback
        sink.fill(
            &mut buf,
            Moment {
                at: t0,
                plays_at: t0 + latency,
            },
        );
        assert!(buf.iter().all(|s| (*s - 0.5).abs() < 1e-6));

        // Before `plays_at`, nothing has reached the speakers yet.
        assert_eq!(sink.clock(track.id, t0), None);
        assert_eq!(sink.clock(track.id, t0 + Duration::from_millis(31)), None);

        // Exactly at `plays_at`: position is 0.0 s.
        let at_play = sink.clock(track.id, t0 + latency).unwrap();
        assert!(at_play.abs() < 1e-6, "at_play={at_play}");

        // 10 ms into playback: position is 10 ms.
        let mid = sink
            .clock(track.id, t0 + latency + Duration::from_millis(10))
            .unwrap();
        assert!((mid - 0.010).abs() < 1e-6, "mid={mid}");

        // Past the segment's end (20 ms): clamped at 20 ms, never ahead of delivered audio.
        let past = sink
            .clock(track.id, t0 + latency + Duration::from_millis(50))
            .unwrap();
        assert!((past - 0.020).abs() < 1e-6, "past={past}");
    }

    #[test]
    fn mute_writes_zeros_while_the_audio_clock_keeps_advancing() {
        let sink = AudioSink::new(48_000, true);
        let track = AudioTrack::new(48_000, 48_000);
        track.push_samples(&vec![0.75f32; 4_800]);
        sink.set_track(Some(Arc::clone(&track)));

        let t0 = Instant::now();
        let latency = Duration::from_millis(20);
        let mut buf = vec![1.0f32; 480 * 2]; // 10 ms
        sink.fill(
            &mut buf,
            Moment {
                at: t0,
                plays_at: t0 + latency,
            },
        );
        assert!(buf.iter().all(|s| *s == 0.0), "muted output must be silent");
        assert_eq!(track.consumed(), 480);
        let pos = sink
            .clock(track.id, t0 + latency + Duration::from_millis(5))
            .unwrap();
        assert!((pos - 0.005).abs() < 1e-6, "pos={pos}");
    }

    #[test]
    fn queued_loop_track_takes_over_seamlessly_in_the_same_callback() {
        let sink = AudioSink::new(48_000, false);
        let first = AudioTrack::new(48_000, 240);
        first.push_samples(&vec![0.25f32; 480]); // 5 ms (240 frames)
        first.mark_eof();
        let second = AudioTrack::new(48_000, 480);
        second.push_samples(&vec![0.75f32; 960]); // 10 ms (480 frames)
        sink.set_track(Some(Arc::clone(&first)));
        sink.queue(Some(Arc::clone(&second)));

        let t0 = Instant::now();
        let latency = Duration::from_millis(10);
        let mut buf = vec![0.0f32; 480 * 2]; // 10 ms callback: 5 ms first + 5 ms second
        sink.fill(
            &mut buf,
            Moment {
                at: t0,
                plays_at: t0 + latency,
            },
        );
        assert_eq!(sink.switches(), 1);
        assert_eq!(sink.current_id(), Some(second.id));
        assert!(buf[..480].iter().all(|s| (*s - 0.25).abs() < 1e-6));
        assert!(buf[480..].iter().all(|s| (*s - 0.75).abs() < 1e-6));

        // 2 ms after plays_at: still hearing the first track.
        assert_eq!(
            sink.playing(t0 + latency + Duration::from_millis(2)),
            Some(first.id)
        );
        // 6 ms after plays_at: now hearing the second track, 1 ms in.
        assert_eq!(
            sink.playing(t0 + latency + Duration::from_millis(6)),
            Some(second.id)
        );
        let pos = sink
            .clock(second.id, t0 + latency + Duration::from_millis(6))
            .unwrap();
        assert!((pos - 0.001).abs() < 1e-6, "pos={pos}");
    }

    #[test]
    fn wall_clock_pauses_and_resumes_from_the_paused_position() {
        let t0 = Instant::now();
        let mut wall = WallClock::reset(1.5);
        assert_eq!(wall.position(t0 + Duration::from_secs(5)), 1.5);

        wall.start(t0);
        assert!((wall.position(t0 + Duration::from_millis(500)) - 2.0).abs() < 1e-6);

        wall.pause(t0 + Duration::from_millis(500));
        assert!((wall.position(t0 + Duration::from_secs(10)) - 2.0).abs() < 1e-6);

        wall.start(t0 + Duration::from_secs(10));
        assert!((wall.position(t0 + Duration::from_millis(10_250)) - 2.25).abs() < 1e-6);
    }

    #[test]
    fn a_stream_with_an_odd_trailing_sample_still_reaches_end_of_track() {
        let sink = AudioSink::new(48_000, false);
        let first = AudioTrack::new(48_000, 0);
        // 3 stereo frames (24 bytes) plus 1 stray mono f32 (4 bytes) = 28 bytes.
        let mut bytes = Vec::new();
        for _ in 0..7 {
            bytes.extend_from_slice(&0.25f32.to_le_bytes());
        }
        first.fill_from(std::io::Cursor::new(bytes));
        let second = AudioTrack::new(48_000, 0);
        second.push_samples(&vec![0.75f32; 480 * 2]);
        sink.set_track(Some(Arc::clone(&first)));
        sink.queue(Some(Arc::clone(&second)));

        let t0 = Instant::now();
        let mut buf = vec![0.0f32; 16 * 2];
        sink.fill(
            &mut buf,
            Moment {
                at: t0,
                plays_at: t0,
            },
        );
        assert!(
            first.ended(),
            "first track must reach EOF despite stray sample"
        );
        assert_eq!(sink.switches(), 1, "must switch cleanly to queued track");
    }
}
