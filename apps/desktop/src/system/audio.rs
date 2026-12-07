//! Sound output behind the [`System`](super::System) trait: [`NativeAudio`]
//! opens the machine's default output device through `cpal` (WASAPI on
//! Windows, ALSA on Linux, CoreAudio on macOS), and in `testing` builds
//! [`SimulatedAudio`] stands in for it so tests can count samples, inject a
//! stream error, switch the device's sample rate, or remove all devices
//! without touching hardware.
//!
//! Each callback receives interleaved stereo `f32` frames and the buffer's
//! [`Moment`] (callback time and reported playback timestamp), so the player
//! clock accounts for output latency.

use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Timing of one audio output callback buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// When the callback ran.
    pub at: Instant,
    /// When the first sample of this buffer will be heard (`at + latency`).
    pub plays_at: Instant,
}

impl Moment {
    /// Reported output latency for this buffer.
    pub fn latency(self) -> Duration {
        self.plays_at.saturating_duration_since(self.at)
    }
}

/// Sample rate and identity of an opened audio output stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamInfo {
    pub rate: u32,
    /// Opaque device identity for detecting default-device changes.
    pub device: String,
}

/// Stereo `f32` buffer fill callback invoked on the audio thread.
pub type Fill = Box<dyn FnMut(&mut [f32], Moment) + Send + 'static>;

/// Error callback invoked when the underlying audio stream fails.
pub type OnError = Box<dyn FnMut(String) + Send + 'static>;

/// A live audio output stream. Kept on the player's pacing thread (`!Send`
/// is allowed because `cpal::Stream` is not `Send` on every platform);
/// dropping it closes the stream.
pub trait Output {
    fn info(&self) -> &StreamInfo;
    fn pause(&self);
    fn play(&self);
}

/// Audio output provided by the operating system or a test double.
/// Shared with the player's pacing thread (`Send + Sync`).
pub trait Audio: Send + Sync {
    /// Opens the default output device and starts it playing. Returns `None`
    /// when no output device exists or opening fails (wall clock takes over).
    fn open(&self, fill: Fill, on_error: OnError) -> Option<Box<dyn Output>>;

    /// Whether the default output device (or its sample rate) changed since
    /// `current` was opened, or a device appeared when `current` is `None`.
    fn device_changed(&self, current: Option<&StreamInfo>) -> bool;
}

/// Real audio output through `cpal`.
#[derive(Debug, Default)]
pub struct NativeAudio;

struct NativeOutput {
    stream: cpal::Stream,
    info: StreamInfo,
}

impl Output for NativeOutput {
    fn info(&self) -> &StreamInfo {
        &self.info
    }

    fn pause(&self) {
        let _ = self.stream.pause();
    }

    fn play(&self) {
        let _ = self.stream.play();
    }
}

fn device_signature(device: &cpal::Device) -> Option<StreamInfo> {
    let config = device.default_output_config().ok()?;
    let id = device
        .id()
        .map(|id| format!("{id:?}"))
        .or_else(|_| device.description().map(|d| d.name().to_string()))
        .unwrap_or_else(|_| "default".to_string());
    Some(StreamInfo {
        rate: config.sample_rate(),
        device: id,
    })
}

fn write_samples<T>(stereo: &[f32], channels: usize, data: &mut [T])
where
    T: cpal::Sample + cpal::FromSample<f32>,
{
    let zero = T::from_sample(0.0);
    for (i, out) in data.chunks_exact_mut(channels).enumerate() {
        let (l, r) = (stereo[2 * i], stereo[2 * i + 1]);
        match channels {
            1 => out[0] = T::from_sample((l + r) * 0.5),
            2 => {
                out[0] = T::from_sample(l);
                out[1] = T::from_sample(r);
            }
            _ => {
                out[0] = T::from_sample(l);
                out[1] = T::from_sample(r);
                out[2..].fill(zero);
            }
        }
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    stream_config: cpal::StreamConfig,
    channels: usize,
    mut fill: Fill,
    mut on_error: OnError,
) -> Option<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let mut scratch: Vec<f32> = Vec::new();
    device
        .build_output_stream::<T, _, _>(
            stream_config,
            move |data: &mut [T], cb: &cpal::OutputCallbackInfo| {
                let now = Instant::now();
                let ts = cb.timestamp();
                let latency = ts.playback.duration_since(ts.callback);
                let moment = Moment {
                    at: now,
                    plays_at: now + latency,
                };
                let frames = data.len() / channels;
                scratch.resize(frames * 2, 0.0);
                fill(&mut scratch[..frames * 2], moment);
                write_samples(&scratch[..frames * 2], channels, data);
            },
            move |err| on_error(err.to_string()),
            None,
        )
        .ok()
}

