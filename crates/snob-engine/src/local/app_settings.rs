use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use snob_core::doc::app::Theme;
use snob_core::telemetry::Depth;

use crate::platform::system::autostart::{self, Autostart};
use crate::platform::update::edition;
use crate::store::paths::AppPaths;

const FILE: &str = "app.json";

const BEFORE: &str = "desktop.json";

const MAX_BYTES: u64 = 64 * 1024;

const KEPT_ENTRY: &str = "start-with-system";

fn yes() -> bool {
    true
}

fn least() -> Depth {
    Depth::Stats
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default = "yes")]
    pub keep_in_tray: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu_bar_alone: Option<bool>,
    #[serde(default = "least")]
    pub diagnostics: Depth,
    #[serde(default)]
    pub program: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incognito: Option<bool>,
}

impl Stored {
    pub fn incognito(&self) -> bool {
        self.incognito != Some(false)
    }

    pub fn keeps_in_tray(&self) -> bool {
        self.keeps(cfg!(target_os = "macos"))
    }

    fn keeps(&self, macos: bool) -> bool {
        if macos {
            self.menu_bar_alone == Some(true)
        } else {
            self.keep_in_tray
        }
    }

    pub fn set_keep_in_tray(&mut self, on: bool) {
        self.keep_in_tray = on;
        self.menu_bar_alone = cfg!(target_os = "macos").then_some(on);
    }
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            language: None,
            keep_in_tray: true,
            menu_bar_alone: None,
            diagnostics: least(),
            program: None,
            incognito: None,
        }
    }
}

#[derive(Deserialize)]
struct Before {
    theme: Option<Theme>,
    language: Option<String>,
    keeps_in_tray: Option<bool>,
    diagnostics: Option<Depth>,
}

pub fn file(paths: &AppPaths) -> PathBuf {
    paths.config_dir().join(FILE)
}

fn read_capped(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)?
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub fn read(paths: &AppPaths) -> Stored {
    let path = file(paths);
    match read_capped(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "the app's settings do not read; what it ships with holds");
            Stored::default()
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => moved(paths),
        Err(e) => {
            tracing::warn!(error = %e, "the app's settings could not be read");
            Stored::default()
        }
    }
}

fn moved(paths: &AppPaths) -> Stored {
    let Ok(bytes) = read_capped(&paths.data_dir().join(BEFORE)) else {
        return Stored::default();
    };
    let Ok(before) = serde_json::from_slice::<Before>(&bytes) else {
        return Stored::default();
    };
    let held = before.theme.is_some()
        || before.language.is_some()
        || before.keeps_in_tray.is_some()
        || before.diagnostics.is_some();
    let stored = Stored {
        theme: before.theme.unwrap_or_default(),
        language: before.language,
        keep_in_tray: before.keeps_in_tray.unwrap_or(true),
        menu_bar_alone: None,
        diagnostics: before.diagnostics.unwrap_or_else(least),
        program: None,
        incognito: None,
    };
    if held && let Err(e) = keep(paths, &stored) {
        tracing::warn!(error = %format!("{e:#}"), "the app's settings were not moved out of desktop.json");
    }
    stored
}

pub fn keep(paths: &AppPaths, stored: &Stored) -> Result<()> {
    crate::store::fs_security::create_private_dir(paths.config_dir())?;
    let path = file(paths);
    let text = serde_json::to_string_pretty(stored)?;
    crate::store::fs_security::replace_private_alone(
        &path,
        &path.with_extension("json.new"),
        text.as_bytes(),
    )
    .map_err(|(path, source)| anyhow::anyhow!("could not write {}: {source}", path.display()))
}

pub fn change(paths: &AppPaths, change: impl FnOnce(&mut Stored)) -> Result<Stored> {
    let mut stored = read(paths);
    let before = stored.clone();
    change(&mut stored);
    if stored != before {
        keep(paths, &stored).context("the app's settings were not kept")?;
    }
    Ok(stored)
}

const TEST_BUILD: bool = cfg!(any(test, feature = "testing"));

pub fn program(stored: &Stored) -> Option<PathBuf> {
    if let Some(this) = this_app() {
        return Some(this);
    }
    if !TEST_BUILD && let Ok(snob) = crate::platform::update::this_exe() {
        let beside = edition::app_beside(&snob);
        if edition::Edition::of(&snob) == edition::Edition::Desktop {
            return Some(beside);
        }
    }
    stored.program.clone().filter(|program| program.is_file())
}

pub fn this_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    (exe.file_name()? == edition::APP).then(autostart::this_program)?
}

