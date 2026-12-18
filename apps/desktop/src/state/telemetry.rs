//! What the app tells the recorder of itself (docs/engine.md, "Telemetry"):
//! the screen shown, the step of the flow, the window's displays and its
//! GPU, how each reel played and what troubled the player, the frames drawn
//! and the scrolling, each as numbers and closed tokens of
//! `snob_core::telemetry`. **No name, account, path, reel or string the
//! system handed over is kept**: a GPU's name is read for its maker and the
//! first number in it, and let go. Frames and scrolls are sums
//! ([`FramesSum`], [`Scrolling`]), never a frame or a wheel's tick. The one
//! file of the app that maps its words to the recorder's; a control's press
//! is recorded with its log line by `ui::input::act!`.

use std::time::{Duration, Instant};

use snob_core::telemetry::{self as recorded, FlowEvent, GpuVendor, PlayerProblem, ReelEnd};

use super::flow::{Event, Screen};
use super::frames::Cadence;
use super::settings::Section;
use crate::player::{Ended, Played, PlayerEvent, StartKind};

/// The app as the recorder knows it.
pub const APP: recorded::Process = recorded::Process {
    front: recorded::Front::App,
    role: recorded::Role::App,
};

/// `screen` without what it carries.
pub fn screen(screen: &Screen) -> recorded::Screen {
    match screen {
        Screen::Splash => recorded::Screen::Splash,
        Screen::Start { .. } => recorded::Screen::Start,
        Screen::Updating { .. } => recorded::Screen::Updating,
        Screen::Browser => recorded::Screen::Browser,
        Screen::Paste => recorded::Screen::Paste,
        Screen::Failed { .. } => recorded::Screen::Failed,
        Screen::Welcome(_) => recorded::Screen::Welcome,
        Screen::Home => recorded::Screen::Home,
        Screen::Search => recorded::Screen::Search,
        Screen::Reels => recorded::Screen::Reels,
        Screen::Automations => recorded::Screen::Automations,
        Screen::Profile(_) => recorded::Screen::Profile,
        Screen::People { .. } => recorded::Screen::People,
        Screen::Scan { .. } => recorded::Screen::Scan,
    }
}

/// The settings, which open over a screen and are none of the flow's.
pub const SETTINGS: recorded::Screen = recorded::Screen::Settings;

/// Their opening, as the step of the flow it was while they were a screen:
/// the recorded series goes on under the same token.
pub const OPEN_SETTINGS: FlowEvent = FlowEvent::OpenSettings;

/// A section of the settings, as the screen it is gone to.
pub fn section(section: Section) -> recorded::Screen {
    match section {
        Section::App => recorded::Screen::SettingsApp,
        Section::Storage => recorded::Screen::SettingsStorage,
        Section::Mcp => recorded::Screen::SettingsMcp,
        Section::Diagnostics => recorded::Screen::SettingsTelemetry,
        Section::About => recorded::Screen::SettingsAbout,
        Section::Thanks => recorded::Screen::SettingsThanks,
    }
}

/// `event` without what it carries.
pub fn flow(event: &Event) -> FlowEvent {
    match event {
        Event::Loaded { .. } => FlowEvent::Loaded,
        Event::Chose(_) => FlowEvent::Chose,
        Event::Checked(_) => FlowEvent::Checked,
        Event::Downloaded(_) => FlowEvent::Downloaded,
        Event::Staged => FlowEvent::Staged,
        Event::UpdateFailed => FlowEvent::UpdateFailed,
        Event::SignedIn(_) => FlowEvent::SignedIn,
        Event::GaveUp => FlowEvent::GaveUp,
        Event::Failed { .. } => FlowEvent::Failed,
        Event::Retry => FlowEvent::Retry,
        Event::Back => FlowEvent::Back,
        Event::Welcomed => FlowEvent::Welcomed,
        Event::Go(_) => FlowEvent::Go,
        Event::AddAccount => FlowEvent::AddAccount,
        Event::SignedOut { .. } => FlowEvent::SignedOut,
        Event::Expired(_) => FlowEvent::Expired,
        Event::OpenProfile(_) => FlowEvent::OpenProfile,
        Event::OpenList { .. } => FlowEvent::OpenList,
        Event::OpenSet { .. } => FlowEvent::OpenSet,
    }
}

