//! Every document a front prints, answers or draws is pinned, and says when
//! a key is left out (docs/cli.md, "Output contract").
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
//!   which is its secrets, nor has a field called as a credential is, nor
//!   holds a struct or an enum that does, wherever it is defined: a request
//!   is serialized to bind an agent's yes.

mod common;
use common::{
    is_test_file, item_len, production_lines, relative, repo_root, source_files, test_modules,
};

/// Where the documents live.
const DOC: &str = "crates/snob-core/src/doc/";

/// Where the use cases and their requests live.
const API: &str = "crates/snob-engine/src/api/";

/// What a request never names.
const SECRETS: [&str; 2] = ["Secret", "Session"];

/// What no field of a request is called, whatever its type: a `String` holds
/// a credential as well as a `Secret` does, and its name is all that says so.
/// Not `headers`: a webhook's are no secrets (`snob_core::automation::Webhook`).
const CREDENTIALS: [&str; 16] = [
    "authorization",
    "bearer",
    "cookie",
    "credential",
    "csrf",
    "hmac",
    "key",
    "passphrase",
    "password",
    "secret",
    "session",
    "sessionid",
    "sign",
    "signature",
    "signing",
    "token",
];

/// Where what a request holds can be defined: the engine and the crates
/// under it.
const HELD: [&str; 3] = [
    "crates/snob-engine/src/",
    "crates/snob-ig/src/",
    "crates/snob-core/src/",
];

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
    let held: Vec<(String, String)> = files
        .into_iter()
        .filter(|(name, _)| HELD.iter().any(|dir| name.starts_with(dir)))
        .collect();
    let held = Held::of(&held);
    let mut wrong = Vec::new();
    for (name, _) in &held.files {
        if name.starts_with(API) {
            wrong.extend(secrets_in_requests(name, &held));
        }
    }
    assert!(
        wrong.is_empty(),
        "a use case's request holds a secret, which an agent's yes would be bound to. Have the \
         use case read it where the engine keeps it (`Engine::secrets`), or hand it to the \
         engine outside a request, as `automations::keep_webhook_secrets` is:\n{}",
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

/// The sources a request's types are looked up in.
struct Held<'a> {
    /// Each file, by its name and its lines.
    files: Vec<(&'a str, Vec<&'a str>)>,
    /// What each file's `use` lines bring in: a name, and the path it is.
    brought: Vec<Vec<(String, Vec<String>)>>,
    /// Where each struct and enum is defined, outside a comment: the file by
    /// its place in `files`, and the line it opens on, counted from 0.
    defined: std::collections::HashMap<&'a str, Vec<(usize, usize)>>,
}

