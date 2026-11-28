//! A front holds no way to send and no start-up of its own: it names the
//! engine's door and its use cases (DESIGN, section 4.1).
//!
//! **What it checks**, reading the fronts' sources (`snob-cli`, `snob-mcp`,
//! `apps/desktop`) but their comments and their tests: each file names each
//! of [`NAMES`] at most as often as [`BOUNDS`] says, today's count, and a
//! file or a name not there not at all. A bound is an upper bound: a package
//! lowers the real count and moves on, and only a wave's seal lowers a bound,
//! to the count the failure message prints. The end state is no row.
//!
//! **[`PERMANENT`] and [`EVERY_FRONT_MAY_NAME`] are what a front may name
//! forever**, each with its reason, and are counted against no bound.

mod common;
use common::{relative, repo_root, source_files};
use std::collections::BTreeMap;

/// Each front's sources.
const FRONTS: [&str; 3] = [
    "crates/snob-cli/src/",
    "crates/snob-mcp/src/",
    "apps/desktop/src/",
];

/// A way to send, a pace of its own, a browser by hand, an account opened
/// past the door, and the engine's start-up.
const NAMES: [&str; 18] = [
    ".client()",
    "client_shared",
    "IgClient",
    ".pacer()",
    "Pacer",
    "runtime::pace::",
    "cdp::",
    "App::open",
    "App::open_with",
    "owner::install",
    "owner::attended",
    "owner::finish",
    "layout::settle",
    "exe::start_as",
    "exe::start_with",
    "tls::use_trust",
    "tell_notices_to",
    "interrupt::install",
];

/// A document built by hand, counted only where a command or a tool answers.
const JSON: &str = "json!(";
const JSON_IN: [&str; 2] = [
    "crates/snob-cli/src/commands/",
    "crates/snob-mcp/src/tools/",
];

/// What a front may name forever: a path (a file, or a directory ending in
/// `/`), a name, and why.
const PERMANENT: [(&str, &str, &str); 9] = [
    (
        "apps/desktop/src/player/pace.rs",
        "Pacer",
        "the player's own frame pacer, which sends nothing",
    ),
    (
        "apps/desktop/src/backend/engine/reels.rs",
        "reels::",
        "the Reels section is the app's alone, and FEED_AND_REPORT keeps the feed out of any use case",
    ),
    (
        "apps/desktop/src/backend/engine/reels.rs",
        "like::Heart",
        "the heart of the app's feed coalesces the person's presses, which only a screen makes",
    ),
    (
        "apps/desktop/src/backend/engine/reels.rs",
        "like::send",
        "a like from the app's feed goes on its own task, so leaving the screen does not abandon it",
    ),
    (
        "apps/desktop/src/backend/engine/reels.rs",
        "platform::ffmpeg",
        "only the app plays a reel",
    ),
    (
        "crates/snob-cli/src/commands/watch/",
        "watch_config",
        "the command line's watch editor writes watch.toml, which only a person does",
    ),
    (
        "crates/snob-cli/src/cli.rs",
        "watch_config",
        "the watch editor's flags parse into watch.toml's own values",
    ),
    (
        "crates/snob-cli/src/main.rs",
        "interrupt::install",
        "the command line owns Ctrl+C for its process",
    ),
    (
        "crates/snob-mcp/src/http.rs",
        "interrupt::install",
        "the server over HTTP owns its process's signals",
    ),
];

/// What every front may name forever, and why.
const EVERY_FRONT_MAY_NAME: [(&str, &str); 3] = [
    ("platform::files", "a front writes its own files"),
    ("platform::log", "a front keeps its own log"),
    ("platform::system::sync", "a front locks its own files"),
];

