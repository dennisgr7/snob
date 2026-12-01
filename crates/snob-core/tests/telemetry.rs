//! What snob records of its own use can hold no name, address, path or free
//! text.
//!
//! The compiler holds most of it: every field of `snob_core::telemetry` is
//! declared through `anonymous!` or `closed!`, which refuse a field whose type
//! is not `Anonymous`. This reads the sources for what the compiler cannot
//! see: that `Anonymous` is said of nothing but the types listed in
//! `anon.rs` ([`ANONYMOUS`]); that nothing in the directory is declared past
//! the two macros but a unit struct or a newtype over an integer; that no
//! production line there names a type that carries text, a path or an
//! account ([`NEVER_NAMED`]); that every closed set is in `VOCABULARY`, so
//! its snapshot pins it; and that the engine writes nothing to the telemetry
//! file but the statements listed in [`INSERTS`], handed nothing but what
//! [`PARAMS`] lists.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// Where the vocabulary lives.
const TELEMETRY: &str = "crates/snob-core/src/telemetry/";

/// The one file that may say `impl Anonymous for`, with what it says.
const ANON: &str = "crates/snob-core/src/telemetry/anon.rs";

/// Where the two macros are defined: the only files whose `impl ...
/// Anonymous for $name` is a macro's body.
const MACROS: [&str; 2] = [ANON, "crates/snob-core/src/telemetry/closed.rs"];

/// Every type `anon.rs` says is anonymous, and nothing else: an integer, a
/// flag, a moment, a closed set kept elsewhere, the four newtypes over an
/// integer, and containers of those.
const ANONYMOUS: [&str; 17] = [
    "impl Anonymous for bool {}",
    "impl Anonymous for u8 {}",
    "impl Anonymous for u16 {}",
    "impl Anonymous for u32 {}",
    "impl Anonymous for u64 {}",
    "impl Anonymous for i32 {}",
    "impl Anonymous for i64 {}",
    "impl Anonymous for crate::EpochMs {}",
    "impl Anonymous for crate::outcome::Outcome {}",
    "impl Anonymous for crate::doc::error::Reason {}",
    "impl Anonymous for super::keys::Key {}",
    "impl Anonymous for super::machine::Tag {}",
    "impl Anonymous for super::skeleton::ShapeId {}",
    "impl Anonymous for super::event::SourceId {}",
    "impl<T: Anonymous> Anonymous for Option<T> {}",
    "impl<T: Anonymous> Anonymous for Vec<T> {}",
    "impl<T: Anonymous> Anonymous for Box<T> {}",
];

/// Names no production line of [`TELEMETRY`] may say, whole words: what
/// carries text, a path, an address, an account or a secret.
const NEVER_NAMED: [&str; 10] = [
    "String", "Pk", "PathBuf", "Path", "Url", "Secret", "Session", "Value", "char", "OsString",
];

/// Attributes that would let a field hold what its type does not say, or
/// leave the JSON saying less than the type.
const NEVER_WRITTEN: [&str; 2] = ["serde(flatten)", "serde(skip"];

/// The functions a borrowed `&str` may be handed to: a token or a word read
/// back, a key or a tag taken apart. Nothing they return keeps it.
const READ_TEXT_IN: [&str; 4] = ["as_str", "parse", "of", "visit_str"];

/// The dictionary, which is words.
const KEYS_FILE: &str = "crates/snob-core/src/telemetry/keys.rs";

/// Where the engine writes the telemetry file. Each must be there: a writer
/// moved elsewhere would be read by nothing.
const WRITERS: [&str; 2] = [
    "crates/snob-engine/src/telemetry/",
    "crates/snob-engine/src/store/telemetry.rs",
];

/// Every `INSERT` the engine may send to the telemetry file, word for word
/// (whitespace aside): what goes in is a `Record` or a `Skeleton`.
const INSERTS: [&str; 3] = [
    "INSERT OR IGNORE INTO events (at_ms, run, seq, kind, grade, body) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    "INSERT INTO shapes (id, op, shape, first_ms, last_ms, times) VALUES (?1, ?2, ?3, ?4, ?4, ?5) ON CONFLICT(id) DO UPDATE SET last_ms = excluded.last_ms, times = times + excluded.times",
    "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
];

