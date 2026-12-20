use std::path::{Path, PathBuf};

use crate::store::paths::AppPaths;
use serde::{Deserialize, Serialize};

pub const SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Auto {
    Off,
    Notify,
    Download,
    #[default]
    Apply,
}

impl Auto {
    pub fn as_str(self) -> &'static str {
        match self {
            Auto::Off => "off",
            Auto::Notify => "notify",
            Auto::Download => "download",
            Auto::Apply => "apply",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Staged {
    pub version: String,
    pub file: Option<PathBuf>,
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<StagedApp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ffmpeg: Option<StagedApp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<StagedApp>,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StagedApp {
    pub file: PathBuf,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub from: String,
    pub to: String,
    pub at: i64,
    #[serde(default)]
    pub told: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Failure {
    pub at: i64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub schema: u32,
    pub auto: Auto,
    pub last_check: Option<i64>,
    pub etag: Option<String>,
    pub latest: Option<String>,
    pub staged: Option<Staged>,
    pub applied: Option<Applied>,
    pub error: Option<Failure>,
    pub told: Option<String>,
    pub asked: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            auto: Auto::default(),
            last_check: None,
            etag: None,
            latest: None,
            staged: None,
            applied: None,
            error: None,
            told: None,
            asked: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Files {
    data: PathBuf,
}

impl Files {
    pub fn of(paths: &AppPaths) -> Self {
        Self {
            data: paths.data_dir().to_path_buf(),
        }
    }

    #[cfg(test)]
    pub fn at(data: &Path) -> Self {
        Self {
            data: data.to_path_buf(),
        }
    }

    pub fn state(&self) -> PathBuf {
        self.data.join("update.json")
    }

    fn state_lock(&self) -> PathBuf {
        self.data.join("update.lock")
    }

    pub fn fetch_lock(&self) -> PathBuf {
        self.data.join("update-fetch.lock")
    }

    pub fn running_lock(&self) -> PathBuf {
        self.data.join("running.lock")
    }

    pub fn dir(&self) -> PathBuf {
        self.data.join("update")
    }

    pub fn staged_dir(&self) -> PathBuf {
        self.dir().join("staged")
    }

    pub fn log(&self) -> PathBuf {
        self.dir().join("update.log")
    }
}

pub fn load(files: &Files) -> State {
    read(&files.state())
}

fn read(path: &Path) -> State {
    let Ok(text) = std::fs::read_to_string(path) else {
        return State::default();
    };
    serde_json::from_str(&text).unwrap_or_else(|e| {
        tracing::debug!(error = %e, "update.json does not read; starting again");
        State::default()
    })
}

pub fn change<T>(files: &Files, edit: impl FnOnce(&mut State) -> T) -> std::io::Result<(T, State)> {
    crate::store::fs_security::create_private_dir(&files.data).map_err(std::io::Error::other)?;
    let _held = crate::store::fs_security::lock_file(&files.state_lock())?;
    let mut state = read(&files.state());
    let answer = edit(&mut state);
    state.schema = SCHEMA;
    let text = serde_json::to_vec_pretty(&state).map_err(std::io::Error::other)?;
    let temporary = files
        .data
        .join(format!("update.json.{}.tmp", std::process::id()));
    crate::store::fs_security::replace_private(&files.state(), &temporary, &text)
        .map_err(|(_, e)| e)?;
    Ok((answer, state))
}

pub fn now() -> i64 {
    snob_core::clock::now_ms().get() / 1000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_written_reads_back_the_same() {
        let tmp = tempfile::tempdir().unwrap();
        let files = Files::at(tmp.path());
        let ((), written) = change(&files, |state| {
            state.auto = Auto::Notify;
            state.latest = Some("0.10.0".into());
            state.staged = Some(Staged {
                version: "0.10.0".into(),
                file: Some("/x/snob.new".into()),
                sha256: Some("ab".into()),
                app: Some(StagedApp {
                    file: "/x/snob-desktop.new".into(),
                    sha256: "cd".into(),
                }),
                ffmpeg: Some(StagedApp {
                    file: "/x/ffmpeg.new".into(),
                    sha256: "ef".into(),
                }),
                share: Some("/x/share".into()),
                setup: Some(StagedApp {
                    file: "/x/snob-desktop-setup.exe".into(),
                    sha256: "01".into(),
                }),
                at: 7,
            });
        })
        .unwrap();
        assert_eq!(load(&files), written);
        assert_eq!(written.schema, SCHEMA);
    }

    #[test]
    fn a_file_that_does_not_read_is_a_fresh_state() {
        let tmp = tempfile::tempdir().unwrap();
        let files = Files::at(tmp.path());
        assert_eq!(load(&files), State::default());
        std::fs::write(files.state(), "{not json").unwrap();
        assert_eq!(load(&files), State::default());
    }

    #[test]
    fn unknown_and_missing_fields_are_tolerated() {
        let tmp = tempfile::tempdir().unwrap();
        let files = Files::at(tmp.path());
        std::fs::write(files.state(), r#"{"auto":"off","later":1}"#).unwrap();
        let state = load(&files);
        assert_eq!(state.auto, Auto::Off);
        assert_eq!(state.latest, None);
    }

    #[test]
    fn an_older_file_reads_as_no_version_asked_for() {
        let tmp = tempfile::tempdir().unwrap();
        let files = Files::at(tmp.path());
        std::fs::write(
            files.state(),
            r#"{"schema":1,"auto":"download","latest":"9.9.9","staged":{"version":"9.9.9","file":"/x/snob.new","sha256":"ab","at":7},"told":"9.9.9"}"#,
        )
        .unwrap();
        let state = load(&files);
        assert_eq!(state.auto, Auto::Download);
        assert_eq!(state.staged.map(|s| s.version).as_deref(), Some("9.9.9"));
        assert_eq!(state.asked, None);
    }
}
