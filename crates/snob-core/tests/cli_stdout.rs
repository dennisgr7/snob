//! The command line's standard output carries data only, and one door writes it
//! (docs/cli.md, "Output contract").
//!
//! What a command prints to standard output is read by a script or redirected to
//! a file; a notice, a warning, progress or a prompt there breaks both. So the
//! command line writes the result through `ui::say!` (which is
//! `snob_engine::platform::files::say_line`, a `println!` that survives the
//! reader leaving: `println!` panics on a closed pipe, which `snob ... | head`
//! is) and everything else to standard error. This reads `crates/snob-cli/src`
//! and fails where production code prints with `println!` or `print!`, or takes
//! hold of standard output itself, other than to ask whether it is a terminal.
//!
//! [`OUTPUT_MODULES`] lists the files that may, each with its reason: none
//! today. Whether what `say!` is given is data cannot be read from the source;
//! the integration tests of each command hold that.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// Where printing to standard output other than through `say!` is allowed,
/// with the reason.
const OUTPUT_MODULES: [(&str, &str); 0] = [];

/// Writes to standard output that do not go through the door.
const PRINTS: [&str; 2] = ["println", "print"];

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether the whole word `stdout` at `at` in `line` only asks whether it is
/// a terminal: `std::io::stdout().is_terminal()` or
/// `IsTerminal::is_terminal(&std::io::stdout())`.
fn is_a_terminal_query(line: &str, at: usize) -> bool {
    let after = &line[at + "stdout".len()..];
    let before = line[..at].trim_end();
    after.starts_with("().is_terminal()")
        || (after.starts_with("())")
            && (before.ends_with("is_terminal(&std::io::")
                || before.ends_with("is_terminal(&io::")))
}

/// The production lines of `source` that print to standard output past the
/// door, as `file:line: what`.
fn printed(file: &str, source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (number, line) in production_lines(source) {
        for name in PRINTS {
            for (at, _) in line.match_indices(name) {
                let before = line[..at].chars().next_back();
                let after = &line[at + name.len()..];
                if !before.is_some_and(is_word_char) && after.trim_start().starts_with('!') {
                    found.push(format!("{file}:{number}: `{name}!`"));
                }
            }
        }
        for (at, _) in line.match_indices("stdout") {
            let before = line[..at].chars().next_back();
            let after = line[at + "stdout".len()..].chars().next();
            if before.is_some_and(is_word_char) || after.is_some_and(is_word_char) {
                continue;
            }
            let named_field = line[at + "stdout".len()..].starts_with(": ");
            if !named_field && !is_a_terminal_query(line, at) {
                found.push(format!("{file}:{number}: `stdout`"));
            }
        }
    }
    found
}

#[test]
fn the_command_line_writes_standard_output_through_one_door() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let mut files: Vec<(String, String)> = source_files(&root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(&root, &file);
            name.starts_with("crates/snob-cli/src/")
                .then(|| std::fs::read_to_string(&file).ok().map(|text| (name, text)))
                .flatten()
        })
        .collect();
    assert!(
        files.len() > 50,
        "the walk read {} files of snob-cli, so it is not reading it",
        files.len()
    );
    let tests = test_modules(&files);
    files.retain(|(name, _)| !is_test_file(name, &tests));
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut found = Vec::new();
    for (name, text) in &files {
        if !OUTPUT_MODULES.iter().any(|(path, _)| path == name) {
            found.extend(printed(name, text));
        }
    }
    assert!(
        found.is_empty(),
        "standard output written past `say!`:\n{}\n\nWrite the result with `say!` (a `println!` \
         that survives a closed pipe) and everything else (warnings, progress, prompts) to \
         standard error. A module that must write it itself goes in OUTPUT_MODULES with its reason.",
        found.join("\n")
    );
}

#[test]
fn a_print_and_a_hold_of_standard_output_are_caught() {
    let planted = "\
// println!(\"in a comment\");
fn show(rows: &[Row]) {
    println!(\"{}\", rows.len());
    print!(\"no newline\");
    let out = std::io::stdout();
    let mut lock = io::stdout().lock();
    eprintln!(\"a warning\");
    ui::say!(\"{}\", rows.len());
    let tty = std::io::stdout().is_terminal();
    let hyperlinks = IsTerminal::is_terminal(&std::io::stdout());
    files::is_stdout(&path);
    refuse_stdout_download_early();
    let sink = files::StdoutSink::default();
    let seen = Seen { stdout: std::io::stdout().is_terminal() };
}
#[cfg(test)]
mod tests {
    fn t() { println!(\"x\"); }
}
";
    assert_eq!(
        printed("crates/snob-cli/src/x.rs", planted),
        [
            "crates/snob-cli/src/x.rs:3: `println!`",
            "crates/snob-cli/src/x.rs:4: `print!`",
            "crates/snob-cli/src/x.rs:5: `stdout`",
            "crates/snob-cli/src/x.rs:6: `stdout`",
        ]
    );
}
