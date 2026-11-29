//! Only `Engine::open` sets what a whole process shares (DESIGN, sections
//! 1.3 and 4.5), and the engine assumes no terminal.
//!
//! **What it checks**, reading `snob-engine` and `snob-ig` but their
//! comments and their tests: every `static` (a `OnceLock`, a `LazyLock`, an
//! atomic, a `thread_local!`'s) is a row of [`PROCESS_STATE`], with its
//! reason, so a new one is a decision written down rather than a second door;
//! and the engine prints, exits, reads standard input or takes Ctrl+C at most
//! as often as [`TERMINAL_BOUNDS`] says, today's count, outside the parts
//! whose work that is ([`TERMINAL_PARTS`]). A bound is an upper bound, lowered
//! only by a wave's seal.

mod common;
use common::{relative, repo_root, source_files};
use std::collections::BTreeMap;

/// The crates whose statics are the process's.
const CRATES: [&str; 2] = ["crates/snob-engine/src/", "crates/snob-ig/src/"];

/// Every static of [`CRATES`] a build without tests holds: its file, its
/// name, and why it is the process's.
const PROCESS_STATE: &[(&str, &str, &str)] = &[
    (
        "crates/snob-engine/src/browser/headless/identity.rs",
        "PROBES",
        "numbers each probe's profile, so two probes at once never share one",
    ),
    (
        "crates/snob-engine/src/browser/headless/mod.rs",
        "HEADLESS",
        "the browsers this process runs, made on the first ask",
    ),
    (
        "crates/snob-engine/src/browser/owner/end_of_session.rs",
        "OWNERS",
        "the owner's one hidden window that hears the session end",
    ),
    (
        "crates/snob-engine/src/browser/owner/end_of_session.rs",
        "REGISTERED",
        "a window class is registered once a process",
    ),
    (
        "crates/snob-engine/src/browser/owner/mod.rs",
        "REMOTE",
        "this process's way to the browsers' owner; set at start-up; Engine::open's alone from wave 1 (DESIGN 1.3)",
    ),
    (
        "crates/snob-engine/src/browser/owner/mod.rs",
        "ATTENDED",
        "whether somebody waits on this process; set at start-up; Engine::open's alone from wave 1 (DESIGN 1.3)",
    ),
    (
        "crates/snob-engine/src/browser/owner/mod.rs",
        "DECIDED",
        "an engine was opened and chose the transport, so owner::ensure installs nothing; Engine::open's alone",
    ),
    (
        "crates/snob-engine/src/browser/owner/wire.rs",
        "BUILD",
        "which binary this is, worked out once",
    ),
    (
        "crates/snob-engine/src/engine.rs",
        "OPENED",
        "what the first Engine::open set for the process, which a second open is held to (engine_open)",
    ),
    (
        "crates/snob-engine/src/platform/system/exe.rs",
        "PROGRAM",
        "the binary the engine starts for its own processes; set at start-up; Engine::open's alone from wave 1 (DESIGN 1.3)",
    ),
    (
        "crates/snob-engine/src/platform/system/exe.rs",
        "GLOBALS",
        "the globals each process it starts takes first; set at start-up; Engine::open's alone from wave 1 (DESIGN 1.3)",
    ),
    (
        "crates/snob-engine/src/platform/system/interrupt.rs",
        "TOKEN",
        "the process's root stop; adopted from the host by Engine::open from wave 1 (DESIGN 1.3)",
    ),
    (
        "crates/snob-engine/src/platform/system/interrupt.rs",
        "BY_THE_SYSTEM",
        "whether the system rather than a person stopped the process",
    ),
    (
        "crates/snob-engine/src/platform/system/interrupt.rs",
        "ON_STDIN_EOF",
        "a worker's stop when its input closes, which a signal handler reads",
    ),
    (
        "crates/snob-engine/src/platform/system/interrupt.rs",
        "BEFORE_EXIT",
        "what to undo before a forced exit, which a signal handler reads",
    ),
    (
        "crates/snob-engine/src/platform/system/interrupt.rs",
        "PARENT",
        "the parent a worker watches, until the handler takes it",
    ),
    (
        "crates/snob-engine/src/platform/system/pipe.rs",
        "STARTING",
        "one child started at a time, while a pipe's ends are inheritable",
    ),
    (
        "crates/snob-engine/src/platform/system/power/battery.rs",
        "LAST",
        "the battery read at most once a minute",
    ),
    (
        "crates/snob-engine/src/platform/system/power/qos.rs",
        "BEFORE",
        "the priority the process had before it was lowered",
    ),
    (
        "crates/snob-engine/src/platform/system/power/qos.rs",
        "NO_CLAMPS",
        "the kernel said once it has no clamps, so it is not asked per thread",
    ),
    (
        "crates/snob-engine/src/platform/system/seat.rs",
        "HERE",
        "where this process sits, read once",
    ),
    (
        "crates/snob-engine/src/runtime/host.rs",
        "TASK_NOTICES",
        "a task-local: the notices of one call, never the process's",
    ),
    (
        "crates/snob-engine/src/runtime/host.rs",
        "FALLBACK_NOTICES",
        "where notices go outside any call; set at start-up; Engine::open's alone from wave 1 (DESIGN 1.3)",
    ),
    (
        "crates/snob-engine/src/store/db/migrations.rs",
        "MIGRATIONS",
        "the account database's migrations, built once from constants",
    ),
    (
        "crates/snob-engine/src/store/db/shared.rs",
        "MIGRATIONS",
        "the shared database's migrations, built once from constants",
    ),
    (
        "crates/snob-engine/src/store/db/snapshots.rs",
        "ID",
        "who this process is, for a walk's claim",
    ),
    (
        "crates/snob-engine/src/store/fs_security.rs",
        "RESTRICTED",
        "the directories whose DACL this process already wrote",
    ),
    (
        "crates/snob-engine/src/store/paths.rs",
        "MADE",
        "numbers an account directory being made, so two at once never clash",
    ),
    (
        "crates/snob-engine/src/store/secrets.rs",
        "INSTALLED",
        "the platform's keyring is installed once a process",
    ),
    (
        "crates/snob-ig/src/awake.rs",
        "START",
        "the process's start, the clock awake time is read against",
    ),
    (
        "crates/snob-ig/src/client/mod.rs",
        "LIVE",
        "Instagram's address, parsed once from a constant",
    ),
    (
        "crates/snob-ig/src/client/mod.rs",
        "SANDBOX_BASE",
        "the testing seam's base address, compiled out of a release",
    ),
    (
        "crates/snob-ig/src/client/page.rs",
        "FACTORY",
        "where requests leave from; set at start-up; Engine::open's alone from wave 1 (DESIGN 1.3)",
    ),
    (
        "crates/snob-ig/src/client/page.rs",
        "PLAIN_HTTP",
        "whether a client may send without a browser, as the engine's transport chose; Engine::open's alone",
    ),
    (
        "crates/snob-ig/src/client/page.rs",
        "OFF_INSTAGRAM",
        "the testing seam's page off Instagram, compiled out of a release",
    ),
    (
        "crates/snob-ig/src/client_hints.rs",
        "VALUE",
        "the system's languages, read once",
    ),
    (
        "crates/snob-ig/src/http.rs",
        "TRUST",
        "the roots every Instagram client trusts; set at start-up; Engine::open's alone from wave 1 (DESIGN 1.3)",
    ),
];

