//! snob's test flows (`cargo xtask ...`), each one command; `HELP` is the
//! one description of them.
//!
//! Kept `std`-only so it compiles fast without adding crates to `Cargo.lock`.

mod affected;
mod args;
mod ci;
mod git;
mod parts;
mod scan;
mod step;

use std::env;
use std::path::Path;
use std::process::ExitCode;

use args::Flag;

const HELP: &str = "\
cargo xtask <flow> [--print] [-- <arguments>]

snob's test flows, cheapest first. Each prints the commands it runs, runs
them in order, and stops at the first that fails, with its exit code;
--print prints them and runs nothing. Runs from any directory of the
repository. Times are this machine's with the build warm; a cold build
adds about two minutes in the workspace and five for the app.

  test <part>... [--browser]                                 10 s to 3 min
      While working on a part: its tests, the browser-driven ones only
      with --browser. Parts: guards (the source-reading tests, 20 s),
      core, ig (and its doc tests), engine, mcp (the server and the
      command line's tests that start it), cli, desktop (the app's
      in-process tests, no window, 1.5 min), browser (every
      browser-driven test, 3 min), all (every part; the browser-driven
      tests only with --browser).

  affected [--base <rev>] [--browser]                        10 s to 3 min
      Before each commit: the tests the files changed since the merge
      base with dev can reach, which are the crates depending on them
      and the source-reading guards, then, in the app's own cargo, the
      app's tests when the app, a crate it links or what builds both
      changed. A change to the app alone runs the guards and the app.

  verify [cli|mcp|browser|app]...                            20 s to 10 min
      Before handing over a change a person would see: the real binary
      against the fake Instagram. cli and mcp drive `snob` and
      `snob mcp` without a browser (20 s each), browser through a
      headless one (3 min), app is `cargo harness quick` with its
      windows hidden. All four when none is named.

  ci [--no-desktop]                                          15 to 30 min
      Before a pull request: every line CI runs on this system, in CI's
      order: fmt, both clippy lines, snob-ig's doc tests, nextest as
      shipped and with every feature, then the app's lints and
      `cargo harness quick`.

  docker [cli|desktop]                                       15 to 20 min
      For a change Linux may take differently: the Linux job in a
      container, with musl, a real keyring, ffmpeg and Chromium, the
      browser-driven tests required (cli, the default), or the app's
      lints and harness under Xvfb (desktop). Longer the first time.

After `--`, arguments reach nextest (`-- -E 'test(scan)'`, `-- --no-capture`),
in the container too, where they run its last test line alone, without the
lints; with `test desktop` alone they reach the app's test binaries, and
with `verify app` alone or `docker desktop` the harness (`-- behavior`).
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((flow, rest)) = args.split_first() else {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    };
    // Anchored on the workspace, not the working directory, so a flow runs
    // the same from any directory of the repository.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask sits in the workspace");

    let planned = match flow.as_str() {
        "-h" | "--help" | "help" => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        "test" => args::parse(rest, &[Flag::Browser])
            .and_then(|asked| Ok((parts::test_steps(root, &asked)?, asked.print))),
        "affected" => args::parse(rest, &[Flag::Base, Flag::Browser])
            .and_then(|asked| Ok((affected::steps(root, &asked)?, asked.print))),
        "verify" => args::parse(rest, &[])
            .and_then(|asked| Ok((parts::verify_steps(root, &asked)?, asked.print))),
        "ci" => args::parse(rest, &[Flag::NoDesktop])
            .and_then(|asked| Ok((ci::ci_steps(&asked, ci::Os::this())?, asked.print))),
        "docker" => {
            args::parse(rest, &[]).and_then(|asked| Ok((ci::docker_steps(&asked)?, asked.print)))
        }
        other => Err(format!(
            "no flow `{other}` (test, affected, verify, ci, docker; `cargo xtask` lists them)"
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
    fn the_help_names_every_flow_and_every_part() {
        for flow in ["test", "affected", "verify", "ci", "docker"] {
            assert!(HELP.contains(&format!("\n  {flow} ")), "{flow}");
        }
        for part in parts::PARTS {
            assert!(HELP.contains(part), "{part}");
        }
        for target in parts::TARGETS {
            assert!(HELP.contains(target), "{target}");
        }
    }
}
