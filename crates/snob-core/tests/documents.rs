//! Every document a front prints, answers or draws is pinned, and says when
//! a key is left out (DESIGN, sections 2.4 and 4.3).
//!
//! **What it checks**, reading the repository's sources but their comments
//! and their tests:
//!
//! - every `impl Document for T` has, in its file, a `samples()` that names
//!   `T`, and a `.snap` in a `snapshots/` directory of its crate whose file
//!   name holds `T::NAME`, which is a literal;
//! - in `snob-core`'s `doc/` and every file that implements `Document`, no
//!   `skip_serializing_if` is without a `// contract:` line above it, saying
//!   when the key is absent;
//! - no `Request` under the engine's `api/` names a `Secret` or a `Session`,
//!   which is its secrets: a request is serialized to bind an agent's yes.

mod common;
use common::{relative, repo_root, source_files};

/// Where the documents live.
const DOC: &str = "crates/snob-core/src/doc/";

/// Where the use cases and their requests live.
const API: &str = "crates/snob-engine/src/api/";

/// What a request never names.
const SECRETS: [&str; 2] = ["Secret", "Session"];

#[test]
fn every_document_has_a_sample_and_a_snapshot() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = code_files(&root);
    let snapshots: Vec<String> = source_files(&root, &["snap"])
        .iter()
        .map(|file| relative(&root, file))
        .filter(|name| name.contains("/snapshots/"))
        .collect();
    assert!(!snapshots.is_empty(), "the walk found no snapshot");
    let tests = test_modules(&files);
    let mut wrong = Vec::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) {
            continue;
        }
        wrong.extend(unpinned(name, contents, &snapshots));
    }
    assert!(
        wrong.is_empty(),
        "{} document(s) are not pinned:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn no_key_is_left_out_without_a_contract_line() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = code_files(&root);
    let tests = test_modules(&files);
    let mut wrong = Vec::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) {
            continue;
        }
        if name.starts_with(DOC) || !documents_in(contents).is_empty() {
            wrong.extend(uncontracted(name, contents));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} key(s) of a document are left out with no `// contract:` line above saying when:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn no_request_names_a_secret() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = code_files(&root);
    let mut wrong = Vec::new();
    for (name, contents) in &files {
        if name.starts_with(API) {
            wrong.extend(secrets_in_requests(name, contents));
        }
    }
    assert!(
        wrong.is_empty(),
        "a use case's request holds a secret, which an agent's yes would be bound to:\n{}",
        wrong.join("\n")
    );
}

/// Every `.rs` file of the crates' and the app's sources, by its name and its
/// contents.
fn code_files(root: &std::path::Path) -> Vec<(String, String)> {
    let files: Vec<(String, String)> = source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            let crate_or_app = name.starts_with("crates/") || name.starts_with("apps/");
            if !crate_or_app || !name.split('/').nth(2).is_some_and(|dir| dir == "src") {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect();
    assert!(files.len() > 100, "the walk read {} files", files.len());
    files
}

/// The types `contents` implements `Document` for, outside its tests: each
/// with the line its `impl` opens on, counted from 0.
fn documents_in(contents: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (number, line) in production_lines(contents) {
        let trimmed = line.trim_start();
        if !trimmed.starts_with("impl") {
            continue;
        }
        let Some(at) = trimmed.find("Document for ") else {
            continue;
        };
        if trimmed[..at]
            .chars()
            .next_back()
            .is_some_and(|c| !(c == ' ' || c == ':'))
        {
            continue;
        }
        let path: String = trimmed[at + "Document for ".len()..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':')
            .collect();
        let ty = path.rsplit("::").next().unwrap_or(&path).to_string();
        if !ty.is_empty() {
            found.push((number - 1, ty));
        }
    }
    found
}

/// What each document `contents` implements lacks: a sample in its file,
/// a literal `NAME`, a snapshot of its crate named by it.
fn unpinned(name: &str, contents: &str, snapshots: &[String]) -> Vec<String> {
    let lines: Vec<&str> = contents.lines().collect();
    let krate: String = name.split('/').take(2).collect::<Vec<_>>().join("/") + "/";
    let samples = function_body(&lines, "fn samples(");
    let mut wrong = Vec::new();
    for (at, ty) in documents_in(contents) {
        if !samples.iter().any(|line| names(line, &ty)) {
            wrong.push(format!(
                "{name}: {ty} has no entry in this file's samples()"
            ));
        }
        let block = &lines[at..at + item_len(&lines[at..])];
        let Some(document) = block.iter().find_map(|line| literal_name(line)) else {
            wrong.push(format!("{name}: {ty}'s NAME is not a literal in its impl"));
            continue;
        };
        let pinned = snapshots.iter().any(|snap| {
            snap.starts_with(&krate)
                && snap
                    .rsplit('/')
                    .next()
                    .is_some_and(|file| file.contains(document))
        });
        if !pinned {
            wrong.push(format!(
                "{name}: {ty} has no snapshot under {krate} whose name holds \"{document}\""
            ));
        }
    }
    wrong
}

/// The lines of the first function whose line holds `head`, as rustfmt
/// lays it out; none when there is none.
fn function_body<'a>(lines: &[&'a str], head: &str) -> Vec<&'a str> {
    let Some(start) = lines.iter().position(|line| line.contains(head)) else {
        return Vec::new();
    };
    lines[start..start + item_len(&lines[start..])].to_vec()
}

/// The value of a `const NAME: &'static str = "...";` on `line`.
fn literal_name(line: &str) -> Option<&str> {
    let (_, rest) = line.trim().split_once("const NAME:")?;
    let (_, value) = rest.split_once('"')?;
    let (value, _) = value.split_once('"')?;
    (!value.is_empty()).then_some(value)
}

