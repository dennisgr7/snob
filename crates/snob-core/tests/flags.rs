//! A development flag decides what is offered and how it is shown, and
//! never widens a rule of the engine (docs/engine.md, "Flags").
//!
//! **What it checks**, reading the crates' and the app's sources but their
//! comments, their tests and the documents' samples:
//!
//! - nothing that owns a hard line names the flags ([`NEVER_FLAGGED`]):
//!   `snob-ig` whole (the allowlist, the pace, the writer), and the engine's
//!   pace, consent, writes and Reels feed;
//! - every [`Flag`] is read somewhere but its registry: no dead flag;
//! - no flag's id is written as a literal but in its registry
//!   ([`SAME_WORD_ELSEWHERE`] lists the words another vocabulary shares);
//! - which kind of build this is is decided in one place, `SNOB_FLAGS` is
//!   read there alone, and no front resolves a flag itself ([`ONE_PLACE`]).

mod common;
use common::{gated_len, is_a_test_gate, relative, repo_root, source_files, test_modules};
use snob_core::flags::Flag;

/// The registry: the one file a flag's id and its variants are spelled in.
const REGISTRY: &str = "crates/snob-core/src/flags.rs";

/// Where the kind of build is decided, `SNOB_FLAGS` read and the flags
/// resolved.
const ONE_PLACE: &str = "crates/snob-engine/src/local/flags.rs";

/// What owns a rule no flag may widen, and the rule (AGENTS.md's number). A
/// path ending in `/` is a directory.
const NEVER_FLAGGED: [(&str, &str); 9] = [
    (
        "crates/snob-ig/src/",
        "the allowlist, the pace, the writer and the classifier of answers (3, 6, 7)",
    ),
    ("crates/snob-engine/src/session/budget.rs", "the pace (6)"),
    (
        "crates/snob-engine/src/session/app.rs",
        "where the pacer is assembled (6)",
    ),
    (
        "crates/snob-engine/src/store/db/rate_budget.rs",
        "the budget under the pace (6)",
    ),
    (
        "crates/snob-engine/src/foundations/pace.rs",
        "the pace's values a front may name (6)",
    ),
    (
        "crates/snob-engine/src/actions/lists/consent.rs",
        "the consent (8)",
    ),
    (
        "crates/snob-engine/src/actions/lists/mod.rs",
        "a list's checks, in their order (6, 8)",
    ),
    (
        "crates/snob-engine/src/actions/writes/",
        "the three writes (3)",
    ),
    (
        "crates/snob-engine/src/reels/",
        "the feed and what it marks as seen (4)",
    ),
];

/// What names the flags: their crate module, the engine's, the type and its
/// values, the engine's snapshot, and the variable.
const NAMES_OF_THE_FLAGS: [&str; 7] = [
    "snob_core::flags",
    "local::flags",
    "Flag",
    "Flags",
    ".flags()",
    "read_flags_again",
    "SNOB_FLAGS",
];

/// The spellings that decide the kind of build, read the variable or
/// resolve a flag, each written in [`ONE_PLACE`] alone.
const DECIDED_IN_ONE_PLACE: [&str; 5] = [
    ": Build",
    "\"SNOB_FLAGS\"",
    "\"flags.json\"",
    "parse_env",
    "flags::resolve",
];

/// A word a flag's id is, that another vocabulary has too: the file, the
/// literal, and what it is there.
const SAME_WORD_ELSEWHERE: [(&str, &str, &str); 2] = [
    (
        "crates/snob-core/src/telemetry/names.rs",
        "\"search\"",
        "the Search screen's token in what snob records",
    ),
    (
        "apps/desktop/src/ui/shell.rs",
        "\"search\"",
        "the Search screen's name in the app's log",
    ),
];

