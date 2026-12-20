mod common;
use common::{gated_len, is_a_test_gate, relative, repo_root, source_files, test_modules};
use snob_core::flags::Flag;

const REGISTRY: &str = "crates/snob-core/src/flags.rs";

const ONE_PLACE: &str = "crates/snob-engine/src/local/flags.rs";

const NEVER_FLAGGED: [(&str, &str); 9] = [
    (
        "crates/snob-ig/src/",
        "the allowlist, the pace, the writer and the classifier of answers",
    ),
    ("crates/snob-engine/src/session/budget.rs", "the pace"),
    (
        "crates/snob-engine/src/session/app.rs",
        "where the pacer is assembled",
    ),
    (
        "crates/snob-engine/src/store/db/rate_budget.rs",
        "the budget under the pace",
    ),
    (
        "crates/snob-engine/src/foundations/pace.rs",
        "the pace's values a front may name",
    ),
    (
        "crates/snob-engine/src/actions/lists/consent.rs",
        "the consent",
    ),
    (
        "crates/snob-engine/src/actions/lists/mod.rs",
        "a list's checks, in their order",
    ),
    ("crates/snob-engine/src/actions/writes/", "the writes"),
    (
        "crates/snob-engine/src/reels/",
        "the feed and what it marks as seen",
    ),
];

const NAMES_OF_THE_FLAGS: [&str; 7] = [
    "snob_core::flags",
    "local::flags",
    "Flag",
    "Flags",
    ".flags()",
    "read_flags_again",
    "SNOB_FLAGS",
];

const DECIDED_IN_ONE_PLACE: [&str; 5] = [
    ": Build",
    "\"SNOB_FLAGS\"",
    "\"flags.json\"",
    "parse_env",
    "flags::resolve",
];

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
        return;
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
        "what owns a hard line names a development flag, and a flag only decides what is offered \
         and how it is shown, never widening a rule of the engine (docs/engine.md, \"Flags\"). \
         Take the flag out of it:\n{}",
        wrong.join("\n")
    );
}

#[test]
fn every_flag_is_read_outside_its_registry() {
    let Some(files) = sources() else {
        return;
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
        "no code but its registry reads {}: a flag nothing reads is dead, so remove it, as \
         docs/engine.md (\"Flags\") says",
        dead.join(", ")
    );
}

#[test]
fn no_flag_id_is_written_outside_its_registry() {
    let Some(files) = sources() else {
        return;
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
        "a flag's id is written only in its registry; everywhere else name its variant \
         (`Flag::...`), or list the word in SAME_WORD_ELSEWHERE when another vocabulary shares \
         it:\n{}",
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
        return;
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
        "only {ONE_PLACE} decides the kind of build, reads SNOB_FLAGS and resolves a flag \
         (docs/engine.md, \"Flags\"). Ask it instead of doing it again:\n{}",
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

fn within(name: &str, path: &str) -> bool {
    name == path || (path.ends_with('/') && name.starts_with(path))
}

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

fn names(line: &str, said: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let starts_named = said.starts_with(ident);
    let ends_named = said.ends_with(ident);
    line.match_indices(said).any(|(at, _)| {
        !(starts_named && line[..at].chars().next_back().is_some_and(ident))
            && !(ends_named && line[at + said.len()..].chars().next().is_some_and(ident))
    })
}
