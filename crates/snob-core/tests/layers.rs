//! The crates depend on each other one way:
//! `snob-core <- snob-ig <- snob-engine <- snob-mcp <- snob-cli`.
//!
//! **What it checks**, reading the manifests: `snob-engine` depends on no
//! crate that draws on or reads from a terminal, nor on `snob-mcp` or
//! `snob-cli`, so an app can link it in process; `snob-mcp` does not depend on
//! `snob-cli`; and `snob-ig` does not depend on `snob-engine`, `snob-mcp`,
//! `snob-cli`, `rusqlite` or `keyring-core`. A dependency is one of
//! `[dependencies]`, `[build-dependencies]` or a target's, and a
//! dev-dependency is held to the same: no test points up either.
//!
//! **And the fronts (`snob-cli`, `snob-mcp`, `apps/desktop`) depend only on
//! `snob-engine` and `snob-core`**: never on `snob-store`, `snob-ig`,
//! `rusqlite`, or `keyring-core`, in `[dependencies]` or `[dev-dependencies]`
//! ([`FORBIDDEN_IN_FRONTS`]), and never on `reqwest` in `[dependencies]` or
//! `[build-dependencies]` ([`FORBIDDEN_IN_FRONT_BUILDS`]; `[dev-dependencies]`
//! may use `reqwest` for loopback HTTP tests).
//!
//! **And the fake Instagram stays out of what ships**: `snob-fake-ig`
//! (`testing/fake-ig`) depends on nothing above `snob-ig`, and every crate
//! that names it does so under `[dev-dependencies]`; so does every crate that
//! names `snob-test-features` (`testing/test-features`), the features a test
//! build gives its dependencies. The desktop app
//! (`apps/desktop`, a workspace of its own) is held to the engine's rule and to
//! that one, and its version is 0.0.0 (not shipped) or the workspace's: the
//! desktop edition's two binaries are one version
//! (`snob_engine::platform::update::edition`), and `release.yml` ships the app
//! only when it says the tag's.
//!
//! **And inside the engine, the parts that others stand on name nothing
//! above them**, reading its sources ([`ENGINE_MAY_NAME`],
//! [`ENGINE_NAMED_ONLY_BY`]): a `crate::<part>` anywhere in a part's files
//! but a comment and its tests. So private storage, operating system
//! plumbing, the browser, the lists and the monitor can each be changed with
//! the rest closed.
//!
//! **And the Reels section's feed is the app's alone** ([`FEED_AND_REPORT`]):
//! the command line, the MCP server and the engine but the section and its
//! browser (the monitor and the automations among them) name nothing of
//! it, so nothing of theirs can name a reel as shown.
//!
//! **And the app crosses and filters no list of its own** ([`APP_NEVER_NAMES`]):
//! a scan's sets and subfilters are the engine's (`Scanned::set`,
//! `Scanned::tallies`), which it only asks for.

mod common;
use common::{relative, repo_root, source_files};

/// The crates that draw on or read from a terminal.
const TERMINAL: [&str; 6] = [
    "clap",
    "console",
    "indicatif",
    "ratatui",
    "crossterm",
    "dialoguer",
];

/// The dependencies a manifest names, by section kind: the build's
/// (`dependencies`, `build-dependencies`, a target's) and the tests'.
#[derive(Debug, Default, PartialEq, Eq)]
struct Named {
    build: Vec<String>,
    dev: Vec<String>,
}

fn named_in(manifest: &str) -> Named {
    #[derive(Clone, Copy)]
    enum Section {
        Build,
        Dev,
        Other,
    }
    let mut named = Named::default();
    let mut section = Section::Other;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            let header = header.trim_end_matches(']');
            let last = header.rsplit('.').next().unwrap_or(header);
            section = match last {
                "dependencies" | "build-dependencies" => Section::Build,
                "dev-dependencies" => Section::Dev,
                _ => Section::Other,
            };
            continue;
        }
        let Some(name) = line
            .split(['=', '.', ' '])
            .next()
            .map(|name| name.trim_matches('"'))
            .filter(|name| {
                line.contains('=')
                    && !name.is_empty()
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            })
        else {
            continue;
        };
        match section {
            Section::Build => named.build.push(name.to_string()),
            Section::Dev => named.dev.push(name.to_string()),
            Section::Other => {}
        }
    }
    named
}

fn manifest_at(root: &std::path::Path, relative: &str) -> Named {
    let path = root.join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("could not read {}: {e}", path.display()));
    named_in(&text)
}

fn manifest_of(root: &std::path::Path, krate: &str) -> Named {
    manifest_at(root, &format!("crates/{krate}/Cargo.toml"))
}

/// Crates that no front (`snob-cli`, `snob-mcp`, `apps/desktop`) may name
/// in `[dependencies]`, `[build-dependencies]`, or `[dev-dependencies]`:
/// storage, Instagram protocol, SQLite, and keyring access live solely inside
/// `snob-engine` and below.
const FORBIDDEN_IN_FRONTS: [&str; 4] = ["snob-store", "snob-ig", "rusqlite", "keyring-core"];

/// Crates that no front may name in `[dependencies]` or `[build-dependencies]`
/// (permitted in `[dev-dependencies]` of `snob-cli` / `snob-mcp` for loopback
/// HTTP tests).
const FORBIDDEN_IN_FRONT_BUILDS: [&str; 1] = ["reqwest"];

/// What a front manifest (`snob-cli`, `snob-mcp`, `the desktop app`) breaks
/// by naming storage, protocol, SQLite, HTTP, or keyring crates directly.
fn front_broken(front: &str, named: &Named) -> Vec<String> {
    let mut broken = Vec::new();
    for name in named.build.iter().chain(&named.dev) {
        if FORBIDDEN_IN_FRONTS.contains(&name.as_str()) {
            broken.push(format!("{front} depends on {name}"));
        }
    }
    for name in &named.build {
        if FORBIDDEN_IN_FRONT_BUILDS.contains(&name.as_str()) {
            broken.push(format!("{front} depends on {name}"));
        }
    }
    broken
}