/// The displays: how many, the window's scale in percent and its display's
/// refresh rate in whole hertz (zero when the system does not say).
pub fn displays(count: usize, scale: f32, refresh: Option<Duration>) -> recorded::Event {
    let hz = refresh
        .filter(|every| !every.is_zero())
        .map_or(0.0, |every| 1.0 / every.as_secs_f64());
    recorded::Event::Display {
        count: u8::try_from(count).unwrap_or(u8::MAX),
        // Saturating casts: a scale and a rate are small and never negative.
        scale_pct: (f64::from(scale) * 100.0)
            .round()
            .clamp(0.0, f64::from(u16::MAX)) as u16,
        refresh_hz: hz.round().clamp(0.0, f64::from(u16::MAX)) as u16,
    }
}

/// How a reel played, without which reel it was.
pub fn played(played: &Played) -> recorded::Event {
    recorded::Event::ReelPlayed {
        start: match played.start {
            StartKind::Ready => recorded::StartKind::Ready,
            StartKind::Spawned => recorded::StartKind::Spawned,
            StartKind::Waited => recorded::StartKind::Waited,
            StartKind::Cold => recorded::StartKind::Cold,
            StartKind::Loop => recorded::StartKind::Loop,
            StartKind::Resume => recorded::StartKind::Resume,
        },
        start_ms: played.start_ms,
        watched_ms: played.watched_ms,
        frames: played.frames,
        late: played.late,
        worst_ms: played.worst_ms,
        stalls: played.stalls,
        underruns: played.underruns,
        loops: played.loops,
        muted: played.muted,
        ended: match played.ended {
            Ended::Next => ReelEnd::Next,
            Ended::Previous => ReelEnd::Previous,
            Ended::Left => ReelEnd::Left,
            Ended::Failed => ReelEnd::Failed,
            Ended::Closed => ReelEnd::Closed,
        },
    }
}

/// What troubled the player, when `event` says something did, with the item
/// `shown` now.
///
/// **A video that failed after the person left it troubled nobody**: the
/// files of what is left behind are let go, and a player that reaches one of
/// them late finds no file where it was. That is the person moving on faster
/// than the player, not a video that could not be decoded.
pub fn trouble(event: &PlayerEvent, shown: Option<u64>) -> Option<PlayerProblem> {
    match event {
        PlayerEvent::Failed { reel, .. } if Some(*reel) != shown => None,
        PlayerEvent::AudioFailed => Some(PlayerProblem::AudioFailed),
        PlayerEvent::AudioReopened { .. } => Some(PlayerProblem::AudioReopened),
        PlayerEvent::Silent => Some(PlayerProblem::AudioSilent),
        PlayerEvent::Failed { .. } => Some(PlayerProblem::DecodeFailed),
        PlayerEvent::Released { .. } => Some(PlayerProblem::Released),
        PlayerEvent::Frame(_)
        | PlayerEvent::Peek { .. }
        | PlayerEvent::State { .. }
        | PlayerEvent::Played(_)
        | PlayerEvent::Ended { .. } => None,
    }
}

/// Where the window last settled, and as what: what was remembered and
/// recorded of it.
///
/// **The system says the window moved when only which window is in front
/// changed**: on Windows each look at the app or away from it came with a
/// change of bounds that changed nothing, recorded half a second later as
/// the window maximized once more.
#[derive(Debug, Default)]
pub struct Settled(Option<(crate::state::prefs::Placement, recorded::WindowEvent)>);

impl Settled {
    /// Whether the window settled somewhere else than the last time, or as
    /// something else; what it is told is the last time from now on.
    pub fn anew(
        &mut self,
        placed: crate::state::prefs::Placement,
        what: recorded::WindowEvent,
    ) -> bool {
        if self.0 == Some((placed, what)) {
            return false;
        }
        self.0 = Some((placed, what));
        true
    }
}