impl Audio for NativeAudio {
    fn open(&self, fill: Fill, on_error: OnError) -> Option<Box<dyn Output>> {
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let config = device.default_output_config().ok()?;
        let rate = config.sample_rate();
        let channels = config.channels().max(1);
        let format = config.sample_format();
        let info = device_signature(&device)?;
        let stream_config = cpal::StreamConfig {
            channels,
            sample_rate: rate,
            buffer_size: cpal::BufferSize::Default,
        };
        let ch = usize::from(channels);
        let stream = match format {
            cpal::SampleFormat::I16 => {
                build_stream::<i16>(&device, stream_config, ch, fill, on_error)?
            }
            cpal::SampleFormat::U16 => {
                build_stream::<u16>(&device, stream_config, ch, fill, on_error)?
            }
            _ => build_stream::<f32>(&device, stream_config, ch, fill, on_error)?,
        };
        stream.play().ok()?;
        Some(Box::new(NativeOutput { stream, info }))
    }

    fn device_changed(&self, current: Option<&StreamInfo>) -> bool {
        let host = cpal::default_host();
        let now = host
            .default_output_device()
            .and_then(|device| device_signature(&device));
        now.as_ref() != current
    }
}

#[cfg(feature = "testing")]
pub use simulated::SimulatedAudio;

#[cfg(feature = "testing")]
mod simulated {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use snob_engine::platform::system::sync::lock;

    use super::{Audio, Fill, Moment, OnError, Output, StreamInfo};

    struct ActiveStream {
        id: u64,
        paused: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        fill: Arc<Mutex<Fill>>,
        on_error: Option<OnError>,
    }

    struct State {
        device: Option<StreamInfo>,
        latency: Duration,
        chunk_frames: usize,
        auto_pump: bool,
        generation: u64,
        opened_count: usize,
        frames_played: u64,
        nonzero_samples: u64,
        paused_calls: usize,
        play_calls: usize,
        device_checks: usize,
        active: Option<ActiveStream>,
    }

    /// Simulated audio sink for tests: counts samples, reports configurable
    /// output latency, can change default device/rate, remove the device, or
    /// fail the active stream on demand.
    #[derive(Clone)]
    pub struct SimulatedAudio {
        state: Arc<Mutex<State>>,
        next_stream: Arc<AtomicU64>,
    }

    impl Default for SimulatedAudio {
        fn default() -> Self {
            Self::new(48_000, Duration::from_millis(30))
        }
    }

    impl SimulatedAudio {
        /// A simulated audio sink pumping callbacks automatically on a
        /// background thread at `rate` Hz with `latency`.
        pub fn new(rate: u32, latency: Duration) -> Self {
            Self::with_mode(Some(rate), latency, true)
        }

        /// A simulated audio sink driven manually via [`pump_once`](Self::pump_once)
        /// for deterministic unit tests.
        pub fn manual(rate: u32, latency: Duration) -> Self {
            Self::with_mode(Some(rate), latency, false)
        }

        /// A simulated system with no audio output device (wall clock mode).
        pub fn unavailable() -> Self {
            Self::with_mode(None, Duration::ZERO, true)
        }

        fn with_mode(rate: Option<u32>, latency: Duration, auto_pump: bool) -> Self {
            let device = rate.map(|r| StreamInfo {
                rate: r,
                device: "sim-1".to_string(),
            });
            Self {
                state: Arc::new(Mutex::new(State {
                    device,
                    latency,
                    chunk_frames: 480,
                    auto_pump,
                    generation: 1,
                    opened_count: 0,
                    frames_played: 0,
                    nonzero_samples: 0,
                    paused_calls: 0,
                    play_calls: 0,
                    device_checks: 0,
                    active: None,
                })),
                next_stream: Arc::new(AtomicU64::new(1)),
            }
        }

        /// Switches the default output device to one at `rate` Hz, or `None`
        /// to simulate unplugging all audio devices.
        pub fn change_device(&self, rate: Option<u32>) {
            let mut state = lock(&self.state);
            state.generation += 1;
            let seq = state.generation;
            state.device = rate.map(|r| StreamInfo {
                rate: r,
                device: format!("sim-{seq}"),
            });
        }

