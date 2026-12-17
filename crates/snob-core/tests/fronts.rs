//! A front holds no way to send and no start-up of its own: it names the
//! engine's door and its use cases (docs/engine.md, "Migration status").
//!
//! **What it checks**, reading the fronts' sources (`snob-cli`, `snob-mcp`,
//! `apps/desktop`) but their comments and their tests: each file names each
//! of [`NAMES`] at most as often as [`BOUNDS`] says, today's count, and a
//! file or a name not there not at all. A bound is an upper bound: a change
//! lowers the real count, and the bound is lowered with it to the count the
//! failure message prints. The end state is no row.
//!
//! **[`PERMANENT`] and [`EVERY_FRONT_MAY_NAME`] are what a front may name
//! forever**, each with its reason, and are counted against no bound.
//!
//! **A way to send ([`WAYS_TO_SEND`]) has no bound at all**: a front names
//! none outside [`PERMANENT`], and the engine re-exports none of them, nor
//! hands out its client or the browser's protocol, outside a test build
//! (`the_engine_reexports_values_and_never_a_way_to_send`).

mod common;
use common::{
    gated_len, is_test_file, production_lines, relative, repo_root, source_files, test_modules,
};
use std::collections::BTreeMap;

/// Each front's sources.
const FRONTS: [&str; 3] = [
    "crates/snob-cli/src/",
    "crates/snob-mcp/src/",
    "apps/desktop/src/",
];

/// A way to send, a pace of its own, a browser by hand, an account opened
/// past the door, the engine's start-up, and what a person looked at
/// (`snob_engine::looked`, the app's story viewer's alone). `foundations::pace`
/// holds the pace's numbers alone since the seal, so naming it is no longer
/// counted.
const NAMES: [&str; 20] = [
    ".client()",
    "client_shared",
    "IgClient",
    ".pacer()",
    "Pacer",
    "cdp::",
    "Acting::open",
    "Acting::open_with",
    "owner::install",
    "owner::attended",
    "owner::finish",
    "layout::settle",
    "exe::start_as",
    "exe::start_with",
    "tls::use_trust",
    "tell_notices_to",
    "interrupt::install",
    "like::Heart",
    "like::send",
    "looked::",
];

/// A client, its pacer, a browser driven by hand, or a way to reach them:
/// bound to none, and handed out by the engine only to a test build.
const WAYS_TO_SEND: [&str; 6] = [
    ".client()",
    "client_shared",
    "IgClient",
    ".pacer()",
    "Pacer",
    "cdp::",
];

/// A document built by hand, counted only where a command or a tool answers.
const JSON: &str = "json!(";
const JSON_IN: [&str; 2] = [
    "crates/snob-cli/src/commands/",
    "crates/snob-mcp/src/tools/",
];