/// What a manifest breaks of the layering, as sentences.
fn broken(engine: &Named, mcp: &Named, ig: &Named) -> Vec<String> {
    let mut broken = Vec::new();
    for name in engine.build.iter().chain(&engine.dev) {
        if TERMINAL.contains(&name.as_str()) {
            broken.push(format!("snob-engine depends on {name}, a terminal crate"));
        }
        if name == "snob-mcp" || name == "snob-cli" || name == "snob-store" {
            broken.push(format!("snob-engine depends on {name}"));
        }
    }
    if mcp
        .build
        .iter()
        .chain(&mcp.dev)
        .any(|name| name == "snob-cli")
    {
        broken.push("snob-mcp depends on snob-cli".to_string());
    }
    for name in ig.build.iter().chain(&ig.dev) {
        if matches!(
            name.as_str(),
            "snob-engine" | "snob-mcp" | "snob-cli" | "snob-store" | "rusqlite" | "keyring-core"
        ) {
            broken.push(format!("snob-ig depends on {name}"));
        }
    }
    broken
}

#[test]
fn the_crates_depend_on_each_other_one_way() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let broken = broken(
        &manifest_of(&root, "snob-engine"),
        &manifest_of(&root, "snob-mcp"),
        &manifest_of(&root, "snob-ig"),
    );
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

#[test]
fn fronts_depend_only_on_the_engine_not_storage_or_protocol() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let mut broken = Vec::new();
    broken.extend(front_broken("snob-cli", &manifest_of(&root, "snob-cli")));
    broken.extend(front_broken("snob-mcp", &manifest_of(&root, "snob-mcp")));
    if let Ok(text) = std::fs::read_to_string(root.join("apps/desktop/Cargo.toml")) {
        broken.extend(front_broken("the desktop app", &named_in(&text)));
    }
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

const FAKE: &str = "snob-fake-ig";

/// The features every test build gives its dependencies
/// (`testing/test-features`): a build that named it would ship them.
const TEST_FEATURES: &str = "snob-test-features";

/// The crates of snob above `snob-ig`: what the fake may not depend on.
const ABOVE_IG: [&str; 3] = ["snob-engine", "snob-mcp", "snob-cli"];

/// What the fake's own manifest breaks, and what a crate naming it breaks.
fn fake_broken(fake: &Named, others: &[(&str, &Named)]) -> Vec<String> {
    let mut broken = Vec::new();
    for name in fake.build.iter().chain(&fake.dev) {
        if ABOVE_IG.contains(&name.as_str()) {
            broken.push(format!("{FAKE} depends on {name}"));
        }
    }
    for name in &fake.build {
        if name == TEST_FEATURES {
            broken.push(format!("{FAKE} links {TEST_FEATURES} outside its tests"));
        }
    }
    for (krate, named) in others {
        for only in [FAKE, TEST_FEATURES] {
            if named.build.iter().any(|name| name == only) {
                broken.push(format!("{krate} links {only} outside its tests"));
            }
        }
    }
    broken
}

/// What the desktop app's manifest breaks: the engine's rule, and no
/// `snob-mcp` or `snob-cli`, which it starts as a program instead.
fn app_broken(app: &Named) -> Vec<String> {
    let mut broken = Vec::new();
    for name in app.build.iter().chain(&app.dev) {
        if TERMINAL.contains(&name.as_str()) {
            broken.push(format!(
                "the desktop app depends on {name}, a terminal crate"
            ));
        }
        if name == "snob-mcp" || name == "snob-cli" {
            broken.push(format!("the desktop app depends on {name}"));
        }
    }
    broken
}

#[test]
fn the_fake_instagram_is_linked_by_tests_only() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let crates = [
        "snob-core",
        "snob-ig",
        "snob-engine",
        "snob-mcp",
        "snob-cli",
    ];
    let named: Vec<Named> = crates.iter().map(|k| manifest_of(&root, k)).collect();
    let mut others: Vec<(&str, &Named)> = crates.iter().copied().zip(&named).collect();
    let app = std::fs::read_to_string(root.join("apps/desktop/Cargo.toml"))
        .ok()
        .map(|text| named_in(&text));
    let mut broken = Vec::new();
    if let Some(app) = &app {
        others.push(("the desktop app", app));
        broken.extend(app_broken(app));
    }
    broken.extend(fake_broken(
        &manifest_at(&root, "testing/fake-ig/Cargo.toml"),
        &others,
    ));
    assert!(broken.is_empty(), "{}", broken.join("\n"));
}

/// The first `version = "..."` of a manifest.
fn version_in(manifest: &str) -> Option<&str> {
    manifest
        .lines()
        .find_map(|line| line.trim().strip_prefix("version = \""))
        .and_then(|rest| rest.split('"').next())
}

#[test]
fn the_app_is_unshipped_or_the_version_of_the_command_line() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let Ok(app) = std::fs::read_to_string(root.join("apps/desktop/Cargo.toml")) else {
        return;
    };
    let workspace = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    let (app, workspace) = (version_in(&app), version_in(&workspace));
    assert!(workspace.is_some());
    assert!(
        app == Some("0.0.0") || app == workspace,
        "apps/desktop/Cargo.toml says {app:?}; it is 0.0.0 or {workspace:?}"
    );
}

#[test]
fn a_fake_linked_into_a_build_is_caught() {
    let of = |build: &[&str], dev: &[&str]| Named {
        build: build.iter().map(|s| s.to_string()).collect(),
        dev: dev.iter().map(|s| s.to_string()).collect(),
    };
    let fake = of(&["snob-core", "snob-ig", "wiremock"], &[]);
    let tested = of(&["snob-ig"], &[FAKE]);
    assert!(fake_broken(&fake, &[("snob-cli", &tested)]).is_empty());

    let linked = of(&[FAKE], &[]);
    assert_eq!(
        fake_broken(&fake, &[("snob-cli", &linked)]),
        ["snob-cli links snob-fake-ig outside its tests"]
    );
    assert_eq!(
        fake_broken(&of(&["snob-engine"], &[]), &[]),
        ["snob-fake-ig depends on snob-engine"]
    );
    let tested = of(&["snob-ig"], &[FAKE, TEST_FEATURES]);
    assert!(fake_broken(&of(&[], &[TEST_FEATURES]), &[("snob-cli", &tested)]).is_empty());
    assert_eq!(
        fake_broken(
            &of(&[TEST_FEATURES], &[]),
            &[("snob-engine", &of(&[TEST_FEATURES], &[]))]
        ),
        [
            "snob-fake-ig links snob-test-features outside its tests",
            "snob-engine links snob-test-features outside its tests"
        ]
    );

    assert!(app_broken(&of(&["snob-engine", "gpui-kit"], &[FAKE])).is_empty());
    assert_eq!(
        app_broken(&of(&["snob-cli"], &["ratatui"])),
        [
            "the desktop app depends on snob-cli",
            "the desktop app depends on ratatui, a terminal crate"
        ]
    );
}