/// Every `params![...]` the writers hand a statement, word for word
/// (whitespace and a last comma aside): an integer, a closed set's token,
/// a moment written as its digits, or the JSON of an `Event` or a
/// `Skeleton`. Never a value read from anywhere else.
const PARAMS: [&str; 10] = [
    "params![record.at.get(), record.run as i64, record.seq, record.event.kind().as_str(), record.event.grade() as i64, serde_json::to_string(&record.event).map_err(to_sql)?]",
    "params![id.get() as i64, op.as_str(), serde_json::to_string(skeleton).map_err(to_sql)?, at.get(), times]",
    "params![SHAPES_AT_MOST]",
    "params![before]",
    "params![n]",
    "params![id]",
    "params![run, seq - i64::from(before), seq + i64::from(after)]",
    "params![key.as_str(), at.get().to_string()]",
    "params![key.as_str(), token]",
    "params![key.as_str()]",
];

/// The vocabulary's files but its test modules, by name, with their
/// sources.
fn telemetry_sources() -> Vec<(String, String)> {
    let Some(root) = repo_root() else {
        return Vec::new();
    };
    let mut found: Vec<(String, String)> = source_files(&root, &["rs"])
        .into_iter()
        .map(|file| relative(&root, &file))
        .filter(|name| name.starts_with(TELEMETRY))
        .map(|name| {
            let source = std::fs::read_to_string(root.join(&name)).expect("a source file");
            (name, source)
        })
        .collect();
    let tests = test_modules(&found);
    found.retain(|(name, _)| !is_test_file(name, &tests));
    found.sort();
    found
}

/// Each `impl ... Anonymous for ...` in `source` outside a comment, with its
/// line, whitespace collapsed.
fn impls_of_anonymous(source: &str) -> Vec<(usize, String)> {
    production_lines(source)
        .into_iter()
        .map(|(at, line)| (at, line.split_whitespace().collect::<Vec<_>>().join(" ")))
        .filter(|(_, line)| {
            line.starts_with("impl")
                && line
                    .split_once(" for ")
                    .is_some_and(|(head, _)| head.ends_with("Anonymous"))
        })
        .collect()
}

/// Where `impl ... Anonymous for` is said of what it should not be: in
/// `file` other than [`ANON`] for a type, and other than [`MACROS`] for a
/// macro's `$name`.
fn stray_impls(file: &str, source: &str) -> Vec<String> {
    impls_of_anonymous(source)
        .into_iter()
        .filter(|(_, line)| {
            let of_a_macro = line.contains(" for $");
            if of_a_macro {
                !MACROS.contains(&file)
            } else {
                file != ANON || !ANONYMOUS.contains(&line.as_str())
            }
        })
        .map(|(at, line)| format!("{file}:{at}: {line}"))
        .collect()
}

/// Whether `declaration` (a `struct` line) is a unit struct or a newtype
/// over an integer, which can hold nothing but a number.
fn holds_a_number_or_nothing(declaration: &str) -> bool {
    let declaration = declaration.trim().trim_end_matches(';');
    if !declaration.contains('(') {
        return !declaration.contains('{');
    }
    let inside = declaration
        .split_once('(')
        .and_then(|(_, rest)| rest.rsplit_once(')'))
        .map(|(inside, _)| inside.trim().trim_start_matches("pub ").trim());
    matches!(inside, Some("u8" | "u16" | "u32" | "u64" | "i32" | "i64"))
}

/// The name of the `struct` or `enum` `line` declares, if it declares one.
fn declared(line: &str) -> Option<(&'static str, String)> {
    let mut words = line.split_whitespace().peekable();
    if words.peek().is_some_and(|word| word.starts_with("pub")) {
        words.next();
    }
    let item = match words.next()? {
        "struct" => "struct",
        "enum" => "enum",
        _ => return None,
    };
    let name: String = words
        .next()?
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!name.is_empty()).then_some((item, name))
}

/// Each `struct` or `enum` of `source` declared past `anonymous!` and
/// `closed!` that is not a unit struct or a newtype over an integer.
fn bare_items(file: &str, source: &str) -> Vec<String> {
    let mut bare = Vec::new();
    let mut inside: Option<usize> = None;
    for (at, line) in production_lines(source) {
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        if let Some(opened) = inside {
            if indent == opened && trimmed == "}" {
                inside = None;
            }
            continue;
        }
        if trimmed == "anonymous! {" || trimmed == "closed! {" {
            inside = Some(indent);
            continue;
        }
        if let Some((item, name)) = declared(trimmed)
            && (item == "enum" || !holds_a_number_or_nothing(trimmed))
        {
            bare.push(format!("{file}:{at}: {item} {name}"));
        }
    }
    bare
}

