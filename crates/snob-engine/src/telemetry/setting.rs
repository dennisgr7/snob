use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use snob_core::telemetry::Front;

use crate::platform::system::env;
use crate::store::paths::AppPaths;

const FILE: &str = "telemetry.json";

pub const SCHEMA: u32 = 1;

pub const VARIABLES: [&str; 4] = ["DO_NOT_TRACK", "SNOB_TELEMETRY", "CI", "GITHUB_ACTIONS"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub schema: u32,
    pub enabled: bool,
    pub noticed: Vec<String>,
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            enabled: true,
            noticed: Vec::new(),
        }
    }
}

impl Stored {
    pub fn noticed(&self, front: Front) -> bool {
        self.noticed.iter().any(|token| token == front.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhyOff {
    Setting,
    DoNotTrack,
    SnobTelemetry,
    Ci,
}

pub fn file(paths: &AppPaths) -> PathBuf {
    paths.config_dir().join(FILE)
}

pub fn stored(paths: &AppPaths) -> Result<Stored> {
    let path = file(paths);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| {
            format!(
                "{} does not read as snob's telemetry setting",
                path.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Stored::default()),
        Err(e) => Err(e).with_context(|| format!("could not read {}", path.display())),
    }
}

pub fn keep(paths: &AppPaths, setting: &Stored) -> Result<()> {
    let dir = paths.config_dir();
    crate::store::fs_security::create_private_dir(dir)?;
    let path = file(paths);
    let text = serde_json::to_string_pretty(setting)?;
    crate::store::fs_security::replace_private_alone(
        &path,
        &path.with_extension("json.new"),
        text.as_bytes(),
    )
    .map_err(|(path, source)| anyhow::anyhow!("could not write {}: {source}", path.display()))
}

fn env_off_in(read: impl Fn(&str) -> Option<OsString>) -> Option<WhyOff> {
    if env::is_on(read("DO_NOT_TRACK").as_deref()) {
        return Some(WhyOff::DoNotTrack);
    }
    let snob = read("SNOB_TELEMETRY");
    if env::is_off(snob.as_deref()) {
        return Some(WhyOff::SnobTelemetry);
    }
    if env::is_on(snob.as_deref()) {
        return None;
    }
    let ci = ["CI", "GITHUB_ACTIONS"]
        .into_iter()
        .any(|name| env::is_on(read(name).as_deref()));
    ci.then_some(WhyOff::Ci)
}

pub fn env_off() -> Option<WhyOff> {
    env_off_in(|name| std::env::var_os(name))
}

pub fn off_by_env() -> bool {
    env_off().is_some()
}

pub fn why_off(paths: &AppPaths) -> Option<WhyOff> {
    env_off().or_else(|| file_off(paths))
}

fn file_off(paths: &AppPaths) -> Option<WhyOff> {
    match stored(paths) {
        Ok(stored) if stored.enabled => None,
        _ => Some(WhyOff::Setting),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_file_it_is_on() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert_eq!(stored(&paths).unwrap(), Stored::default());
        assert!(Stored::default().enabled);
    }

    #[test]
    fn the_setting_is_kept_and_read_back() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let setting = Stored {
            enabled: false,
            noticed: vec![Front::Cli.as_str().to_string()],
            ..Stored::default()
        };
        keep(&paths, &setting).unwrap();
        assert_eq!(stored(&paths).unwrap(), setting);
        assert!(setting.noticed(Front::Cli) && !setting.noticed(Front::App));
    }

    #[test]
    fn a_file_that_does_not_read_is_off() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(file(&paths), "{ not json").unwrap();
        assert_eq!(file_off(&paths), Some(WhyOff::Setting));
    }

    #[test]
    fn the_environment_turns_it_off_in_order() {
        let off = |set: &[(&str, &str)]| {
            env_off_in(|name| {
                set.iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            })
        };
        type Set = &'static [(&'static str, &'static str)];
        let cases: &[(Set, Option<WhyOff>)] = &[
            (&[], None),
            (&[("DO_NOT_TRACK", "1")], Some(WhyOff::DoNotTrack)),
            (&[("DO_NOT_TRACK", "true")], Some(WhyOff::DoNotTrack)),
            (&[("DO_NOT_TRACK", "0")], None),
            (&[("DO_NOT_TRACK", "")], None),
            (&[("SNOB_TELEMETRY", "0")], Some(WhyOff::SnobTelemetry)),
            (&[("SNOB_TELEMETRY", "false")], Some(WhyOff::SnobTelemetry)),
            (&[("SNOB_TELEMETRY", "no")], Some(WhyOff::SnobTelemetry)),
            (&[("SNOB_TELEMETRY", "off")], Some(WhyOff::SnobTelemetry)),
            (&[("SNOB_TELEMETRY", "OFF")], Some(WhyOff::SnobTelemetry)),
            (&[("DO_NOT_TRACK", "off")], None),
            (&[("SNOB_TELEMETRY", "1")], None),
            (&[("SNOB_TELEMETRY", "")], None),
            (&[("CI", "true")], Some(WhyOff::Ci)),
            (&[("CI", "1")], Some(WhyOff::Ci)),
            (&[("CI", "")], None),
            (&[("CI", "0")], None),
            (&[("CI", "false")], None),
            (&[("CI", "no")], None),
            (&[("GITHUB_ACTIONS", "true")], Some(WhyOff::Ci)),
            (&[("GITHUB_ACTIONS", "false")], None),
            (&[("CI", "true"), ("SNOB_TELEMETRY", "1")], None),
            (
                &[("GITHUB_ACTIONS", "true"), ("SNOB_TELEMETRY", "yes")],
                None,
            ),
            (&[("CI", "true"), ("SNOB_TELEMETRY", "")], Some(WhyOff::Ci)),
            (
                &[("CI", "true"), ("SNOB_TELEMETRY", "off")],
                Some(WhyOff::SnobTelemetry),
            ),
            (
                &[("CI", "true"), ("SNOB_TELEMETRY", "0")],
                Some(WhyOff::SnobTelemetry),
            ),
            (
                &[
                    ("DO_NOT_TRACK", "1"),
                    ("SNOB_TELEMETRY", "1"),
                    ("CI", "true"),
                    ("GITHUB_ACTIONS", "true"),
                ],
                Some(WhyOff::DoNotTrack),
            ),
            (
                &[("DO_NOT_TRACK", "1"), ("SNOB_TELEMETRY", "0")],
                Some(WhyOff::DoNotTrack),
            ),
        ];
        for (set, expected) in cases {
            assert_eq!(off(set), *expected, "{set:?}");
        }
    }

    #[test]
    fn a_newer_snob_s_front_leaves_the_file_readable() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(
            file(&paths),
            r#"{"schema": 2, "enabled": true, "noticed": ["phone"], "more": 1}"#,
        )
        .unwrap();
        let read = stored(&paths).unwrap();
        assert!(read.enabled && !read.noticed(Front::Cli));
    }
}