/// The longest a run of frames is summed before it is recorded: a reel that
/// plays on is a run for as long as it plays, summed by the frame meter
/// every 2 s (`frames::REPORTED_EVERY`), which recorded as it comes would
/// be some 30 events a minute of reels against a handful for everything
/// else of a reel.
pub const FRAMES_SUMMED_FOR: Duration = Duration::from_secs(60);

/// The frame meter's summaries of one run, summed into one event when the
/// run ends or has gone on for [`FRAMES_SUMMED_FOR`].
#[derive(Debug, Clone, Default)]
pub struct FramesSum {
    label: Option<&'static str>,
    frames: u64,
    /// The intervals summed, in milliseconds.
    span_ms: f64,
    /// The largest of the parts' 95th percentiles: at least 95 of 100
    /// frames of the whole came within it, as they did within each part's.
    p95_ms: f32,
    worst_ms: f32,
}

impl FramesSum {
    /// One summary of the frame meter: the run's event, once it is whole.
    pub fn add(&mut self, cadence: &Cadence) -> Option<recorded::Event> {
        if self.frames > 0 && self.label != cadence.label {
            let done = self.take();
            self.add(cadence);
            return done;
        }
        self.label = cadence.label;
        self.frames += cadence.frames as u64;
        self.span_ms += f64::from(cadence.mean_ms) * cadence.frames as f64;
        self.p95_ms = self.p95_ms.max(cadence.p95_ms);
        self.worst_ms = self.worst_ms.max(cadence.worst_ms);
        if cadence.ended.is_some() || self.span_ms >= FRAMES_SUMMED_FOR.as_secs_f64() * 1000.0 {
            return self.take();
        }
        None
    }

    fn take(&mut self) -> Option<recorded::Event> {
        let summed = std::mem::take(self);
        if summed.frames == 0 {
            return None;
        }
        let mean = summed.span_ms / summed.frames as f64;
        // Saturating casts: intervals and rates are small and never negative.
        let ms = |value: f64| value.round().clamp(0.0, f64::from(u16::MAX)) as u16;
        Some(recorded::Event::Frames {
            label: match summed.label {
                Some("video") => recorded::FrameLabel::Reels,
                _ => recorded::FrameLabel::Other,
            },
            frames: u32::try_from(summed.frames).unwrap_or(u32::MAX),
            mean_ms: ms(mean),
            p95_ms: ms(f64::from(summed.p95_ms)),
            worst_ms: ms(f64::from(summed.worst_ms)),
            hz: ms(if mean > 0.0 { 1000.0 / mean } else { 0.0 }),
        })
    }
}

/// How long a scroll holds still before its gesture is recorded.
pub const RESTED: Duration = Duration::from_secs(1);

/// The scrolling of the area in sight, read at each frame, recorded once a
/// gesture rests: how many of its own heights it went, and which way.
#[derive(Debug, Clone, Default)]
pub struct Scrolling {
    /// The screen watched and how far down it stood last.
    at: Option<(recorded::Screen, f32)>,
    gesture: Option<Gesture>,
}

#[derive(Debug, Clone, Copy)]
struct Gesture {
    screen: recorded::Screen,
    from: f32,
    to: f32,
    page: f32,
    last: Instant,
}

impl Scrolling {
    /// Where the area in sight stands at `now`: on `screen`, `down` pixels
    /// from its top, `page` pixels high; none when nothing watched is in
    /// sight. A gesture left for another screen is recorded at once.
    pub fn stands(
        &mut self,
        watched: Option<(recorded::Screen, f32, f32)>,
        now: Instant,
    ) -> Option<recorded::Event> {
        let Some((screen, down, page)) = watched else {
            self.at = None;
            return self.gesture.take().map(Gesture::event);
        };
        match self.at {
            Some((was, before)) if was == screen => {
                // Less than a pixel is a layout settling, not a scroll.
                if (down - before).abs() >= 1.0 {
                    let gesture = self.gesture.get_or_insert(Gesture {
                        screen,
                        from: before,
                        to: down,
                        page,
                        last: now,
                    });
                    gesture.to = down;
                    gesture.page = page;
                    gesture.last = now;
                    self.at = Some((screen, down));
                }
                None
            }
            _ => {
                self.at = Some((screen, down));
                self.gesture.take().map(Gesture::event)
            }
        }
    }