/// Today's counts: a file, a name, and the most of it the file may hold.
const BOUNDS: &[(&str, &str, usize)] = &[
    ("apps/desktop/src/backend/engine/auth.rs", "App::open", 2),
    ("apps/desktop/src/backend/engine/mod.rs", "App::open", 1),
    (
        "apps/desktop/src/backend/engine/mod.rs",
        "layout::settle",
        1,
    ),
    (
        "apps/desktop/src/backend/engine/mod.rs",
        "tell_notices_to",
        1,
    ),
    ("apps/desktop/src/backend/engine/profile.rs", ".client()", 4),
    ("apps/desktop/src/backend/engine/reels.rs", ".client()", 10),
    ("apps/desktop/src/backend/engine/scans.rs", "App::open", 1),
    ("apps/desktop/src/backend/mod.rs", "runtime::pace::", 1),
    ("apps/desktop/src/front.rs", "exe::start_as", 1),
    ("apps/desktop/src/main.rs", "exe::start_with", 1),
    ("apps/desktop/src/main.rs", "owner::finish", 1),
    ("apps/desktop/src/system/native.rs", "owner::attended", 1),
    ("crates/snob-cli/src/commands/account.rs", "json!(", 2),
    ("crates/snob-cli/src/commands/changes.rs", "json!(", 4),
    ("crates/snob-cli/src/commands/common.rs", ".client()", 3),
    (
        "crates/snob-cli/src/commands/common.rs",
        "App::open_with",
        1,
    ),
    ("crates/snob-cli/src/commands/dry_run.rs", "json!(", 3),
    ("crates/snob-cli/src/commands/fetch.rs", "json!(", 1),
    ("crates/snob-cli/src/commands/follow.rs", "json!(", 1),
    ("crates/snob-cli/src/commands/highlights.rs", ".client()", 7),
    (
        "crates/snob-cli/src/commands/highlights.rs",
        "client_shared",
        2,
    ),
    ("crates/snob-cli/src/commands/highlights.rs", "json!(", 7),
    (
        "crates/snob-cli/src/commands/highlights.rs",
        "runtime::pace::",
        1,
    ),
    ("crates/snob-cli/src/commands/import.rs", "json!(", 1),
    ("crates/snob-cli/src/commands/like.rs", "json!(", 1),
    ("crates/snob-cli/src/commands/likers.rs", ".client()", 3),
    ("crates/snob-cli/src/commands/likers.rs", ".pacer()", 1),
    ("crates/snob-cli/src/commands/login.rs", "cdp::", 5),
    (
        "crates/snob-cli/src/commands/login.rs",
        "interrupt::install",
        2,
    ),
    ("crates/snob-cli/src/commands/login.rs", "json!(", 1),
    (
        "crates/snob-cli/src/commands/login.rs",
        "runtime::pace::",
        1,
    ),
    ("crates/snob-cli/src/commands/pfp.rs", ".client()", 4),
    ("crates/snob-cli/src/commands/pfp.rs", ".pacer()", 2),
    ("crates/snob-cli/src/commands/pfp.rs", "json!(", 2),
    ("crates/snob-cli/src/commands/post.rs", ".client()", 5),
    ("crates/snob-cli/src/commands/post.rs", "json!(", 4),
    ("crates/snob-cli/src/commands/posts.rs", ".client()", 4),
    ("crates/snob-cli/src/commands/posts.rs", "client_shared", 2),
    ("crates/snob-cli/src/commands/posts.rs", "json!(", 4),
    ("crates/snob-cli/src/commands/profile.rs", ".client()", 3),
    ("crates/snob-cli/src/commands/profile.rs", ".pacer()", 3),
    ("crates/snob-cli/src/commands/profile.rs", "json!(", 6),
    ("crates/snob-cli/src/commands/scan.rs", "json!(", 3),
    ("crates/snob-cli/src/commands/status.rs", "json!(", 16),
    ("crates/snob-cli/src/commands/stories.rs", ".client()", 4),
    (
        "crates/snob-cli/src/commands/stories.rs",
        "client_shared",
        1,
    ),
    ("crates/snob-cli/src/commands/stories.rs", "json!(", 2),
    (
        "crates/snob-cli/src/commands/watch/deliver.rs",
        "interrupt::install",
        1,
    ),
    ("crates/snob-cli/src/commands/watch/kept.rs", "json!(", 2),
    (
        "crates/snob-cli/src/commands/watch/scheduled.rs",
        "interrupt::install",
        2,
    ),
    (
        "crates/snob-cli/src/commands/watch/scheduled.rs",
        "owner::finish",
        1,
    ),
    (
        "crates/snob-cli/src/commands/watch/setup.rs",
        "runtime::pace::",
        1,
    ),
    ("crates/snob-cli/src/commands/whoami.rs", "IgClient", 2),
    (
        "crates/snob-cli/src/commands/whoami.rs",
        "interrupt::install",
        1,
    ),
    ("crates/snob-cli/src/commands/whoami.rs", "json!(", 4),
    ("crates/snob-cli/src/front.rs", "tell_notices_to", 1),
    ("crates/snob-cli/src/jobs/start.rs", "interrupt::install", 1),
    ("crates/snob-cli/src/main.rs", "layout::settle", 1),
    ("crates/snob-cli/src/main.rs", "owner::attended", 1),
    ("crates/snob-cli/src/main.rs", "owner::finish", 1),
    ("crates/snob-cli/src/main.rs", "owner::install", 1),
    ("crates/snob-cli/src/main.rs", "tls::use_trust", 1),
    ("crates/snob-cli/src/output/media.rs", "IgClient", 3),
    ("crates/snob-cli/src/output/posts.rs", "IgClient", 3),
    (
        "crates/snob-cli/src/ui/browser/busy.rs",
        "runtime::pace::",
        1,
    ),
    (
        "crates/snob-cli/src/ui/browser/input.rs",
        "owner::attended",
        2,
    ),
    (
        "crates/snob-cli/src/ui/browser/input.rs",
        "runtime::pace::",
        1,
    ),
    ("crates/snob-cli/src/ui/highlights.rs", ".pacer()", 6),
    ("crates/snob-cli/src/ui/highlights.rs", "IgClient", 4),
    ("crates/snob-cli/src/ui/people.rs", ".client()", 1),
    ("crates/snob-cli/src/ui/people.rs", ".pacer()", 1),
    ("crates/snob-cli/src/ui/posts.rs", ".pacer()", 8),
    ("crates/snob-cli/src/ui/posts.rs", "IgClient", 6),
    ("crates/snob-cli/src/ui/profile.rs", ".client()", 28),
    ("crates/snob-cli/src/ui/profile.rs", ".pacer()", 15),
    ("crates/snob-cli/src/ui/profile.rs", "IgClient", 2),
    ("crates/snob-cli/src/ui/profile.rs", "client_shared", 2),
    ("crates/snob-cli/src/ui/stories.rs", ".pacer()", 3),
    ("crates/snob-cli/src/ui/stories.rs", "IgClient", 5),
    ("crates/snob-cli/src/ui/tui.rs", "owner::attended", 1),
    ("crates/snob-mcp/src/front.rs", "App::open_with", 1),
    ("crates/snob-mcp/src/front.rs", "exe::start_as", 1),
    ("crates/snob-mcp/src/front.rs", "exe::start_with", 1),
    ("crates/snob-mcp/src/front.rs", "layout::settle", 1),
    ("crates/snob-mcp/src/front.rs", "owner::attended", 1),
    ("crates/snob-mcp/src/front.rs", "owner::finish", 1),
    ("crates/snob-mcp/src/front.rs", "owner::install", 1),
    ("crates/snob-mcp/src/front.rs", "runtime::pace::", 1),
    ("crates/snob-mcp/src/http.rs", "runtime::pace::", 1),
    ("crates/snob-mcp/src/lib.rs", "runtime::pace::", 3),
    ("crates/snob-mcp/src/tools/accounts.rs", "IgClient", 2),
    ("crates/snob-mcp/src/tools/accounts.rs", "json!(", 29),
    ("crates/snob-mcp/src/tools/automations.rs", "json!(", 4),
    ("crates/snob-mcp/src/tools/content.rs", ".client()", 26),
    ("crates/snob-mcp/src/tools/content.rs", ".pacer()", 1),
    ("crates/snob-mcp/src/tools/content.rs", "json!(", 38),
    ("crates/snob-mcp/src/tools/jobs.rs", "json!(", 5),
    ("crates/snob-mcp/src/tools/lists.rs", "json!(", 19),
    ("crates/snob-mcp/src/tools/mod.rs", "json!(", 10),
    ("crates/snob-mcp/src/tools/writes.rs", "json!(", 7),
];

