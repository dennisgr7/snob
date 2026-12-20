mod common;
use common::{relative, repo_root, source_files};

use std::path::{Path, PathBuf};

const THIS_FILE: &str = "crates/snob-core/tests/language.rs";

const GENERATED: [&str; 1] = ["pnpm-lock.yaml"];

struct Guard {
    extensions: &'static [&'static str],
    marker: Option<&'static str>,
    skip_line: fn(&str) -> bool,
    detect: fn(&str) -> Option<String>,
}

impl Guard {
    fn violations(&self, root: &Path, files: &[PathBuf]) -> Vec<String> {
        let mut violations = Vec::new();
        for file in files {
            let read_here = file
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| self.extensions.contains(&e));
            let relative = relative(root, file);
            let generated = file
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| GENERATED.contains(&n));
            if !read_here || generated || relative == THIS_FILE {
                continue;
            }

            let Ok(contents) = std::fs::read_to_string(file) else {
                continue;
            };

            for (number, line) in contents.lines().enumerate() {
                if self.marker.is_some_and(|marker| line.contains(marker)) || (self.skip_line)(line)
                {
                    continue;
                }
                if let Some(found) = (self.detect)(line) {
                    violations.push(format!("{relative}:{}: {found}", number + 1));
                }
            }
        }
        violations
    }

    fn in_the_repository(&self) -> Vec<String> {
        let Some(root) = repo_root() else {
            return Vec::new();
        };
        self.violations(&root, &source_files(&root, self.extensions))
    }
}

const SPANISH_CHARS: [char; 15] = [
    'á', 'é', 'í', 'ó', 'ú', 'Á', 'É', 'Í', 'Ó', 'Ú', 'ñ', 'Ñ', '¿', '¡', '»',
];

const SPANISH_SUFFIXES: [&str; 13] = [
    "cion", "ciones", "miento", "mientos", "mente", "ando", "iendo", "ados", "adas", "idos",
    "idas", "aron", "aban",
];

const SUFFIX_EXCEPTIONS: [&str; 8] = [
    "commando",
    "commands",
    "avocados",
    "tornados",
    "desperados",
    "aficionados",
    "suspicion",
    "coercion",
];

const SPANISH_WORDS: [&str; 44] = [
    "motivo",
    "aviso",
    "instantanea",
    "presupuesto",
    "recorrido",
    "ritmo",
    "cancelacion",
    "desenlace",
    "procedencia",
    "entorno",
    "usuario",
    "usuarios",
    "cuenta",
    "cuentas",
    "seguidores",
    "seguidos",
    "peticion",
    "peticiones",
    "pagina",
    "paginas",
    "consulta",
    "fichero",
    "archivo",
    "carpeta",
    "llavero",
    "enfriamiento",
    "espera",
    "guardar",
    "borrar",
    "buscar",
    "escribir",
    "porque",
    "aunque",
    "mientras",
    "tambien",
    "cuando",
    "donde",
    "siempre",
    "nunca",
    "hasta",
    "desde",
    "entre",
    "mejor",
    "puede",
];

const OLD_NAMES: [&str; 13] = [
    "Motivo",
    "Instantanea",
    "Presupuesto",
    "Recorrido",
    "Ritmo",
    "Cancelacion",
    "Desenlace",
    "Procedencia",
    "Entorno",
    "snapshots_utiles",
    "emision_ms",
    "rafaga_ms",
    "SNOB_IGNORAR_ENFRIAMIENTO",
];

const EXTENSIONS: [&str; 10] = [
    "rs", "sql", "md", "toml", "yml", "yaml", "sh", "ps1", "rb", "json",
];

const SPANISH: Guard = Guard {
    extensions: &EXTENSIONS,
    marker: Some("i18n-allow"),
    skip_line: |_| false,
    detect: spanish_in,
};

