mod common;
use common::{production_lines, relative, repo_root, source_files};

const ROOTS: [&str; 5] = [
    ".github/workflows/",
    "xtask/",
    "tools/",
    "packaging/",
    ".cargo/",
];

const RESOLVING: [&str; 17] = [
    "build", "check", "clippy", "test", "run", "nextest", "doc", "fetch", "metadata", "tree",
    "install", "bench", "llvm-cov", "mutants", "package", "publish", "rustc",
];

const NOT_RESOLVING: [(&str, &str); 3] = [
    ("fmt", "reads no dependency"),
    (
        "xtask",
        "an alias in .cargo/config.toml, which carries `--locked` itself",
    ),
    (
        "harness",
        "an alias in apps/desktop/.cargo/config.toml, which carries `--locked` itself",
    ),
];

const NOT_LOCKED: [(&str, &str, &str); 1] = [(
    ".github/workflows/weekly.yml",
    "cargo llvm-cov report",
    "reads the coverage the run before wrote and resolves nothing",
)];

const CALLER_CHOOSES: [(&str, &str); 1] = [(
    "xtask/src/step.rs",
    "`Step::bash` reuses the constructor with the arguments its caller chose",
)];

const RUSTFLAGS: [&str; 2] = ["RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"];

fn lines_of<'a>(file: &str, source: &'a str) -> Vec<(usize, &'a str)> {
    if file.ends_with(".rs") {
        return production_lines(source);
    }
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let line = line.trim_start();
            !line.starts_with('#') || line.starts_with("#!")
        })
        .map(|(at, line)| (at + 1, line))
        .collect()
}

fn subcommand_at(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("cargo")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut words = rest.split_whitespace();
    let mut word = words.next()?;
    if word.starts_with('+') {
        word = words.next()?;
    }
    let word = word.trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '-'));
    Some(word)
}

fn command_from(lines: &[(usize, &str)], at: usize, column: usize, in_rust: bool) -> String {
    let mut text = String::new();
    let mut line = &lines[at].1[column..];
    let mut next = at + 1;
    loop {
        let continued = line.trim_end().ends_with('\\');
        let body = line.trim_end().trim_end_matches('\\');
        text.push_str(body);
        text.push(' ');
        if !continued || next >= lines.len() {
            break;
        }
        line = lines[next].1;
        next += 1;
    }
    let mut end = text.len();
    for stop in ["&&", "||", ";", "|", ")", "`"] {
        if let Some(found) = text.find(stop) {
            end = end.min(found);
        }
    }
    if in_rust && let Some(found) = text.find('"') {
        end = end.min(found);
    }
    text[..end].to_string()
}

fn cargos_flags(command: &str) -> &str {
    let padded = command;
    padded
        .split_once(" -- ")
        .map_or(padded.trim_end_matches(" --"), |(flags, _)| flags)
}

fn unlocked_commands(file: &str, source: &str) -> Vec<String> {
    let lines = lines_of(file, source);
    let in_rust = file.ends_with(".rs");
    let mut found = Vec::new();
    for (at, (number, line)) in lines.iter().enumerate() {
        for (column, _) in line.match_indices("cargo") {
            let before = line[..column].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || "_-./".contains(c)) {
                continue;
            }
            let Some(sub) = subcommand_at(&line[column..]) else {
                continue;
            };
            if !RESOLVING.contains(&sub) {
                continue;
            }
            let command = command_from(&lines, at, column, in_rust);
            let flags = cargos_flags(&command);
            let resolves_nothing = flags.contains(" --version") || flags.contains(" -V");
            let excused = NOT_LOCKED
                .iter()
                .any(|(path, start, _)| *path == file && command.starts_with(start));
            if !flags.contains("--locked") && !resolves_nothing && !excused {
                found.push(format!("{file}:{number}: {}", command.trim()));
            }
        }
    }
    found
}