impl<'a> Held<'a> {
    fn of(files: &'a [(String, String)]) -> Self {
        let files: Vec<(&str, Vec<&str>)> = files
            .iter()
            .map(|(name, contents)| (name.as_str(), contents.lines().collect()))
            .collect();
        let mut defined = std::collections::HashMap::<_, Vec<_>>::new();
        for (file, (_, lines)) in files.iter().enumerate() {
            for (at, line) in lines.iter().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                let words: Vec<&str> = words(line).collect();
                for pair in words.windows(2) {
                    if ["struct", "enum"].contains(&pair[0]) {
                        defined.entry(pair[1]).or_default().push((file, at));
                    }
                }
            }
        }
        let brought = files.iter().map(|(_, lines)| brought_in(lines)).collect();
        Self {
            files,
            brought,
            defined,
        }
    }

    /// Where the type the file `from` names by `path` is defined: there,
    /// or where its `use` lines and the path lead, as Rust would read them.
    /// When a module only re-exports it, every definition of that name
    /// under the module, or else in its crate. None for a type of another
    /// crate, which holds no secret of snob's, and for a name that is no
    /// type, as a variant's is.
    fn definitions(&self, path: &[String], from: usize) -> Vec<(usize, usize)> {
        let Some((ty, modules)) = path.split_last() else {
            return Vec::new();
        };
        let all = self.defined.get(ty.as_str()).map_or(&[][..], Vec::as_slice);
        let among = |keep: &dyn Fn(&str) -> bool| -> Vec<(usize, usize)> {
            all.iter()
                .copied()
                .filter(|(file, _)| keep(self.files[*file].0))
                .collect()
        };
        if modules.is_empty() {
            let here = among(&|file| file == self.files[from].0);
            if !here.is_empty() {
                return here;
            }
        }
        let Some((root, module)) = self.spelled_out(path, from) else {
            return Vec::new();
        };
        let at = format!("{root}{}", module.join("/"));
        let (file, under) = (format!("{at}.rs"), format!("{at}/"));
        let there = among(&|known| known == file || known.starts_with(&under));
        if there.is_empty() {
            among(&|known| known.starts_with(&root))
        } else {
            there
        }
    }

    /// The crate and the module the type `path` of the file `from` is in:
    /// the crate by its `src/`, the module by its segments.
    fn spelled_out(&self, path: &[String], from: usize) -> Option<(String, Vec<String>)> {
        let name = self.files[from].0;
        let (root, rest) = name.split_at(name.find("/src/")? + "/src/".len());
        let mut own: Vec<String> = rest
            .trim_end_matches(".rs")
            .split('/')
            .map(String::from)
            .collect();
        if own
            .last()
            .is_some_and(|last| ["mod", "lib", "main"].contains(&last.as_str()))
        {
            own.pop();
        }
        let (_, modules) = path.split_last()?;
        let mut modules = modules.to_vec();
        let brought = |name: &str| {
            self.brought[from]
                .iter()
                .find(|(known, _)| known == name)
                .map(|(_, path)| path.clone())
        };
        // Until the path opens on a crate, at most as many times as a `use`
        // can lead to another.
        for _ in 0..4 {
            let first = match modules.first() {
                Some(first) => first.clone(),
                None => {
                    let mut full = brought(path.last()?)?;
                    full.pop();
                    modules = full;
                    modules.first()?.clone()
                }
            };
            match first.as_str() {
                "crate" => return Some((root.to_string(), modules[1..].to_vec())),
                "snob_core" | "snob_ig" | "snob_engine" => {
                    let root = format!("crates/{}/src/", first.replace('_', "-"));
                    return Some((root, modules[1..].to_vec()));
                }
                "self" => {
                    modules.splice(..1, own.clone());
                    modules.insert(0, "crate".to_string());
                }
                "super" => {
                    own.pop();
                    modules.splice(..1, ["self".to_string()]);
                }
                module => match brought(module) {
                    Some(full) => {
                        modules.splice(..1, full);
                    }
                    None if self.files.iter().any(|(known, _)| {
                        let child = format!(
                            "{root}{}",
                            [own.as_slice(), std::slice::from_ref(&first)]
                                .concat()
                                .join("/")
                        );
                        *known == format!("{child}.rs") || *known == format!("{child}/mod.rs")
                    }) =>
                    {
                        modules.insert(0, "self".to_string());
                    }
                    None => return None,
                },
            }
        }
        None
    }
}

/// What the `use` lines of a file bring in: each name, and the path it is.
fn brought_in(lines: &[&str]) -> Vec<(String, Vec<String>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at].trim();
        let line = ["pub(crate) ", "pub(super) ", "pub "]
            .iter()
            .find_map(|seen| line.strip_prefix(seen))
            .unwrap_or(line);
        if let Some(tree) = line.strip_prefix("use ") {
            let mut tree = tree.to_string();
            while !tree.contains(';') && at + 1 < lines.len() {
                at += 1;
                tree.push_str(lines[at].trim());
            }
            brought_by(&[], tree.split(';').next().unwrap_or_default(), &mut found);
        }
        at += 1;
    }
    found
}

/// What the `use` tree `tree` brings in under `prefix`.
fn brought_by(prefix: &[String], tree: &str, found: &mut Vec<(String, Vec<String>)>) {
    let segments = |path: &str| -> Vec<String> {
        path.split("::")
            .map(str::trim)
            .filter(|segment| !segment.is_empty())
            .map(String::from)
            .collect()
    };
    let tree = tree.trim();
    if let Some(open) = tree.find('{') {
        let prefix = [prefix, &segments(&tree[..open])].concat();
        let inner = &tree[open + 1..tree.rfind('}').unwrap_or(tree.len())];
        let (mut depth, mut start) = (0, 0);
        for (at, c) in inner.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                ',' if depth == 0 => {
                    brought_by(&prefix, &inner[start..at], found);
                    start = at + 1;
                }
                _ => {}
            }
        }
        brought_by(&prefix, &inner[start..], found);
        return;
    }
    let (path, renamed) = match tree.split_once(" as ") {
        Some((path, renamed)) => (path, Some(renamed.trim().to_string())),
        None => (tree, None),
    };
    let path = segments(path);
    if path.is_empty() {
        return;
    }
    let mut full = [prefix, &path].concat();
    if full.last().is_some_and(|last| last == "self") {
        full.pop();
    }
    if let Some(name) = renamed.or_else(|| full.last().cloned())
        && name != "*"
        && name != "_"
    {
        found.push((name, full));
    }
}

