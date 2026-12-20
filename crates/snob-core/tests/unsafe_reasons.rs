mod common;
use common::{relative, repo_root, source_files};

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
                    continue;
                }
                abi
            }
            None => rest,
        };
        if rest.starts_with("fn(") || rest.starts_with("fn (") {
            continue;
        }
        if rest.starts_with('(') {
            continue;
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
            continue;
        };
        found.push(kind);
    }
    found
}

fn says_why(comment: &str, kind: &str) -> bool {
    comment.contains("SAFETY:") || (kind == "fn" && comment.contains("# Safety"))
}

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

fn has_a_reason_above(lines: &[&str], at: usize, kind: &str) -> bool {
    let mut code_lines = 0;
    for line in lines[..at].iter().rev() {
        let line = line.trim();
        if line.starts_with("//") {
            if says_why(line, kind) {
                return true;
            }
        } else if line.starts_with("#[") {
        } else if line.is_empty() {
            return false;
        } else {
            if line.ends_with([';', '{', '}']) || code_lines >= 6 {
                return false;
            }
            code_lines += 1;
        }
    }
    false
}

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
        "{} `unsafe` have no reason beside them: an `unsafe` is a promise the compiler does not \
         check, and clippy's `undocumented_unsafe_blocks` runs on Linux alone. Say, in a \
         `// SAFETY:` comment directly above (an `unsafe fn` may have a `# Safety` section \
         instead), what makes it sound here, never what it does:\n{}",
        violations.len(),
        violations.join("\n")
    );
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