/// What only a terminal's program does.
const TERMINAL: [&str; 5] = [
    "eprintln!",
    "println!",
    "process::exit",
    "io::stdin",
    "interrupt::install(",
];

/// The engine's parts whose work is the terminal's: Ctrl+C, the parent
/// gone, replacing the binary, and a file's own errors.
const TERMINAL_PARTS: [&str; 4] = [
    "crates/snob-engine/src/platform/system/interrupt.rs",
    "crates/snob-engine/src/platform/system/parent.rs",
    "crates/snob-engine/src/platform/update/",
    "crates/snob-engine/src/platform/files.rs",
];

/// Today's counts: a file of the engine, a name of [`TERMINAL`], and the
/// most of it the file may hold.
const TERMINAL_BOUNDS: &[(&str, &str, usize)] = &[
    (
        "crates/snob-engine/src/actions/fetch.rs",
        "interrupt::install(",
        1,
    ),
    (
        "crates/snob-engine/src/automation/automations/run.rs",
        "interrupt::install(",
        2,
    ),
    (
        "crates/snob-engine/src/automation/jobs/show.rs",
        "interrupt::install(",
        1,
    ),
    (
        "crates/snob-engine/src/automation/jobs/supervise.rs",
        "interrupt::install(",
        1,
    ),
    (
        "crates/snob-engine/src/automation/watch/run.rs",
        "interrupt::install(",
        1,
    ),
    (
        "crates/snob-engine/src/browser/headless/mod.rs",
        "interrupt::install(",
        1,
    ),
    (
        "crates/snob-engine/src/runtime/app.rs",
        "interrupt::install(",
        1,
    ),
    ("crates/snob-engine/src/runtime/host.rs", "eprintln!", 2),
];

