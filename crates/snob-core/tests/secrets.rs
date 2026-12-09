//! A `Secret` never reaches a log or a print (AGENTS.md, rule 9).
//!
//! `Secret`'s `Debug` implementation prints `<hidden>`, which keeps accidental
//! logging safe only until a call site writes `.expose()` inside a logging or
//! printing macro. This guard walks every production `.rs` file of `crates/`
//! and `apps/` and fails if `.expose(` appears inside a logging or printing
//! macro outside [`ALLOWED_REVEALS`], which lists the places that reveal a
//! secret to its owner on purpose.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// Directories whose production sources are scanned.
const ROOTS: [&str; 2] = ["crates/", "apps/"];

/// Logging and printing macro names whose arguments must not call `.expose()`.
const MACROS: [&str; 12] = [
    "trace", "debug", "info", "warn", "error", "event", "println", "print", "eprintln", "eprint",
    "dbg", "say",
];

/// Places that reveal a secret to its owner on purpose, each with its reason.
const ALLOWED_REVEALS: [(&str, &str); 1] = [(
    "crates/snob-cli/src/commands/mcp_key.rs",
    "prints the MCP key to a terminal (or with --print) when the person makes or reveals it",
)];

/// Every production `.rs` file under `crates/*/src/` and `apps/*/src/`.
fn production_sources(root: &std::path::Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            let in_root = ROOTS.iter().any(|prefix| name.starts_with(prefix));
            if !in_root || !name.contains("/src/") {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect();
    let tests = test_modules(&files);
    files.retain(|(name, _)| !is_test_file(name, &tests));
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// Every logging or printing macro invocation in `source`'s production lines
/// whose argument tokens call `.expose(`.
fn exposed_in_logs_or_prints(file: &str, source: &str) -> Vec<String> {
    let lines = production_lines(source);
    let mut joined = String::new();
    let mut line_starts: Vec<(usize, usize)> = Vec::with_capacity(lines.len());
    for (num, text) in lines {
        line_starts.push((joined.len(), num));
        joined.push_str(text);
        joined.push('\n');
    }

    let line_of = |offset: usize| -> usize {
        match line_starts.binary_search_by_key(&offset, |(start, _)| *start) {
            Ok(idx) => line_starts[idx].1,
            Err(idx) => line_starts[idx.saturating_sub(1)].1,
        }
    };

    let bytes = joined.as_bytes();
    let mut violations = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i = skip_line_comment(bytes, i);
            continue;
        }
        if bytes[i] == b'"' {
            i = skip_string(bytes, i);
            continue;
        }
        if bytes[i] == b'\''
            && let Some(next) = try_skip_char(bytes, i)
        {
            i = next;
            continue;
        }
        if bytes[i] == b'r' && is_raw_string_start(bytes, i) {
            i = skip_raw_string(bytes, i);
            continue;
        }
        if is_ident_start(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let ident = &joined[start..i];
            if MACROS.contains(&ident) {
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && bytes[j] == b'!' {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < bytes.len() && matches!(bytes[j], b'(' | b'[' | b'{') {
                        let end = match_delim(bytes, j);
                        let args = &joined[j..end];
                        if calls_expose(args) {
                            let line = line_of(start);
                            violations.push(format!("{file}:{line}: `{ident}!` calls `.expose()`"));
                        }
                        i = end;
                        continue;
                    }
                }
            }
            continue;
        }
        i += 1;
    }
    violations
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn skip_line_comment(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 2;
    while i < bytes.len() && bytes[i] != b'\n' {
        i += 1;
    }
    i
}

fn try_skip_char(bytes: &[u8], start: usize) -> Option<usize> {
    if start + 2 >= bytes.len() {
        return None;
    }
    if bytes[start + 1] == b'\\' {
        let mut i = start + 2;
        while i < bytes.len() && i <= start + 10 {
            if bytes[i] == b'\'' {
                return Some(i + 1);
            }
            i += 1;
        }
        return None;
    }
    if bytes[start + 2] == b'\'' {
        return Some(start + 3);
    }
    None
}

fn skip_string(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn is_raw_string_start(bytes: &[u8], start: usize) -> bool {
    if start > 0 && is_ident_continue(bytes[start - 1]) {
        return false;
    }
    let mut i = start + 1;
    while i < bytes.len() && bytes[i] == b'#' {
        i += 1;
    }
    i < bytes.len() && bytes[i] == b'"'
}

fn skip_raw_string(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    let mut hashes = 0usize;
    while i < bytes.len() && bytes[i] == b'#' {
        hashes += 1;
        i += 1;
    }
    i += 1; // opening '"'
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let mut matched = 0;
            while matched < hashes
                && i + 1 + matched < bytes.len()
                && bytes[i + 1 + matched] == b'#'
            {
                matched += 1;
            }
            if matched == hashes {
                return i + 1 + hashes;
            }
        }
        i += 1;
    }
    bytes.len()
}