pub fn autostart(paths: &AppPaths, program: PathBuf) -> Option<Autostart> {
    if TEST_BUILD {
        return Some(Autostart::kept_in(
            paths.data_dir().join(KEPT_ENTRY),
            program,
        ));
    }
    Autostart::for_program(program)
}

pub fn started_as(paths: &AppPaths, program: &Path) -> Result<Stored> {
    let stored = change(paths, |stored| {
        stored.program = Some(program.to_path_buf());
    })?;
    if let Some(autostart) = autostart(paths, program.to_path_buf()) {
        autostart.keep_current();
    }
    Ok(stored)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> (tempfile::TempDir, AppPaths) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        (tmp, paths)
    }

    #[test]
    fn nothing_kept_reads_as_what_the_app_ships_with() {
        let (_tmp, paths) = paths();
        let stored = read(&paths);
        assert_eq!(stored, Stored::default());
        assert!(stored.keep_in_tray && stored.diagnostics == Depth::Stats);
        assert!(!file(&paths).exists(), "nothing to move, nothing written");
    }

    #[test]
    fn on_macos_the_dock_is_left_only_when_asked_to() {
        let kept_by_a_start = r#"{"keep_in_tray":true}"#;
        let stored: Stored = serde_json::from_str(kept_by_a_start).unwrap();
        assert!(stored.keeps(false), "beside the clock elsewhere");
        assert!(!stored.keeps(true), "what an earlier version wrote alone");
        let asked = Stored {
            menu_bar_alone: Some(true),
            ..Stored::default()
        };
        assert!(asked.keeps(true));
        for on in [false, true] {
            let mut stored = Stored::default();
            stored.set_keep_in_tray(on);
            assert_eq!(stored.keeps_in_tray(), on);
        }
    }

    #[test]
    fn what_the_app_kept_before_is_moved_once_and_nothing_is_lost() {
        let (_tmp, paths) = paths();
        let before = r#"{"window":{"x":1,"y":2,"width":1100,"height":760},"theme":"dark",
            "language":"es","keeps_in_tray":false,"diagnostics":"full","reels_muted":false}"#;
        std::fs::write(paths.data_dir().join(BEFORE), before).unwrap();
        let stored = read(&paths);
        assert_eq!(
            stored,
            Stored {
                theme: Theme::Dark,
                language: Some("es".into()),
                keep_in_tray: false,
                menu_bar_alone: None,
                diagnostics: Depth::Full,
                program: None,
                incognito: None,
            }
        );
        assert!(file(&paths).is_file(), "moved");
        assert_eq!(
            std::fs::read_to_string(paths.data_dir().join(BEFORE)).unwrap(),
            before
        );

        std::fs::write(
            paths.data_dir().join(BEFORE),
            r#"{"theme":"light","keeps_in_tray":true}"#,
        )
        .unwrap();
        assert_eq!(read(&paths).theme, Theme::Dark, "app.json is read now");
    }

    #[test]
    fn a_change_is_kept_whole_and_a_damaged_file_is_nothing_chosen() {
        let (_tmp, paths) = paths();
        let changed = change(&paths, |stored| {
            stored.theme = Theme::Light;
            stored.diagnostics = Depth::Failures;
        })
        .unwrap();
        assert_eq!(read(&paths), changed);
        let text = std::fs::read_to_string(file(&paths)).unwrap();
        assert!(text.contains(r#""theme": "light""#), "{text}");

        std::fs::write(file(&paths), b"{ not json").unwrap();
        assert_eq!(read(&paths), Stored::default());
    }

    #[test]
    fn the_app_counts_as_installed_only_while_its_program_is_there() {
        let (tmp, _paths) = paths();
        assert_eq!(program(&Stored::default()), None);
        let app = tmp.path().join(edition::APP);
        let noted = Stored {
            program: Some(app.clone()),
            ..Stored::default()
        };
        assert_eq!(program(&noted), None, "not there");
        std::fs::write(&app, "app").unwrap();
        assert_eq!(program(&noted), Some(app));
    }

    #[test]
    fn a_start_notes_the_program_and_keeps_its_entry_naming_it() {
        let (tmp, paths) = paths();
        let first = tmp.path().join("one").join(edition::APP);
        let entry = autostart(&paths, first.clone()).unwrap();
        entry.set(true).unwrap();
        let moved = tmp.path().join("two").join(edition::APP);
        let stored = started_as(&paths, &moved).unwrap();
        assert_eq!(stored.program, Some(moved.clone()));
        assert_eq!(read(&paths).program, Some(moved.clone()));
        let kept = std::fs::read_to_string(paths.data_dir().join(KEPT_ENTRY)).unwrap();
        assert_eq!(Path::new(&kept), moved);
    }
}
