//! Every module opens with its `//!` header, and every `unsafe` says why it
//! is sound (AGENTS.md, rule 15).
//!
//! What a module does, and why, is written in that module, and an agent is told
//! to read a file's header before changing it, so a module with no header is a
//! file it is told to read and cannot. And `unsafe` is a promise the compiler
//! does not check: the reason has to be next to it for the reviewer, and the
//! `clippy::undocumented_unsafe_blocks` lint that holds blocks to it runs on
//! Linux alone, so the code only Windows and macOS compile is read here.
//!
//! - **Headers** (`every_module_opens_with_its_header`): the first line of every
//!   file of a crate's `src/` and of the app's, after any `#![...]`, is a `//!`
//!   line. A module that holds only tests (`#[cfg(test)] mod tests;`) is the
//!   one kind that needs none. How *short* a header is stays a matter of
//!   review: nothing here counts lines.
//! - **`unsafe`** (`every_unsafe_says_why`): a block, an `impl`, a `trait` and a
//!   `fn` have a `// SAFETY:` comment on the line, in the comment lines above it
//!   (or above the statement it is in), or at the top of the block; an `unsafe
//!   fn` may instead have a `# Safety` section in its doc. **Not read**: an
//!   `unsafe extern "C" { ... }` block, which only declares what a call must then
//!   justify, an `unsafe extern "system" fn` callback, whose signature is the
//!   system's and whose unsafe operations carry their own reason, a
//!   function-pointer *type*, and `#[unsafe(...)]` attributes.
//!
//! **When this fails**, write the header or the reason. For `unsafe`, the reason
//! is what makes the operation sound here, never what it does: a pointer that is
//! valid for as long as it is used, a descriptor this process owns and closes
//! once.

mod common;
use common::{is_test_file, relative, repo_root, source_files, test_modules};

/// Where a header is required: the source of each crate and of the app.
fn needs_a_header(name: &str) -> bool {
    let mut parts = name.split('/');
    let (top, _, third) = (parts.next(), parts.next(), parts.next());
    (top == Some("crates") || top == Some("apps")) && third == Some("src")
}

/// Whether `contents` opens with a `//!` line, after blank lines and `#![...]`
/// attributes.
fn opens_with_a_header(contents: &str) -> bool {
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with("#![") {
            continue;
        }
        return line.starts_with("//!");
    }
    false
}

#[test]
fn every_module_opens_with_its_header() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let sources: Vec<(String, String)> = source_files(&root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(&root, &file);
            needs_a_header(&name).then(|| Some((name, std::fs::read_to_string(&file).ok()?)))?
        })
        .collect();
    assert!(
        sources.len() > 300,
        "the walk read {} modules: it is not reading the crates",
        sources.len()
    );
    let tests = test_modules(&sources);
    let missing: Vec<&str> = sources
        .iter()
        .filter(|(name, contents)| !is_test_file(name, &tests) && !opens_with_a_header(contents))
        .map(|(name, _)| name.as_str())
        .collect();
    assert!(
        missing.is_empty(),
        "{} module(s) have no `//!` header. Open each with one or two sentences that say what \
         the module does and why it exists, so the next reader knows before changing it:\n{}",
        missing.len(),
        missing.join("\n")
    );
}

/// `line` with its string literals emptied and its trailing `//` comment cut.
fn code_of(line: &str) -> String {
    let mut code = String::new();
    let mut in_string = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if in_string {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => {
                    in_string = false;
                    code.push('"');
                }
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
            code.push('"');
        } else if c == '/' && chars.peek() == Some(&'/') {
            break;
        } else {
            code.push(c);
        }
    }
    code
}

/// What follows each `unsafe` of `code` that makes a promise: its kind, and
/// the rest of the line.
fn promises_in(code: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    for (at, _) in code.match_indices("unsafe") {
        let before = code[..at].chars().next_back();
        let rest = &code[at + 6..];
        let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if before.is_some_and(is_name) || rest.chars().next().is_some_and(is_name) {
            continue;
        }
        let rest = rest.trim_start();
        let rest = match rest.strip_prefix("extern") {
            Some(abi) => {
                let abi = abi.trim_start();
                let abi = abi
                    .strip_prefix('"')
                    .and_then(|a| a.split_once('"'))
                    .map_or(abi, |(_, after)| after)
                    .trim_start();
                if abi.is_empty() || abi.starts_with('{') || abi.starts_with("fn") {
                    // A block that declares foreign items, or a callback the
                    // system calls: the signature is the system's, and what it
                    // does unsafely inside says why where it does it.
                    continue;
                }
                abi
            }
            None => rest,
        };
        if rest.starts_with("fn(") || rest.starts_with("fn (") {
            continue; // a function-pointer type
        }
        if rest.starts_with('(') {
            continue; // `#[unsafe(no_mangle)]`
        }
        let kind = if rest.starts_with("impl ") || rest.starts_with("impl<") {
            "impl"
        } else if rest.starts_with("trait ") {
            "trait"
        } else if rest.starts_with("fn ") {
            "fn"
        } else if rest.is_empty() || rest.starts_with('{') {
            "block"
        } else {
            continue; // prose, not code
        };
        found.push(kind);
    }
    found
}

fn says_why(comment: &str, kind: &str) -> bool {
    comment.contains("SAFETY:") || (kind == "fn" && comment.contains("# Safety"))
}

/// Each `unsafe` of `contents` with no reason beside it: its line and its kind.
fn without_a_reason(contents: &str) -> Vec<(usize, &'static str)> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        for kind in promises_in(&code_of(line)) {
            if line.contains("//") && says_why(line.split_once("//").map_or("", |(_, c)| c), kind) {
                continue;
            }
            if has_a_reason_above(&lines, at, kind) || has_a_reason_inside(&lines, at, kind) {
                continue;
            }
            found.push((at + 1, kind));
        }
    }
    found
}

