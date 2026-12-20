mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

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

const PLATFORM: [&str; 14] = [
    "windows_sys",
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

const TESTS: [&str; 5] = [
    "app",
    "engine.rs",
    "engine_reads.rs",
    "approved",
    "baseline",
];

const STATE: &str = "apps/desktop/src/state/";
const SYSTEM: &str = "apps/desktop/src/system/";

fn names(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + word.len()..].chars().next();
        let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        !before.is_some_and(is_name) && !after.is_some_and(is_name)
    })
}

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
        return;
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