fn unlocked_steps(file: &str, source: &str) -> Vec<String> {
    let lines = lines_of(file, source);
    let mut found = Vec::new();
    let mut joined = String::new();
    let mut starts = Vec::new();
    for (number, line) in &lines {
        starts.push((joined.len(), *number));
        joined.push_str(line);
        joined.push('\n');
    }
    let line_of = |offset: usize| {
        starts
            .iter()
            .rev()
            .find(|(start, _)| *start <= offset)
            .map_or(0, |(_, number)| *number)
    };
    for (at, _) in joined.match_indices("Step::cargo(") {
        let open = at + "Step::cargo".len();
        let close = matching_paren(&joined, open);
        let call = &joined[open..close];
        let number = line_of(at);
        let args = call.split_once(',').map_or("", |(_, args)| args.trim());
        if !args.starts_with("&[") {
            let variable = args.trim_start_matches('&').trim().trim_end_matches(')');
            let built = ["let mut ", "let "].iter().find_map(|head| {
                joined[..at]
                    .rfind(&format!("{head}{variable} "))
                    .or_else(|| joined[..at].rfind(&format!("{head}{variable}:")))
            });
            match built {
                Some(from)
                    if joined[from..at]
                        .split("Step::cargo(")
                        .next()
                        .is_some_and(|built| built.contains("\"--locked\"")) => {}
                None if CALLER_CHOOSES.iter().any(|(path, _)| *path == file) => {}
                _ => found.push(format!(
                    "{file}:{number}: `{variable}` is not built with \"--locked\" in sight"
                )),
            }
            continue;
        }
        let Some(sub) = first_literal(args) else {
            found.push(format!("{file}:{number}: no subcommand can be read"));
            continue;
        };
        if NOT_RESOLVING.iter().any(|(name, _)| *name == sub) {
            continue;
        }
        if !RESOLVING.contains(&sub) {
            found.push(format!(
                "{file}:{number}: `{sub}` is in neither RESOLVING nor NOT_RESOLVING"
            ));
        } else if !call.contains("\"--locked\"") {
            found.push(format!("{file}:{number}: `{sub}` without \"--locked\""));
        }
    }
    found
}

fn first_literal(text: &str) -> Option<&str> {
    let start = text.find('"')? + 1;
    let end = start + text[start..].find('"')?;
    Some(&text[start..end])
}