/// Whether `line` names `word` as a whole identifier.
fn names(line: &str, word: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(word).any(|(at, _)| {
        !line[..at].chars().next_back().is_some_and(ident)
            && !line[at + word.len()..].chars().next().is_some_and(ident)
    })
}

/// Each `skip_serializing_if` of `contents`' code with no `// contract:`
/// line in the attributes and comments above its field.
fn uncontracted(name: &str, contents: &str) -> Vec<String> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut wrong = Vec::new();
    for (number, line) in production_lines(contents) {
        if !line.contains("skip_serializing_if") {
            continue;
        }
        let mut at = number - 1;
        // Up to where the attribute opens, when rustfmt spread it.
        while at > 0 && !lines[at].trim_start().starts_with("#[") && number - at < 8 {
            at -= 1;
        }
        let said = lines[..at]
            .iter()
            .rev()
            .map(|line| line.trim_start())
            .take_while(|line| line.starts_with("#[") || line.starts_with("//"))
            .any(|line| line.starts_with("// contract:"));
        if !said {
            wrong.push(format!("{name}:{number}: {}", line.trim()));
        }
    }
    wrong
}

/// Each line of a `Request` in `contents` that names a secret: a struct or
/// an enum called `Request`, or the one a `type Request = T;` names.
fn secrets_in_requests(name: &str, contents: &str) -> Vec<String> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut requests = vec!["Request".to_string()];
    for line in &lines {
        if let Some((_, ty)) = line.trim().split_once("type Request = ") {
            let ty = ty.trim_end_matches(';').trim();
            requests.push(ty.rsplit("::").next().unwrap_or(ty).to_string());
        }
    }
    let mut wrong = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let words: Vec<&str> = line
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|word| !word.is_empty())
            .collect();
        let opens = words.windows(2).any(|pair| {
            ["struct", "enum"].contains(&pair[0]) && requests.iter().any(|r| r == pair[1])
        });
        if !opens {
            continue;
        }
        for (offset, held) in lines[at..at + item_len(&lines[at..])].iter().enumerate() {
            if held.trim_start().starts_with("//") {
                continue;
            }
            let secret = held
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|word| word.contains(SECRETS[0]) || word == SECRETS[1]);
            if secret {
                wrong.push(format!("{name}:{}: {}", at + offset + 1, held.trim()));
            }
        }
    }
    wrong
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
fn an_unpinned_document_is_caught() {
    let pinned = r#"
#[derive(Debug, Serialize)]
pub struct Whoami {
    pub username: Option<String>,
}

impl Document for Whoami {
    const NAME: &'static str = "whoami";
    fn to_json(&self) -> Value {
        json(self)
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<Sample> {
    vec![(Whoami::NAME, json(&Whoami { username: None }))]
}
"#;
    let snapshots = [
        "crates/snob-core/src/doc/snapshots/snob_core__doc__whoami__tests__whoami.snap".to_string(),
        "crates/snob-cli/src/snapshots/snob_cli__status.snap".to_string(),
    ];
    let file = "crates/snob-core/src/doc/whoami.rs";
    assert_eq!(documents_in(pinned), [(6, "Whoami".to_string())]);
    assert!(unpinned(file, pinned, &snapshots).is_empty());

    let unsampled = pinned.replace(
        "vec![(Whoami::NAME, json(&Whoami { username: None }))]",
        "Vec::new()",
    );
    assert_eq!(unpinned(file, &unsampled, &snapshots).len(), 1);

    let status = pinned
        .replace("Whoami", "Status")
        .replace("\"whoami\"", "\"status\"");
    let wrong = unpinned("crates/snob-core/src/doc/status.rs", &status, &snapshots);
    assert_eq!(
        wrong.len(),
        1,
        "another crate's snapshot pins nothing here: {wrong:?}"
    );

    let named_elsewhere = pinned.replace("\"whoami\"", "OTHER_NAME");
    assert_eq!(unpinned(file, &named_elsewhere, &snapshots).len(), 1);

    let a_tests = concat!(
        "#[cfg(test)]\n",
        "mod tests {\n",
        "    impl Document for Probe {\n",
        "    }\n",
        "}\n",
    );
    assert!(
        documents_in(a_tests).is_empty(),
        "a test's document is no contract"
    );
    assert!(documents_in("impl FooDocument for X {}\n").is_empty());
    assert_eq!(
        documents_in("impl snob_core::doc::Document for crate::api::Out {\n}\n"),
        [(0, "Out".to_string())]
    );
}

#[test]
fn a_key_left_out_without_a_contract_line_is_caught() {
    let contents = r#"
pub struct Status {
    /// When the cooldown lifts.
    // contract: absent when no cooldown holds, as `snob status --json` says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<Epoch>,
    /// Where the session is kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub storage: Option<String>,
    // contract: absent unless an update waits.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub update: Option<Update>,
}
"#;
    let wrong = uncontracted("crates/snob-core/src/doc/status.rs", contents);
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    assert!(wrong[0].contains(":8:"), "{wrong:?}");
}

#[test]
fn a_secret_in_a_request_is_caught() {
    let contents = r#"
pub struct Request {
    pub target: Option<String>,
    // A Secret named in a comment holds nothing.
    pub session: Session,
}
pub struct Login;
impl UseCase for Login {
    type Request = Pasted;
}
pub struct Pasted {
    pub sessionid: snob_core::Secret,
    pub store: SessionStore,
}
pub struct Other {
    pub token: Secret,
}
"#;
    let wrong = secrets_in_requests("crates/snob-engine/src/api/accounts/login.rs", contents);
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    assert!(
        wrong[0].contains(":5:") && wrong[1].contains(":12:"),
        "{wrong:?}"
    );
}