        /// Triggers an asynchronous error on the active stream, as `cpal`
        /// does when a device disconnects or its stream fails.
        pub fn fail_stream(&self) {
            let callback = {
                let mut state = lock(&self.state);
                if let Some(active) = state.active.as_mut() {
                    active.stop.store(true, Ordering::SeqCst);
                    active.on_error.take()
                } else {
                    None
                }
            };
            if let Some(mut on_error) = callback {
                on_error("simulated audio stream error".to_string());
            }
        }

        /// Pumps `frames` stereo frames through the active stream at `at`,
        /// returning the stereo samples written (used in manual mode).
        pub fn pump_once(&self, frames: usize, at: Instant) -> Vec<f32> {
            let (fill, latency, paused) = {
                let state = lock(&self.state);
                let Some(active) = &state.active else {
                    return Vec::new();
                };
                (
                    Arc::clone(&active.fill),
                    state.latency,
                    active.paused.load(Ordering::SeqCst),
                )
            };
            if paused {
                return Vec::new();
            }
            let mut buf = vec![0.0f32; frames * 2];
            let moment = Moment {
                at,
                plays_at: at + latency,
            };
            {
                let mut f = lock(&fill);
                f(&mut buf, moment);
            }
            let nonzero = buf.iter().filter(|s| s.abs() > 0.0).count() as u64;
            let mut state = lock(&self.state);
            state.frames_played += frames as u64;
            state.nonzero_samples += nonzero;
            buf
        }

        pub fn opened_count(&self) -> usize {
            lock(&self.state).opened_count
        }

        /// How often the system was asked whether its device changed.
        pub fn device_checks(&self) -> usize {
            lock(&self.state).device_checks
        }

        pub fn frames_played(&self) -> u64 {
            lock(&self.state).frames_played
        }

        pub fn nonzero_samples(&self) -> u64 {
            lock(&self.state).nonzero_samples
        }

        pub fn current_rate(&self) -> Option<u32> {
            lock(&self.state).device.as_ref().map(|d| d.rate)
        }

        pub fn pause_play_counts(&self) -> (usize, usize) {
            let state = lock(&self.state);
            (state.paused_calls, state.play_calls)
        }
    }

    struct SimulatedOutput {
        id: u64,
        info: StreamInfo,
        state: Arc<Mutex<State>>,
        paused: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        pump: Option<JoinHandle<()>>,
    }

    impl Output for SimulatedOutput {
        fn info(&self) -> &StreamInfo {
            &self.info
        }

        fn pause(&self) {
            self.paused.store(true, Ordering::SeqCst);
            let mut state = lock(&self.state);
            state.paused_calls += 1;
        }

        fn play(&self) {
            self.paused.store(false, Ordering::SeqCst);
            let mut state = lock(&self.state);
            state.play_calls += 1;
        }
    }