/// The names `closed!` declares in `source`.
fn closed_names(source: &str) -> Vec<String> {
    let lines = production_lines(source);
    lines
        .iter()
        .enumerate()
        .filter(|(_, (_, line))| line.trim() == "closed! {")
        .filter_map(|(at, _)| {
            lines[at + 1..]
                .iter()
                .find_map(|(_, line)| declared(line.trim()))
                .map(|(_, name)| name)
        })
        .collect()
}

/// Whether `line` hands out a borrowed `str` that is not `'static`.
fn borrows_text(line: &str) -> bool {
    line.match_indices('&').any(|(at, _)| {
        let rest = line[at + 1..].trim_start();
        let rest = match rest.strip_prefix('\'') {
            Some(lifetime) => {
                let (name, after) = lifetime
                    .split_once(char::is_whitespace)
                    .unwrap_or((lifetime, ""));
                if name == "static" {
                    return false;
                }
                after.trim_start()
            }
            None => rest,
        };
        rest.strip_prefix("str").is_some_and(|after| {
            !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
        })
    })
}

/// Each word of [`NEVER_NAMED`], attribute of [`NEVER_WRITTEN`] and borrowed
/// `&str` outside [`READ_TEXT_IN`] or a constant, in `source`.
fn forbidden_words(file: &str, source: &str) -> Vec<String> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let names = |line: &str, word: &str| {
        line.match_indices(word).any(|(at, _)| {
            let before = line[..at].chars().next_back();
            let after = line[at + word.len()..].chars().next();
            !before.is_some_and(part) && !after.is_some_and(part)
        })
    };
    let mut found = Vec::new();
    let mut functions: Vec<(usize, String)> = Vec::new();
    for (at, line) in production_lines(source) {
        let indent = line.len() - line.trim_start().len();
        let trimmed = line.trim();
        if functions
            .last()
            .is_some_and(|(opened, _)| *opened == indent && trimmed.starts_with('}'))
        {
            functions.pop();
        }
        if let Some(name) = trimmed
            .split_once("fn ")
            .filter(|(head, _)| head.is_empty() || head.ends_with(' '))
            .map(|(_, rest)| rest.chars().take_while(|c| part(*c)).collect::<String>())
            && !trimmed.ends_with(';')
            && !trimmed.ends_with('}')
        {
            functions.push((indent, name));
        }
        let in_a_reader = functions
            .iter()
            .any(|(_, name)| READ_TEXT_IN.contains(&name.as_str()));
        let a_constant = ["const ", "pub const ", "static ", "pub static "]
            .iter()
            .any(|start| trimmed.starts_with(start));

        for word in NEVER_NAMED {
            let associated = word == "Value" && trimmed.starts_with("type Value =");
            if names(line, word) && !associated {
                found.push(format!("{file}:{at}: names {word}"));
            }
        }
        for attribute in NEVER_WRITTEN {
            if line.replace(' ', "").contains(attribute) {
                found.push(format!("{file}:{at}: says {attribute}"));
            }
        }
        if file != KEYS_FILE && borrows_text(line) && !in_a_reader && !a_constant {
            found.push(format!("{file}:{at}: borrows text outside a reader"));
        }
    }
    found
}

/// Each `INSERT` of `source` not in [`INSERTS`], whitespace collapsed.
fn unlisted_inserts(file: &str, source: &str) -> Vec<String> {
    let text: String = production_lines(source)
        .into_iter()
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join("\n");
    let mut found = Vec::new();
    for (at, _) in text.match_indices("INSERT") {
        let statement: String = text[at..]
            .chars()
            .take_while(|c| *c != '"' && *c != '\'')
            .collect();
        let statement = statement.split_whitespace().collect::<Vec<_>>().join(" ");
        if !INSERTS.contains(&statement.as_str()) {
            found.push(format!("{file}: {statement}"));
        }
    }
    found
}

