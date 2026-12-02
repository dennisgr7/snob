//! What the app tells the recorder of itself (docs/engine.md, "Telemetry"):
//! the screen shown, the step of the flow, the window's displays and its
//! GPU, each as numbers and closed tokens of `snob_core::telemetry`. **No
//! name, account, path or string the system handed over is kept**: a GPU's
//! name is read for its maker and the first number in it, and let go. The
//! one file of the app that maps its words to the recorder's; a control's
//! press is recorded with its log line by `ui::input::act!`.

use std::time::Duration;

use snob_core::telemetry::{self as recorded, FlowEvent, GpuVendor};

use super::flow::{Event, Screen};
use super::settings::Section;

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
        Screen::Settings => recorded::Screen::Settings,
        Screen::Profile(_) => recorded::Screen::Profile,
        Screen::People { .. } => recorded::Screen::People,
        Screen::Scan { .. } => recorded::Screen::Scan,
    }
}

/// A section of the settings, as the screen it is gone to.
pub fn section(section: Section) -> recorded::Screen {
    match section {
        Section::App => recorded::Screen::SettingsApp,
        Section::Storage => recorded::Screen::SettingsStorage,
        Section::Mcp => recorded::Screen::SettingsMcp,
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
        Event::OpenSettings => FlowEvent::OpenSettings,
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

    /// Screens the app does not record yet, and why.
    const NOT_YET: [&str; 1] = [
        // The view of what was recorded comes with its settings section.
        "recorded_view",
    ];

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
            .filter(|screen| !NOT_YET.contains(&screen.as_str()))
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