#[test]
fn a_front_naming_storage_or_protocol_is_caught() {
    let of = |build: &[&str], dev: &[&str]| Named {
        build: build.iter().map(|s| s.to_string()).collect(),
        dev: dev.iter().map(|s| s.to_string()).collect(),
    };
    assert!(
        front_broken(
            "snob-cli",
            &of(&["snob-engine", "snob-core"], &["tempfile", "reqwest"])
        )
        .is_empty()
    );
    for forbidden in FORBIDDEN_IN_FRONTS {
        assert_eq!(
            front_broken("snob-cli", &of(&[forbidden], &[])),
            [format!("snob-cli depends on {forbidden}")]
        );
        assert_eq!(
            front_broken("snob-mcp", &of(&[], &[forbidden])),
            [format!("snob-mcp depends on {forbidden}")]
        );
        assert_eq!(
            front_broken("the desktop app", &of(&[forbidden], &[])),
            [format!("the desktop app depends on {forbidden}")]
        );
    }
    for forbidden in FORBIDDEN_IN_FRONT_BUILDS {
        assert_eq!(
            front_broken("snob-cli", &of(&[forbidden], &[])),
            [format!("snob-cli depends on {forbidden}")]
        );
        assert_eq!(
            front_broken("snob-mcp", &of(&[forbidden], &[])),
            [format!("snob-mcp depends on {forbidden}")]
        );
        assert_eq!(
            front_broken("the desktop app", &of(&[forbidden], &[])),
            [format!("the desktop app depends on {forbidden}")]
        );
        assert!(front_broken("snob-cli", &of(&[], &[forbidden])).is_empty());
        assert!(front_broken("snob-mcp", &of(&[], &[forbidden])).is_empty());
    }
}

/// Where the engine's parts are: files or directories of `src/`.
const ENGINE_SRC: &str = "crates/snob-engine/src/";

/// What a part of the engine may name of the rest of it, for the parts held
/// to a list. A part not listed is held to [`ENGINE_NAMED_ONLY_BY`] alone.
const ENGINE_MAY_NAME: [(&str, &[&str]); 15] = [
    // Private storage stands on nothing else in the engine.
    ("store", &[]),
    // What snob records of its own use: its file, the system, and how a
    // failure is read. Never a use case, a write or the feed: what is
    // recorded is handed to it, and the panic hook, `log::failed` and the
    // processes with no engine record through it.
    (
        "telemetry",
        &["store", "platform::system", "foundations::exit"],
    ),
    // What the engine is handed, and what it answers with, stand on nothing.
    ("foundations::host", &[]),
    ("foundations::exit", &[]),
    // What a run knows of itself and of a list, as data.
    ("foundations::facts", &[]),
    // Operating system plumbing, files, ffmpeg, logging, and updates.
    ("platform::system", &["foundations::host", "store"]),
    ("platform::files", &["foundations::host"]),
    // Recording which ffmpeg was found, and when one failed.
    ("platform::ffmpeg", &["platform::system", "telemetry"]),
    ("platform::log", &["platform::system", "store", "telemetry"]),
    (
        "platform::update",
        &[
            "platform::files",
            "platform::system",
            "foundations::exit",
            "foundations::host",
            "store",
            // What came of a check, a download and an update.
            "telemetry",
        ],
    ),
    // The words: of what a run knows and stored write/claim facts, never of
    // the run itself, a list, a post, the monitor, the browser or an
    // automation.
    (
        "foundations::sentences",
        &["foundations::exit", "foundations::facts", "store"],
    ),
    // The browser: the system, storage and what it says, and what it records
    // of itself (found, started, lost, pushed back).
    (
        "browser",
        &[
            "platform::system",
            "foundations::host",
            "foundations::sentences",
            "store",
            "telemetry",
        ],
    ),
    // The lists: never the monitor, an automation, a post, media or a profile.
    (
        "actions::lists",
        &[
            "actions::history",
            "platform::system",
            "session::app",
            "foundations::exit",
            "foundations::facts",
            "foundations::host",
            "foundations::sentences",
            "store",
        ],
    ),
    // Stories and the files a download keeps: never a post.
    (
        "actions::media",
        &[
            "platform::ffmpeg",
            "platform::files",
            "session::app",
            "foundations::exit",
            "foundations::host",
            "foundations::sentences",
            "store",
        ],
    ),
    // The door: the process-wide state a host opens the engine with, and an
    // account it acts as. Never an action, a use case or the monitor.
    (
        "engine",
        &[
            "browser",
            "platform::system",
            "session::account",
            "session::app",
            "session::budget",
            "foundations::exit",
            "foundations::facts",
            "foundations::host",
            "local::layout",
            // The development flags, read at the open and kept as a value.
            "local::flags",
            "agents::mcp_acts",
            "foundations::sentences",
            "foundations::tls",
            "store",
            "telemetry",
        ],
    ),
];