/// The comment lines directly above line `at`, or above the statement it is
/// in, say why.
fn has_a_reason_above(lines: &[&str], at: usize, kind: &str) -> bool {
    let mut code_lines = 0;
    for line in lines[..at].iter().rev() {
        let line = line.trim();
        if line.starts_with("//") {
            if says_why(line, kind) {
                return true;
            }
        } else if line.starts_with("#[") {
            // An attribute sits between the comment and its item.
        } else if line.is_empty() {
            return false;
        } else {
            // A line of the statement the `unsafe` is in, if it goes on.
            if line.ends_with([';', '{', '}']) || code_lines >= 6 {
                return false;
            }
            code_lines += 1;
        }
    }
    false
}

/// The comment lines at the top of the block opened on line `at` say why.
fn has_a_reason_inside(lines: &[&str], at: usize, kind: &str) -> bool {
    lines[at + 1..]
        .iter()
        .map(|line| line.trim())
        .take_while(|line| line.starts_with("//"))
        .any(|line| says_why(line, kind))
}

#[test]
fn every_unsafe_says_why() {
    let Some(root) = repo_root() else {
        return;
    };
    let files = source_files(&root, &["rs"]);
    assert!(files.len() > 300, "the walk read {} files", files.len());
    let mut violations = Vec::new();
    let mut seen = 0;
    for file in files {
        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        if !contents.contains("unsafe") {
            continue;
        }
        let name = relative(&root, &file);
        seen += contents
            .lines()
            .map(|l| promises_in(&code_of(l)).len())
            .sum::<usize>();
        for (line, kind) in without_a_reason(&contents) {
            violations.push(format!("{name}:{line}: unsafe {kind}"));
        }
    }
    assert!(
        seen > 100,
        "the reader found {seen} unsafe: it is not reading the code"
    );
    assert!(
        violations.is_empty(),
        "{} `unsafe` have no reason beside them. Say, in a `// SAFETY:` comment directly above \
         (an `unsafe fn` may have a `# Safety` section instead), what makes it sound here:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

#[test]
fn a_module_without_its_header_is_caught_and_one_with_it_passes() {
    assert!(opens_with_a_header("//! What it does.\n\nuse std::fmt;\n"));
    assert!(opens_with_a_header(
        "#![allow(dead_code)]\n//! What it does.\n"
    ));
    assert!(!opens_with_a_header("use std::fmt;\n//! Too late.\n"));
    assert!(!opens_with_a_header(
        "// A comment, not a header.\nfn main() {}\n"
    ));
    assert!(!opens_with_a_header(""));
    assert!(needs_a_header("crates/snob-core/src/lib.rs"));
    assert!(needs_a_header("apps/desktop/src/main.rs"));
    assert!(!needs_a_header("crates/snob-core/tests/docs.rs"));
}

#[test]
fn an_unsafe_with_no_reason_is_caught_and_one_with_it_passes() {
    let bare = "fn f() {\n  unsafe { libc::close(fd) };\n}\n";
    assert_eq!(without_a_reason(bare), [(2, "block")]);

    let above =
        "fn f() {\n  // SAFETY: `fd` is ours and closed once.\n  unsafe { libc::close(fd) };\n}\n";
    assert!(without_a_reason(above).is_empty());

    let statement = "let n = foo(\n  // SAFETY: valid for the call.\n  unsafe { bar() },\n);\nlet m = baz(\n  unsafe { bar() },\n);\n";
    assert_eq!(without_a_reason(statement), [(6, "block")]);

    let long = "// SAFETY: the whole contract of `pre_exec`.\n//\n// And a second paragraph.\nunsafe {\n  command.pre_exec(f);\n}\n";
    assert!(without_a_reason(long).is_empty());

    let inside = "unsafe {\n  // SAFETY: owned here.\n  close(fd);\n}\n";
    assert!(without_a_reason(inside).is_empty());

    let trailing = "let n = unsafe { bar() }; // SAFETY: pure.\n";
    assert!(without_a_reason(trailing).is_empty());

    let blank = "// SAFETY: stale, about the item above.\n\nunsafe impl Send for Job {}\n";
    assert_eq!(without_a_reason(blank), [(3, "impl")]);

    let item = "// SAFETY: a handle is a number.\nunsafe impl Send for Job {}\nunsafe impl Sync for Job {}\n";
    assert_eq!(without_a_reason(item), [(3, "impl")]);

    let documented = "/// Reads it.\n///\n/// # Safety\n///\n/// `process` is open.\npub unsafe fn of(process: HANDLE) -> User {\n";
    assert!(without_a_reason(documented).is_empty());
    assert_eq!(without_a_reason("pub unsafe fn of() {}\n"), [(1, "fn")]);
    assert_eq!(
        without_a_reason("// SAFETY: x\npub unsafe trait Token {}\n"),
        []
    );
    assert_eq!(
        without_a_reason("pub unsafe trait Token {}\n"),
        [(1, "trait")]
    );

    let not_promises = "unsafe extern \"C\" {\n  fn nw_start();\n}\ntype Filter = unsafe extern \"system\" fn(*const u8) -> i32;\n#[unsafe(no_mangle)]\nlet s = \"unsafe { not code }\";\nlet unsafe_code = 1;\n";
    assert!(without_a_reason(not_promises).is_empty());
    assert!(without_a_reason("unsafe extern \"system\" fn heard(code: u32) {\n").is_empty());
}