#[test]
fn no_new_process_state() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = files_of(&root, &CRATES);
    assert!(files.len() > 100, "the walk read {} files", files.len());
    let tests = test_modules(&files);
    let mut unlisted = Vec::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) {
            continue;
        }
        for (line, held) in statics(contents) {
            if !listed(name, held, PROCESS_STATE) {
                unlisted.push(format!("    ({name:?}, {held:?}, \"\"), // line {line}"));
            }
        }
    }
    assert!(
        unlisted.is_empty(),
        "{} static(s) of the engine are in no row of PROCESS_STATE. Only Engine::open \
         sets what the process shares; a static that must stay gets a row with its reason:\n{}",
        unlisted.len(),
        unlisted.join("\n")
    );
}

#[test]
fn every_row_of_process_state_says_why() {
    for (file, name, why) in PROCESS_STATE {
        assert!(
            CRATES.iter().any(|krate| file.starts_with(krate)),
            "{file} is in no crate this guard reads"
        );
        assert!(
            !name.is_empty() && !why.trim().is_empty(),
            "{file}: {name} says no reason"
        );
    }
}

#[test]
fn the_engine_assumes_no_terminal() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = files_of(&root, &CRATES[..1]);
    assert!(files.len() > 100, "the walk read {} files", files.len());
    let tests = test_modules(&files);
    let mut counts = BTreeMap::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) {
            continue;
        }
        for (held, count) in terminal_names(name, contents) {
            counts.insert((name.clone(), held), count);
        }
    }
    let over = over_bounds(&counts, TERMINAL_BOUNDS);
    assert!(
        over.is_empty(),
        "the engine does more of a terminal's work than its bound:\n{}\n\n\
         The front prints, exits and reads; the engine hands it what to say. \
         Today's counts, for a seal:\n{}",
        over.join("\n"),
        table(&counts)
    );
}

/// Every `.rs` file under `dirs`, by its name and its contents.
fn files_of(root: &std::path::Path, dirs: &[&str]) -> Vec<(String, String)> {
    source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            if !dirs.iter().any(|dir| name.starts_with(dir)) {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect()
}

/// Whether `held`, in the file `name`, is a row of `rows`.
fn listed(name: &str, held: &str, rows: &[(&str, &str, &str)]) -> bool {
    rows.iter()
        .any(|(file, row, _)| *file == name && *row == held)
}

/// The statics `contents` declares outside its tests: each with its line.
fn statics(contents: &str) -> Vec<(usize, &str)> {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut found = Vec::new();
    for (number, line) in production_lines(contents) {
        for (at, _) in line.match_indices("static ") {
            if line[..at]
                .chars()
                .next_back()
                .is_some_and(|c| ident(c) || c == '\'')
            {
                continue;
            }
            let rest = line[at + "static ".len()..].trim_start();
            let rest = rest.strip_prefix("mut ").unwrap_or(rest).trim_start();
            let end = rest.find(|c: char| !ident(c)).unwrap_or(rest.len());
            let (name, after) = rest.split_at(end);
            if !name.is_empty() && after.trim_start().starts_with(':') {
                found.push((number, name));
            }
        }
    }
    found
}

/// How often `name`'s code does a terminal's work, but in [`TERMINAL_PARTS`].
fn terminal_names(name: &str, contents: &str) -> BTreeMap<&'static str, usize> {
    let mut held = BTreeMap::new();
    if TERMINAL_PARTS.iter().any(|part| name.starts_with(part)) {
        return held;
    }
    for (_, line) in production_lines(contents) {
        for bounded in TERMINAL {
            let count = occurrences(line, bounded);
            if count > 0 {
                *held.entry(bounded).or_insert(0) += count;
            }
        }
    }
    held
}