/// The parts only these others may name: the use cases are the fronts'
/// alone, the door is the use cases' and the pass's (`looked`), the monitor is a front's and the
/// automations', an automation is a front's and its use cases', and so is
/// the Reels section's feed, the app's alone
/// ([`the_feed_and_the_report_are_the_apps_alone`]), a reel's like, a
/// post's like, save and repost, and a follow or an unfollow.
const ENGINE_NAMED_ONLY_BY: [(&str, &[&str]); 11] = [
    // Everything a front calls: nothing in the engine stands on it.
    ("api", &[]),
    // The door: no part of the engine below it reaches back up to it.
    ("engine", &["api", "looked"]),
    ("automation::monitor", &["automation::automations"]),
    ("automation::automations", &["api"]),
    ("reels", &[]),
    // What the app's person looked at: the app's alone, never a use case's
    // (`nothing_but_the_app_says_what_was_looked_at`).
    ("looked", &[]),
    // A reel's like: no schedule, monitor or automation ever likes.
    ("actions::writes::like", &["api"]),
    // A post's like, save and repost, pressed in the home feed: the same.
    ("actions::writes::post", &["api"]),
    // A story's like, pressed in its viewer: the same.
    ("actions::writes::story", &["api"]),
    // A follow or an unfollow: no schedule, monitor or automation ever
    // follows. The likes and the save share its gate (`write_gate`,
    // `refuse_no_csrf`).
    (
        "actions::writes::follow",
        &[
            "actions::writes::like",
            "actions::writes::post",
            "actions::writes::story",
            "api",
        ],
    ),
    ("actions::writes", &["api"]),
];

/// Whether `part` is the writes or one of them (`actions::writes::<item>`).
fn is_a_write(part: &str) -> bool {
    part == "actions::writes" || part.starts_with("actions::writes::")
}

/// Maps module segments under `crates/snob-engine/src/` to their canonical
/// layering part.
fn canonical_part(segments: &[&str]) -> Option<String> {
    let first = *segments.first()?;
    if first == "lib" {
        return None;
    }
    Some(match first {
        "store" | "browser" | "reels" | "sandbox" => first.to_string(),
        "platform" | "automation" | "foundations" | "session" | "accounts" | "local" | "agents" => {
            match segments.get(1) {
                Some(second) => format!("{first}::{second}"),
                None => first.to_string(),
            }
        }
        "actions" => match (segments.get(1), segments.get(2)) {
            (Some(&"writes"), Some(third)) => format!("actions::writes::{third}"),
            (Some(second), _) => format!("actions::{second}"),
            (None, _) => "actions".to_string(),
        },
        other => other.to_string(),
    })
}

/// The part of the engine a source file is of, by its path from the
/// repository's root; `None` for `lib.rs`, for a file of another crate, and
/// for a module's tests moved out of it (`tests.rs`, and what is under a
/// `tests/` beside it), which are test code as an inline `mod tests` is.
fn engine_part(file: &str) -> Option<String> {
    let inside = file.strip_prefix(ENGINE_SRC)?;
    let mut segments: Vec<&str> = inside.split('/').collect();
    if segments
        .iter()
        .any(|segment| *segment == "tests.rs" || *segment == "tests")
    {
        return None;
    }
    let last = segments.last_mut()?;
    *last = last.strip_suffix(".rs")?;
    if segments.len() > 1 && *segments.last()? == "mod" {
        segments.pop();
    }
    canonical_part(&segments)
}

/// Expands one `crate::` path or brace group into full `::`-joined paths
/// without the leading `crate::`.
fn expand_crate_paths(text: &str) -> Vec<String> {
    fn parse_group(text: &str) -> Vec<String> {
        let mut items = Vec::new();
        let (mut depth, mut start, mut closed) = (0usize, 0usize, false);
        for (at, c) in text.char_indices() {
            match c {
                '{' => depth += 1,
                '}' if depth == 0 => {
                    items.push(&text[start..at]);
                    closed = true;
                    break;
                }
                '}' => depth -= 1,
                ',' if depth == 0 => {
                    items.push(&text[start..at]);
                    start = at + 1;
                }
                _ => {}
            }
        }
        if !closed {
            items.push(&text[start..]);
        }
        items
            .into_iter()
            .map(str::trim)
            .filter(|entry| !entry.is_empty())
            .flat_map(expand_crate_paths)
            .collect()
    }

    let text = text.trim_start();
    if let Some(group) = text.strip_prefix('{') {
        return parse_group(group);
    }
    let seg: String = text
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    if seg.is_empty() {
        return Vec::new();
    }
    let rest = text[seg.len()..].trim_start();
    if let Some(after) = rest.strip_prefix("::") {
        let sub = expand_crate_paths(after);
        if sub.is_empty() {
            return vec![seg];
        }
        return sub
            .into_iter()
            .map(|tail| {
                if tail == "self" {
                    seg.clone()
                } else {
                    format!("{seg}::{tail}")
                }
            })
            .collect();
    }
    vec![seg]
}

/// The parts a source names as `crate::<part>` or in a group,
/// `crate::{<part>, <part>::{...}}` however it is wrapped, outside its
/// comments and above its tests (`mod tests {` at the margin, where docs/testing.md,
/// "Tests", keeps them).
fn parts_named(source: &str) -> Vec<String> {
    let code: String = source
        .lines()
        .take_while(|line| *line != "mod tests {")
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut named = Vec::new();
    let mut rest = code.as_str();
    while let Some(at) = rest.find("crate::") {
        let before = rest[..at].chars().next_back();
        let after = &rest[at + "crate::".len()..];
        rest = after;
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue; // another crate's name ending in "crate"
        }
        let mut expr_parts = Vec::new();
        for path in expand_crate_paths(after) {
            let segs: Vec<&str> = path.split("::").collect();
            if let Some(part) = canonical_part(&segs)
                && !expr_parts.contains(&part)
            {
                expr_parts.push(part);
            }
        }
        named.extend(expr_parts);
    }
    named
}

/// What the engine's sources break of its own layering, as sentences:
/// `named` is each file's part and the parts it names.
fn engine_broken(named: &[(String, Vec<String>)]) -> Vec<String> {
    let mut broken = Vec::new();
    for (part, names) in named {
        let may = ENGINE_MAY_NAME
            .iter()
            .find(|(held, _)| held == part)
            .map(|(_, may)| *may);
        for name in names.iter().filter(|name| *name != part) {
            if may.is_some_and(|may| !may.contains(&name.as_str())) {
                broken.push(format!("{part} names crate::{name}, which it stands under"));
            }
            // A write of the engine's without a row of its own is held as
            // the writes are: named by the use cases and by the writes.
            let only = ENGINE_NAMED_ONLY_BY
                .iter()
                .find(|(kept, _)| kept == name)
                .map(|(_, only)| *only)
                .or_else(|| (is_a_write(name) && !is_a_write(part)).then_some(&["api"][..]));
            if let Some(only) = only.filter(|only| !only.contains(&part.as_str())) {
                let whose = match only {
                    [] => "no part of the engine".to_string(),
                    only => format!("only {}", only.join(" and ")),
                };
                broken.push(format!(
                    "{part} names crate::{name}, which {whose} may name"
                ));
            }
        }
    }
    broken.extend(reached_through(named));
    broken.sort();
    broken.dedup();
    broken
}

