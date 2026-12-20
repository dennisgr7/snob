use serde::{Deserialize, Serialize};

use super::{Document, json};
use crate::telemetry::Depth;

pub const LANGUAGES: [&str; 2] = ["en", "es"];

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppSettings {
    pub installed: bool,
    pub theme: Theme,
    pub language: Option<String>,
    pub keep_in_tray: bool,
    pub start_with_system: bool,
    pub diagnostics: Depth,
    pub incognito: bool,
    pub done: Done,
}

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