    impl Drop for SimulatedOutput {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(pump) = self.pump.take() {
                let _ = pump.join();
            }
            let mut state = lock(&self.state);
            if state.active.as_ref().is_some_and(|a| a.id == self.id) {
                state.active = None;
            }
        }
    }

    impl Audio for SimulatedAudio {
        fn open(&self, fill: Fill, on_error: OnError) -> Option<Box<dyn Output>> {
            let id = self.next_stream.fetch_add(1, Ordering::SeqCst);
            let paused = Arc::new(AtomicBool::new(false));
            let stop = Arc::new(AtomicBool::new(false));
            let fill = Arc::new(Mutex::new(fill));
            let (info, latency, chunk_frames, auto_pump) = {
                let mut state = lock(&self.state);
                let info = state.device.clone()?;
                state.opened_count += 1;
                state.active = Some(ActiveStream {
                    id,
                    paused: Arc::clone(&paused),
                    stop: Arc::clone(&stop),
                    fill: Arc::clone(&fill),
                    on_error: Some(on_error),
                });
                (info, state.latency, state.chunk_frames, state.auto_pump)
            };
            let pump = if auto_pump {
                let state = Arc::clone(&self.state);
                let paused = Arc::clone(&paused);
                let stop = Arc::clone(&stop);
                let rate = info.rate.max(1);
                let chunk = chunk_frames.max(64);
                let step = Duration::from_secs_f64(chunk as f64 / f64::from(rate));
                std::thread::Builder::new()
                    .name(format!("sim-audio-{id}"))
                    .spawn(move || {
                        let mut buf = vec![0.0f32; chunk * 2];
                        let mut next_tick = Instant::now();
                        while !stop.load(Ordering::SeqCst) {
                            let now = Instant::now();
                            // A device plays at its rate however late its
                            // thread wakes, so every chunk owed is handed
                            // over now and heard at its own time; the
                            // player's clock counts what was heard. Only a
                            // second behind does it start over, as a device
                            // that was stopped would.
                            if now.saturating_duration_since(next_tick) > Duration::from_secs(1) {
                                next_tick = now;
                            }
                            while next_tick <= now {
                                let due = next_tick;
                                next_tick += step;
                                if paused.load(Ordering::SeqCst) {
                                    continue;
                                }
                                buf.fill(0.0);
                                let moment = Moment {
                                    at: now,
                                    plays_at: due + latency,
                                };
                                {
                                    let mut f = lock(&fill);
                                    f(&mut buf, moment);
                                }
                                let nonzero = buf.iter().filter(|s| s.abs() > 0.0).count() as u64;
                                let mut s = lock(&state);
                                s.frames_played += chunk as u64;
                                s.nonzero_samples += nonzero;
                            }
                            let sleep = next_tick.saturating_duration_since(Instant::now());
                            std::thread::sleep(sleep.min(Duration::from_millis(20)));
                        }
                    })
                    .ok()
            } else {
                None
            };
            Some(Box::new(SimulatedOutput {
                id,
                info,
                state: Arc::clone(&self.state),
                paused,
                stop,
                pump,
            }))
        }

        fn device_changed(&self, current: Option<&StreamInfo>) -> bool {
            let mut state = lock(&self.state);
            state.device_checks += 1;
            state.device.as_ref() != current
        }
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn simulated_audio_counts_samples_reports_device_changes_and_fires_errors() {
        let sink = SimulatedAudio::manual(48_000, Duration::from_millis(25));
        let errored = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&errored);
        let stream = sink
            .open(
                Box::new(|buf, moment| {
                    assert_eq!(moment.latency(), Duration::from_millis(25));
                    buf.fill(0.25);
                }),
                Box::new(move |_| flag.store(true, Ordering::SeqCst)),
            )
            .unwrap();
        assert_eq!(sink.opened_count(), 1);
        assert_eq!(stream.info().rate, 48_000);
        assert!(!sink.device_changed(Some(stream.info())));

        let samples = sink.pump_once(240, Instant::now());
        assert_eq!(samples.len(), 480);
        assert_eq!(sink.frames_played(), 240);
        assert_eq!(sink.nonzero_samples(), 480);

        sink.change_device(Some(44_100));
        assert!(sink.device_changed(Some(stream.info())));

        sink.fail_stream();
        assert!(errored.load(Ordering::SeqCst));
        drop(stream);
    }

    #[test]
    fn unavailable_audio_returns_none_until_a_device_appears() {
        let sink = SimulatedAudio::unavailable();
        assert!(sink.open(Box::new(|_, _| {}), Box::new(|_| {})).is_none());
        assert!(!sink.device_changed(None));

        sink.change_device(Some(48_000));
        assert!(sink.device_changed(None));
        let stream = sink.open(Box::new(|_, _| {}), Box::new(|_| {})).unwrap();
        assert_eq!(stream.info().rate, 48_000);
    }

    #[test]
    fn output_samples_map_stereo_to_mono_stereo_and_multichannel_for_f32_i16_and_u16() {
        let stereo = [0.5f32, -0.5, 1.0, 0.0];

        let mut mono_f32 = [0.0f32; 2];
        write_samples(&stereo, 1, &mut mono_f32);
        assert_eq!(mono_f32, [0.0, 0.5]);

        let mut stereo_i16 = [0i16; 4];
        write_samples(&stereo, 2, &mut stereo_i16);
        assert!(stereo_i16[0] > 16_000 && stereo_i16[1] < -16_000);
        assert_eq!(stereo_i16[2], i16::MAX);
        assert_eq!(stereo_i16[3], 0);

        use cpal::Sample as _;
        let mut surround_u16 = [123u16; 8];
        write_samples(&stereo, 4, &mut surround_u16);
        let mid = u16::from_sample(0.0f32);
        assert_eq!(surround_u16[2], mid);
        assert_eq!(surround_u16[3], mid);
        assert_eq!(surround_u16[6], mid);
        assert_eq!(surround_u16[7], mid);
    }
}