    /// Whether a gesture is going, to be looked at again after [`RESTED`].
    pub fn going(&self) -> bool {
        self.gesture.is_some()
    }

    /// How long until the gesture going rests, if it holds still from `now`.
    pub fn rests_in(&self, now: Instant) -> Option<Duration> {
        self.gesture.map(|gesture| {
            RESTED
                .saturating_sub(now.saturating_duration_since(gesture.last))
                .max(Duration::from_millis(1))
        })
    }

    /// The gesture, once it has held still for [`RESTED`] at `now`.
    pub fn rested(&mut self, now: Instant) -> Option<recorded::Event> {
        let rested = self
            .gesture
            .is_some_and(|gesture| now.saturating_duration_since(gesture.last) >= RESTED);
        if rested {
            self.gesture.take().map(Gesture::event)
        } else {
            None
        }
    }
}

impl Gesture {
    fn event(self) -> recorded::Event {
        let pages = ((self.to - self.from).abs() / self.page.max(1.0)).ceil();
        recorded::Event::Scrolled {
            screen: self.screen,
            // A saturating cast: a count of heights, at least one.
            pages: pages.clamp(1.0, f32::from(u16::MAX)) as u16,
            down: self.to > self.from,
        }
    }
}

/// The GPU, read off the names the system gives its device and driver,
/// which are not kept: its maker, the number the device's name gives first
/// as a word of its own (a model, as `3080` of "GeForce RTX 3080"), and
/// whether it is a CPU standing in for one.
pub fn gpu(device: &str, driver: &str, software: bool) -> recorded::Event {
    let both = format!("{device} {driver}").to_ascii_lowercase();
    let vendor = MAKERS
        .iter()
        .find(|(_, words)| words.iter().any(|word| both.contains(word)))
        .map_or(
            if both.trim().is_empty() {
                GpuVendor::Unknown
            } else {
                GpuVendor::Other
            },
            |(vendor, _)| *vendor,
        );
    recorded::Event::Gpu {
        vendor,
        model: first_number(device),
        software,
    }
}

/// Each maker by the words its devices and drivers are named with, the
/// software renderers last (a CPU standing in names no maker of its own).
const MAKERS: [(GpuVendor, &[&str]); 10] = [
    (GpuVendor::Nvidia, &["nvidia", "geforce", "quadro", "tegra"]),
    (GpuVendor::Amd, &["amd", "radeon", "ati "]),
    (GpuVendor::Intel, &["intel"]),
    (GpuVendor::Apple, &["apple"]),
    (GpuVendor::Qualcomm, &["qualcomm", "adreno"]),
    (GpuVendor::Arm, &["mali", "immortalis"]),
    (GpuVendor::Broadcom, &["broadcom", "v3d", "videocore"]),
    (GpuVendor::Imagination, &["powervr", "imagination"]),
    (GpuVendor::Microsoft, &["microsoft", "basic render"]),
    (
        GpuVendor::Mesa,
        &["llvmpipe", "lavapipe", "softpipe", "swiftshader", "mesa"],
    ),
];

