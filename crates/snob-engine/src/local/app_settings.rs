//! The desktop app's own settings (`api::app::Settings`): `app.json` in the
//! configuration directory, written whole as `flags.json` is, and whether
//! the app is on this computer ([`program`]).
//!
//! - **Moved once from `desktop.json`**, where the app kept them alone
//!   before: with no `app.json`, its four values are read there and
//!   `app.json` is written at once, so nothing the person chose is lost.
//!   `desktop.json` stays the app's, for what it remembers that is no
//!   setting (its window, what it showed).
//! - **Starting with the system is not kept here**: it is read from the
//!   system every time (`platform::system::autostart`).
//! - **Where the app was last started from is**: its being still there is
//!   how a `snob` that is not the app's own tells the app is installed.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use snob_core::doc::app::Theme;
use snob_core::telemetry::Depth;

use crate::platform::system::autostart::{self, Autostart};
use crate::platform::update::edition;
use crate::store::paths::AppPaths;

/// The file, in the configuration directory.
const FILE: &str = "app.json";

/// What the app kept them in before, in the data directory.
const BEFORE: &str = "desktop.json";

/// The most of either file that is read.
const MAX_BYTES: u64 = 64 * 1024;

/// What a test build keeps its entry in, in the data directory, instead of
/// the system's place.
const KEPT_ENTRY: &str = "start-with-system";

fn yes() -> bool {
    true
}

fn least() -> Depth {
    Depth::Stats
}

/// What `app.json` holds. Every field may be absent: a value left out is
/// the one the app ships with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    #[serde(default)]
    pub theme: Theme,
    /// A language tag, or the system's with none.
    #[serde(default)]
    pub language: Option<String>,
    /// On until turned off.
    #[serde(default = "yes")]
    pub keep_in_tray: bool,
    /// The counts alone until the person chooses more.
    #[serde(default = "least")]
    pub diagnostics: Depth,
    /// The program the app was last started as.
    #[serde(default)]
    pub program: Option<PathBuf>,
    /// Whether the desktop app keeps what its person looks at to itself:
    /// on unless turned off (`Stored::incognito`). Only the app reads it
    /// (`crate::looked`); nothing else ever tells Instagram what was seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub incognito: Option<bool>,
}

impl Stored {
    /// Incognito is on unless the file says off: a missing field, and a
    /// file that does not read or parse ([`read`]), say on.
    pub fn incognito(&self) -> bool {
        self.incognito != Some(false)
    }
}

impl Default for Stored {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            language: None,
            keep_in_tray: true,
            diagnostics: least(),
            program: None,
            incognito: None,
        }
    }
}

/// The values `desktop.json` held, under the names the app gave them.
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

/// What is kept, moved from `desktop.json` the first time. A file that does
/// not read counts as nothing chosen, said in the log.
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

/// The values `desktop.json` holds, kept in `app.json` when it held any.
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
        diagnostics: before.diagnostics.unwrap_or_else(least),
        program: None,
        incognito: None,
    };
    if held && let Err(e) = keep(paths, &stored) {
        tracing::warn!(error = %format!("{e:#}"), "the app's settings were not moved out of desktop.json");
    }
    stored
}

/// Keeps `stored`, whole, readable by this user alone.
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

/// Reads what is kept, applies `change`, and keeps the result when it
/// differs.
pub fn change(paths: &AppPaths, change: impl FnOnce(&mut Stored)) -> Result<Stored> {
    let mut stored = read(paths);
    let before = stored.clone();
    change(&mut stored);
    if stored != before {
        keep(paths, &stored).context("the app's settings were not kept")?;
    }
    Ok(stored)
}

/// A test build: the engine's own tests, and every front built for tests.
const TEST_BUILD: bool = cfg!(any(test, feature = "testing"));

/// The app's program on this computer, when it is installed:
///
/// 1. this process, when it is the app;
/// 2. the app beside this `snob`, when this is the desktop edition's: its
///    installer, bundle or archive puts both in one directory, and takes
///    both away;
/// 3. the program the app was last started as, when a file is still there:
///    a `snob` installed apart from it (Homebrew, Scoop, WinGet, a script)
///    next to an app that ran here once.
///
/// **An app taken away is gone from all three on every system**: Windows'
/// uninstaller deletes the directory it installed both into; on macOS the
/// app is Snob.app, and moving it to the Trash moves its files off the path
/// kept; on Linux the AppImage or the archive's directory deleted is the
/// file kept gone. A test build skips (2), so the target directory a test
/// runs from never counts.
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

/// This process's program, when this process is the app.
pub fn this_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    (exe.file_name()? == edition::APP).then(autostart::this_program)?
}

/// Where the app is started with the system from, starting `program`: the
/// system's own place, or a test build's file. None where the system has no
/// place for it.
pub fn autostart(paths: &AppPaths, program: PathBuf) -> Option<Autostart> {
    if TEST_BUILD {
        return Some(Autostart::kept_in(
            paths.data_dir().join(KEPT_ENTRY),
            program,
        ));
    }
    Autostart::for_program(program)
}

/// Notes that the app runs as `program`, and has an entry that starts it
/// with the system name it: an app moved or updated to another path since
/// it was turned on.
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

    /// What the app chose in `desktop.json` is moved to `app.json` the first
    /// time, and `desktop.json` is left as it was.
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

    /// The program noted counts only while a file is there; a test build
    /// never counts the directory it runs from.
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