#[test]
fn no_spanish_is_left_in_the_repository() {
    let violations = SPANISH.in_the_repository();
    assert!(
        violations.is_empty(),
        "Spanish found in {} place(s). This repository is written in English, and Spanish lives \
         only in the app's `.ftl` files (docs/release.md, \"Language\"). Translate it; a line that \
         must say a Spanish word on purpose carries `i18n-allow`:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

const BRITISH: [&str; 19] = [
    "ageing",
    "behaviour",
    "cancelling",
    "cancelled",
    "centred",
    "colour",
    "equalled",
    "honoured",
    "judgement",
    "labelled",
    "licence",
    "neighbouring",
    "neighbours",
    "neighbour",
    "recognising",
    "recognised",
    "recognise",
    "travelling",
    "travelled",
];

const SPELLING: Guard = Guard {
    extensions: &EXTENSIONS,
    marker: Some("spelling-allow"),
    skip_line: |_| false,
    detect: british_in,
};

#[test]
fn us_spelling_is_what_the_repository_writes() {
    let violations = SPELLING.in_the_repository();
    assert!(
        violations.is_empty(),
        "British spelling found in {} place(s). Write US spelling (docs/release.md, \"Language\"); \
         a line that must keep the British word carries `spelling-allow`:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

fn british_in(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    BRITISH
        .iter()
        .find(|word| whole_word(&lower, word))
        .map(|word| (*word).to_string())
}

fn whole_word(haystack: &str, needle: &str) -> bool {
    let mut from = 0;
    while let Some(at) = haystack[from..].find(needle) {
        let start = from + at;
        let end = start + needle.len();
        let before_ok = start == 0
            || !haystack[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphabetic());
        let after_ok = !haystack[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic());
        if before_ok && after_ok {
            return true;
        }
        from = end;
    }
    false
}

#[test]
fn the_spelling_guard_knows_a_word_from_a_word_that_contains_one() {
    assert_eq!(
        british_in("the walk was cancelled"),
        Some("cancelled".into())
    );
    assert_eq!(
        british_in("neighbouring pages"),
        Some("neighbouring".into()),
        "the longer form names itself"
    );
    assert_eq!(
        british_in("Behaviour at the edge"),
        Some("behaviour".into())
    );

    assert_eq!(
        british_in("cancellation is spelled this way in both"),
        None,
        "two Ls is correct US English and there are twenty of these"
    );
    assert_eq!(british_in("the walk was canceled"), None);
    assert_eq!(
        british_in("licenced"),
        None,
        "whole words only, or the list has to grow a form for every suffix"
    );
}

fn spanish_in(line: &str) -> Option<String> {
    if let Some(c) = line.chars().find(|c| SPANISH_CHARS.contains(c)) {
        return Some(format!("Spanish character '{c}'"));
    }

    for name in OLD_NAMES {
        if line.contains(name) {
            return Some(format!("old name \"{name}\""));
        }
    }

    for word in words_of(line) {
        let lower = word.to_lowercase();
        if lower.len() < 4 || SUFFIX_EXCEPTIONS.contains(&lower.as_str()) {
            continue;
        }
        if SPANISH_WORDS.contains(&lower.as_str()) {
            return Some(format!("Spanish word \"{word}\""));
        }
        if lower.len() >= 6 && SPANISH_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
            return Some(format!("Spanish ending in \"{word}\""));
        }
    }

    None
}

fn words_of(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
}

fn stray_spaces_in(line: &str) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != ' ' {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i] == ' ' {
            i += 1;
        }
        if i - start < 3 || start == 0 || i == chars.len() {
            continue;
        }
        let before = chars[start - 1];
        let after = chars[i];
        let mid_sentence =
            before.is_ascii_lowercase() && (after.is_ascii_lowercase() || after == '{');
        let after_a_break = i - start >= 8
            && (matches!(before, ',' | '-') || before.is_ascii_lowercase())
            && (after.is_ascii_lowercase() || after == '"' || after == '\\');
        if mid_sentence || after_a_break {
            return Some(format!("{} spaces mid-sentence", i - start));
        }
    }
    None
}

#[test]
fn a_rejoined_continuation_is_caught_and_deliberate_alignment_is_not() {
    for caught in [
        r#"    "text/html,application/xml;q=0.9,                 image/webp,*/*""#,
        r#"    "at least 32 characters. Generate one --              \"openssl rand -hex 32\"""#,
        r#"    "id, account_pk, kind,                                 declared_count""#,
        r#"    "a secret has to be at least {FLOOR} and this one is              {length}.""#,
        r#"    "the session stored for account {} is account {}'s; log in again with              \"snob login\"","#,
    ] {
        assert!(
            stray_spaces_in(caught).is_some(),
            "missed a rejoined continuation: {caught}"
        );
    }
    for left_alone in [
        r#"             is_private  = coalesce(excluded.is_private,  users.is_private),"#,
        r#"        for input in ["", "   ", "noseparator"] {"#,
        "///   - a bullet in a doc comment, indented on purpose",
    ] {
        assert!(
            stray_spaces_in(left_alone).is_none(),
            "reported deliberate alignment: {left_alone}"
        );
    }
}

fn is_an_example_row(line: &str) -> bool {
    line.starts_with("  snob ")
}

const LAYOUT: Guard = Guard {
    extensions: &["rs"],
    marker: Some("layout-allow"),
    skip_line: is_an_example_row,
    detect: stray_spaces_in,
};

#[test]
fn no_run_of_spaces_is_left_inside_a_sentence() {
    let violations = LAYOUT.in_the_repository();
    assert!(
        violations.is_empty(),
        "{} sentence(s) with a run of spaces in them: a string written with a `\\` continuation \
         keeps the next line's indentation once `cargo fmt` joins the line, and the person \
         reads it. Break the sentence at a space or put it on one line; a deliberate alignment \
         carries `layout-allow`:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

fn at_name_in_a_command(line: &str) -> Option<String> {
    let mut rest = line;
    while let Some(at) = rest.find("snob ") {
        let after = &rest[at + "snob ".len()..];
        let command = after.split(['"', '`']).next().unwrap_or(after);
        if command.contains('@') {
            return Some(format!("snob {}", command.trim_end()));
        }
        rest = after;
    }
    None
}

const AT_NAME: Guard = Guard {
    extensions: &EXTENSIONS,
    marker: None,
    skip_line: |_| false,
    detect: at_name_in_a_command,
};

#[test]
fn no_command_is_written_with_an_at_name_to_type_back() {
    let violations = AT_NAME.in_the_repository();
    assert!(
        violations.is_empty(),
        "{} command(s) a reader would copy and lose the name from: PowerShell swallows an at \
         sign. Write the name without it (there is no escape hatch):\n{}",
        violations.len(),
        violations.join("\n")
    );
}

#[test]
fn it_catches_the_three_kinds_of_giveaway() {
    assert!(spanish_in("// la paginación").is_some());
    assert!(spanish_in("let desplazamiento = 1;").is_some());
    assert!(spanish_in("// esto es un fichero").is_some());
    assert!(spanish_in("struct Motivo;").is_some());
}

#[test]
fn it_does_not_flag_ordinary_english() {
    for line in [
        "let error = red_channel();",
        "// the final base value is normal",
        "fn find(&self) -> Option<User>",
        "// this is a real, simple, general purpose comment",
        "let total = sin(x) + cos(y);",
        "// no data, so the result is None",
        "pub const HARD_PAGE_CAP: u32 = 2_000;",
        "// commands are parsed here",
        "// the walk is resumed from the stored cursor",
        "// checking whether the counter moved",
    ] {
        assert!(spanish_in(line).is_none(), "false positive on: {line}");
    }
}

#[test]
fn a_hole_punched_in_a_sentence_is_found() {
    assert!(stray_spaces_in("so nothing will send      {it}. They expire").is_some());
    assert!(stray_spaces_in("says nothing about      having served").is_some());
}

#[test]
fn deliberate_layout_is_not_a_hole() {
    for line in [
        r#"format!("Origin:   {}", session.origin)"#,
        r#"text.contains("Account:      @someone")"#,
        r#""JOIN users u            ON u.pk = h.pk""#,
        r#""full_name   = coalesce(excluded.full_name,   users.full_name)""#,
        "let total = sin(x) + cos(y);",
        "// the walk is resumed from the stored cursor",
        "        indented(code);",
    ] {
        assert!(stray_spaces_in(line).is_none(), "false positive on: {line}");
    }
}

#[test]
fn a_command_that_hands_over_an_at_name_is_found() {
    assert!(
        at_name_in_a_command(r#"row.push_str("  for details, run \"snob fans @someone\"")"#)
            .is_some()
    );
    assert!(at_name_in_a_command("Run `snob followers @someone` once.").is_some());
    assert!(at_name_in_a_command("    snob unfollowers @someone").is_some());
}

#[test]
fn prose_around_a_command_is_not_the_command() {
    for line in [
        r#"Run \"snob followers {}\" once and the monitor will have @someone stored."#,
        "Run `snob scan someone` to see @someone's picture.",
        "A username may be written with or without a leading @.",
        r#"assert!(text.contains("for details, run \"snob fans someone\""));"#,
        "  snob unfollowers                    who does not follow you back",
    ] {
        assert!(
            at_name_in_a_command(line).is_none(),
            "false positive on: {line}"
        );
    }
}

#[test]
fn the_escape_hatch_is_honored_by_the_caller() {
    assert!(spanish_in("valor = 'usuario' // i18n-allow").is_some());
}

#[test]
fn every_guard_reports_a_planted_offense_and_skips_what_it_should() {
    let root = std::env::temp_dir().join(format!("snob-language-{}", std::process::id()));
    let every = EVERY_EXTENSION.as_slice();
    let all_markers = "i18n-allow spelling-allow layout-allow";

    let spanish = (&SPANISH, "the usuario", "i18n-allow");
    planted(&root.join("spanish"), spanish, every, &[1, 3]);
    let spelling = (&SPELLING, "it was cancelled", "spelling-allow");
    planted(&root.join("spelling"), spelling, every, &[1, 3]);
    let layout = (
        &LAYOUT,
        "says nothing about      having served",
        "layout-allow",
    );
    planted(&root.join("layout"), layout, &["rs"], &[1]);
    let at_name = (&AT_NAME, "run `snob fans @someone`", all_markers);
    planted(&root.join("at-name"), at_name, every, &[1, 2, 3]);

    let _ = std::fs::remove_dir_all(&root);
}

const EVERY_EXTENSION: [&str; 10] = [
    "rs", "sql", "md", "toml", "yml", "yaml", "sh", "ps1", "rb", "json",
];

fn planted(
    dir: &Path,
    (guard, offense, marker): (&Guard, &str, &str),
    read: &[&str],
    lines: &[u32],
) {
    std::fs::create_dir_all(dir.join("crates/snob-core/tests")).unwrap();
    let contents = format!("{offense}\n{offense} {marker}\n  snob {offense}\n");

    let mut files = Vec::new();
    for extension in EVERY_EXTENSION.iter().chain(&["txt"]) {
        let file = dir.join(format!("planted.{extension}"));
        std::fs::write(&file, &contents).unwrap();
        files.push(file);
    }
    let exempt = dir.join(THIS_FILE);
    std::fs::write(&exempt, &contents).unwrap();
    files.push(exempt);
    for name in GENERATED {
        let generated = dir.join(name);
        std::fs::write(&generated, &contents).unwrap();
        files.push(generated);
    }
    files.push(dir.join("missing.rs"));

    let found = guard.violations(dir, &files);

    let expected: Vec<String> = read
        .iter()
        .flat_map(|extension| {
            lines
                .iter()
                .map(move |n| format!("planted.{extension}:{n}"))
        })
        .collect();
    let reported: Vec<String> = found
        .iter()
        .map(|line| line.splitn(3, ':').take(2).collect::<Vec<_>>().join(":"))
        .collect();
    assert_eq!(reported, expected, "{offense}: {found:#?}");
    assert_eq!(
        found[0],
        format!("planted.rs:1: {}", (guard.detect)(offense).unwrap())
    );
}
