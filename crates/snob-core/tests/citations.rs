//! A section cited by name exists in the doc it is cited from.
//!
//! `AGENTS.md` says a comment that cites a section by name ("Known walls",
//! "Consent", "Pace", ...) means the section of that name in the doc of the
//! index. A comment is the only place a rule is written next to the code it
//! binds, and a doc that loses or renames a heading leaves every such comment
//! pointing at nothing, with every build still green. So each citation found in
//! the sources, the manifests, the scripts, the workflows and the docs
//! themselves is resolved against the headings of `docs/`, outside code fences.
//!
//! **The forms read** (a citation may wrap over lines and comment markers; every
//! quoted name after the doc is one heading, in order):
//!
//! - `docs/<name>.md, "Section"`, with `'s`, a bracket, a backtick, `under` or
//!   `files under` between the doc and the quote: `docs/<name>.md's "Section"`,
//!   `docs/<name>.md ("Section")`, `docs/<name>.md, under "Section"`;
//! - a quote written `\"Section\"` inside a Rust string;
//! - a chain of names, `docs/<name>.md, "Section", "Subsection"`;
//! - in a Markdown file only, the bare name `(<name>, "Section")`, as the index
//!   of `AGENTS.md` writes it;
//! - `<name>.md "Section"` with no `docs/` before it, for the names of `docs/`.
//!
//! **Not read**: a doc cited with no section (`docs/<name>.md` alone, which only
//! has to exist), a section named with no doc beside it (a doc's own references
//! to itself, `"Over HTTP"`), and a heading paraphrased without quotes. When the
//! doc you are editing cites a section of itself, check that heading by hand.
//!
//! **When this fails**, the heading a comment names is gone or reworded. Write
//! the name of the heading that exists, or, if the rule moved to the code, move
//! the sentence there and drop the citation. Do not add an exception for a name
//! that merely changed.
//!
//! **A rule is never cited by a number** (`rule 9`): `AGENTS.md` numbers none.
//! Name the guard that holds it, or the doc and its section.
//!
//! `cargo test -p snob-core --test citations -- --nocapture` also prints how
//! many citations each section receives, for whoever prunes a doc.

mod common;
use std::collections::BTreeMap;

use common::{relative, repo_root, source_files};

/// What a citation is read from: everything the repository ships that can
/// carry a comment or a sentence.
const EXTENSIONS: [&str; 17] = [
    "rs", "md", "toml", "yml", "yaml", "sh", "js", "mjs", "ts", "astro", "py", "iss", "plist",
    "ps1", "rb", "css", "html",
];

/// Files that name the forms on purpose, not cite them.
const SAMPLES: [(&str, &str); 1] = [(
    "crates/snob-core/tests/citations.rs",
    "its header and its planted samples are written in the forms it reads",
)];

/// A citation that is not of a heading, each with what it really is. A row is
/// for a quoted name that is a phrase and not a heading; a heading that was
/// renamed is fixed where it is cited.
const EXCEPTIONS: [(&str, &str, &str); 4] = [
    (
        "crates/snob-cli/src/cli.rs",
        "a tray level and an items level",
        "a phrase of the \"Terminal UI\" section of docs/cli.md, not a heading; under review",
    ),
    (
        "crates/snob-engine/src/platform/system/crash.rs",
        "Crash reports",
        "a bold item under \"Rust\" of docs/engine.md, not a heading; under review",
    ),
    (
        "crates/snob-engine/tests/crash.rs",
        "Crash reports",
        "a bold item under \"Rust\" of docs/engine.md, not a heading; under review",
    ),
    (
        "docs/engine.md",
        "Reels",
        "a bullet of \"How it is put together\" of docs/app.md, not a heading; under review",
    ),
];

/// One doc named in one place, with the sections it names.
#[derive(Debug, PartialEq)]
struct Citation {
    file: String,
    line: usize,
    doc: String,
    sections: Vec<String>,
}

