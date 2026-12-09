//! Every use case on every front that offers it: every production `impl UseCase`
//! is registered in [`snob_engine::api::entries`], a front whose `Offer` is
//! `Yes` names the use case at a call site as `api::<area>::<Type>`, a front
//! whose `Offer` is `No` does not name it in production code, and a front left
//! out says why in its `Offer::No`. **An unlisted gap is a failing test**: the
//! exceptions live on the use cases ([`snob_engine::api::entries`]).

use std::path::{Path, PathBuf};

use snob_engine::api::{Entry, Offer, entries};

/// Each front, by the name its `Fronts` field has, and where its sources are.
const FRONTS: [(&str, &str); 3] = [
    ("cli", "crates/snob-cli/src"),
    ("mcp", "crates/snob-mcp/src"),
    ("app", "apps/desktop/src"),
];

/// Where use-case implementations live.
const API_SRC: &str = "crates/snob-engine/src/api";

/// The repository, when the sources are there to read (not in a package).
fn repo_root() -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| dir.join("Cargo.lock").is_file() && dir.join("crates").is_dir())
        .map(Path::to_path_buf)
}

/// Every non-test `.rs` file under `dir`, as `(relative_path, contents)`.
fn sources(dir: &Path) -> Vec<(String, String)> {
    let mut read = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(current) = pending.pop() {
        let Ok(inside) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in inside.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                if name != "tests" {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && name != "tests.rs"
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                let rel = path
                    .strip_prefix(dir)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                read.push((rel, text));
            }
        }
    }
    read.sort_by(|a, b| a.0.cmp(&b.0));
    read
}

/// Whether `source`'s code names `path` whole: `api::content::Profile` is
/// not named by `api::content::ProfilePage` nor by `xapi::content::Profile`,
/// and a comment or the tests at the bottom of a file name nothing.
fn names(source: &str, path: &str) -> bool {
    let code = code_of(source);
    let part_of_a_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
    code.match_indices(path).any(|(at, _)| {
        !code[..at].chars().next_back().is_some_and(part_of_a_name)
            && !code[at + path.len()..]
                .chars()
                .next()
                .is_some_and(part_of_a_name)
    })
}

/// `source` without its line comments and without its `#[cfg(test)]` items.
fn code_of(source: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let mut code = String::new();
    let mut at = 0;
    while at < lines.len() {
        let trimmed = lines[at].trim();
        if trimmed == "#[cfg(test)]" || trimmed.starts_with("#[cfg(all(test,") {
            at += gated_len(&lines[at..]);
            continue;
        }
        let line = match lines[at].find("//") {
            Some(pos) => &lines[at][..pos],
            None => lines[at],
        };
        code.push_str(line);
        code.push('\n');
        at += 1;
    }
    code
}

/// How many lines a `#[cfg(test)]` attribute and the item it gates span.
fn gated_len(rest: &[&str]) -> usize {
    let mut at = 1;
    while at < rest.len() {
        let line = rest[at].trim_start();
        if !(line.starts_with("#[") || line.starts_with("//")) {
            break;
        }
        at += 1;
    }
    let Some(first) = rest.get(at) else {
        return rest.len();
    };
    let indent = first.len() - first.trim_start().len();
    let mut opened = false;
    for (offset, line) in rest[at..].iter().enumerate() {
        let end = line.trim_end();
        if opened {
            let own = line.len() - line.trim_start().len() == indent;
            if own && line.trim_start().starts_with('}') {
                return at + offset + 1;
            }
            continue;
        }
        let balanced = end.matches('{').count() == end.matches('}').count();
        if end.ends_with(';')
            || (offset == 0 && end.ends_with(','))
            || (end.ends_with('}') && balanced)
        {
            return at + offset + 1;
        }
        opened = end.ends_with('{');
    }
    rest.len()
}

/// Every `api::<area>::<Type>` implemented as a `UseCase` in `rel_path`
/// (relative to `crates/snob-engine/src/api/`), outside comments and tests.
fn use_case_impls(rel_path: &str, source: &str) -> Vec<String> {
    let area = rel_path.split_once('/').map(|(area, _)| area);
    let mut found = Vec::new();
    for line in code_of(source).lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("impl ") else {
            continue;
        };
        let Some((trait_part, after_for)) = rest.split_once(" for ") else {
            continue;
        };
        let trait_name = trait_part.trim().rsplit("::").next().unwrap_or("");
        if trait_name != "UseCase" {
            continue;
        }
        let ty: String = after_for
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == ':')
            .collect();
        if ty.is_empty() {
            continue;
        }
        let path = match area {
            Some(area) => format!("api::{area}::{ty}"),
            None => format!("api::{ty}"),
        };
        found.push(path);
    }
    found
}

/// Files of a front that name a use case whose `Offer` for that front is `No`.
fn unoffered_mentions(
    front: &str,
    files: &[(String, String)],
    unoffered: &[(&str, String)],
) -> Vec<String> {
    let mut violations = Vec::new();
    for (name, path) in unoffered {
        for (file, source) in files {
            if names(source, path) {
                violations.push(format!(
                    "{front} says Offer::No for {name}, yet {file} names {path}"
                ));
            }
        }
    }
    violations
}