/// What a part held to parts that are themselves held reaches through the
/// names of those it names: only held parts, and never itself. So a part
/// low enough to be held cannot stand on the run or a list by way of one it
/// may name (`browser`, through `sentences`, on `app`).
fn reached_through(named: &[(String, Vec<String>)]) -> Vec<String> {
    let held = |part: &str| ENGINE_MAY_NAME.iter().any(|(held, _)| *held == part);
    let names_of = |part: &str| -> Vec<&str> {
        named
            .iter()
            .filter(|(of, _)| of == part)
            .flat_map(|(_, names)| names.iter().map(String::as_str))
            .filter(|name| *name != part)
            .collect()
    };
    let mut broken = Vec::new();
    for (part, may) in ENGINE_MAY_NAME {
        if !may.iter().all(|name| held(name)) {
            continue;
        }
        // What it names itself is held by its list; what those name is not.
        let mut seen: Vec<&str> = names_of(part);
        let mut next: Vec<&str> = seen
            .iter()
            .filter(|name| held(name))
            .flat_map(|name| names_of(name))
            .collect();
        while let Some(name) = next.pop() {
            if seen.contains(&name) {
                continue;
            }
            seen.push(name);
            if name == part {
                broken.push(format!("{part} reaches itself through what it names"));
            } else if !held(name) {
                broken.push(format!(
                    "{part} reaches crate::{name} through what it names, which it stands under"
                ));
            } else {
                next.extend(names_of(name));
            }
        }
    }
    broken
}

#[test]
fn the_parts_of_the_engine_name_nothing_above_them() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let named: Vec<(String, Vec<String>)> = source_files(&root, &["rs"])
        .iter()
        .filter_map(|file| {
            let part = engine_part(&relative(&root, file))?;
            let source = std::fs::read_to_string(file).ok()?;
            Some((part, parts_named(&source)))
        })
        .collect();
    // Every part held to a list is there to be read: a renamed one would
    // otherwise pass by being absent.
    for held in ENGINE_MAY_NAME
        .iter()
        .chain(&ENGINE_NAMED_ONLY_BY)
        .map(|(part, _)| *part)
    {
        assert!(
            named.iter().any(|(part, _)| part == held),
            "no file of the engine's {held} was read"
        );
    }
    let broken = engine_broken(&named);
    assert!(
        broken.is_empty(),
        "{}\n(the parts and what each may name are in this file)",
        broken.join("\n")
    );
}

/// What only the app's Reels section reaches: the engine's part holding the
/// feed, the feed itself and its token of a reel shown, the builders of a
/// page of the feed and of a play report, the token they are built from,
/// and the report itself: its kind, its path, a play start and its id.
/// The list of reels shown is named here through its
/// constant's name, `crates/snob-core/tests/no_seen.rs` holding its spelling
/// to one line.
///
/// **And a reel's comments as the reels surface reads them**: their four
/// calls, their builders, their asks and their readers. They go from the
/// reels tab, from the address of a reel its pages served, so they are no
/// front's to send otherwise; `snob post` and `snob_post` read a post's
/// comments, a reel's included, through the REST reads.
const FEED_AND_REPORT: [&str; 31] = [
    "snob_engine::reels",
    "reels::",
    "Feed",
    "make_current",
    "clips_page",
    "ClipsHome",
    "ClipsHomePage",
    "web::SEEN_REELS",
    "ServedReel",
    "ShownReel",
    "reels::played",
    "web::played",
    "Ask::Played",
    "ReelsAsk",
    "UNIFIED_CVC",
    "graphql::Report",
    "Report::Play",
    "PlayStart",
    "PlayStarted",
    "PlayId",
    "ReelCommentsHeader",
    "ReelComments",
    "ReelCommentsPage",
    "ReelReplies",
    "reel_comments_header",
    "reel_comments",
    "reel_comments_after",
    "reel_replies",
    "CommentsAsk",
    "CommentsRead",
    "model::comments",
];

/// Where nothing of the feed may be named: the command line, the MCP
/// server, and the engine but the section itself and the browser that
/// answers its calls ([`FEED_IN_THE_ENGINE`]), so the monitor, the
/// automations, the lists and the posts reach it neither through `reels`
/// nor past it, straight to `snob_ig`. Each is read: a renamed tree is not
/// passed by being absent.
const NO_FEED_IN: [&str; 5] = [
    "crates/snob-cli/",
    "crates/snob-mcp/",
    "crates/snob-engine/src/automation/monitor/",
    "crates/snob-engine/src/automation/automations/",
    ENGINE_SRC,
];

/// The engine's parts that name the feed: the section, the browser that
/// sends its calls from the reels tab, and what the app's story viewer
/// reports of a video it played (a play start and its id).
const FEED_IN_THE_ENGINE: [&str; 3] = ["reels/", "browser/", "looked/"];

/// Whether `file`, by its path from the repository's root, must name
/// nothing of the feed.
fn kept_from_the_feed(file: &str) -> bool {
    match file.strip_prefix(ENGINE_SRC) {
        Some(inside) => !FEED_IN_THE_ENGINE
            .iter()
            .any(|part| inside.starts_with(part)),
        None => NO_FEED_IN.iter().any(|tree| file.starts_with(tree)),
    }
}

/// Each name of [`FEED_AND_REPORT`] in `source` outside a comment, with its
/// line: a whole name, so `FeedbackRequired` and `Reels::` are not one.
fn feed_named_in(source: &str) -> Vec<(usize, &'static str)> {
    names_in(source, &FEED_AND_REPORT)
}

