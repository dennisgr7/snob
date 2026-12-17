//! The desktop app's own settings, as every front shows and changes them
//! (`api::app::Settings`): how it looks, the language it speaks, whether
//! closing it leaves it in the notification area and whether it starts with
//! the system, how much the diagnostic data handed over holds, and whether
//! the app is on this computer at all.

use serde::{Deserialize, Serialize};

use super::{Document, json};
use crate::telemetry::Depth;

/// The languages the app speaks, by tag: a language chosen is one of them.
pub const LANGUAGES: [&str; 2] = ["en", "es"];

/// The theme chosen: the system's, or one of the two whatever the system
/// says. **The contrast is always the system's.**
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.as_str() == token)
    }
}

/// The app's settings, and what was just done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppSettings {
    /// Whether the app is on this computer. With none, the settings are
    /// kept for it and nothing is changed.
    pub installed: bool,
    pub theme: Theme,
    /// One of [`LANGUAGES`]; `null`: the system's.
    pub language: Option<String>,
    /// Whether closing the window leaves the app running in the
    /// notification area, where the automations go on.
    pub keep_in_tray: bool,
    /// Whether the app starts, hidden, at the person's sign-in: read from
    /// the system each time, so one turned off in the system's own settings
    /// reads as off.
    pub start_with_system: bool,
    /// How much the diagnostic data the person hands over holds.
    pub diagnostics: Depth,
    /// Whether the desktop app keeps what its person looks at to itself:
    /// on, it tells nobody they saw their story; off, it marks a story of
    /// Home's tray seen as it shows it, as Instagram's app does. Only the
    /// app's own viewing: the command line and the agents never mark
    /// anything, whatever it says. On unless turned off.
    pub incognito: bool,
    pub done: Done,
}

/// What the call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Done {
    Shown,
    Changed,
}

impl Document for AppSettings {
    const NAME: &'static str = "app_settings";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// Settings changed from what the app ships with, on a computer where it is.
#[cfg(any(test, feature = "samples"))]
pub fn changed() -> AppSettings {
    AppSettings {
        installed: true,
        theme: Theme::Dark,
        language: Some("es".into()),
        keep_in_tray: false,
        start_with_system: true,
        diagnostics: Depth::Failures,
        incognito: false,
        done: Done::Changed,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![(AppSettings::NAME, changed().to_json())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_settings_serialize_to_the_contract_shape() {
        for (name, told) in samples() {
            insta::assert_snapshot!(name, serde_json::to_string_pretty(&told).unwrap());
        }
    }

    #[test]
    fn a_theme_is_read_back_from_its_token() {
        for theme in Theme::ALL {
            assert_eq!(Theme::parse(theme.as_str()), Some(theme));
            assert_eq!(
                serde_json::to_value(theme).unwrap(),
                serde_json::json!(theme.as_str())
            );
        }
        assert_eq!(Theme::parse("blue"), None);
    }
}
