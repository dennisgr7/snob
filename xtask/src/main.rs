//! snob's test flows (`cargo xtask ...`), each one command; `HELP` is the
//! one description of them.
//!
//! Kept `std`-only so it compiles fast without adding crates to `Cargo.lock`.

mod affected;
mod args;
mod ci;
#[cfg(test)]
mod features;
mod git;
mod parts;
mod scan;
mod seam;
mod step;

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use args::Flag;
use parts::Screen;

const HELP: &str = "\
cargo xtask <flow> [--print] [-- <arguments>]

snob's test flows, cheapest first. Each prints the commands it runs, runs
them in order, and stops at the first that fails, with its exit code;
--print prints them and runs nothing. Where the workspace and the app
build in target directories of their own, the app's test build starts
beside the workspace's last one (`and beside it:`), its output held until
that one ends; one that fails stops nothing, as its own step builds it
again. The tests still run one after the other. It runs from any
directory of the repository, apps/desktop included (an alias of its own),
but two: those below apps/desktop, where that alias's relative path
misses, and fuzz/, a workspace of its own where cargo finds no xtask.

On Windows what a flow runs keeps its temporary files under target/tmp/xtask,
not in the system's: a test killed half-way leaves its sandbox there, where
the next flow removes it once a day old and `cargo clean` at once.
Elsewhere a temporary directory longer than 50 bytes, as an agent's harness
may set, is replaced by /tmp: a test's sockets would not fit below it.

No flow puts a window on this desktop. snob-engine's browser_pipe tests
open the login window, which is never headless. On Windows each puts it
on a desktop of its own, which nobody sees, and fails if anything of it
shows on this one, so they run with the other browser-driven tests, and
--open-browser-window changes nothing there. Elsewhere every flow leaves
them out unless given it, and then a real browser window opens on the
screen; the Linux container runs them on a display of its own. The
app's harness runs hidden on Windows and under xvfb-run with openbox
on Linux, as CI runs it (refused without them, saying what to install),
and is refused on macOS, where nothing hides it.