/// Each of `list` in `source` outside a comment, with its line, as
/// [`feed_named_in`] reads them.
fn names_in(source: &str, list: &'static [&'static str]) -> Vec<(usize, &'static str)> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let names = |line: &str, name: &str| {
        line.match_indices(name).any(|(at, _)| {
            let before = line[..at].chars().next_back();
            let after = line[at + name.len()..].chars().next();
            !before.is_some_and(part) && (name.ends_with(':') || !after.is_some_and(part))
        })
    };
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .flat_map(|(at, line)| {
            list.iter()
                .copied()
                .filter(move |name| names(line, name))
                .map(move |name| (at + 1, name))
        })
        .collect()
}

#[test]
fn the_feed_and_the_report_are_the_apps_alone() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let mut read = [0; NO_FEED_IN.len()];
    let mut broken = Vec::new();
    for file in source_files(&root, &["rs"]) {
        let name = relative(&root, &file);
        if !kept_from_the_feed(&name) {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        for (tree, read) in NO_FEED_IN.iter().zip(read.iter_mut()) {
            if name.starts_with(tree) {
                *read += 1;
            }
        }
        for (line, feed) in feed_named_in(&source) {
            broken.push(format!("{name}:{line} names {feed}"));
        }
    }
    for (tree, read) in NO_FEED_IN.iter().zip(read) {
        assert!(read > 0, "no file of {tree} was read");
    }
    assert!(
        broken.is_empty(),
        "{}\n(the Reels section's feed and its play report are the desktop app's alone)",
        broken.join("\n")
    );
}

/// The lists, the posts, the app's own run and the monitor are read for
/// the feed's names as the fronts are; the section, the browser that sends
/// its calls, the desktop app and the crates under the engine are not.
#[test]
fn the_feed_is_kept_out_of_the_engine_but_the_section_and_its_browser() {
    for kept in [
        "crates/snob-engine/src/actions/posts/mod.rs",
        "crates/snob-engine/src/actions/lists/walk.rs",
        "crates/snob-engine/src/session/app.rs",
        "crates/snob-engine/src/automation/monitor/tick.rs",
        "crates/snob-engine/src/automation/automations/read.rs",
        "crates/snob-cli/src/commands/post.rs",
        "crates/snob-mcp/src/tools.rs",
    ] {
        assert!(kept_from_the_feed(kept), "{kept}");
    }
    for free in [
        "crates/snob-engine/src/reels/feed.rs",
        "crates/snob-engine/src/browser/headless/answer.rs",
        "crates/snob-engine/src/looked/mod.rs",
        "apps/desktop/src/main.rs",
        "crates/snob-ig/src/web/reels.rs",
        "testing/fake-ig/src/clips.rs",
    ] {
        assert!(!kept_from_the_feed(free), "{free}");
    }
}

#[test]
fn a_name_of_the_feed_in_a_front_is_caught_and_a_comment_is_not() {
    let source = "\
// snob_engine::reels::Feed in a comment
use snob_engine::reels::{Feed, ShownReel};
let error = IgError::FeedbackRequired;
let tab = ProfileTab::Reels;
let page = client.clips_page(&after, &shown, from).await?;
    /// make_current in a doc
let shown = feed.make_current(at);
let ask = Ask::Played(report);
client.report(Report::Play, reel, PlayStart { muted, start_ms, played_ms }, play, from).await?;
let url = base.join(snob_ig::web::UNIFIED_CVC)?;
let reports = [snob_ig::graphql::Report::ALL];
fn sent(play: PlayStarted, id: PlayId) {}
let report = Report::of(&run);
let page = client.reel_comments(reel, None, from).await?;
use snob_ig::model::comments::CommentsPage;
let thread = posts::comments::replies(post, ReelRepliesShown);
";
    assert_eq!(
        feed_named_in(source),
        [
            (2, "snob_engine::reels"),
            (2, "reels::"),
            (2, "Feed"),
            (2, "ShownReel"),
            (5, "clips_page"),
            (7, "make_current"),
            (8, "Ask::Played"),
            (9, "Report::Play"),
            (9, "PlayStart"),
            (10, "UNIFIED_CVC"),
            (11, "graphql::Report"),
            (12, "PlayStarted"),
            (12, "PlayId"),
            (14, "reel_comments"),
            (15, "model::comments"),
        ]
    );
}

/// What crosses or filters a list, which only the engine names.
const APP_NEVER_NAMES: [&str; 6] = [
    "Crossing::of",
    "sets::difference",
    "sets::intersection",
    "cross::counts",
    "Filter::",
    "filters::Filter",
];

/// Each name of [`APP_NEVER_NAMES`] in `source` outside a comment, with its
/// line.
fn crossed_in_the_app(source: &str) -> Vec<(usize, &'static str)> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| !line.trim_start().starts_with("//"))
        .flat_map(|(at, line)| {
            APP_NEVER_NAMES
                .into_iter()
                .filter(move |name| line.contains(name))
                .map(move |name| (at + 1, name))
        })
        .collect()
}

#[test]
fn the_app_crosses_and_filters_no_list_of_its_own() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let mut read = 0;
    let mut broken = Vec::new();
    for file in source_files(&root, &["rs"]) {
        let name = relative(&root, &file);
        if !name.starts_with("apps/desktop/src/") {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        read += 1;
        for (line, crossing) in crossed_in_the_app(&source) {
            broken.push(format!("{name}:{line} names {crossing}"));
        }
    }
    assert!(read > 0, "no file of the app was read");
    assert!(
        broken.is_empty(),
        "{}\n(the app asks the engine for a scan's sets: Backend::scan_set)",
        broken.join("\n")
    );
}

#[test]
fn a_crossing_or_a_filter_named_in_the_app_is_caught_and_a_comment_is_not() {
    let source = "\
// Crossing::of in a comment
let fans = Crossing::of(&followers, &following);
let kept = snob_core::filters::Filter::default();
    /// cross::counts in a doc
let n = cross::counts(a, b);
";
    assert_eq!(
        crossed_in_the_app(source),
        [
            (2, "Crossing::of"),
            (3, "Filter::"),
            (3, "filters::Filter"),
            (5, "cross::counts")
        ]
    );
}

