//! The desktop app keeps its layers: what it knows apart from how it draws,
//! what it asks of the system apart from where it draws, and one test binary
//! for its windows (docs/app.md, "How it is put together" and "Its tests").
//!
//! The app is a workspace of its own and is not built with this one, so these
//! read its sources, which runs without compiling it:
//!
//! - **`state/` is pure** (`state_names_no_window_clock_network_file_or_runtime`):
//!   its production code names no GPUI, no clock, no network, no file and no
//!   runtime ([`IMPURE`]), so it is tested without a window and on any date.
//!   What it is given (a moment, a size, a path) it takes as a parameter.
//! - **A platform crate is named under `system/` alone**
//!   (`a_platform_crate_is_named_only_under_system`): [`PLATFORM`] is named
//!   nowhere else in `src/`, so a run that simulates the system is deterministic
//!   and a platform is added in one place. The rows of [`OUTSIDE_SYSTEM`] are
//!   what is outside today, each with what it is.
//! - **One window-test binary** (`the_app_has_one_binary_for_its_window_tests`):
//!   `apps/desktop/tests/` holds only [`TESTS`]. Each top-level `.rs` there is
//!   a binary of its own that links the whole of the app's dependencies
//!   again, gigabytes of build output apiece; a new window test is a module of
//!   `tests/app/`.
//!
//! Comments and test code are not read. **A row is an exception, with its
//! reason, never a loosened pattern.** When one of these fails, move the code
//! to the layer it belongs to, or, if the row is right, say so in the table.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// What `state/` never names, each with what it would bring in.
const IMPURE: [(&str, &str); 18] = [
    ("gpui", "a window"),
    ("gpui_kit", "a window"),
    ("Instant::now", "a clock"),
    ("SystemTime::now", "a clock"),
    ("clock::now", "a clock"),
    ("std::net", "a network"),
    ("TcpStream", "a network"),
    ("UdpSocket", "a network"),
    ("reqwest", "a network"),
    ("hyper", "a network"),
    ("std::fs", "a file"),
    ("fs_security", "a file"),
    ("tokio", "a runtime"),
    ("std::thread", "a runtime"),
    ("std::process", "a process"),
    ("std::env", "the environment"),
    ("rusqlite", "a database"),
    ("keyring", "the keyring"),
];

/// Where `state/` names one of [`IMPURE`] anyway, with what it is.
const STATE_ROWS: [(&str, &str, &str); 3] = [
    (
        "apps/desktop/src/state/about.rs",
        "gpui",
        "the projects the app thanks, by name: their addresses and the words of their rows, no crate",
    ),
    (
        "apps/desktop/src/state/prefs.rs",
        "std::fs",
        "what the app remembers between runs: the one file `desktop.json`, read at start and replaced on a change",
    ),
    (
        "apps/desktop/src/state/prefs.rs",
        "fs_security",
        "the same file, replaced so that only its owner can read it",
    ),
];

/// The crates that reach an operating system.
const PLATFORM: [&str; 14] = [
    "windows_sys",
    // The `windows` crate by its modules: the word alone is also `cfg(windows)`.
    "windows::core",
    "windows::Data",
    "windows::Foundation",
    "windows::UI",
    "objc2",
    "objc2_foundation",
    "objc2_app_kit",
    "objc2_user_notifications",
    "dispatch2",
    "block2",
    "zbus",
    "sys_locale",
    "tray_icon",
];

/// Where a platform crate is named outside `system/`, with what it is.
const OUTSIDE_SYSTEM: [(&str, &str); 2] = [
    (
        "apps/desktop/src/instance.rs",
        "`AllowSetForegroundWindow`: a second launch lets the running one take the foreground",
    ),
    (
        "apps/desktop/src/player/pace.rs",
        "a high-resolution waitable timer and a thread priority for the Reels pacing; under review, a platform call \
         outside `system/`",
    ),
];

/// What `apps/desktop/tests/` holds: the one window-test binary, the two
/// engine ones, the approved pictures, and this machine's baselines.
const TESTS: [&str; 5] = [
    "app",
    "engine.rs",
    "engine_reads.rs",
    "approved",
    "baseline",
];

const STATE: &str = "apps/desktop/src/state/";
const SYSTEM: &str = "apps/desktop/src/system/";

/// Whether `word` is in `line` as a name, not inside a longer one.
fn names(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + word.len()..].chars().next();
        let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        !before.is_some_and(is_name) && !after.is_some_and(is_name)
    })
}

/// Every `(line, word)` of `contents`'s production code naming one of `words`.
fn named_in<'a>(contents: &str, words: &[&'a str]) -> Vec<(usize, &'a str)> {
    let mut found = Vec::new();
    for (number, line) in production_lines(contents) {
        for word in words {
            if names(line, word) {
                found.push((number, *word));
            }
        }
    }
    found
}

fn sources_of_the_app(root: &std::path::Path) -> Vec<(String, String)> {
    let files: Vec<(String, String)> = source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            name.starts_with("apps/desktop/src/")
                .then(|| Some((name, std::fs::read_to_string(&file).ok()?)))?
        })
        .collect();
    assert!(
        files.len() > 50,
        "the walk read {} files of the app: it is not reading apps/desktop",
        files.len()
    );
    files
}