/// The digits that begin the first word of `name` that begins with one
/// (`7` of "V3D 7.1"), when they fit a `u16`.
fn first_number(name: &str) -> Option<u16> {
    let word = name
        .split(|c: char| c.is_whitespace() || c == '(')
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))?;
    let digits: String = word.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_settles_where_it_was_is_told_once() {
        use crate::state::prefs::Placement;
        let placed = Placement {
            x: 10.0,
            y: 20.0,
            width: 800.0,
            height: 600.0,
            maximized: true,
        };
        let mut settled = Settled::default();
        assert!(settled.anew(placed, recorded::WindowEvent::Maximized));
        assert!(!settled.anew(placed, recorded::WindowEvent::Maximized));
        assert!(!settled.anew(placed, recorded::WindowEvent::Maximized));
        let restored = Placement {
            maximized: false,
            ..placed
        };
        assert!(settled.anew(restored, recorded::WindowEvent::Resized));
        assert!(!settled.anew(restored, recorded::WindowEvent::Resized));
        assert!(settled.anew(placed, recorded::WindowEvent::Maximized));
    }

    #[test]
    fn a_video_left_behind_that_fails_is_no_trouble() {
        let failed = PlayerEvent::Failed {
            reel: 7,
            message: "7.mp4 is not a file on this machine".into(),
        };
        assert_eq!(trouble(&failed, Some(7)), Some(PlayerProblem::DecodeFailed));
        assert_eq!(trouble(&failed, Some(8)), None);
        assert_eq!(trouble(&failed, None), None);
        assert_eq!(
            trouble(&PlayerEvent::AudioFailed, Some(8)),
            Some(PlayerProblem::AudioFailed)
        );
    }

    /// The app's sources, but this file, each read whole.
    fn sources() -> Vec<(std::path::PathBuf, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut read = Vec::new();
        let mut pending = vec![root];
        while let Some(path) = pending.pop() {
            if path.is_dir() {
                pending.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && !path.ends_with("state/telemetry.rs")
            {
                let text = std::fs::read_to_string(&path).unwrap();
                read.push((path, text));
            }
        }
        read
    }

    /// `token` as its variant is spelled: `open_settings` is `OpenSettings`.
    fn variant(token: &str) -> String {
        token
            .split('_')
            .map(|part| {
                let mut letters = part.chars();
                letters.next().map_or_else(String::new, |first| {
                    first.to_ascii_uppercase().to_string() + letters.as_str()
                })
            })
            .collect()
    }

    /// Every control the app logs is recorded through `act!` with a token
    /// of `AppAction`, and every token is a control's: **no `action` line is
    /// written by hand**, so a saved log and what was recorded say the same.
    /// Every screen the recorder knows is one the app records.
    #[test]
    fn every_screen_and_action_has_its_telemetry_name() {
        let sources = sources();
        let by_hand: Vec<_> = sources
            .iter()
            .filter(|(_, text)| text.contains("action = \""))
            .map(|(path, _)| path.clone())
            .collect();
        assert!(
            by_hand.is_empty(),
            "an action logged without act!: {by_hand:?}"
        );
        let unused: Vec<_> = recorded::AppAction::ALL
            .iter()
            .filter(|action| {
                let named = format!("AppAction::{}", variant(action.as_str()));
                !sources.iter().any(|(_, text)| text.contains(&named))
            })
            .collect();
        assert!(unused.is_empty(), "no control is {unused:?}");
        let this = include_str!("telemetry.rs");
        let unrecorded: Vec<_> = recorded::Screen::ALL
            .iter()
            .filter(|screen| {
                let named = format!("Screen::{}", variant(screen.as_str()));
                let mapped = format!("recorded::{named}");
                let told = format!("telemetry::{named}");
                !this.contains(&mapped)
                    && !sources
                        .iter()
                        .any(|(_, text)| text.contains(&told) || text.contains(&mapped))
            })
            .collect();
        assert!(unrecorded.is_empty(), "never recorded: {unrecorded:?}");
    }

    #[test]
    fn a_gpu_is_kept_as_its_maker_and_a_number_never_its_name() {
        let gpu = |device: &str, driver: &str| match super::gpu(device, driver, false) {
            recorded::Event::Gpu { vendor, model, .. } => (vendor, model),
            _ => unreachable!(),
        };
        assert_eq!(
            gpu("NVIDIA GeForce RTX 3080", "NVIDIA"),
            (GpuVendor::Nvidia, Some(3080))
        );
        assert_eq!(
            gpu("V3D 7.1.7.0", "V3DV Mesa"),
            (GpuVendor::Broadcom, Some(7))
        );
        assert_eq!(
            gpu("llvmpipe (LLVM 19.1.7, 256 bits)", "llvmpipe"),
            (GpuVendor::Mesa, Some(19))
        );
        assert_eq!(
            gpu("AMD Radeon RX 7900 XTX", ""),
            (GpuVendor::Amd, Some(7900))
        );
        assert_eq!(gpu("Apple M3 Pro", ""), (GpuVendor::Apple, None));
        assert_eq!(gpu("Some Board", "its driver"), (GpuVendor::Other, None));
        assert_eq!(gpu("", ""), (GpuVendor::Unknown, None));
        assert_eq!(
            gpu("Card 999999", ""),
            (GpuVendor::Other, None),
            "past a u16"
        );
    }

    fn cadence(label: Option<&'static str>, frames: usize, mean_ms: f32, ended: bool) -> Cadence {
        Cadence {
            label,
            frames,
            mean_ms,
            p95_ms: mean_ms * 1.5,
            worst_ms: mean_ms * 3.0,
            hz: 1000.0 / mean_ms,
            ended: ended.then_some(Duration::from_millis(500)),
        }
    }

    #[test]
    fn a_run_of_frames_is_recorded_once_whole_not_at_each_summary() {
        let mut sum = FramesSum::default();
        // A reel playing at 60 Hz, summed by the meter every 2 s.
        assert_eq!(sum.add(&cadence(Some("video"), 120, 16.0, false)), None);
        assert_eq!(sum.add(&cadence(Some("video"), 120, 18.0, false)), None);
        let whole = sum.add(&cadence(Some("video"), 60, 20.0, true));
        assert_eq!(
            whole,
            Some(recorded::Event::Frames {
                label: recorded::FrameLabel::Reels,
                frames: 300,
                mean_ms: 18,
                p95_ms: 30,
                worst_ms: 60,
                hz: 57,
            })
        );
        assert_eq!(
            sum.add(&cadence(None, 30, 7.0, true))
                .map(|event| event.kind()),
            Some(recorded::EventKind::Frames)
        );
    }

    #[test]
    fn a_run_that_goes_on_is_recorded_each_minute() {
        let mut sum = FramesSum::default();
        let recorded: Vec<_> = (0..100)
            .filter_map(|_| sum.add(&cadence(Some("video"), 120, 16.667, false)))
            .collect();
        // 100 summaries of 2 s are 200 s of a reel: three whole minutes.
        assert_eq!(recorded.len(), 3, "{recorded:?}");
    }

    #[test]
    fn a_scroll_is_recorded_once_a_gesture_once_it_rests() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let list = Some((recorded::Screen::People, 0.0, 500.0));
        let mut scrolling = Scrolling::default();
        assert_eq!(scrolling.stands(list, at(0)), None);
        assert!(!scrolling.going(), "seen standing is no gesture");
        for (step, ms) in (1..=30).zip((16..).step_by(16)) {
            let down = Some((recorded::Screen::People, step as f32 * 40.0, 500.0));
            assert_eq!(
                scrolling.stands(down, at(ms)),
                None,
                "a wheel's tick is no event"
            );
        }
        assert!(scrolling.going());
        assert_eq!(
            scrolling.rests_in(at(480 + 900)),
            Some(Duration::from_millis(100))
        );
        assert_eq!(scrolling.rested(at(480 + 900)), None, "not rested yet");
        assert_eq!(
            scrolling.rested(at(480 + 1000)),
            Some(recorded::Event::Scrolled {
                screen: recorded::Screen::People,
                pages: 3,
                down: true,
            })
        );
        assert!(!scrolling.going());
        assert_eq!(scrolling.rested(at(5000)), None);

        // Back up a little, then away to another screen before it rests.
        let up = Some((recorded::Screen::People, 1100.0, 500.0));
        assert_eq!(scrolling.stands(up, at(6000)), None);
        assert_eq!(
            scrolling.stands(Some((recorded::Screen::Home, 0.0, 700.0)), at(6100)),
            Some(recorded::Event::Scrolled {
                screen: recorded::Screen::People,
                pages: 1,
                down: false,
            })
        );
        assert_eq!(scrolling.stands(None, at(6200)), None);
    }

    #[test]
    fn a_display_is_kept_in_whole_numbers() {
        assert_eq!(
            displays(2, 1.25, Some(Duration::from_secs_f64(1.0 / 164.0))),
            recorded::Event::Display {
                count: 2,
                scale_pct: 125,
                refresh_hz: 164,
            }
        );
        assert_eq!(
            displays(1, 1.0, None),
            recorded::Event::Display {
                count: 1,
                scale_pct: 100,
                refresh_hz: 0,
            }
        );
    }
}