/// What a front may name forever: a path (a file, or a directory ending in
/// `/`), a name, and why.
const PERMANENT: [(&str, &str, &str); 10] = [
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
        "apps/desktop/src/backend/engine/stories.rs",
        "looked::",
        "what the person looked at is the app's alone to say, and the layers guard keeps its pass there",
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
    (
        "crates/snob-cli/src/commands/common.rs",
        "Acting::open_with",
        1,
    ),
    (
        "crates/snob-cli/src/commands/login.rs",
        "interrupt::install",
        2,
    ),
    ("crates/snob-cli/src/commands/login.rs", "json!(", 1),
    (
        "crates/snob-cli/src/commands/watch/deliver.rs",
        "interrupt::install",
        1,
    ),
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
    ("crates/snob-cli/src/jobs/start.rs", "interrupt::install", 1),
    (
        "crates/snob-cli/src/ui/browser/input.rs",
        "owner::attended",
        2,
    ),
    ("crates/snob-cli/src/ui/tui.rs", "owner::attended", 1),
    ("crates/snob-mcp/src/tools/accounts.rs", "json!(", 8),
    ("crates/snob-mcp/src/tools/config.rs", "json!(", 3),
    ("crates/snob-mcp/src/tools/content.rs", "json!(", 17),
    ("crates/snob-mcp/src/tools/jobs.rs", "json!(", 4),
    ("crates/snob-mcp/src/tools/lists.rs", "json!(", 8),
    ("crates/snob-mcp/src/tools/mod.rs", "json!(", 10),
    ("crates/snob-mcp/src/tools/writes.rs", "json!(", 4),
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
fn no_bound_lets_a_front_hold_a_way_to_send() {
    let bounded: Vec<_> = BOUNDS
        .iter()
        .filter(|(_, name, _)| WAYS_TO_SEND.contains(name))
        .collect();
    assert!(
        bounded.is_empty(),
        "a front may hold no way to send since wave 4's seal: {bounded:?}"
    );
    for way in WAYS_TO_SEND {
        assert!(NAMES.contains(&way), "{way} is counted");
    }
}

/// What the engine re-exports a front could send with, or reach a client
/// through: the client, the CDN's client and the pacer, by whatever path.
const NEVER_REEXPORTED: [&str; 3] = ["IgClient", "CdnClient", "Pacer"];

/// The same, named only from `snob-ig`, where the names are its own: the
/// pacer's settings and a browser page to send from (the engine has a
/// document named `Page` of its own).
const NEVER_REEXPORTED_FROM_IG: [&str; 3] = ["Pace", "Page", "PageFactory"];

/// The modules of `snob-ig` whose whole re-export would hand out a way to send.
const SENDING_MODULES: [&str; 4] = [
    "snob_ig::client",
    "snob_ig::pace",
    "snob_ig::http",
    "snob_ig",
];

/// What hands out the client or the browser's protocol, which only the
/// engine and a test build may reach: `Acting`'s accessors and `browser::cdp`.
const HANDED_OUT: [&str; 4] = ["fn client(", "fn client_shared(", "fn pacer(", "mod cdp"];

#[test]
fn the_engine_reexports_values_and_never_a_way_to_send() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let mut found = Vec::new();
    let mut read = 0;
    for file in source_files(&root, &["rs"]) {
        let name = relative(&root, &file);
        if !name.starts_with("crates/snob-engine/src/") {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        read += 1;
        found.extend(ways_to_send_handed_out(&name, &contents));
    }
    assert!(read > 50, "the walk read {read} engine files");
    assert!(
        found.is_empty(),
        "the engine hands a front a way to send outside a test build:\n{}\n\n\
         Re-export values only, keep the accessor `pub(crate)`, or gate it with \
         #[cfg(any(test, feature = \"fixtures\"))] or #[cfg(feature = \"testing\")].",
        found.join("\n")
    );
}

/// The `pub use`s and `pub fn`s of `contents` a build with no test seam
/// compiles that hand out a way to send.
fn ways_to_send_handed_out(name: &str, contents: &str) -> Vec<String> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].trim_start();
        if is_a_test_build_gate(line) {
            at += gated_len(&lines[at..]);
            continue;
        }
        if line.starts_with("pub use ") {
            let end = lines[at..]
                .iter()
                .position(|l| l.trim_end().ends_with(';'))
                .map_or(lines.len(), |n| at + n + 1);
            let statement = lines[at..end].join(" ");
            if hands_out_a_way_to_send(&statement) {
                found.push(format!("{name}:{}: {}", at + 1, line.trim_end()));
            }
            at = end;
            continue;
        }
        if HANDED_OUT
            .iter()
            .any(|item| line.starts_with(&format!("pub {item}")))
        {
            found.push(format!("{name}:{}: {}", at + 1, line.trim_end()));
        }
        at += 1;
    }
    found
}

/// Whether a `pub use` statement names a way to send, or re-exports a
/// sending module of `snob-ig` whole.
fn hands_out_a_way_to_send(statement: &str) -> bool {
    let words: Vec<&str> = statement
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
        .collect();
    let from_ig = statement.contains("snob_ig::");
    if words
        .iter()
        .any(|w| NEVER_REEXPORTED.contains(w) || (from_ig && NEVER_REEXPORTED_FROM_IG.contains(w)))
    {
        return true;
    }
    let path = statement
        .trim()
        .trim_start_matches("pub use ")
        .trim_end_matches(';')
        .split(" as ")
        .next()
        .unwrap_or("")
        .trim();
    path.ends_with("::*") || SENDING_MODULES.contains(&path)
}