fn matching_paren(text: &str, open: usize) -> usize {
    let mut depth = 0usize;
    for (offset, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return open + offset + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

fn exported_rustflags(file: &str, source: &str) -> Vec<String> {
    lines_of(file, source)
        .into_iter()
        .filter(|(_, line)| {
            RUSTFLAGS.iter().any(|name| line.contains(name))
                && !line.contains("unset")
                && !line.contains("env_remove")
                && !RUSTFLAGS
                    .iter()
                    .any(|name| line.contains(&format!("${{{name}")))
        })
        .map(|(number, line)| format!("{file}:{number}: {}", line.trim()))
        .collect()
}

fn scripts(root: &std::path::Path) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> =
        source_files(root, &["yml", "yaml", "sh", "ps1", "rs", "toml"])
            .into_iter()
            .filter_map(|file| {
                let name = relative(root, &file);
                let wanted = ROOTS.iter().any(|prefix| name.starts_with(prefix))
                    && !name.contains("/tests/")
                    && !name.ends_with("Cargo.toml")
                    && !name.ends_with("Cargo.lock");
                wanted.then(|| std::fs::read_to_string(&file).ok().map(|text| (name, text)))?
            })
            .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

#[test]
fn everything_that_resolves_dependencies_takes_locked() {
    let Some(root) = repo_root() else {
        return;
    };
    let files = scripts(&root);
    assert!(
        files.len() > 15,
        "the walk read {} scripts, so it is not reading the repository",
        files.len()
    );
    let mut found = Vec::new();
    for (name, text) in &files {
        found.extend(unlocked_commands(name, text));
        if name.starts_with("xtask/") && name.ends_with(".rs") {
            found.extend(unlocked_steps(name, text));
        }
    }
    assert!(
        found.is_empty(),
        "cargo runs without `--locked`:\n{}\n\nAdd `--locked`: without it cargo re-resolves a \
         lockfile that does not match and passes. A command that resolves nothing, or cannot \
         take it, goes in NOT_LOCKED with its reason.",
        found.join("\n")
    );
}

#[test]
fn every_unlocked_command_excused_is_still_there() {
    let Some(root) = repo_root() else {
        return;
    };
    for (file, start, reason) in NOT_LOCKED {
        assert!(!reason.trim().is_empty(), "{file}: {start} has no reason");
        let text = std::fs::read_to_string(root.join(file)).expect(file);
        assert!(
            text.contains(start),
            "{file} no longer runs `{start}`: remove its row from NOT_LOCKED"
        );
    }
}

#[test]
fn the_desktop_harness_alias_is_locked() {
    let Some(root) = repo_root() else {
        return;
    };
    let config = std::fs::read_to_string(root.join("apps/desktop/.cargo/config.toml"))
        .expect("apps/desktop/.cargo/config.toml");
    let alias = config
        .lines()
        .find(|line| line.trim_start().starts_with("harness"))
        .expect("the harness alias");
    assert!(alias.contains("--locked"), "{alias}");
}

#[test]
fn rustflags_is_never_exported() {
    let Some(root) = repo_root() else {
        return;
    };
    let mut found = Vec::new();
    for (name, text) in &scripts(&root) {
        found.extend(exported_rustflags(name, text));
    }
    assert!(
        found.is_empty(),
        "RUSTFLAGS is set:\n{}\n\n`RUSTFLAGS` replaces `.cargo/config.toml` instead of merging \
         with it. Put the flag in a config file and pass it with `--config`.",
        found.join("\n")
    );
}

#[test]
fn an_unlocked_command_and_an_exported_rustflags_are_caught() {
    let script = "\
# cargo test in a comment
cargo build --release
cargo test -p snob-core --locked --test layers
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo nextest run --profile ci \\
  --workspace --locked
cargo run --release -- --locked
cargo +nightly fuzz run target
cargo install cargo-deb --locked
cargo clippy --version
x=$(cargo metadata --format-version 1)
cargo fmt --all --check
IgCargo test
";
    assert_eq!(
        unlocked_commands("tools/x.sh", script),
        [
            "tools/x.sh:2: cargo build --release",
            "tools/x.sh:7: cargo run --release -- --locked",
            "tools/x.sh:11: cargo metadata --format-version 1",
        ]
    );
    let rust = "\
fn a() -> Vec<Step> {
    let mut words = vec![\"clippy\".to_string()];
    words.extend([\"--locked\"]);
    let bare = vec![\"test\".to_string()];
    vec![
        Step::cargo(Dir::Root, &[\"fmt\", \"--check\"]),
        Step::cargo(Dir::Root, &[\"test\", \"--locked\"]),
        Step::cargo(Dir::Root, &[\"test\", \"-p\", \"x\"]),
        Step::cargo(Dir::Root, &words),
        Step::cargo(Dir::Root, &bare),
        Step::cargo(Dir::Root, &[\"frobnicate\"]),
    ]
}
";
    assert_eq!(
        unlocked_steps("xtask/src/a.rs", rust),
        [
            "xtask/src/a.rs:8: `test` without \"--locked\"",
            "xtask/src/a.rs:10: `bare` is not built with \"--locked\" in sight",
            "xtask/src/a.rs:11: `frobnicate` is in neither RESOLVING nor NOT_RESOLVING",
        ]
    );
    let flags = "\
export RUSTFLAGS=\"-D warnings\"
  RUSTFLAGS: -C target-cpu=native
$env:RUSTFLAGS = \"-C x\"
if [[ -n \"${RUSTFLAGS:-}\" ]]; then unset RUSTFLAGS; fi
# export RUSTFLAGS=x
";
    assert_eq!(
        exported_rustflags("tools/x.sh", flags),
        [
            "tools/x.sh:1: export RUSTFLAGS=\"-D warnings\"",
            "tools/x.sh:2: RUSTFLAGS: -C target-cpu=native",
            "tools/x.sh:3: $env:RUSTFLAGS = \"-C x\"",
        ]
    );
}