#[test]
fn state_names_no_window_clock_network_file_or_runtime() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let sources = sources_of_the_app(&root);
    let tests = test_modules(&sources);
    let words: Vec<&str> = IMPURE.iter().map(|(word, _)| *word).collect();
    let mut violations = Vec::new();
    let mut used = vec![false; STATE_ROWS.len()];
    for (name, contents) in &sources {
        if !name.starts_with(STATE) || is_test_file(name, &tests) {
            continue;
        }
        for (number, word) in named_in(contents, &words) {
            let row = STATE_ROWS
                .iter()
                .position(|(file, named, _)| file == name && *named == word);
            if let Some(row) = row {
                used[row] = true;
                continue;
            }
            let brings = IMPURE
                .iter()
                .find(|(w, _)| *w == word)
                .map_or("", |(_, b)| b);
            violations.push(format!(
                "{name}:{number}: `{word}`, which brings in {brings}"
            ));
        }
    }
    for (row, used) in STATE_ROWS.iter().zip(used) {
        if !used {
            violations.push(format!(
                "{}: `{}` is no longer named: delete its row",
                row.0, row.1
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "state/ is what the app knows apart from how it draws it: no window, no clock, no \
         network, no file and no runtime. Take what it needs as a parameter, or move the code \
         to the layer that has it:\n{}",
        violations.join("\n")
    );
}

#[test]
fn a_platform_crate_is_named_only_under_system() {
    let Some(root) = repo_root() else {
        return;
    };
    let sources = sources_of_the_app(&root);
    let tests = test_modules(&sources);
    let mut violations = Vec::new();
    let mut used = vec![false; OUTSIDE_SYSTEM.len()];
    for (name, contents) in &sources {
        if name.starts_with(SYSTEM) || is_test_file(name, &tests) {
            continue;
        }
        let found = named_in(contents, &PLATFORM);
        if found.is_empty() {
            continue;
        }
        if let Some(row) = OUTSIDE_SYSTEM.iter().position(|(file, _)| file == name) {
            used[row] = true;
            continue;
        }
        for (number, word) in found {
            violations.push(format!("{name}:{number}: `{word}`"));
        }
    }
    for (row, used) in OUTSIDE_SYSTEM.iter().zip(used) {
        if !used {
            violations.push(format!(
                "{}: names no platform crate now: delete its row",
                row.0
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "an operating system is reached through `System` in system/, so that a simulated run is \
         deterministic and a platform is one more file there. Move the call into system/ and \
         ask for it through `System`:\n{}",
        violations.join("\n")
    );
}

/// The entries of `apps/desktop/tests/` that [`TESTS`] does not list.
fn unlisted(entries: &[String]) -> Vec<String> {
    entries
        .iter()
        .filter(|entry| !TESTS.contains(&entry.as_str()))
        .cloned()
        .collect()
}

#[test]
fn the_app_has_one_binary_for_its_window_tests() {
    let Some(root) = repo_root() else {
        return;
    };
    let dir = root.join("apps/desktop/tests");
    let entries: Vec<String> = std::fs::read_dir(&dir)
        .expect("apps/desktop/tests reads")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        entries.iter().any(|e| e == "app"),
        "apps/desktop/tests/app is not there: update this guard with where the window tests went"
    );
    let extra = unlisted(&entries);
    assert!(
        extra.is_empty(),
        "apps/desktop/tests/ holds only {TESTS:?}. Each top-level .rs is a test binary that links \
         the app's whole dependency tree again; put a new window test in a module of tests/app/, \
         and if a directory is not a binary, add it to TESTS:\n{}",
        extra.join("\n")
    );
}

#[test]
fn an_impure_state_a_platform_call_and_a_new_test_binary_are_caught() {
    let state = "\
use std::time::Instant;
pub fn age(at: Instant) -> u64 { at.elapsed().as_secs() }
pub fn now() -> Instant { Instant::now() }
use gpui_kit::px;
";
    let found = named_in(state, &["Instant::now", "gpui", "gpui_kit"]);
    assert_eq!(found, [(3, "Instant::now"), (4, "gpui_kit")]);

    let kept = "\
/// Takes the moment it is given, never reading `Instant::now` itself.
pub fn age(now: Instant, at: Instant) -> u64 { (now - at).as_secs() }
#[cfg(test)]
mod tests {
    fn t() { let _ = std::time::Instant::now(); }
}
";
    assert!(named_in(kept, &["Instant::now"]).is_empty());

    let platform = "use windows_sys::Win32::UI::AllowSetForegroundWindow;\nlet w = cx.windows();\n";
    assert_eq!(named_in(platform, &PLATFORM), [(1, "windows_sys")]);
    assert!(
        named_in(
            "#![cfg_attr(windows, windows_subsystem = \"windows\")]",
            &PLATFORM
        )
        .is_empty()
    );
    assert_eq!(
        named_in("use objc2_app_kit::NSWorkspace; use objc2::rc;", &PLATFORM).len(),
        2
    );

    let names_of =
        |entries: &[&str]| unlisted(&entries.iter().map(|e| e.to_string()).collect::<Vec<_>>());
    assert!(names_of(&["app", "engine.rs", "approved", "baseline"]).is_empty());
    assert_eq!(names_of(&["app", "scan.rs"]), ["scan.rs"]);
}