/// Each `params![...]` of `source`, whitespace and a last comma collapsed.
fn params_in(source: &str) -> Vec<String> {
    let text: String = production_lines(source)
        .into_iter()
        .map(|(_, line)| line)
        .collect::<Vec<_>>()
        .join("\n");
    let mut found = Vec::new();
    for (at, _) in text.match_indices("params![") {
        let mut depth = 0usize;
        let mut end = text.len();
        for (offset, c) in text[at..].char_indices() {
            match c {
                '[' | '(' => depth += 1,
                ']' | ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = at + offset + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        found.push(
            text[at..end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace("[ ", "[")
                .replace(" ]", "]")
                .replace(",]", "]"),
        );
    }
    found
}

/// Each `params![...]` of `source` not in [`PARAMS`].
fn unlisted_params(file: &str, source: &str) -> Vec<String> {
    params_in(source)
        .into_iter()
        .filter(|call| !PARAMS.contains(&call.as_str()))
        .map(|call| format!("{file}: {call}"))
        .collect()
}

/// The writers' sources but their test modules, by name.
fn writer_sources(root: &std::path::Path) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = source_files(root, &["rs"])
        .into_iter()
        .map(|file| relative(root, &file))
        .filter(|name| WRITERS.iter().any(|writer| name.starts_with(writer)))
        .map(|name| {
            let source = std::fs::read_to_string(root.join(&name)).expect("a source file");
            (name, source)
        })
        .collect();
    let tests = test_modules(&found);
    found.retain(|(name, _)| !is_test_file(name, &tests));
    found
}

#[test]
fn anonymous_is_said_of_the_listed_types_alone() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to read
    };
    let mut stray = Vec::new();
    let mut listed = Vec::new();
    for file in source_files(&root, &["rs"]) {
        let name = relative(&root, &file);
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        stray.extend(stray_impls(&name, &source));
        if name == ANON {
            listed = impls_of_anonymous(&source)
                .into_iter()
                .map(|(_, line)| line)
                .filter(|line| !line.contains(" for $"))
                .collect();
        }
    }
    assert!(
        stray.is_empty(),
        "{}\n(only anon.rs says what is anonymous, and only of the types its guard lists)",
        stray.join("\n")
    );
    assert_eq!(
        listed, ANONYMOUS,
        "anon.rs says Anonymous of exactly these, in this order"
    );
}

#[test]
fn everything_in_the_vocabulary_is_declared_through_its_macros() {
    let sources = telemetry_sources();
    if sources.is_empty() {
        return; // packaged build
    }
    for anchor in ["mod.rs", "anon.rs", "closed.rs", "event.rs", "skeleton.rs"] {
        assert!(
            sources
                .iter()
                .any(|(name, _)| *name == format!("{TELEMETRY}{anchor}")),
            "{anchor} was not read"
        );
    }
    let bare: Vec<String> = sources
        .iter()
        .flat_map(|(name, source)| bare_items(name, source))
        .collect();
    assert!(
        bare.is_empty(),
        "{}\n(declare it inside anonymous! or closed!, so its fields are proven anonymous)",
        bare.join("\n")
    );
}

#[test]
fn nothing_in_the_vocabulary_names_text_a_path_or_an_account() {
    let found: Vec<String> = telemetry_sources()
        .iter()
        .flat_map(|(name, source)| forbidden_words(name, source))
        .collect();
    assert!(
        found.is_empty(),
        "{}\n(what snob records holds no name, address, path or free text)",
        found.join("\n")
    );
}

#[test]
fn every_closed_set_is_pinned_by_the_vocabulary() {
    let sources = telemetry_sources();
    if sources.is_empty() {
        return; // packaged build
    }
    let mut declared: Vec<String> = sources
        .iter()
        .flat_map(|(_, source)| closed_names(source))
        .collect();
    declared.sort();
    let mut pinned: Vec<String> = snob_core::telemetry::VOCABULARY
        .iter()
        .map(|(name, _)| name.to_string())
        .collect();
    pinned.sort();
    assert_eq!(
        declared, pinned,
        "VOCABULARY lists every closed! set, and nothing else"
    );
}

#[test]
fn the_engine_writes_nothing_but_records_and_skeletons() {
    let Some(root) = repo_root() else {
        return; // packaged build
    };
    for writer in WRITERS {
        assert!(
            root.join(writer).exists(),
            "{writer} is gone: point WRITERS at where the telemetry file is written now"
        );
    }
    let sources = writer_sources(&root);
    let found: Vec<String> = sources
        .iter()
        .flat_map(|(name, source)| unlisted_inserts(name, source))
        .collect();
    assert!(
        found.is_empty(),
        "{}\n(only a Record or a Skeleton goes into the telemetry file: list the statement \
         in INSERTS once it writes nothing else)",
        found.join("\n")
    );
    let found: Vec<String> = sources
        .iter()
        .flat_map(|(name, source)| unlisted_params(name, source))
        .collect();
    assert!(
        found.is_empty(),
        "{}\n(a statement into the telemetry file is handed integers, tokens, moments and \
         the JSON of an Event or a Skeleton: list the call in PARAMS once that is all it hands)",
        found.join("\n")
    );
    let used: Vec<String> = sources
        .iter()
        .flat_map(|(_, source)| params_in(source))
        .collect();
    let stale: Vec<&str> = PARAMS
        .iter()
        .filter(|listed| !used.iter().any(|used| used == *listed))
        .copied()
        .collect();
    assert!(stale.is_empty(), "listed and used nowhere: {stale:?}");
}