fn match_delim(bytes: &[u8], open: usize) -> usize {
    let (opener, closer) = match bytes[open] {
        b'(' => (b'(', b')'),
        b'[' => (b'[', b']'),
        b'{' => (b'{', b'}'),
        _ => return open + 1,
    };
    let mut depth = 0usize;
    let mut i = open;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i = skip_line_comment(bytes, i);
            continue;
        }
        if bytes[i] == b'"' {
            i = skip_string(bytes, i);
            continue;
        }
        if bytes[i] == b'\''
            && let Some(next) = try_skip_char(bytes, i)
        {
            i = next;
            continue;
        }
        if bytes[i] == b'r' && is_raw_string_start(bytes, i) {
            i = skip_raw_string(bytes, i);
            continue;
        }
        if bytes[i] == opener {
            depth += 1;
        } else if bytes[i] == closer {
            depth -= 1;
            if depth == 0 {
                return i + 1;
            }
        }
        i += 1;
    }
    bytes.len()
}

/// Whether `args` calls `.expose(` outside string literals and comments.
fn calls_expose(args: &str) -> bool {
    let bytes = args.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i = skip_line_comment(bytes, i);
            continue;
        }
        if bytes[i] == b'"' {
            i = skip_string(bytes, i);
            continue;
        }
        if bytes[i] == b'\''
            && let Some(next) = try_skip_char(bytes, i)
        {
            i = next;
            continue;
        }
        if bytes[i] == b'r' && is_raw_string_start(bytes, i) {
            i = skip_raw_string(bytes, i);
            continue;
        }
        if args[i..].starts_with(".expose(") {
            return true;
        }
        i += 1;
    }
    false
}

#[test]
fn no_secret_is_exposed_inside_a_log_or_print_macro() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = production_sources(&root);
    assert!(
        files.len() > 100,
        "the walk read {} production files, so it is not reading the workspace",
        files.len()
    );
    let mut violations = Vec::new();
    for (name, contents) in &files {
        if ALLOWED_REVEALS.iter().any(|(path, _)| path == name) {
            continue;
        }
        violations.extend(exposed_in_logs_or_prints(name, contents));
    }
    assert!(
        violations.is_empty(),
        "a secret's `.expose()` appears inside a logging or printing macro:\n{}\n\n\
         Log a fingerprint or omit the secret instead; if this place reveals a secret to its \
         owner on purpose, add it to ALLOWED_REVEALS with its reason.",
        violations.join("\n")
    );
}

#[test]
fn every_allowed_reveal_exists_and_says_why() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    for (path, reason) in ALLOWED_REVEALS {
        assert!(!reason.trim().is_empty(), "{path} has no reason");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} could not be read: {e}"));
        assert!(
            !exposed_in_logs_or_prints(path, &contents).is_empty(),
            "{path} no longer reveals a secret through a print macro: remove it from ALLOWED_REVEALS"
        );
    }
}

#[test]
fn an_exposed_secret_in_a_log_or_print_is_caught() {
    let planted = "\
// tracing::debug!(\"{}\", secret.expose());
fn send(secret: &Secret) {
    let header = HeaderValue::try_from(secret.expose());
    tracing::debug!(\"cookie {}\", secret.expose());
    tracing::warn!(
        token = secret.expose(),
        \"push-back\"
    );
    println!(\"{}\", secret.expose());
    eprintln!(\"failed: {}\", secret.expose());
    dbg!(secret.expose());
    ui::say!(\"{}\", secret.expose());
    tracing::info!(\"literal .expose() inside a string is not a call\");
}
#[cfg(test)]
mod tests {
    fn check(secret: &Secret) {
        println!(\"{}\", secret.expose());
    }
}
";
    let caught = exposed_in_logs_or_prints("crates/snob-engine/src/example.rs", planted);
    assert_eq!(
        caught,
        [
            "crates/snob-engine/src/example.rs:4: `debug!` calls `.expose()`",
            "crates/snob-engine/src/example.rs:5: `warn!` calls `.expose()`",
            "crates/snob-engine/src/example.rs:9: `println!` calls `.expose()`",
            "crates/snob-engine/src/example.rs:10: `eprintln!` calls `.expose()`",
            "crates/snob-engine/src/example.rs:11: `dbg!` calls `.expose()`",
            "crates/snob-engine/src/example.rs:12: `say!` calls `.expose()`",
        ]
    );
}