#[test]
fn no_front_holds_more_of_a_way_to_send_than_its_bound() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = front_files(&root);
    assert!(
        files.len() > 100,
        "the walk read {} front files, so it is not reading the fronts",
        files.len()
    );
    let tests = test_modules(&files);
    let mut counts = BTreeMap::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) {
            continue;
        }
        for (held, count) in counted(name, contents) {
            counts.insert((name.clone(), held), count);
        }
    }
    let over = over_bounds(&counts, BOUNDS);
    assert!(
        over.is_empty(),
        "a front names more of a way to send than its bound:\n{}\n\n\
         Name it through the engine's door instead. Today's counts, for a seal:\n{}",
        over.join("\n"),
        table(&counts)
    );
}

#[test]
fn every_permanent_name_is_a_fronts_and_says_why() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    for (path, name, why) in PERMANENT {
        assert!(
            FRONTS.iter().any(|front| path.starts_with(front)),
            "{path} is no front's"
        );
        assert!(!name.is_empty() && !why.trim().is_empty(), "{path}: {name}");
        assert!(root.join(path).exists(), "{path} does not exist");
    }
    for (name, why) in EVERY_FRONT_MAY_NAME {
        assert!(!name.is_empty() && !why.trim().is_empty(), "{name}");
    }
}