/// The text of a file as a reader sees a comment: each line without its
/// comment marker, joined by one space, with the line of every byte.
fn flatten(contents: &str) -> (String, Vec<usize>) {
    let mut text = String::new();
    let mut lines = Vec::new();
    for (at, line) in contents.lines().enumerate() {
        let mut line = line.trim_start();
        for marker in ["//!", "///", "//", "#", ";"] {
            if let Some(rest) = line.strip_prefix(marker) {
                line = rest.trim_start();
                break;
            }
        }
        for word in line.split_whitespace() {
            if !text.is_empty() {
                text.push(' ');
                lines.push(at + 1);
            }
            text.push_str(word);
            lines.extend(std::iter::repeat_n(at + 1, word.len()));
        }
    }
    (text, lines)
}

/// The quoted names that follow `rest`, after what may stand between a doc and
/// its section: `'s`, `,`, a bracket, a backtick, `under`, `files`, a colon.
/// None when no quote comes next, or the quote is a sentence and not a name.
fn names_after(rest: &str) -> Option<Vec<String>> {
    let mut rest = rest;
    loop {
        rest = rest.trim_start();
        let before = rest;
        for token in ["'s", ",", "(", "`", "under", "files", ":"] {
            if let Some(after) = rest.strip_prefix(token) {
                rest = after;
                break;
            }
        }
        if rest.len() == before.len() {
            break;
        }
    }
    let mut names = Vec::new();
    loop {
        let opened = rest
            .strip_prefix("\\\"")
            .or_else(|| rest.strip_prefix('"'))?;
        let end = opened.find('"')?;
        let name = opened[..end].trim_end_matches('\\').trim();
        if name.is_empty() || name.len() > 60 {
            return None;
        }
        names.push(name.to_string());
        rest = opened[end + 1..].trim_start();
        match rest.strip_prefix(',') {
            Some(after) if after.trim_start().starts_with(['"', '\\']) => {
                rest = after.trim_start();
            }
            _ => break,
        }
    }
    Some(names)
}

/// Every doc named in `contents`, as the doc's stem, with the sections named
/// beside it. `docs` are the stems of `docs/*.md`. A `docs/<name>.md` whose
/// name is not one of them comes back as a citation of a doc that is not there
/// (`sections` empty).
fn citations_in(file: &str, contents: &str, docs: &[String]) -> Vec<Citation> {
    let is_markdown = file.ends_with(".md");
    if !is_markdown && !contents.contains(".md") {
        return Vec::new();
    }
    let (text, lines) = flatten(contents);
    let mut found = Vec::new();

    for (at, _) in text.match_indices(".md") {
        let after = &text[at + 3..];
        if after.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            continue;
        }
        let stem_start = text[..at]
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .map_or(0, |i| i + 1);
        let stem = &text[stem_start..at];
        if stem.is_empty() {
            continue;
        }
        let in_docs = text[..stem_start].ends_with("docs/");
        let known = docs.iter().any(|d| d == stem);
        let alone = !text[..stem_start].ends_with(['/', '.', '-', '_']);
        if !(in_docs || (known && alone)) {
            continue;
        }
        // A path in a string, as a list of files is written, names no section.
        let a_path = text[..stem_start].trim_end_matches("docs/").ends_with('"');
        let sections = if known && !a_path {
            names_after(after).unwrap_or_default()
        } else {
            Vec::new()
        };
        found.push(Citation {
            file: file.to_string(),
            line: lines[stem_start],
            doc: stem.to_string(),
            sections,
        });
    }

    if is_markdown {
        for doc in docs {
            for (at, _) in text.match_indices(&format!("({doc},")) {
                let sections = names_after(&text[at + doc.len() + 2..]);
                if let Some(sections) = sections.filter(|s| !s.is_empty()) {
                    found.push(Citation {
                        file: file.to_string(),
                        line: lines[at],
                        doc: doc.clone(),
                        sections,
                    });
                }
            }
        }
    }
    found
}