#[test]
fn nothing_that_owns_a_hard_line_names_the_flags() {
    let Some(files) = sources() else {
        return; // packaged build, nothing to walk
    };
    for (path, _) in NEVER_FLAGGED {
        assert!(
            files.iter().any(|(name, _)| within(name, path)),
            "{path} is no longer there: name what owns its rule now"
        );
    }
    let mut wrong = Vec::new();
    for (name, contents) in &files {
        let Some((_, rule)) = NEVER_FLAGGED.iter().find(|(path, _)| within(name, path)) else {
            continue;
        };
        for (number, line) in compiled(contents) {
            if let Some(said) = NAMES_OF_THE_FLAGS.iter().find(|said| names(line, said)) {
                wrong.push(format!("{name}:{number}: {said} ({rule}): {}", line.trim()));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "what owns a hard line names a development flag, which only decides what is offered:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn every_flag_is_read_outside_its_registry() {
    let Some(files) = sources() else {
        return; // packaged build, nothing to walk
    };
    let dead: Vec<String> = Flag::ALL
        .iter()
        .map(|flag| format!("Flag::{flag:?}"))
        .filter(|variant| {
            !files.iter().any(|(name, contents)| {
                name != REGISTRY
                    && compiled(contents)
                        .iter()
                        .any(|(_, line)| names(line, variant))
            })
        })
        .collect();
    assert!(
        dead.is_empty(),
        "no code but its registry reads {}: remove the flag, as docs/engine.md (\"Flags\") says",
        dead.join(", ")
    );
}

#[test]
fn no_flag_id_is_written_outside_its_registry() {
    let Some(files) = sources() else {
        return; // packaged build, nothing to walk
    };
    let mut wrong = Vec::new();
    for flag in Flag::ALL {
        let literal = format!("\"{}\"", flag.id());
        for (name, contents) in &files {
            if name == REGISTRY {
                continue;
            }
            let shared = SAME_WORD_ELSEWHERE
                .iter()
                .any(|(file, word, _)| file == name && *word == literal);
            for (number, line) in compiled(contents) {
                if line.contains(&literal) && !shared {
                    wrong.push(format!("{name}:{number}: {}", line.trim()));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "a flag is named by its id; name its variant (`Flag::...`):\n{}",
        wrong.join("\n")
    );
    for (file, word, _) in SAME_WORD_ELSEWHERE {
        let still = files
            .iter()
            .any(|(name, contents)| name == file && contents.contains(word));
        assert!(
            still,
            "{file} no longer writes {word}: take it off the list"
        );
    }
}

#[test]
fn the_kind_of_build_is_decided_and_the_flags_resolved_in_one_place() {
    let Some(files) = sources() else {
        return; // packaged build, nothing to walk
    };
    let mut wrong = Vec::new();
    let mut found = Vec::new();
    for (name, contents) in &files {
        if name == REGISTRY {
            continue;
        }
        for (number, line) in compiled(contents) {
            for said in DECIDED_IN_ONE_PLACE {
                if !line.contains(said) {
                    continue;
                }
                if name == ONE_PLACE {
                    found.push(said);
                } else {
                    wrong.push(format!("{name}:{number}: {said}: {}", line.trim()));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "only {ONE_PLACE} decides the kind of build, reads SNOB_FLAGS and resolves a flag:\n{}",
        wrong.join("\n")
    );
    for said in [": Build", "\"SNOB_FLAGS\"", "\"flags.json\""] {
        assert!(found.contains(&said), "{ONE_PLACE} no longer has {said}");
    }
}

#[test]
fn a_name_of_the_flags_is_told_from_a_longer_one() {
    assert!(names("use snob_core::flags::Flag;", "Flag"));
    assert!(names("let on = engine.flags().on(x);", ".flags()"));
    assert!(!names("CliFlag::Json", "Flag"));
    assert!(!names("let flags = CLIPS_FLAGS;", "Flags"));
    assert!(!names("Flagged", "Flag"));
    let gated = "fn kept() {}\n#[cfg(any(test, feature = \"samples\"))]\npub fn sample() {\n    \
                 Build::Development;\n}\n// Flag in a comment\nfn after() {}\n";
    let lines: Vec<&str> = compiled(gated).iter().map(|(_, line)| *line).collect();
    assert_eq!(lines, ["fn kept() {}", "fn after() {}"]);
}

/// Every `.rs` file of the crates' and the app's sources but test code, by
/// its name and its contents; `None` in a packaged build.
fn sources() -> Option<Vec<(String, String)>> {
    let root = repo_root()?;
    let files: Vec<(String, String)> = source_files(&root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(&root, &file);
            let crate_or_app = name.starts_with("crates/") || name.starts_with("apps/");
            if !crate_or_app || name.split('/').nth(2) != Some("src") {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect();
    assert!(files.len() > 100, "the walk read {} files", files.len());
    let tests = test_modules(&files);
    Some(
        files
            .into_iter()
            .filter(|(name, _)| !common::is_test_file(name, &tests))
            .collect(),
    )
}

/// Whether the file `name` is `path` or under it.
fn within(name: &str, path: &str) -> bool {
    name == path || (path.ends_with('/') && name.starts_with(path))
}

/// The lines a release compiles, less comments: neither tests nor the
/// documents' samples, which a test or the app's scripted backend reads.
fn compiled(contents: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut kept = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        let samples = line.trim() == "#[cfg(any(test, feature = \"samples\"))]";
        if is_a_test_gate(line) || samples {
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

/// Whether `line` names `said`, not as part of a longer name.
fn names(line: &str, said: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let starts_named = said.starts_with(ident);
    let ends_named = said.ends_with(ident);
    line.match_indices(said).any(|(at, _)| {
        !(starts_named && line[..at].chars().next_back().is_some_and(ident))
            && !(ends_named && line[at + said.len()..].chars().next().is_some_and(ident))
    })
}