/// A name that points up is caught in each spelling, and a comment, a test
/// and the part's own name are passed over.
#[test]
fn a_part_of_the_engine_that_names_up_is_caught() {
    assert_eq!(
        engine_part("crates/snob-engine/src/platform/system/power/qos.rs").as_deref(),
        Some("platform::system")
    );
    assert_eq!(
        engine_part("crates/snob-engine/src/actions/profile.rs").as_deref(),
        Some("actions::profile")
    );
    assert_eq!(
        engine_part("crates/snob-engine/src/actions/writes/like.rs").as_deref(),
        Some("actions::writes::like")
    );
    assert_eq!(
        engine_part("crates/snob-engine/src/store/db/accounts.rs").as_deref(),
        Some("store")
    );
    assert_eq!(engine_part("crates/snob-engine/src/lib.rs"), None);
    assert_eq!(
        engine_part("crates/snob-engine/src/store/db/snapshots/tests.rs"),
        None
    );
    assert_eq!(
        engine_part("crates/snob-engine/src/browser/headless/tests/guard.rs"),
        None
    );
    assert_eq!(engine_part("crates/snob-cli/src/main.rs"), None);

    let source = "\
//! Says `crate::session::app` in a comment.
use crate::{foundations::host, platform::system::pipe};
use crate::platform::{
    // crate::automation::monitor
    files::{keep, Kept},
    ffmpeg,
};
use crate::actions::writes::{self, like::Heart};
fn f() { crate::platform::system::env::flag(\"X\"); snob_crate::session::app::x(); }
    // crate::automation::monitor
mod tests {
    use crate::automation::automations;
}
";
    assert_eq!(
        parts_named(source),
        [
            "foundations::host",
            "platform::system",
            "platform::files",
            "platform::ffmpeg",
            "actions::writes",
            "actions::writes::like",
            "platform::system"
        ]
    );

    let of = |part: &str, names: &[&str]| {
        (
            part.to_string(),
            names.iter().map(|name| name.to_string()).collect(),
        )
    };
    assert!(
        engine_broken(&[
            of(
                "platform::system",
                &["foundations::host", "platform::system"]
            ),
            of("browser", &["platform::system", "foundations::sentences"]),
            of(
                "automation::automations",
                &["automation::monitor", "actions::lists"]
            ),
            of("actions::posts", &["actions::media", "actions::lists"]),
            of("actions::writes::like", &["actions::writes::follow"]),
        ])
        .is_empty()
    );
    assert_eq!(
        engine_broken(&[
            of("platform::system", &["session::app"]),
            of("actions::lists", &["automation::monitor"]),
            of("actions::media", &["actions::posts"]),
            of("foundations::sentences", &["actions::posts"]),
            of("browser", &["foundations::sentences"]),
            of("foundations::exit", &["session::app"]),
            of("session::app", &["automation::monitor"]),
            of("automation::monitor", &["automation::automations"]),
            of("automation::automations", &["actions::writes::follow"]),
            of("store", &["foundations::host"]),
        ]),
        [
            "actions::lists names crate::automation::monitor, which it stands under",
            "actions::lists names crate::automation::monitor, which only automation::automations may name",
            "actions::media names crate::actions::posts, which it stands under",
            "automation::automations names crate::actions::writes::follow, which only actions::writes::like and actions::writes::post and actions::writes::story and api may name",
            "automation::monitor names crate::automation::automations, which only api may name",
            "browser reaches crate::actions::posts through what it names, which it stands under",
            "foundations::exit names crate::session::app, which it stands under",
            "foundations::sentences names crate::actions::posts, which it stands under",
            "platform::system names crate::session::app, which it stands under",
            "session::app names crate::automation::monitor, which only automation::automations may name",
            "store names crate::foundations::host, which it stands under",
        ]
    );
}

/// The use cases stand on everything and nothing stands on them; the door
/// is theirs alone, and so is every write, a write the rows do not list
/// included.
#[test]
fn a_part_that_names_the_door_or_a_write_is_caught() {
    assert_eq!(
        engine_part("crates/snob-engine/src/api/content/profile.rs").as_deref(),
        Some("api")
    );
    assert_eq!(
        engine_part("crates/snob-engine/src/engine.rs").as_deref(),
        Some("engine")
    );
    let of = |part: &str, names: &[&str]| {
        (
            part.to_string(),
            names.iter().map(|name| name.to_string()).collect(),
        )
    };
    assert!(
        engine_broken(&[
            of(
                "api",
                &[
                    "engine",
                    "actions::writes::follow",
                    "actions::writes::like",
                    "actions::writes::gate",
                    "automation::automations",
                    "session::app",
                ]
            ),
            of("engine", &["session::app", "browser", "store"]),
            of("actions::writes::like", &["actions::writes::gate"]),
        ])
        .is_empty()
    );
    assert_eq!(
        engine_broken(&[
            of("session::app", &["api", "engine"]),
            of("actions::profile", &["actions::writes::gate"]),
            of("automation::monitor", &["actions::writes::like"]),
            of("engine", &["actions::lists"]),
        ]),
        [
            "actions::profile names crate::actions::writes::gate, which only api may name",
            "automation::monitor names crate::actions::writes::like, which only api may name",
            "engine names crate::actions::lists, which it stands under",
            "session::app names crate::api, which no part of the engine may name",
            "session::app names crate::engine, which only api and looked may name",
        ]
    );
}

/// The reading finds a dependency in every spelling a manifest has, in every
/// kind of section, and passes over what is no dependency.
#[test]
fn every_spelling_of_a_dependency_is_read() {
    let named = named_in(
        r#"
[package]
name = "x"

[features]
mcp = ["dep:snob-mcp"]

[dependencies]
snob-core.workspace = true
# clap = "4"
tokio = { workspace = true, features = ["net"] }
"console" = "0.16"

[target.'cfg(windows)'.dependencies]
windows-sys.workspace = true

[dev-dependencies]
snob-cli.workspace = true
"#,
    );
    assert_eq!(
        named.build,
        ["snob-core", "tokio", "console", "windows-sys"]
    );
    assert_eq!(named.dev, ["snob-cli"]);
}

/// Each way up is caught, a test's included.
#[test]
fn a_dependency_that_points_up_is_caught() {
    let of = |build: &[&str], dev: &[&str]| Named {
        build: build.iter().map(|s| s.to_string()).collect(),
        dev: dev.iter().map(|s| s.to_string()).collect(),
    };
    let clean = || {
        (
            of(&["snob-core"], &[]),
            of(&["snob-engine"], &["tempfile"]),
            of(&[], &[]),
        )
    };
    let (engine, mcp, ig) = clean();
    assert!(broken(&engine, &mcp, &ig).is_empty());
    for (engine, mcp, ig, said) in [
        (of(&["clap"], &[]), clean().1, clean().2, "terminal crate"),
        (
            of(&[], &["ratatui"]),
            clean().1,
            clean().2,
            "terminal crate",
        ),
        (
            of(&["snob-mcp"], &[]),
            clean().1,
            clean().2,
            "snob-engine depends on snob-mcp",
        ),
        (
            clean().0,
            of(&["snob-cli"], &[]),
            clean().2,
            "snob-mcp depends on snob-cli",
        ),
        (
            clean().0,
            of(&[], &["snob-cli"]),
            clean().2,
            "snob-mcp depends on snob-cli",
        ),
        (
            clean().0,
            clean().1,
            of(&["snob-engine"], &[]),
            "snob-ig depends on snob-engine",
        ),
        (
            clean().0,
            clean().1,
            of(&["rusqlite"], &[]),
            "snob-ig depends on rusqlite",
        ),
        (
            clean().0,
            clean().1,
            of(&["keyring-core"], &[]),
            "snob-ig depends on keyring-core",
        ),
    ] {
        let broken = broken(&engine, &mcp, &ig);
        assert!(
            broken.iter().any(|b| b.contains(said)),
            "{said}: {broken:?}"
        );
    }
}

/// What says what a person looked at: the engine's part that makes it
/// (`snob_engine::looked`), its pass and what a pass makes, the story's
/// seen and its report as `snob-ig` builds and sends them, and the mark of
/// the one host that may (`HostKind::DesktopApp`). Their spellings are held
/// to one line each by `crates/snob-core/tests/no_seen.rs`.
const LOOKED: [&str; 14] = [
    "snob_engine::looked",
    "looked::",
    "Pass::of",
    "StoryShown",
    "StorySeen",
    "story_seen",
    "story_shown",
    "StoryPlayed",
    "story_played",
    "story_report",
    "SEEN_NAME",
    "SEEN_DOC_ID",
    "SEEN_KEYS",
    "DesktopApp",
];

/// Where nothing of [`LOOKED`] may be named: the command line, the MCP
/// server, the automations, the monitor, and the engine but the part itself,
/// the browser that sends from the home tab and the door that defines the
/// host's mark ([`LOOKED_IN_THE_ENGINE`]). Each is read.
const NO_LOOKED_IN: [&str; 5] = [
    "crates/snob-cli/",
    "crates/snob-mcp/",
    "crates/snob-engine/src/automation/monitor/",
    "crates/snob-engine/src/automation/automations/",
    ENGINE_SRC,
];

const LOOKED_IN_THE_ENGINE: [&str; 3] = ["looked/", "browser/", "engine.rs"];

/// The one file of the app that opens its engine as the app.
const THE_APPS_HOST: &str = "apps/desktop/src/backend/engine/mod.rs";

fn kept_from_what_was_looked_at(file: &str) -> bool {
    match file.strip_prefix(ENGINE_SRC) {
        Some(inside) => !LOOKED_IN_THE_ENGINE
            .iter()
            .any(|part| inside.starts_with(part)),
        None => NO_LOOKED_IN.iter().any(|tree| file.starts_with(tree)),
    }
}

/// Only the desktop app says what its person looked at: the command line,
/// the MCP server, the automations and the monitor name nothing that could,
/// and the app marks its engine as the app's in one file.
#[test]
fn nothing_but_the_app_says_what_was_looked_at() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let mut read = [0; NO_LOOKED_IN.len()];
    let mut broken = Vec::new();
    let mut marked = Vec::new();
    for file in source_files(&root, &["rs"]) {
        let name = relative(&root, &file);
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        if name.starts_with("apps/desktop/") && !names_in(&source, &["DesktopApp"]).is_empty() {
            marked.push(name.clone());
        }
        if !kept_from_what_was_looked_at(&name) {
            continue;
        }
        for (tree, read) in NO_LOOKED_IN.iter().zip(read.iter_mut()) {
            if name.starts_with(tree) {
                *read += 1;
            }
        }
        for (line, looked) in names_in(&source, &LOOKED) {
            broken.push(format!("{name}:{line} names {looked}"));
        }
    }
    for (tree, read) in NO_LOOKED_IN.iter().zip(read) {
        assert!(read > 0, "no file of {tree} was read");
    }
    assert!(
        broken.is_empty(),
        "{}\n(only the desktop app says what its person looked at: docs/instagram.md, \"Hard lines\")",
        broken.join("\n")
    );
    assert_eq!(
        marked,
        [THE_APPS_HOST],
        "the app opens its engine as the app in one file"
    );
}

#[test]
fn a_name_of_what_was_looked_at_in_a_front_is_caught_and_a_comment_is_not() {
    for kept in [
        "crates/snob-cli/src/commands/stories.rs",
        "crates/snob-mcp/src/tools.rs",
        "crates/snob-engine/src/automation/automations/read.rs",
        "crates/snob-engine/src/actions/media/story.rs",
        "crates/snob-engine/src/api/media/stories.rs",
    ] {
        assert!(kept_from_what_was_looked_at(kept), "{kept}");
    }
    for free in [
        "crates/snob-engine/src/looked/mod.rs",
        "crates/snob-engine/src/browser/headless/answer.rs",
        "crates/snob-engine/src/engine.rs",
        "apps/desktop/src/backend/engine/mod.rs",
    ] {
        assert!(!kept_from_what_was_looked_at(free), "{free}");
    }
    let source = "\
// snob_engine::looked::Pass in a comment
let pass = snob_engine::looked::Pass::of(&engine);
client.story_seen(&story).await?;
let host = HostKind::DesktopApp;
let seen = already_seen(&story);
";
    assert_eq!(
        names_in(source, &LOOKED),
        [
            (2, "snob_engine::looked"),
            (2, "looked::"),
            (2, "Pass::of"),
            (3, "story_seen"),
            (4, "DesktopApp"),
        ]
    );
}