/// Each line of what the use cases of the file `name` are asked with that
/// names a secret: of its `Request`, of what a `type Request = T;` names,
/// and of every struct and enum those hold, wherever `held` defines them.
fn secrets_in_requests(name: &str, held: &Held) -> Vec<String> {
    let Some(asked) = held.files.iter().position(|(file, _)| *file == name) else {
        return Vec::new();
    };
    // Each type to read: its path, the file that names it, and the place
    // here of the type that holds it.
    let mut named = vec![(vec!["Request".to_string()], asked, None)];
    for line in &held.files[asked].1 {
        if let Some((_, ty)) = line.trim().split_once("type Request = ") {
            named.extend(types_named(ty).map(|ty| (ty, asked, None)));
        }
    }
    let mut read = Vec::new();
    let mut wrong = Vec::new();
    let mut next = 0;
    while next < named.len() {
        let (path, from, _) = named[next].clone();
        for (file, at) in held.definitions(&path, from) {
            if read.contains(&(file, at)) {
                continue;
            }
            read.push((file, at));
            let (defined_in, lines) = &held.files[file];
            for (offset, line) in lines[at..at + item_len(&lines[at..])].iter().enumerate() {
                let code = line.split("//").next().unwrap_or_default();
                if names_a_secret(code) {
                    let mut through = Vec::new();
                    let mut holder = Some(next);
                    while let Some(at) = holder {
                        through.push(named[at].0.last().map_or("", String::as_str));
                        holder = named[at].2;
                    }
                    through.reverse();
                    let whose = if file == asked && through.len() == 1 {
                        String::new()
                    } else {
                        format!("{name} asks with {}: ", through.join(", which holds "))
                    };
                    wrong.push(format!(
                        "{whose}{defined_in}:{}: {}",
                        at + offset + 1,
                        line.trim()
                    ));
                    continue;
                }
                for ty in types_named(code) {
                    if !named.iter().any(|known| known.0 == ty && known.1 == file) {
                        named.push((ty, file, Some(next)));
                    }
                }
            }
        }
        next += 1;
    }
    wrong
}

/// The identifiers of `code`.
fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
}

/// The types `code` names, each by the segments of its path.
fn types_named(code: &str) -> impl Iterator<Item = Vec<String>> {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let mut paths: Vec<Vec<String>> = Vec::new();
    let mut rest = code;
    while let Some(start) = rest.find(ident) {
        let end = rest[start..]
            .find(|c| !ident(c))
            .map_or(rest.len(), |end| start + end);
        let word = rest[start..end].to_string();
        match paths.last_mut() {
            Some(path) if &rest[..start] == "::" => path.push(word),
            _ => paths.push(vec![word]),
        }
        rest = &rest[end..];
    }
    paths.into_iter().filter(|path| {
        path.last()
            .is_some_and(|ty| ty.starts_with(char::is_uppercase))
    })
}

/// Whether `code` names a type that is a secret, or has a field called as a
/// credential is. A `bool` holds none, whatever it is called.
fn names_a_secret(code: &str) -> bool {
    if words(code).any(|word| word.contains(SECRETS[0]) || word == SECRETS[1]) {
        return true;
    }
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    code.match_indices(':').any(|(at, _)| {
        let after = &code[at + 1..];
        let before = &code[..at];
        if after.starts_with(':') || before.ends_with(':') || after.trim_start().starts_with("bool")
        {
            return false;
        }
        let start = before
            .char_indices()
            .rev()
            .take_while(|(_, c)| ident(*c))
            .last()
            .map_or(at, |(start, _)| start);
        let field = &before[start..];
        field.starts_with(|c: char| c.is_lowercase() || c == '_')
            && field.split('_').any(|part| {
                CREDENTIALS.contains(&part) || CREDENTIALS.contains(&part.trim_end_matches('s'))
            })
    })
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
    let login = "crates/snob-engine/src/api/accounts/login.rs";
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
    let files = [(login.to_string(), contents.to_string())];
    let wrong = secrets_in_requests(login, &Held::of(&files));
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    assert!(
        wrong[0].contains(":5:") && wrong[1].contains(":12:"),
        "{wrong:?}"
    );
}