Times are wall-clock with the build warm, measured 2026-11-28 and 29 on
a 16-thread Windows 11 x86-64 machine; where two are given, the
longer had other agents' builds and browsers running beside. A cold build
adds about 5 minutes in the workspace and 6 for the app.

  test <part>... [--fast] [--browser]                        16 s to 19 min
      While working on a part: its tests, the browser-driven ones only
      with --browser (and --open-browser-window). With --fast, runs the
      guards and unit tests (--lib --bins) only, skipping integration and
      binary-level tests while iterating; does not replace `affected`
      before a commit. Parts: guards (the source-reading tests, 30 s),
      core (16 s), ig (and its doc tests), engine (45 s, 3 min), mcp
      (the server and the command line's tests that start it, 100 s,
      3.5 min), cli, desktop (the app's in-process tests, no window,
      96 s, 4 min), browser (every browser-driven test, none on the
      screen, 3.5 min, 19 min), all (every part, 5 min; 7 to 12 min with
      --browser).

  affected [--base <rev>] [--fast] [--lint] [--browser]       30 s to 5 min
      Before each commit: checks `cargo fmt` first (and in apps/desktop
      when the app is reached), with --lint runs clippy on the reached
      crates with CI's flags, then runs the tests the files changed since
      the merge base with origin/dev (else dev, or <rev>) can reach: the
      crates depending on them (on a crate's tests/ alone, that crate's
      tests) and the source-reading guards, snob-ig's doc tests when
      snob-ig or snob-core changed, then, in the app's own cargo, the
      app's tests when the app, a crate it links or what builds both
      changed: the harness's own alone when nothing of the app changed
      but apps/desktop/examples/harness and the pictures it compares
      (tests/approved). With --fast, runs fmt, guards and unit tests (--lib
      --bins) only, skipping integration and binary-level tests while
      iterating; does not replace full `affected` before a commit. Takes
      --open-browser-window like `test`. A change to the app alone runs
      fmt, the guards and the app (30 s and 96 s), to its harness alone
      the harness's own instead of the app's (27 s, where they took 96 to
      138 s, 2026-12-15). Everything changed is `test all`.

  verify [cli|mcp|browser|app]...                             2.5 to 40 min
      Before handing over a change a person would see: the real binary
      against the fake Instagram. cli and mcp drive `snob` and `snob mcp`
      without a browser (2.5 min the two, 4 min), browser through a
      headless one (5 min, 14 min), app is `cargo harness quick`
      (11 min on Windows with 8 threads or more, where its suites run
      side by side, 21 min in order on 16, 2026-12-15). All four when
      none is named.

  quick-ci [--no-desktop] [--open-browser-window]                     7 min
      While a branch is under way: ci but the two lines that build snob
      as it ships, without the testing feature (nextest without
      --all-features, snob-cli's clippy without its default features),
      which CI still runs; every test then runs with every feature. With
      --no-desktop, after a change to the engine, on a 4-core Raspberry
      Pi 5: 7 min, where ci took 9; the app's lines are ci's.

  ci [--no-desktop] [--open-browser-window]                   7.5 to 50 min
      Before a pull request: every line CI runs on this system, in CI's
      order: fmt, both clippy lines, snob-ig's doc tests, nextest as
      shipped, then `seam` (7.5 min, 16 min, with --no-desktop), then
      the app's lints and `cargo harness quick`.

  seam
      CI's second test line, after nextest as shipped: with every
      feature, the tests that line did not run, which are those only the
      testing seam builds and those ignored without it. It asks nextest
      for the tests of both builds, so it follows the suite as it grows.
      After `--`, what listing and running both take (`--target`, a
      filterset).

  docker [cli|desktop]                                         18 to 36 min
      For a change Linux may take differently: the Linux job in a
      container, with musl, a real keyring, ffmpeg and Chromium, the
      browser-driven tests required (cli, the default, about 18 min, its
      caches partly warm), or the app's lints and harness under Xvfb
      (desktop, 33 min warm, 36 cold), on Docker Desktop's engine 29.9.
      A first run of cli also builds the image and compiles every crate,
      which was not timed.

  telemetry <export>...                                        8 s to 2 min
      Not a test: for the owner, reading the files people exported with
      `snob telemetry export` and handed over. Runs snob-engine's example
      telemetry-summary on them: their summaries added into one, the
      failures by class and call, each panic's file and line in this
      checkout, each native crash with the release's symbols and the
      command that reads its address, and the answers' structures that
      hold a key snob does not know or differ between exports. After
      `--`, `--json` prints the summary alone. The first run compiles it.

After `--`, arguments reach nextest, and a filterset there narrows the
flow's own (`-- -E 'test(scan)'`, `-- --no-capture`); in the container they
run its last test line alone, without the lints. With `test desktop` alone
they reach the app's test binaries, and with `verify app` alone or `docker
desktop` the harness (`-- behavior`).

If you touch (root workspace medians measured 2026-12-07; app adds ~6 min
cold):
    Zone                        | Flow            | Warm    | Cold
    docs/, web/, .github/       | affected        | 12 s    | 37 s
    AGENTS.md                   | affected        | 13 s    | 3.2 min
    crates/snob-cli (iterating) | affected --fast | 25 s    | 3.2 min
    crates/snob-cli (commit)    | affected        | 56 s    | 3.2 min
    crates/snob-engine (iter.)  | affected --fast | 60 s    | 3.2 min
    crates/snob-engine (commit) | affected        | 2.4 min | 3.2 min
    Any crate (+ clippy)        | affected --lint | 2.6 min | 3.5 min
    Cargo.toml, xtask/          | affected        | 1.2 min | 3.2 min
    apps/desktop/ (logic)       | test desktop    | 1.6 min | 6 min
    Before a pull request       | ci --no-desktop | 7.5 min | 13 min
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((flow, rest)) = args.split_first() else {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    };
    if matches!(flow.as_str(), "-h" | "--help" | "help") {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    // Anchored on the workspace, not the working directory, so a flow runs
    // the same from any directory of the repository. Refuse to act if this
    // binary was compiled for another worktree (for instance via a shared
    // target directory).
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the workspace");
    let runtime_manifest = env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    let here = env::current_dir().ok();
    if let Err(why) = verify_tree(root, runtime_manifest.as_deref(), here.as_deref()) {
        eprintln!("xtask: {why}");
        return ExitCode::from(2);
    }

    if flow == "seam" {
        return match args::parse(rest, &[]) {
            Ok(asked) => seam::run(root, &asked),
            Err(why) => {
                eprintln!("xtask: {why}");
                ExitCode::from(2)
            }
        };
    }
    let planned = match flow.as_str() {
        "test" => {
            args::parse(rest, &[Flag::Fast, Flag::Browser, Flag::BrowserWindow]).and_then(|asked| {
                Ok((
                    parts::test_steps(root, &asked, Screen::this())?,
                    asked.print,
                ))
            })
        }
        "affected" => args::parse(
            rest,
            &[
                Flag::Base,
                Flag::Fast,
                Flag::Lint,
                Flag::Browser,
                Flag::BrowserWindow,
            ],
        )
        .and_then(|asked| {
            if asked.base.is_none()
                && let Some(note) = git::default_base_note(root)
            {
                eprintln!("xtask: {note}");
            }
            Ok((affected::steps(root, &asked, Screen::this())?, asked.print))
        }),
        "verify" => args::parse(rest, &[]).and_then(|asked| {
            Ok((
                parts::verify_steps(root, &asked, Screen::this())?,
                asked.print,
            ))
        }),
        "ci" | "quick-ci" => {
            args::parse(rest, &[Flag::NoDesktop, Flag::BrowserWindow]).and_then(|asked| {
                let lines = if flow == "ci" {
                    ci::Lines::All
                } else {
                    ci::Lines::Quick
                };
                Ok((
                    parts::app_built_beside(
                        ci::ci_steps(&asked, ci::Os::this(), Screen::this(), lines)?,
                        || parts::builds_apart(root),
                    ),
                    asked.print,
                ))
            })
        }
        "docker" => {
            args::parse(rest, &[]).and_then(|asked| Ok((ci::docker_steps(&asked)?, asked.print)))
        }
        "telemetry" => args::parse(rest, &[]).and_then(|asked| {
            Ok((
                telemetry_steps(&asked, &env::current_dir().map_err(|e| e.to_string())?)?,
                asked.print,
            ))
        }),
        other => Err(format!(
            "no flow `{other}` (test, affected, verify, quick-ci, ci, seam, docker, telemetry; `cargo \
             xtask` lists them)"
        )),
    };
    match planned {
        Ok((steps, print)) => step::run_all(root, &steps, print),
        Err(why) => {
            eprintln!("xtask: {why}");
            ExitCode::from(2)
        }
    }
}

/// Ensures `compiled_root` matches the checkout that invoked `xtask`.
///
/// With a shared `target` directory across worktrees, Cargo can reuse an
/// `xtask` binary whose compiled `CARGO_MANIFEST_DIR` still points at the
/// other worktree. Checking both the runtime `CARGO_MANIFEST_DIR` Cargo sets
/// and the caller's working directory (via git, falling back to a workspace
/// root walk when git is unavailable or refuses a container mount) catches
/// that mismatch instead of silently checking the wrong tree.
fn verify_tree(
    compiled_root: &Path,
    runtime_manifest: Option<&Path>,
    cwd: Option<&Path>,
) -> Result<(), String> {
    if let Some(manifest) = runtime_manifest
        && let Some(runtime_root) = manifest.parent()
        && !same_path(compiled_root, runtime_root)
    {
        return Err(mismatch_message(compiled_root, runtime_root));
    }
    if let Some(dir) = cwd
        && let Some(caller_root) = caller_repo_root(dir)
        && !same_path(compiled_root, &caller_root)
    {
        return Err(mismatch_message(compiled_root, &caller_root));
    }
    Ok(())
}

fn mismatch_message(compiled_root: &Path, caller_root: &Path) -> String {
    format!(
        "this xtask binary was built for {}, not {}: rebuild it in this tree \
         (`cargo build -p xtask --locked`) and do not share `target` across worktrees",
        compiled_root.display(),
        caller_root.display()
    )
}

/// Finds the repository root containing `dir`: walks up to an ancestor holding
/// both `Cargo.lock` and `xtask/Cargo.toml` (stopping at `target/` so a
/// packaged build or scratch directory under `target/` does not climb into the
/// enclosing checkout, and skipping `apps/desktop/Cargo.lock`), then falls
/// back to `git rev-parse --show-toplevel` when outside a snob checkout.
fn caller_repo_root(dir: &Path) -> Option<PathBuf> {
    for ancestor in dir.ancestors() {
        if ancestor.join("Cargo.lock").is_file()
            && ancestor.join("xtask").join("Cargo.toml").is_file()
        {
            return Some(ancestor.to_path_buf());
        }
        if ancestor.file_name().is_some_and(|name| name == "target") {
            return None;
        }
    }
    git_toplevel(dir)
}

fn git_toplevel(dir: &Path) -> Option<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

fn same_path(a: &Path, b: &Path) -> bool {
    normalize_path(a) == normalize_path(b)
}

fn normalize_path(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy();
    let stripped = text
        .strip_prefix(r"\\?\")
        .unwrap_or(&text)
        .replace('\\', "/");
    let trimmed = stripped.trim_end_matches('/');
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

/// The owner's summary of the exports named, each path made whole against
/// `here`, the directory the flow was started in: the step runs at the root.
fn telemetry_steps(asked: &args::Args, here: &Path) -> Result<Vec<step::Step>, String> {
    if asked.words.is_empty() {
        return Err("telemetry takes the exported files to read".to_string());
    }
    let files: Vec<String> = asked
        .words
        .iter()
        .map(|file| here.join(file).display().to_string())
        .collect();
    Ok(vec![
        step::Step::cargo(
            step::Dir::Root,
            &[
                "run",
                "--quiet",
                "--locked",
                "-p",
                "snob-engine",
                "--example",
                "telemetry-summary",
                "--",
            ],
        )
        .with_args(&files)
        .with_args(&asked.extra),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_help_fits_a_terminal_eighty_columns_wide() {
        for line in HELP.lines() {
            assert!(line.chars().count() <= 80, "{line}");
        }
    }

    #[test]
    fn every_flows_time_ends_in_one_column() {
        let ends: Vec<(usize, &str)> = HELP
            .lines()
            .filter(|line| {
                line.starts_with("  ") && !line.starts_with("   ") && line.ends_with(" min")
            })
            .map(|line| (line.chars().count(), line))
            .collect();
        assert_eq!(ends.len(), 7, "{ends:?}");
        assert!(ends.iter().all(|(end, _)| *end == ends[0].0), "{ends:?}");
    }

    #[test]
    fn the_help_holds_no_placeholder_for_a_time_left_to_measure() {
        for word in HELP.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            let shouting = word.len() > 3
                && word.contains('_')
                && word.chars().all(|c| c.is_ascii_uppercase() || c == '_');
            assert!(!shouting, "{word}");
        }
    }

    #[test]
    fn the_help_names_every_flow_and_every_part() {
        for flow in [
            "test",
            "affected",
            "verify",
            "quick-ci",
            "ci",
            "docker",
            "telemetry",
        ] {
            assert!(HELP.contains(&format!("\n  {flow} ")), "{flow}");
        }
        for part in parts::PARTS {
            assert!(HELP.contains(part), "{part}");
        }
        for target in parts::TARGETS {
            assert!(HELP.contains(target), "{target}");
        }
    }

    #[test]
    fn every_flow_cited_in_the_touch_table_exists() {
        let table = HELP
            .split("If you touch ")
            .nth(1)
            .expect("the touch table in HELP");
        let rows: Vec<&str> = table
            .lines()
            .filter(|line| line.starts_with("    ") && line.contains('|'))
            .skip(1) // header row
            .collect();
        assert!(!rows.is_empty(), "touch table has no rows");
        for row in rows {
            let flow_col = row.split('|').nth(1).expect("a Flow column").trim();
            let words: Vec<String> = flow_col.split_whitespace().map(String::from).collect();
            let (flow, rest) = words.split_first().expect("a flow name");
            match flow.as_str() {
                "test" => {
                    let parsed =
                        args::parse(rest, &[Flag::Fast, Flag::Browser, Flag::BrowserWindow])
                            .unwrap_or_else(|e| panic!("bad row `{row}`: {e}"));
                    assert!(
                        !parsed.words.is_empty()
                            && parsed
                                .words
                                .iter()
                                .all(|w| parts::PARTS.contains(&w.as_str())),
                        "unknown part in `{row}`"
                    );
                }
                "affected" => {
                    let parsed = args::parse(
                        rest,
                        &[
                            Flag::Base,
                            Flag::Fast,
                            Flag::Lint,
                            Flag::Browser,
                            Flag::BrowserWindow,
                        ],
                    )
                    .unwrap_or_else(|e| panic!("bad row `{row}`: {e}"));
                    assert!(parsed.words.is_empty(), "unexpected words in `{row}`");
                }
                "verify" => {
                    let parsed =
                        args::parse(rest, &[]).unwrap_or_else(|e| panic!("bad row `{row}`: {e}"));
                    assert!(
                        parsed
                            .words
                            .iter()
                            .all(|w| parts::TARGETS.contains(&w.as_str())),
                        "unknown target in `{row}`"
                    );
                }
                "ci" | "quick-ci" => {
                    let parsed = args::parse(rest, &[Flag::NoDesktop, Flag::BrowserWindow])
                        .unwrap_or_else(|e| panic!("bad row `{row}`: {e}"));
                    assert!(parsed.words.is_empty(), "unexpected words in `{row}`");
                }
                "docker" | "telemetry" => {}
                other => panic!("unknown flow `{other}` in touch table row `{row}`"),
            }
        }
    }

    #[test]
    fn telemetry_reads_the_files_named_from_where_it_was_started() {
        let asked = args::parse(
            &["a.json".to_string(), "--".to_string(), "--json".to_string()],
            &[],
        )
        .unwrap();
        let steps = telemetry_steps(&asked, Path::new("/home/owner")).unwrap();
        assert_eq!(steps.len(), 1);
        let shown = steps[0].shown();
        let named = Path::new("/home/owner").join("a.json");
        assert!(
            shown.ends_with(&format!(
                "--example telemetry-summary -- {} --json",
                step::quoted(&named.display().to_string())
            )),
            "{shown}"
        );
        let none = args::parse(&[], &[]).unwrap();
        assert!(telemetry_steps(&none, Path::new("/")).is_err());
    }

    #[test]
    fn verify_tree_accepts_this_checkout_and_its_desktop_subdirectory() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        assert!(verify_tree(root, Some(manifest), Some(root)).is_ok());
        assert!(verify_tree(root, Some(manifest), Some(&root.join("apps/desktop"))).is_ok());
        assert!(verify_tree(root, None, Some(&root.join("crates/snob-core"))).is_ok());
    }

    #[test]
    fn verify_tree_refuses_another_worktree_via_env_or_working_directory() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let other = env::temp_dir().join(format!("snob-xtask-other-tree-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&other);
        std::fs::create_dir_all(other.join("xtask")).unwrap();
        std::fs::write(other.join("Cargo.lock"), "").unwrap();
        std::fs::write(
            other.join("xtask/Cargo.toml"),
            "[package]\nname = \"xtask\"\n",
        )
        .unwrap();

        let from_env = verify_tree(root, Some(&other.join("xtask")), None).unwrap_err();
        assert!(from_env.contains("cargo build -p xtask"), "{from_env}");

        let from_cwd = verify_tree(root, None, Some(&other)).unwrap_err();
        assert!(from_cwd.contains("cargo build -p xtask"), "{from_cwd}");

        let _ = std::fs::remove_dir_all(&other);
    }
}