// Each check fails on a made-up source that breaks it, so a check that
// passes is passing for a reason.

const TELEMETRY_FILE: &str = "crates/snob-core/src/telemetry/event.rs";

#[test]
fn a_field_that_holds_text_is_found() {
    let planted = "\
anonymous! {
    pub struct Leak {
        pub name: String,
    }
}
";
    assert_eq!(
        forbidden_words(TELEMETRY_FILE, planted),
        [format!("{TELEMETRY_FILE}:3: names String")]
    );
    let borrowed = "\
pub struct Leak<'a> {
    pub name: &'a str,
}
";
    assert!(!forbidden_words(TELEMETRY_FILE, borrowed).is_empty());
    let skipped = "\
    #[serde(skip)]
    pub kept: u8,
";
    assert!(!forbidden_words(TELEMETRY_FILE, skipped).is_empty());
}

#[test]
fn text_read_in_a_reader_or_a_constant_is_let_through() {
    let planted = "\
impl Key {
    pub fn of(word: &str) -> Key {
        Key(0)
    }

    pub fn as_str(self) -> &'static str {
        \"x\"
    }
}
pub const ALL: &[&str] = &[];
";
    assert_eq!(
        forbidden_words(TELEMETRY_FILE, planted),
        Vec::<String>::new()
    );
    let outside = "\
impl Key {
    pub fn name(word: &str) -> u8 {
        0
    }
}
";
    assert!(!forbidden_words(TELEMETRY_FILE, outside).is_empty());
}

#[test]
fn a_bare_struct_is_found() {
    let planted = "\
pub struct Leak {
    pub name: u8,
}

struct Reader(u8);
struct Seed;
";
    assert_eq!(
        bare_items(TELEMETRY_FILE, planted),
        [format!("{TELEMETRY_FILE}:1: struct Leak")]
    );
    let wrapped = "pub struct Leak(Vec<u8>);\n";
    assert!(!bare_items(TELEMETRY_FILE, wrapped).is_empty());
    let declared = "\
anonymous! {
    pub struct Fine {
        pub n: u8,
    }
}
closed! {
    pub enum Word {
        A = \"a\",
    }
}
";
    assert_eq!(bare_items(TELEMETRY_FILE, declared), Vec::<String>::new());
}

#[test]
fn a_stray_impl_of_anonymous_is_found() {
    let stray = "impl Anonymous for String {}\n";
    assert!(!stray_impls(ANON, stray).is_empty(), "not in the list");
    assert!(
        !stray_impls(TELEMETRY_FILE, stray).is_empty(),
        "not in anon.rs"
    );
    let generic = "impl<T> crate::telemetry::Anonymous for std::collections::HashMap<T, T> {}\n";
    assert!(!stray_impls(ANON, generic).is_empty());
    let macro_body = "impl $crate::telemetry::anon::Anonymous for $name {}\n";
    assert!(stray_impls(MACROS[1], macro_body).is_empty());
    assert!(!stray_impls(TELEMETRY_FILE, macro_body).is_empty());
    assert!(stray_impls(ANON, "impl Anonymous for u8 {}\n").is_empty());
}

#[test]
fn an_unlisted_param_is_found() {
    let planted = "\
conn.execute(
    \"DELETE FROM events WHERE id = ?1\",
    params![
        id,
    ],
)?;
conn.execute(\"INSERT INTO meta (key, value) VALUES (?1, ?2)\", params![key.as_str(), name])?;
";
    assert_eq!(
        unlisted_params("store/telemetry.rs", planted),
        ["store/telemetry.rs: params![key.as_str(), name]"]
    );
}

#[test]
fn an_unlisted_insert_is_found() {
    let planted = "conn.execute(\"INSERT INTO events (body) VALUES (?1)\", params![name])?;\n";
    assert_eq!(
        unlisted_inserts("store/telemetry.rs", planted),
        ["store/telemetry.rs: INSERT INTO events (body) VALUES (?1)"]
    );
}
