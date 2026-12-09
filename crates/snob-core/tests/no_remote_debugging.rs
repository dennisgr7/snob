//! Snob drives Chromium over `--remote-debugging-pipe` and never opens a
//! `--remote-debugging-port` TCP socket.
//!
//! Opening a localhost debugging port exposes the signed-in browser session to
//! every other process on the machine; inherited pipes stay private to snob.
//! This guard fails if any production line passes `--remote-debugging-port`.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// The forbidden Chromium flag.
const FORBIDDEN: &str = "--remote-debugging-port";

/// Where snob's browser launch binds CDP over pipes instead.
const CDP_LAUNCH: &str = "crates/snob-engine/src/browser/cdp/mod.rs";

#[test]
fn no_production_line_passes_a_remote_debugging_port() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let cdp = std::fs::read_to_string(root.join(CDP_LAUNCH))
        .unwrap_or_else(|e| panic!("{CDP_LAUNCH} missing: {e}"));
    assert!(
        production_lines(&cdp)
            .iter()
            .any(|(_, line)| line.contains("--remote-debugging-pipe")),
        "{CDP_LAUNCH} no longer passes `--remote-debugging-pipe`"
    );

    let files = rust_files(&root);
    assert!(
        files.len() > 150,
        "the walk read {} Rust files, so it is not reading the workspace",
        files.len()
    );
    let tests = test_modules(&files);
    let mut violations = Vec::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) || is_integration_test(name) {
            continue;
        }
        violations.extend(check_rust(name, contents));
    }

    for file in source_files(&root, &["sh", "ps1", "js", "ts"]) {
        let name = relative(&root, &file);
        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        violations.extend(check_script(&name, &contents));
    }

    assert!(
        violations.is_empty(),
        "a production line passes `{FORBIDDEN}`:\n{}\n\n\
         Use `--remote-debugging-pipe` in `{CDP_LAUNCH}` so CDP never listens on a TCP port.",
        violations.join("\n")
    );
}

fn rust_files(root: &std::path::Path) -> Vec<(String, String)> {
    source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            if !(name.starts_with("crates/")
                || name.starts_with("apps/desktop/src/")
                || name.starts_with("xtask/src/"))
            {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect()
}

fn is_integration_test(name: &str) -> bool {
    name.contains("/tests/") || name.contains("/examples/") || name.contains("/benches/")
}

fn check_rust(name: &str, contents: &str) -> Vec<String> {
    production_lines(contents)
        .into_iter()
        .filter(|(_, line)| line.contains(FORBIDDEN))
        .map(|(num, line)| format!("{name}:{num}: {}", line.trim()))
        .collect()
}

fn check_script(name: &str, contents: &str) -> Vec<String> {
    contents
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let trimmed = line.trim_start();
            !trimmed.starts_with('#') && !trimmed.starts_with("//") && line.contains(FORBIDDEN)
        })
        .map(|(idx, line)| format!("{name}:{}: {}", idx + 1, line.trim()))
        .collect()
}

#[test]
fn planted_remote_debugging_port_is_caught_and_pipe_passes() {
    for bad in [
        r#"    args.push("--remote-debugging-port=0".to_string());"#,
        r#"    cmd.arg("--remote-debugging-port=9222");"#,
        r#"    const FLAG: &str = "--remote-debugging-port";"#,
    ] {
        assert_eq!(
            check_rust(CDP_LAUNCH, bad).len(),
            1,
            "missed planted flag: {bad}"
        );
    }

    let ok_rust = "\
// Never use --remote-debugging-port; inherited pipes stay private.
fn args() -> &'static str {
    \"--remote-debugging-pipe\"
}
#[cfg(test)]
mod tests {
    const _TEST_ONLY: &str = \"--remote-debugging-port=0\";
}
";
    assert!(check_rust(CDP_LAUNCH, ok_rust).is_empty());

    assert_eq!(
        check_script("tools/run.sh", "chrome --remote-debugging-port=9222\n").len(),
        1
    );
    assert!(check_script("tools/run.sh", "# no --remote-debugging-port here\n").is_empty());
}
