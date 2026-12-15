//! `ci`, `quick-ci` and `docker`: what `.github/workflows/ci.yml` and
//! `desktop.yml` run, on this machine or in the Linux container.

use crate::args::Args;
use crate::parts::{self, Screen};
use crate::step::{Dir, Step};

/// The operating system CI's lines are chosen for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    /// Windows and macOS, whose runners require a browser.
    Hosted,
    /// Linux, whose CI job runs against musl in a session bus: `docker` is
    /// that job, and here the same lines run against the host's target.
    Linux,
}

impl Os {
    pub fn this() -> Self {
        if cfg!(target_os = "linux") {
            Os::Linux
        } else {
            Os::Hosted
        }
    }
}

/// Which of CI's lines a flow runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lines {
    /// Every one (`ci`).
    All,
    /// All but the two that build snob as it ships, without the `testing`
    /// feature, which CI still runs (`quick-ci`): nextest without
    /// `--all-features`, and snob-cli's clippy without its default features.
    Quick,
}

impl Lines {
    fn flow(self) -> &'static str {
        match self {
            Lines::All => "ci",
            Lines::Quick => "quick-ci",
        }
    }
}

/// The steps of `cargo xtask ci` or `quick-ci`, in CI's order. **But for
/// `browser_pipe`** where nothing hides its login window, off Windows: there
/// CI's lines run it only with `--open-browser-window`.
pub fn ci_steps(args: &Args, os: Os, screen: Screen, lines: Lines) -> Result<Vec<Step>, String> {
    let flow = lines.flow();
    if let Some(word) = args.words.first() {
        return Err(format!("{flow} takes no `{word}`"));
    }
    if !args.extra.is_empty() {
        return Err(format!(
            "{flow} runs CI's lines as they are and takes nothing after `--`"
        ));
    }
    let window = format!("not {}", parts::OPENS_A_WINDOW);
    let without_a_window = !args.browser_window && !screen.hides_the_login_window();
    let nextest = |features: &[&str]| {
        let mut words = [
            &["nextest", "run", "--profile", "ci", "--workspace"],
            features,
            &["--locked"],
        ]
        .concat();
        if without_a_window {
            words.extend(["-E", window.as_str()]);
        }
        requiring_a_browser(Step::cargo(Dir::Root, &words), os)
    };
    let mut steps = vec![
        Step::cargo(Dir::Root, &["fmt", "--all", "--check"]),
        Step::cargo(
            Dir::Root,
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
        ),
    ];
    if lines == Lines::All {
        steps.push(Step::cargo(
            Dir::Root,
            &[
                "clippy",
                "-p",
                "snob-cli",
                "--all-targets",
                "--no-default-features",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
        ));
    }
    steps.push(parts::ig_doc_tests());
    match lines {
        // The second line runs what the first did not (`seam.rs`).
        Lines::All => steps.extend([nextest(&[]), seam(os, without_a_window.then_some(&window))]),
        Lines::Quick => steps.push(nextest(&["--all-features"])),
    }
    if !args.no_desktop {
        steps.extend([
            Step::cargo(Dir::Desktop, &["fmt", "--check"]),
            Step::cargo(
                Dir::Desktop,
                &[
                    "clippy",
                    "--all-targets",
                    "--features",
                    "testing",
                    "--locked",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
            Step::cargo(
                Dir::Desktop,
                &[
                    "clippy",
                    "--all-targets",
                    "--locked",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
            parts::harness(&[], screen)
                .map_err(|why| format!("{why}; or leave the app out with --no-desktop"))?,
        ]);
    }
    Ok(steps)
}

/// A test line with the browser its runner has required of it.
fn requiring_a_browser(step: Step, os: Os) -> Step {
    match os {
        Os::Hosted => step.with_env("SNOB_TEST_REQUIRE_BROWSER", "1"),
        Os::Linux => step,
    }
}

/// CI's second test line, narrowed as the first is.
fn seam(os: Os, filterset: Option<&String>) -> Step {
    let step = Step::cargo(Dir::Root, &["xtask", "seam"]);
    requiring_a_browser(
        match filterset {
            Some(filterset) => step.with_args(&["--", "-E", filterset]),
            None => step,
        },
        os,
    )
}

/// The steps of `cargo xtask docker [cli|desktop]`.
pub fn docker_steps(args: &Args) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for word in &args.words {
        let script = match word.as_str() {
            "cli" => "tools/ci/run.sh",
            "desktop" => "tools/ci/run-desktop.sh",
            other => return Err(format!("no container `{other}` (docker: cli, desktop)")),
        };
        steps.push(Step::bash(&[script]));
    }
    if steps.is_empty() {
        steps.push(Step::bash(&["tools/ci/run.sh"]));
    }
    if !args.extra.is_empty() {
        if steps.len() > 1 {
            return Err(
                "arguments after `--` go to one container: name cli or desktop alone".to_string(),
            );
        }
        let extra = if steps[0].args[0] == "tools/ci/run-desktop.sh" {
            parts::harness_args(&args.extra)?
        } else {
            args.extra.clone()
        };
        steps[0] = steps[0].clone().with_args(&extra);
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Flag, parse};

    fn asked(words: &[&str]) -> Args {
        let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
        parse(&words, &[Flag::NoDesktop, Flag::BrowserWindow]).unwrap()
    }

    fn shown(steps: &[Step]) -> Vec<String> {
        steps.iter().map(Step::shown).collect()
    }

    #[test]
    fn ci_runs_the_workflows_lines_in_their_order_then_the_apps() {
        let steps = shown(&ci_steps(&asked(&[]), Os::Hosted, Screen::Windows, Lines::All).unwrap());
        assert_eq!(
            steps[..6],
            [
                "cargo fmt --all --check",
                "cargo clippy --workspace --all-targets --all-features --locked -- -D warnings",
                "cargo clippy -p snob-cli --all-targets --no-default-features --locked -- -D warnings",
                "cargo test --doc -p snob-ig --locked",
                "SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --locked",
                "SNOB_TEST_REQUIRE_BROWSER=1 cargo xtask seam",
            ]
        );
        assert_eq!(steps[6], "(cd apps/desktop && cargo fmt --check)");
        assert_eq!(
            steps[9],
            "(cd apps/desktop && cargo harness quick --window hidden)"
        );
        assert_eq!(steps.len(), 10);
    }

    #[test]
    fn ci_builds_the_harness_beside_its_first_test_line_and_runs_every_line_as_before() {
        let steps = ci_steps(&asked(&[]), Os::Hosted, Screen::Windows, Lines::All).unwrap();
        let beside = parts::app_built_beside(steps.clone(), || true);
        assert_eq!(beside.len(), steps.len() + 1);
        assert_eq!(beside[..4], steps[..4]);
        assert_eq!(beside[5..], steps[4..]);
        assert_eq!(
            beside[4].shown(),
            "SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --no-run --profile ci --workspace --locked"
        );
        assert_eq!(
            beside[4].beside.as_deref().map(Step::shown).as_deref(),
            Some("(cd apps/desktop && cargo build --locked --features testing --example harness)")
        );
        let without = ci_steps(
            &asked(&["--no-desktop"]),
            Os::Hosted,
            Screen::Windows,
            Lines::All,
        )
        .unwrap();
        assert_eq!(
            parts::app_built_beside(without.clone(), || panic!("no app")),
            without
        );
        assert_eq!(parts::app_built_beside(steps.clone(), || false), steps);
    }

    #[test]
    fn where_nothing_hides_the_login_window_it_is_opened_only_when_asked() {
        let lines = |words: &[&str]| {
            shown(&ci_steps(&asked(words), Os::Hosted, Screen::Other, Lines::All).unwrap())
        };
        assert_eq!(
            lines(&["--no-desktop"])[4],
            "SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --locked \
             -E 'not binary(browser_pipe)'"
        );
        assert_eq!(
            lines(&["--no-desktop", "--open-browser-window"])[4],
            "SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --locked"
        );
        let linux = ci_steps(
            &asked(&[]),
            Os::Linux,
            Screen::Linux {
                xvfb_run: true,
                window_manager: true,
            },
            Lines::All,
        )
        .unwrap();
        assert!(linux[4].shown().ends_with("-E 'not binary(browser_pipe)'"));
        assert_eq!(
            linux[5].shown(),
            "cargo xtask seam -- -E 'not binary(browser_pipe)'"
        );
    }

    #[test]
    fn no_desktop_leaves_the_app_out() {
        for screen in [Screen::Windows, Screen::Other] {
            let steps =
                ci_steps(&asked(&["--no-desktop"]), Os::Hosted, screen, Lines::All).unwrap();
            assert_eq!(steps.len(), 6);
            assert!(steps.iter().all(|step| step.dir == Dir::Root));
        }
    }

    #[test]
    fn where_nothing_hides_the_app_ci_asks_to_leave_it_out() {
        let refused = ci_steps(&asked(&[]), Os::Hosted, Screen::Other, Lines::All).unwrap_err();
        assert!(refused.contains("--no-desktop"), "{refused}");
    }

    #[test]
    fn linux_requires_no_browser_as_its_runners_do_not() {
        let steps = ci_steps(
            &asked(&[]),
            Os::Linux,
            Screen::Linux {
                xvfb_run: true,
                window_manager: true,
            },
            Lines::All,
        )
        .unwrap();
        assert!(steps.iter().all(|step| step.env.is_empty()));
        assert!(
            steps[9].shown().contains(
                "xvfb-run -a bash ../../tools/ci/with-a-window-manager.sh cargo harness quick"
            ),
            "{}",
            steps[9].shown()
        );
    }

    #[test]
    fn quick_ci_is_ci_without_the_two_lines_that_build_snob_as_it_ships() {
        let all = shown(&ci_steps(&asked(&[]), Os::Hosted, Screen::Windows, Lines::All).unwrap());
        let quick =
            shown(&ci_steps(&asked(&[]), Os::Hosted, Screen::Windows, Lines::Quick).unwrap());
        let left_out: Vec<&String> = all.iter().filter(|line| !quick.contains(line)).collect();
        assert_eq!(
            left_out,
            [
                "cargo clippy -p snob-cli --all-targets --no-default-features --locked -- -D warnings",
                "SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --locked",
                "SNOB_TEST_REQUIRE_BROWSER=1 cargo xtask seam",
            ]
        );
        // With no first line to leave them to, its test line runs every test.
        let only_quick: Vec<&String> = quick.iter().filter(|line| !all.contains(line)).collect();
        assert_eq!(
            only_quick,
            [
                "SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run --profile ci --workspace --all-features \
                 --locked"
            ]
        );
        let no_desktop = ci_steps(
            &asked(&["--no-desktop"]),
            Os::Linux,
            Screen::Other,
            Lines::Quick,
        )
        .unwrap();
        assert_eq!(no_desktop.len(), 4);
        let refused =
            ci_steps(&asked(&["fast"]), Os::Hosted, Screen::Windows, Lines::Quick).unwrap_err();
        assert!(refused.starts_with("quick-ci takes no"), "{refused}");
    }

    #[test]
    fn docker_is_the_command_lines_container_unless_told_and_hands_on_its_arguments() {
        assert_eq!(
            shown(&docker_steps(&asked(&[])).unwrap()),
            ["bash tools/ci/run.sh"]
        );
        let mut args = asked(&["desktop"]);
        args.extra = vec!["behavior".to_string()];
        assert_eq!(
            shown(&docker_steps(&args).unwrap()),
            ["bash tools/ci/run-desktop.sh behavior"]
        );
        let mut both = asked(&["cli", "desktop"]);
        assert_eq!(docker_steps(&both).unwrap().len(), 2);
        both.extra = vec!["-E".to_string(), "binary(headless)".to_string()];
        assert!(docker_steps(&both).is_err());
        assert!(docker_steps(&asked(&["windows"])).is_err());
    }

    #[test]
    fn the_apps_container_runs_quick_unless_a_suite_is_named_and_never_the_demo() {
        let mut args = asked(&["desktop"]);
        args.extra = vec!["--approve".to_string()];
        assert_eq!(
            shown(&docker_steps(&args).unwrap()),
            ["bash tools/ci/run-desktop.sh quick --approve"]
        );
        args.extra = vec!["demo".to_string()];
        assert!(docker_steps(&args).is_err());
        let mut cli = asked(&["cli"]);
        cli.extra = vec!["--no-capture".to_string()];
        assert_eq!(
            shown(&docker_steps(&cli).unwrap()),
            ["bash tools/ci/run.sh --no-capture"]
        );
    }
}