/// The counts past their bounds, each as a line to read.
fn over_bounds(
    counts: &BTreeMap<(String, &'static str), usize>,
    bounds: &[(&str, &str, usize)],
) -> Vec<String> {
    counts
        .iter()
        .filter_map(|((file, name), count)| {
            let bound = bounds
                .iter()
                .find(|(f, n, _)| f == file && n == name)
                .map_or(0, |(_, _, bound)| *bound);
            (*count > bound).then(|| format!("{file}: `{name}` {count}, bound {bound}"))
        })
        .collect()
}

/// The counts as the bounds spell them.
fn table(counts: &BTreeMap<(String, &'static str), usize>) -> String {
    counts
        .iter()
        .map(|((file, name), count)| format!("    ({file:?}, {name:?}, {count}),"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// How often `line` names `name`, as a whole name: `println!` is not
/// `eprintln!`.
fn occurrences(line: &str, name: &str) -> usize {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let starts = name.starts_with(ident);
    let ends = name.ends_with(ident);
    line.match_indices(name)
        .filter(|(at, _)| {
            let before = line[..*at].chars().next_back();
            let after = line[at + name.len()..].chars().next();
            !(starts && before.is_some_and(ident)) && !(ends && after.is_some_and(ident))
        })
        .count()
}

// The reader of test code below is `fronts.rs`'s, copied: a guard binary
// shares only `tests/common/mod.rs`.

/// The lines of `contents` a build without `cfg(test)` compiles, less the
/// comments: each with its number.
fn production_lines(contents: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut kept = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        if is_a_test_gate(line) {
            at += gated_len(&lines[at..]);
            continue;
        }
        if !line.trim_start().starts_with("//") {
            kept.push((at + 1, line));
        }
        at += 1;
    }
    kept
}

/// Whether `line` gates the next item for tests alone: `#[cfg(test)]` or
/// `#[cfg(all(test, ...))]`.
fn is_a_test_gate(line: &str) -> bool {
    let line = line.trim();
    line == "#[cfg(test)]" || line.starts_with("#[cfg(all(test,")
}

/// How many lines the gate at `rest[0]` covers: itself, the attributes and
/// comments after it, and the item, as rustfmt lays it out.
fn gated_len(rest: &[&str]) -> usize {
    let mut at = 1;
    while at < rest.len() {
        let line = rest[at].trim_start();
        if !(line.starts_with("#[") || line.starts_with("//")) {
            break;
        }
        at += 1;
    }
    at + item_len(&rest[at..])
}

/// How many lines the item at `rest[0]` spans: to its `;`, or to the line
/// closing its block at its own indentation.
fn item_len(rest: &[&str]) -> usize {
    let Some(first) = rest.first() else {
        return 0;
    };
    let indent = first.len() - first.trim_start().len();
    let mut opened = false;
    for (at, line) in rest.iter().enumerate() {
        let end = line.trim_end();
        if opened {
            let own = line.len() - line.trim_start().len() == indent;
            if own && line.trim_start().starts_with('}') {
                return at + 1;
            }
            continue;
        }
        let balanced = end.matches('{').count() == end.matches('}').count();
        if end.ends_with(';') || (at == 0 && end.ends_with(',')) || (end.ends_with('}') && balanced)
        {
            return at + 1;
        }
        opened = end.ends_with('{');
    }
    rest.len()
}

/// The files and directories that hold only test modules, from each
/// `#[cfg(test)] mod name;` in `files`.
fn test_modules(files: &[(String, String)]) -> Vec<String> {
    let mut found = Vec::new();
    for (name, contents) in files {
        let lines: Vec<&str> = contents.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            if !is_a_test_gate(line) {
                continue;
            }
            let Some(item) = lines[at + 1..]
                .iter()
                .find(|l| !l.trim_start().starts_with("#[") && !l.trim_start().starts_with("//"))
            else {
                continue;
            };
            let words: Vec<&str> = item
                .trim()
                .trim_end_matches(';')
                .split_whitespace()
                .collect();
            if !item.trim_end().ends_with(';') || words.len() < 2 || words[words.len() - 2] != "mod"
            {
                continue;
            }
            found.extend(child_paths(name, words[words.len() - 1]));
        }
    }
    found
}

/// Where the module `child` declared in the file `parent` lives: its file,
/// and its directory.
fn child_paths(parent: &str, child: &str) -> [String; 2] {
    let (dir, file) = parent.rsplit_once('/').unwrap_or(("", parent));
    let stem = file.trim_end_matches(".rs");
    let base = if ["mod", "lib", "main"].contains(&stem) {
        dir.to_string()
    } else {
        format!("{dir}/{stem}")
    };
    [format!("{base}/{child}.rs"), format!("{base}/{child}/")]
}

fn is_test_file(name: &str, tests: &[String]) -> bool {
    tests
        .iter()
        .any(|test| name == test || (test.ends_with('/') && name.starts_with(test.as_str())))
}

#[test]
fn a_new_static_of_the_engine_is_caught() {
    let planted = "\
use std::sync::OnceLock;
/// The client every call shares.
pub(crate) static SHARED: OnceLock<IgClient> = OnceLock::new();
static mut COUNT: u32 = 0;
pub fn f(x: &'static str) -> &'static str {
    static SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let html = r#\"<MPD type=\"static\">\"#;
    x
}
thread_local! {
    static HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(test)]
mod tests {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
}
";
    let found: Vec<&str> = statics(planted).into_iter().map(|(_, name)| name).collect();
    assert_eq!(found, ["SHARED", "COUNT", "SEEN", "HERE"]);

    let rows = [("crates/snob-ig/src/x.rs", "SHARED", "the one client")];
    assert!(listed("crates/snob-ig/src/x.rs", "SHARED", &rows));
    assert!(
        !listed("crates/snob-ig/src/y.rs", "SHARED", &rows),
        "a row is its file's"
    );
    assert!(!listed("crates/snob-ig/src/x.rs", "COUNT", &rows));
}

#[test]
fn a_terminal_in_the_engine_is_caught() {
    let planted = "\
pub fn tell(text: &str) {
    eprintln!(\"{text}\");
    println!(\"{text}\");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).ok();
    let stop = crate::platform::system::interrupt::install();
    std::process::exit(1);
}
";
    let held = terminal_names("crates/snob-engine/src/runtime/status.rs", planted);
    for name in TERMINAL {
        assert_eq!(held.get(name), Some(&1), "{name}");
    }
    assert!(
        terminal_names(
            "crates/snob-engine/src/platform/system/interrupt.rs",
            planted
        )
        .is_empty(),
        "Ctrl+C is the interrupt's own work"
    );
    let mut counts = BTreeMap::new();
    for (name, count) in held {
        counts.insert(
            ("crates/snob-engine/src/runtime/status.rs".to_string(), name),
            count,
        );
    }
    let bounds = [("crates/snob-engine/src/runtime/status.rs", "eprintln!", 1)];
    let over = over_bounds(&counts, &bounds);
    assert_eq!(over.len(), TERMINAL.len() - 1, "{over:?}");
}
