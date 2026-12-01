//! Whether snob records: `telemetry.json` in the configuration directory
//! (`{schema, enabled, noticed}`), so forgetting what was recorded leaves
//! the choice, written as `mcp.json` is. **The environment wins over it**:
//! `SNOB_TELEMETRY=0` or `DO_NOT_TRACK=1` and nothing is recorded, whatever
//! the file says.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use snob_core::telemetry::Front;

use crate::platform::system::env;
use crate::store::paths::AppPaths;

/// The file, in the configuration directory.
const FILE: &str = "telemetry.json";

/// What this build writes as `schema`.
pub const SCHEMA: u32 = 1;

/// The setting as kept. A file that is not there is the default: on, and
/// the notice shown to no front.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub schema: u32,
    pub enabled: bool,
    /// The fronts that showed the notice, by `Front`'s token. Tokens, not
    /// values: a newer snob's front must not make the file unreadable here.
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

/// Why nothing is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhyOff {
    /// The person turned it off, or the file does not read.
    Setting,
    /// `SNOB_TELEMETRY=0` or `DO_NOT_TRACK=1`.
    Env,
}

pub fn file(paths: &AppPaths) -> PathBuf {
    paths.config_dir().join(FILE)
}

/// The setting kept here; the default when there is none.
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

/// Keeps `setting`, whole, readable by this user alone.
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

/// Whether the environment turns it off.
pub fn off_by_env() -> bool {
    env::switched_off("SNOB_TELEMETRY") || env::flag("DO_NOT_TRACK")
}

/// Why nothing is recorded here, if it is not. **A file that does not read
/// is off**: a choice the person made is never taken for its opposite.
pub fn why_off(paths: &AppPaths) -> Option<WhyOff> {
    if off_by_env() {
        return Some(WhyOff::Env);
    }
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
        if !off_by_env() {
            assert_eq!(why_off(&paths), Some(WhyOff::Setting));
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