/// The headings of a doc, in order, outside code fences, as a citation writes
/// them: without backticks.
fn headings(doc: &str) -> Vec<String> {
    let mut fenced = false;
    let mut found = Vec::new();
    for line in doc.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let hashes = line.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes)
            && let Some(title) = line[hashes..].strip_prefix(' ')
        {
            found.push(title.replace('`', "").trim().to_string());
        }
    }
    found
}

/// The names of `citation` that its doc has no heading for, in the order they
/// are cited: each after the one before it.
fn missing<'a>(citation: &'a Citation, headings: Option<&[String]>) -> Vec<&'a str> {
    let Some(headings) = headings else {
        return vec!["(the doc is not there)"];
    };
    let mut from = 0;
    let mut gone = Vec::new();
    for name in &citation.sections {
        match headings[from..].iter().position(|h| h == name) {
            Some(at) => from += at + 1,
            None => gone.push(name.as_str()),
        }
    }
    gone
}

struct Read {
    citations: Vec<Citation>,
    headings: BTreeMap<String, Vec<String>>,
}

fn read_repository(root: &std::path::Path) -> Read {
    let mut headings_of = BTreeMap::new();
    for file in source_files(root, &["md"]) {
        let name = relative(root, &file);
        if let Some(stem) = name
            .strip_prefix("docs/")
            .and_then(|n| n.strip_suffix(".md"))
            .filter(|n| !n.contains('/'))
            && let Ok(text) = std::fs::read_to_string(&file)
        {
            headings_of.insert(stem.to_string(), headings(&text));
        }
    }
    let docs: Vec<String> = headings_of.keys().cloned().collect();

    let mut citations = Vec::new();
    for file in source_files(root, &EXTENSIONS) {
        let name = relative(root, &file);
        if SAMPLES.iter().any(|(sample, _)| *sample == name) {
            continue;
        }
        if let Ok(contents) = std::fs::read_to_string(&file) {
            citations.extend(citations_in(&name, &contents, &docs));
        }
    }
    Read {
        citations,
        headings: headings_of,
    }
}