/// Whether `line` gates the next item for a test build: `cfg(test)`, the
/// `fixtures` feature or the `testing` seam, and not their negation.
fn is_a_test_build_gate(line: &str) -> bool {
    line.starts_with("#[cfg(")
        && !line.contains("not(")
        && (line.contains("test")
            || line.contains("feature = \"fixtures\"")
            || line.contains("feature = \"testing\""))
}

#[test]
fn a_way_to_send_handed_out_is_caught() {
    let planted = "\
pub use snob_ig::client::{Direction, IgClient, ProfileTab};
pub use snob_ig::pace::{
    ACCOUNTS_PER_PAGE, Pacer,
};
pub use snob_ig::client::page::a_client_would_use_a_page;
pub use snob_ig::pace::*;
pub use snob_ig::client;
pub(crate) use snob_ig::pace::Pacer;
impl Acting {
    pub fn client(&self) -> &IgClient {
        &self.client
    }
    pub(crate) fn client_shared(&self) -> Arc<IgClient> {
        Arc::clone(&self.client)
    }
}
#[cfg(any(test, feature = \"fixtures\"))]
pub use snob_ig::client::IgClient;
#[cfg(feature = \"testing\")]
pub mod pace {
    pub use snob_ig::pace::{CancelToken, Pacer};
}
#[cfg(not(feature = \"testing\"))]
pub use snob_ig::pace::Pace;
pub mod cdp;
#[cfg(feature = \"fixtures\")]
pub mod cdp;
#[cfg(not(feature = \"fixtures\"))]
pub(crate) mod cdp;
";
    let found = ways_to_send_handed_out("crates/snob-engine/src/foundations/ig.rs", planted);
    let lines: Vec<usize> = found
        .iter()
        .map(|f| f.split(':').nth(1).unwrap().parse().unwrap())
        .collect();
    assert_eq!(lines, [1, 2, 6, 7, 10, 24, 25], "{found:#?}");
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

/// How often `line` names `name`, as a whole name: `Acting::open` is not
/// `Acting::open_with`, and `IgClient` is not `MyIgClient`.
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

#[test]
fn a_way_to_send_past_its_bound_is_caught() {
    let planted = "\
use snob_engine::session::app::Acting;
// Acting::open_with in a comment is no call.
fn walk() {
    let app = Acting::open_with(front, paths, config)?;
    let client = app.client();
    let pace = snob_ig::pace::Pacer::new();
    snob_engine::browser::owner::install(&paths, start);
    snob_engine::platform::system::interrupt::install();
}
#[cfg(test)]
mod tests {
    fn helper() {
        let app = Acting::open(front)?;
    }
}
";
    let held = counted("crates/snob-cli/src/commands/list.rs", planted);
    assert_eq!(held.get("Acting::open_with"), Some(&1));
    assert_eq!(
        held.get("Acting::open"),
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
        (
            "crates/snob-cli/src/commands/list.rs",
            "Acting::open_with",
            1,
        ),
        ("crates/snob-cli/src/commands/list.rs", ".client()", 0),
    ];
    let over = over_bounds(&counts, &bounds);
    assert!(
        over.iter()
            .any(|line| line.contains("`.client()` 1, bound 0"))
    );
    assert!(
        !over.iter().any(|line| line.contains("Acting::open_with")),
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

    let like = "let _ = like::send(&app, press).await;\nlet _: like::Heart;\n";
    let in_elsewhere = counted("apps/desktop/src/backend/engine/profile.rs", like);
    assert_eq!(in_elsewhere.get("like::send"), Some(&1));
    assert_eq!(in_elsewhere.get("like::Heart"), Some(&1));
    let in_reels = counted("apps/desktop/src/backend/engine/reels.rs", like);
    assert_eq!(in_reels.get("like::send"), None);
    assert_eq!(in_reels.get("like::Heart"), None);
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
    fn f() { Acting::open(x); }
}
fn g() { Acting::open(y); }
";
    let lines = production_lines(spread);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].0, 8);
}
