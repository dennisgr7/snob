//! Every use case on every front that offers it: a front whose `Offer` is
//! `Yes` names the use case at a call site as `api::<area>::<Type>`, and a
//! front left out says why in its `Offer::No`. **An unlisted gap is a failing
//! test**: the exceptions live on the use cases ([`snob_engine::api::entries`]).

use std::path::{Path, PathBuf};

use snob_engine::api::{Entry, Offer, entries};

/// Each front, by the name its `Fronts` field has, and where its sources are.
const FRONTS: [(&str, &str); 3] = [
    ("cli", "crates/snob-cli/src"),
    ("mcp", "crates/snob-mcp/src"),
    ("app", "apps/desktop/src"),
];

/// The repository, when the sources are there to read (not in a package).
fn repo_root() -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .find(|dir| dir.join("Cargo.lock").is_file() && dir.join("crates").is_dir())
        .map(Path::to_path_buf)
}

/// Every `.rs` file under `dir`, read.
fn sources(dir: &Path) -> Vec<String> {
    let mut read = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(inside) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in inside.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && let Ok(text) = std::fs::read_to_string(&path)
            {
                read.push(text);
            }
        }
    }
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

/// `source` without its line comments and without its `#[cfg(test)]`
/// module, which this codebase keeps at the bottom of a file.
fn code_of(source: &str) -> String {
    let mut code = String::new();
    let mut lines = source.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim() == "#[cfg(test)]"
            && lines
                .peek()
                .is_some_and(|next| next.trim_start().starts_with("mod tests"))
        {
            break;
        }
        let line = match line.find("//") {
            Some(at) => &line[..at],
            None => line,
        };
        code.push_str(line);
        code.push('\n');
    }
    code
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
            if offered && !read.iter().any(|source| names(source, &path)) {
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