/// Every `.rs` file of the fronts, by its name and its contents.
fn front_files(root: &std::path::Path) -> Vec<(String, String)> {
    source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            if !FRONTS.iter().any(|front| name.starts_with(front)) {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect()
}

/// How often `name`'s code names each bounded name, but where [`PERMANENT`]
/// lets it.
fn counted(name: &str, contents: &str) -> BTreeMap<&'static str, usize> {
    let mut held = BTreeMap::new();
    let json = JSON_IN.iter().any(|dir| name.starts_with(dir));
    for (_, line) in production_lines(contents) {
        for bounded in NAMES.iter().copied().chain(json.then_some(JSON)) {
            let permanent = PERMANENT
                .iter()
                .any(|(path, allowed, _)| *allowed == bounded && name.starts_with(path))
                || EVERY_FRONT_MAY_NAME
                    .iter()
                    .any(|(allowed, _)| *allowed == bounded);
            if permanent {
                continue;
            }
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

/// The counts as [`BOUNDS`] spells them.
fn table(counts: &BTreeMap<(String, &'static str), usize>) -> String {
    counts
        .iter()
        .map(|((file, name), count)| format!("    ({file:?}, {name:?}, {count}),"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// How often `line` names `name`, as a whole name: `App::open` is not
/// `App::open_with`, and `IgClient` is not `MyIgClient`.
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
fn a_way_to_send_past_its_bound_is_caught() {
    let planted = "\
use snob_engine::runtime::app::App;
// App::open_with in a comment is no call.
fn walk() {
    let app = App::open_with(front, paths, config)?;
    let client = app.client();
    let pace = snob_ig::pace::Pacer::new();
    snob_engine::browser::owner::install(&paths, start);
    snob_engine::platform::system::interrupt::install();
}
#[cfg(test)]
mod tests {
    fn helper() {
        let app = App::open(front)?;
    }
}
";
    let held = counted("crates/snob-cli/src/commands/list.rs", planted);
    assert_eq!(held.get("App::open_with"), Some(&1));
    assert_eq!(
        held.get("App::open"),
        None,
        "a test's open and a longer name are not it"
    );
    assert_eq!(held.get(".client()"), Some(&1));
    assert_eq!(held.get("Pacer"), Some(&1));
    assert_eq!(held.get("owner::install"), Some(&1));
    assert_eq!(held.get("interrupt::install"), Some(&1));

    let mut counts = BTreeMap::new();
    for (name, count) in held {
        counts.insert(
            ("crates/snob-cli/src/commands/list.rs".to_string(), name),
            count,
        );
    }
    let bounds = [
        ("crates/snob-cli/src/commands/list.rs", "App::open_with", 1),
        ("crates/snob-cli/src/commands/list.rs", ".client()", 0),
    ];
    let over = over_bounds(&counts, &bounds);
    assert!(
        over.iter()
            .any(|line| line.contains("`.client()` 1, bound 0"))
    );
    assert!(
        !over.iter().any(|line| line.contains("App::open_with")),
        "{over:?}"
    );
    assert!(
        over.iter().any(|line| line.contains("`Pacer` 1, bound 0")),
        "a name with no row is bound to none"
    );

    let in_main = counted("crates/snob-cli/src/main.rs", planted);
    assert_eq!(
        in_main.get("interrupt::install"),
        None,
        "the command line owns Ctrl+C"
    );

    let json = "    Ok(json!({ \"a\": 1 }))\n";
    assert_eq!(
        counted("crates/snob-mcp/src/tools/lists.rs", json).get(JSON),
        Some(&1)
    );
    assert_eq!(
        counted("crates/snob-mcp/src/answer.rs", json).get(JSON),
        None
    );
}

#[test]
fn a_test_module_of_a_front_is_not_counted() {
    let files = [
        (
            "crates/snob-mcp/src/tools/mod.rs".to_string(),
            "#[cfg(test)]\nmod tests;\npub mod lists;\n".to_string(),
        ),
        (
            "crates/snob-cli/src/commands/watch/once.rs".to_string(),
            "#[cfg(all(test, feature = \"testing\"))]\nmod probe;\n".to_string(),
        ),
    ];
    let tests = test_modules(&files);
    assert!(is_test_file("crates/snob-mcp/src/tools/tests.rs", &tests));
    assert!(is_test_file(
        "crates/snob-mcp/src/tools/tests/case.rs",
        &tests
    ));
    assert!(!is_test_file("crates/snob-mcp/src/tools/lists.rs", &tests));
    assert!(is_test_file(
        "crates/snob-cli/src/commands/watch/once/probe.rs",
        &tests
    ));

    let spread = "\
#[cfg(test)]
impl<T> Thing<T>
where
    T: Clone,
{
    fn f() { App::open(x); }
}
fn g() { App::open(y); }
";
    let lines = production_lines(spread);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].0, 8);
}