fn offers(entry: &Entry) -> [(&'static str, Offer); 3] {
    let fronts = entry.spec.fronts;
    [
        ("cli", fronts.cli),
        ("mcp", fronts.mcp),
        ("app", fronts.app),
    ]
}

#[test]
fn every_use_case_implementation_is_in_entries() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let read = sources(&root.join(API_SRC));
    assert!(!read.is_empty(), "no source under {API_SRC} was read");
    let mut implemented: Vec<String> = read
        .iter()
        .flat_map(|(rel, text)| use_case_impls(rel, text))
        .collect();
    implemented.sort();
    let mut listed: Vec<String> = entries().iter().map(Entry::path).collect();
    listed.sort();
    assert_eq!(
        implemented, listed,
        "every production `impl UseCase` under {API_SRC} must be registered in \
         crates/snob-engine/src/api/entries.rs"
    );
}

#[test]
fn every_use_case_is_named_by_every_front_that_offers_it() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let mut missing = Vec::new();
    for (front, dir) in FRONTS {
        let read = sources(&root.join(dir));
        assert!(!read.is_empty(), "no source of the {front} front was read");
        for entry in entries() {
            let offered = offers(&entry)
                .into_iter()
                .any(|(of, offer)| of == front && offer == Offer::Yes);
            let path = entry.path();
            if offered && !read.iter().any(|(_, source)| names(source, &path)) {
                missing.push(format!(
                    "{front} offers {} and names no {path}",
                    entry.spec.name
                ));
            }
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn a_front_left_out_does_not_name_the_use_case() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let mut violations = Vec::new();
    for (front, dir) in FRONTS {
        let read = sources(&root.join(dir));
        assert!(!read.is_empty(), "no source of the {front} front was read");
        let unoffered: Vec<(&str, String)> = entries()
            .into_iter()
            .filter(|entry| {
                offers(entry)
                    .into_iter()
                    .any(|(of, offer)| of == front && matches!(offer, Offer::No(_)))
            })
            .map(|entry| (entry.spec.name, entry.path()))
            .collect();
        violations.extend(unoffered_mentions(front, &read, &unoffered));
    }
    assert!(
        violations.is_empty(),
        "{}\n\nEither flip SPEC.fronts to Offer::Yes in the use case or remove the front call.",
        violations.join("\n")
    );
}

#[test]
fn a_front_left_out_says_why() {
    for entry in entries() {
        for (front, offer) in offers(&entry) {
            if let Offer::No(why) = offer {
                assert!(
                    !why.trim().is_empty(),
                    "{} leaves out {front} without a reason",
                    entry.spec.name
                );
            }
        }
    }
}

#[test]
fn every_use_case_is_listed_once_under_its_own_name() {
    let entries = entries();
    let mut names: Vec<&str> = entries.iter().map(|entry| entry.spec.name).collect();
    let mut paths: Vec<String> = entries.iter().map(Entry::path).collect();
    names.sort_unstable();
    names.dedup();
    paths.sort_unstable();
    paths.dedup();
    assert_eq!(names.len(), entries.len(), "two use cases share a name");
    assert_eq!(paths.len(), entries.len(), "a use case is listed twice");
    for path in paths {
        assert!(path.starts_with("api::"), "{path} is not a use case's path");
    }
}

#[test]
fn a_path_is_named_only_whole() {
    let source = "engine.run::<api::content::ProfilePage>(call, request)";
    assert!(!names(source, "api::content::Profile"));
    assert!(names(source, "api::content::ProfilePage"));
    assert!(names(
        "crate::case::run::<api::content::Profile>(request, None)",
        "api::content::Profile"
    ));
    assert!(!names("xapi::content::Profile", "api::content::Profile"));
}

#[test]
fn a_comment_or_a_test_names_no_use_case() {
    let path = "api::content::Profile";
    assert!(!names("// engine.run::<api::content::Profile>", path));
    assert!(!names("/// calls api::content::Profile", path));
    assert!(!names(
        "fn f() {}\n#[cfg(test)]\nmod tests {\n\tuse api::content::Profile;\n}\n",
        path
    ));
    assert!(names(
        "engine.run::<api::content::Profile>(call, request); // a profile",
        path
    ));
}

#[test]
fn an_unregistered_use_case_implementation_is_caught() {
    let planted = "\
// impl UseCase for CommentedOut {
pub struct Hello;
impl UseCase for Hello {
    const SPEC: Spec = todo!();
}
impl crate::api::UseCase for World {
    const SPEC: Spec = todo!();
}
#[cfg(test)]
mod tests {
    impl UseCase for Probe {}
}
";
    assert_eq!(
        use_case_impls("content/hello.rs", planted),
        ["api::content::Hello", "api::content::World"]
    );
}

#[test]
fn a_front_naming_an_unoffered_use_case_is_caught() {
    let files = [
        (
            "commands/clean.rs".to_string(),
            "// api::mcp::Key in a comment\n#[cfg(test)]\nmod tests {\n    fn t() { api::mcp::Key; }\n}\n"
                .to_string(),
        ),
        (
            "commands/mcp_key.rs".to_string(),
            "fn show() { crate::case::run::<api::mcp::Key>(req, None); }\n".to_string(),
        ),
    ];
    let unoffered = [("mcp_key", "api::mcp::Key".to_string())];
    assert_eq!(
        unoffered_mentions("cli", &files, &unoffered),
        ["cli says Offer::No for mcp_key, yet commands/mcp_key.rs names api::mcp::Key"]
    );
    assert!(unoffered_mentions("cli", &files[..1], &unoffered).is_empty());
}