#[test]
fn every_section_cited_by_name_is_a_heading_of_its_doc() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let read = read_repository(&root);
    assert!(
        read.headings.len() >= 5 && read.citations.len() >= 50,
        "the reader found {} docs and {} citations: it is not reading this repository",
        read.headings.len(),
        read.citations.len()
    );

    let mut violations = Vec::new();
    for citation in &read.citations {
        let gone = missing(
            citation,
            read.headings.get(&citation.doc).map(Vec::as_slice),
        );
        let gone: Vec<&str> = gone
            .into_iter()
            .filter(|name| {
                !EXCEPTIONS
                    .iter()
                    .any(|(file, quoted, _)| *file == citation.file && quoted == name)
            })
            .collect();
        if !gone.is_empty() {
            violations.push(format!(
                "{}:{} cites docs/{}.md, {}: no such heading",
                citation.file,
                citation.line,
                citation.doc,
                gone.iter()
                    .map(|name| format!("\"{name}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    assert!(
        violations.is_empty(),
        "{} citation(s) name a section its doc does not have. Write the heading that exists, \
         or move the sentence into the code that holds the rule and drop the citation:\n{}",
        violations.len(),
        violations.join("\n")
    );

    print_what_each_section_receives(&read);
}

/// The names `AGENTS.md` gives as examples of a section are headings of some
/// doc.
#[test]
fn the_sections_agents_md_names_as_examples_exist() {
    let Some(root) = repo_root() else {
        return;
    };
    let agents = std::fs::read_to_string(root.join("AGENTS.md")).expect("AGENTS.md reads");
    let (text, _) = flatten(&agents);
    let Some((_, after)) = text.split_once("cites a section by name (") else {
        panic!("AGENTS.md no longer says what a cited section is: update this guard with it");
    };
    let examples = after.split(')').next().unwrap_or_default();
    let names: Vec<&str> = examples.split('"').skip(1).step_by(2).collect();
    assert!(!names.is_empty(), "AGENTS.md gives no example of a section");

    let read = read_repository(&root);
    for name in names {
        assert!(
            read.headings.values().any(|h| h.iter().any(|t| t == name)),
            "AGENTS.md gives \"{name}\" as a section, and no doc has a heading of that name"
        );
    }
}

/// Where `text` cites a rule by a number, `rule 9` or `rules 3 to 8`: the byte
/// each one starts at.
fn numbered_rules(text: &str) -> Vec<usize> {
    let lower = text.to_ascii_lowercase();
    let mut found = Vec::new();
    for word in ["rule ", "rules "] {
        for (at, _) in lower.match_indices(word) {
            let starts_a_word = !lower[..at]
                .chars()
                .next_back()
                .is_some_and(char::is_alphanumeric);
            let a_number_follows =
                lower[at + word.len()..].starts_with(|c: char| c.is_ascii_digit());
            if starts_a_word && a_number_follows {
                found.push(at);
            }
        }
    }
    found.sort_unstable();
    found
}

/// No rule is cited by a number. `AGENTS.md` numbers none, so "rule 9" names
/// nothing a reader can find, and a number outlives the list it counted in.
#[test]
fn no_rule_is_cited_by_a_number() {
    assert_eq!(numbered_rules("(AGENTS.md, rule 9)"), [12]);
    assert_eq!(numbered_rules("Rules 3 to 8 are the hard lines"), [0]);
    assert!(numbered_rules("the rule on messages; a ferrule 9; rule one").is_empty());

    let Some(root) = repo_root() else {
        return;
    };
    let mut violations = Vec::new();
    for file in source_files(&root, &EXTENSIONS) {
        let name = relative(&root, &file);
        if SAMPLES.iter().any(|(sample, _)| *sample == name) {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        let (text, lines) = flatten(&contents);
        for at in numbered_rules(&text) {
            let said: String = text[at..].chars().take(40).collect();
            violations.push(format!("{name}:{}: {said}", lines[at]));
        }
    }
    assert!(
        violations.is_empty(),
        "{} citation(s) of a rule by its number. Name what holds the rule instead: the guard \
         in `crates/snob-core/tests/`, or the doc and its section:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

/// How many citations name each heading of each doc, and how many name the doc
/// alone.
fn print_what_each_section_receives(read: &Read) {
    println!(
        "\ncitations received per section (a chain counts each name; `file` = the doc named alone)"
    );
    for (doc, headings) in &read.headings {
        let of_doc: Vec<&Citation> = read.citations.iter().filter(|c| c.doc == *doc).collect();
        let alone = of_doc.iter().filter(|c| c.sections.is_empty()).count();
        println!(
            "\ndocs/{doc}.md  ({} citation(s), {alone} of the file alone)",
            of_doc.len()
        );
        for heading in headings {
            let count = of_doc
                .iter()
                .filter(|c| c.sections.iter().any(|s| s == heading))
                .count();
            println!("  {count:>3}  {heading}");
        }
    }
}

fn docs() -> Vec<String> {
    ["engine", "instagram", "release", "app"]
        .map(String::from)
        .to_vec()
}

/// A citation as a sample states it: its line, its doc, its sections.
type Found = (usize, String, Vec<String>);

fn sections(file: &str, contents: &str) -> Vec<Found> {
    citations_in(file, contents, &docs())
        .into_iter()
        .map(|c| (c.line, c.doc, c.sections))
        .collect()
}

fn one(line: usize, doc: &str, sections: &[&str]) -> Found {
    (
        line,
        doc.to_string(),
        sections.iter().map(|s| s.to_string()).collect(),
    )
}

/// Each form the repository writes is read, wrapped or not.
#[test]
fn every_form_a_citation_is_written_in_is_read() {
    let cases: [(&str, &str, Vec<Found>); 9] = [
        (
            "a.rs",
            "/// (docs/instagram.md, \"Consent\")",
            vec![one(1, "instagram", &["Consent"])],
        ),
        (
            "a.rs",
            "//! docs/engine.md's \"Signing\n//! out\" order",
            vec![one(1, "engine", &["Signing out"])],
        ),
        (
            "a.toml",
            "# docs/engine.md, under \"Costs worth knowing\"",
            vec![one(1, "engine", &["Costs worth knowing"])],
        ),
        (
            "a.rs",
            "// docs/instagram.md (\"Push-back and retries\") promises",
            vec![one(1, "instagram", &["Push-back and retries"])],
        ),
        (
            "a.rs",
            "// docs/instagram.md files under \"Known walls\"",
            vec![one(1, "instagram", &["Known walls"])],
        ),
        (
            "a.rs",
            "\"as docs/engine.md (\\\"Flags\\\") says\"",
            vec![one(1, "engine", &["Flags"])],
        ),
        (
            "a.toml",
            "# the one place, docs/release.md \"Platforms\".",
            vec![one(1, "release", &["Platforms"])],
        ),
        (
            "a.md",
            "(docs/app.md, \"How it is put together\", \"Reels\")",
            vec![one(1, "app", &["How it is put together", "Reels"])],
        ),
        (
            "AGENTS.md",
            "x\n(engine, \"Migration\n status\")",
            vec![one(2, "engine", &["Migration status"])],
        ),
    ];
    for (file, text, want) in cases {
        assert_eq!(sections(file, text), want, "{text}");
    }
}

/// What is not a citation of a section is not read as one.
#[test]
fn a_doc_named_alone_or_a_bare_word_is_no_citation_of_a_section() {
    assert_eq!(
        sections("a.rs", "// see docs/engine.md for the door"),
        vec![one(1, "engine", &[])]
    );
    assert_eq!(
        sections(
            "a.rs",
            "// docs/app.md, a long sentence, then \"quoted words that are a whole sentence and not a name of any heading at all\""
        ),
        vec![one(1, "app", &[])]
    );
    assert_eq!(
        sections("a.rs", "&[\"docs/engine.md\", \"Pace\"][..]"),
        vec![one(1, "engine", &[])],
        "a path in a string is a file, not a section"
    );
    assert_eq!(
        sections("a.rs", "let x = (app, \"profile-options\");"),
        Vec::<Found>::new()
    );
    assert_eq!(
        sections("a.rs", "// assets/app/README.md and tools/capture/reels.md"),
        Vec::<Found>::new()
    );
}

/// A heading that is gone is caught, one that is there passes, and a `#` inside
/// a code fence is not a heading.
#[test]
fn a_heading_that_is_gone_is_caught_and_one_that_is_there_passes() {
    let doc = "# Title\n\n## Pace\n\n```sh\n# a comment, not a heading\n```\n\n### Known walls\n";
    let found = headings(doc);
    assert_eq!(found, ["Title", "Pace", "Known walls"]);

    let cite = |sections: &[&str]| Citation {
        file: "a.rs".into(),
        line: 1,
        doc: "instagram".into(),
        sections: sections.iter().map(|s| s.to_string()).collect(),
    };
    assert!(missing(&cite(&["Pace"]), Some(&found)).is_empty());
    assert!(missing(&cite(&["Title", "Known walls"]), Some(&found)).is_empty());
    assert_eq!(missing(&cite(&["Consent"]), Some(&found)), ["Consent"]);
    assert_eq!(
        missing(&cite(&["a comment, not a heading"]), Some(&found)),
        ["a comment, not a heading"]
    );
    assert_eq!(
        missing(&cite(&["Known walls", "Pace"]), Some(&found)),
        ["Pace"],
        "a chain is read in order"
    );
    assert_eq!(missing(&cite(&["Pace"]), None), ["(the doc is not there)"]);
}

/// A `docs/<name>.md` that is not a doc is a citation of one that is not there.
#[test]
fn a_doc_that_is_not_there_is_caught() {
    let found = citations_in("a.rs", "// docs/gone.md, \"Pace\"", &docs());
    assert_eq!(found.len(), 1);
    assert!(found[0].sections.is_empty());
    assert_eq!(missing(&found[0], None), ["(the doc is not there)"]);
}