#[test]
fn a_credential_in_a_plain_string_is_caught() {
    let deliver = "crates/snob-engine/src/api/automations/deliver.rs";
    let contents = r#"
pub struct Request {
    pub target: Option<String>,
    pub user_agent: Option<String>,
    pub sign_with: Option<String>,
    pub password: String,
}
pub enum Asked {
    Keep { api_key: String, replace: bool },
    Show,
}
impl UseCase for Keep {
    type Request = Asked;
}
"#;
    let files = [(deliver.to_string(), contents.to_string())];
    let wrong = secrets_in_requests(deliver, &Held::of(&files));
    assert_eq!(wrong.len(), 3, "{wrong:?}");
    assert!(
        wrong[0].contains(":5:") && wrong[1].contains(":6:") && wrong[2].contains(":9:"),
        "{wrong:?}"
    );
    for held in [
        "pub path: std::path::PathBuf,",
        "pub session: bool,",
        "pub headers: BTreeMap<String, String>,",
        "Show,",
        "#[serde(rename = \"key\")]",
    ] {
        assert!(!names_a_secret(held), "{held}");
    }
}

#[test]
fn a_secret_a_request_holds_from_elsewhere_is_caught() {
    let file = |name: &str, lines: &[&str]| (name.to_string(), lines.join("\n"));
    let deliver = "crates/snob-engine/src/api/automations/deliver.rs";
    let start = "crates/snob-engine/src/api/automations/start.rs";
    let stop = "crates/snob-engine/src/api/automations/stop.rs";
    let files = [
        file(
            deliver,
            &[
                "use crate::automation::deliver::{self, Given};",
                "pub struct Request {",
                "    #[serde(skip)]",
                "    pub given: Given,",
                "    pub wait: Duration,",
                "}",
            ],
        ),
        file(
            start,
            &[
                "use crate::automation::deliver;",
                "impl UseCase for Start {",
                "    type Request = deliver::Asked;",
                "}",
            ],
        ),
        file(
            stop,
            &[
                "pub enum Request {",
                "    Asked,",
                "    Shared(String),",
                "}",
            ],
        ),
        file(
            "crates/snob-engine/src/automation/deliver.rs",
            &[
                "use snob_core::doc::Signed;",
                "pub struct Given {",
                "    pub webhook: Option<String>,",
                "    pub signed: Signed,",
                "}",
                "pub struct Asked {",
                "    pub id: String,",
                "    pub token: Option<String>,",
                "}",
                "struct Shared {",
                "    key: String,",
                "}",
            ],
        ),
        file(
            "crates/snob-core/src/doc/delivery.rs",
            &[
                "pub enum Signed {",
                "    No,",
                "    With { sign_with: String },",
                "}",
            ],
        ),
    ];
    let held = Held::of(&files);
    assert_eq!(
        secrets_in_requests(deliver, &held),
        [format!(
            "{deliver} asks with Request, which holds Given, which holds Signed: \
             crates/snob-core/src/doc/delivery.rs:3: With {{ sign_with: String }},"
        )]
    );
    assert_eq!(
        secrets_in_requests(start, &held),
        [format!(
            "{start} asks with Asked: \
             crates/snob-engine/src/automation/deliver.rs:8: pub token: Option<String>,"
        )]
    );
    assert!(
        secrets_in_requests(stop, &held).is_empty(),
        "a variant is no type, whatever is called as it is elsewhere"
    );
}

#[test]
fn a_use_line_says_where_a_type_is() {
    let brought = brought_in(&[
        "use std::time::Duration;",
        "pub(crate) use crate::api::{",
        "    Cx, Run as Ran,",
        "    spec::{self, Spec},",
        "};",
        "use super::*;",
    ]);
    let path = |path: &str| path.split("::").map(String::from).collect::<Vec<_>>();
    assert_eq!(
        brought,
        [
            ("Duration".to_string(), path("std::time::Duration")),
            ("Cx".to_string(), path("crate::api::Cx")),
            ("Ran".to_string(), path("crate::api::Run")),
            ("spec".to_string(), path("crate::api::spec")),
            ("Spec".to_string(), path("crate::api::spec::Spec")),
        ]
    );
    assert_eq!(
        types_named("pub of: Option<snob_core::Pk>, at: std::time::Instant, x: u8")
            .collect::<Vec<_>>(),
        [
            path("Option"),
            path("snob_core::Pk"),
            path("std::time::Instant")
        ]
    );
}
