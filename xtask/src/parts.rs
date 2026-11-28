//! `test` and `verify`: which tests each part is, and the commands that run
//! a set of parts.

use std::path::Path;

use crate::affected::GUARDS_FILTER;
use crate::args::{Args, chooses_a_profile};
use crate::scan;
use crate::step::{Dir, Step};

/// The browser-driven tests: the complement of the `agent` profile's
/// default filter in `.config/nextest.toml`, held to it by a test.
pub const BROWSER_FILTER: &str = "binary(headless) \
    | binary(browser_pipe) \
    | (package(snob-engine) & (\
      test(/^browser::headless::tests::[^:]+$/) \
      | test(=browser::owner::tests::an_intent_is_answered_through_the_owner_and_without_one)\
    ))";

/// The packages that hold a browser-driven test.
const BROWSER_PACKAGES: [&str; 2] = ["snob-engine", "snob-cli"];

pub const PARTS: [&str; 9] = [
    "guards", "core", "ig", "engine", "mcp", "cli", "desktop", "browser", "all",
];

/// What part of the root workspace's suite a set of parts asks nextest for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Empty means the whole workspace.
    pub packages: Vec<&'static str>,
    /// `None` runs every test of the packages built.
    pub filter: Option<String>,
    pub whole_workspace: bool,
}

impl Selection {
    fn add(&mut self, packages: &[&'static str]) {
        for package in packages {
            if !self.packages.contains(package) {
                self.packages.push(package);
            }
        }
    }
}

/// How nextest is to run a selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browsers {
    /// The `agent` profile, which skips the browser-driven tests.
    Skipped,
    /// The `ci` profile, which retries a browser's flake, with a browser
    /// that does not start failing the run instead of skipping it.
    Required,
}

/// The nextest command of a selection.
pub fn nextest(selection: &Selection, browsers: Browsers, extra: &[String]) -> Step {
    let mut args = vec!["nextest".to_string(), "run".to_string()];
    if selection.whole_workspace {
        args.push("--workspace".to_string());
    } else {
        for package in &selection.packages {
            args.push("-p".to_string());
            args.push(package.to_string());
        }
    }
    args.extend(["--all-features", "--locked"].map(String::from));
    if !chooses_a_profile(extra) {
        args.push("--profile".to_string());
        args.push(
            match browsers {
                Browsers::Skipped => "agent",
                Browsers::Required => "ci",
            }
            .to_string(),
        );
    }
    if let Some(filter) = &selection.filter {
        args.push("-E".to_string());
        args.push(filter.clone());
    }
    args.extend(extra.iter().cloned());
    let step = Step::cargo(Dir::Root, &args);
    match browsers {
        Browsers::Skipped => step,
        Browsers::Required => step.with_env("SNOB_TEST_REQUIRE_BROWSER", "1"),
    }
}

/// snob-ig's compile-fail doc tests, which nextest does not run.
pub fn ig_doc_tests() -> Step {
    Step::cargo(Dir::Root, &["test", "--doc", "-p", "snob-ig", "--locked"])
}

/// The app's in-process tests, as the harness's `logic` suite runs them:
/// GPUI's test platform, which opens no window.
pub fn desktop_tests(extra: &[String]) -> Step {
    let step = Step::cargo(
        Dir::Desktop,
        &[
            "test",
            "--features",
            "testing",
            "--lib",
            "--tests",
            "--locked",
        ],
    );
    if extra.is_empty() {
        step
    } else {
        step.with_args(&["--"]).with_args(extra)
    }
}

/// The filter of the command line's tests that drive `snob mcp`.
fn mcp_filter(root: &Path) -> Result<String, String> {
    let found = scan::mcp_tests(&root.join("crates").join("snob-cli").join("tests"))?;
    let binaries = scan::filter_of(&found).map_or(String::new(), |found| format!(" | {found}"));
    Ok(format!(
        "package(snob-mcp) | (package(snob-cli) & (binary(mcp_lines){binaries}))"
    ))
}

/// The steps of `cargo xtask test <parts>`.
pub fn test_steps(root: &Path, args: &Args) -> Result<Vec<Step>, String> {
    if args.words.is_empty() {
        return Err(format!("name a part: {}", PARTS.join(", ")));
    }
    for word in &args.words {
        if !PARTS.contains(&word.as_str()) {
            return Err(format!("no part `{word}` (parts: {})", PARTS.join(", ")));
        }
    }
    let asked = |part: &str| args.words.iter().any(|word| word == part);
    let all = asked("all");
    let browsers = if args.browser || asked("browser") {
        Browsers::Required
    } else {
        Browsers::Skipped
    };

    let mut selection = Selection::default();
    let mut filters: Vec<String> = Vec::new();
    let mut narrowed = false;
    if all {
        selection.whole_workspace = true;
    } else {
        for word in &args.words {
            let (packages, expression, narrows): (&[&'static str], String, bool) =
                match word.as_str() {
                    "guards" => (&["snob-core"], format!("({GUARDS_FILTER})"), true),
                    "core" => (&["snob-core"], "package(snob-core)".to_string(), false),
                    "ig" => (&["snob-ig"], "package(snob-ig)".to_string(), false),
                    "engine" => (&["snob-engine"], "package(snob-engine)".to_string(), false),
                    "cli" => (&["snob-cli"], "package(snob-cli)".to_string(), false),
                    "mcp" => (
                        &["snob-mcp", "snob-cli"],
                        format!("({})", mcp_filter(root)?),
                        true,
                    ),
                    "browser" => (&BROWSER_PACKAGES, format!("({BROWSER_FILTER})"), true),
                    _ => continue,
                };
            selection.add(packages);
            if !filters.contains(&expression) {
                filters.push(expression);
            }
            narrowed |= narrows;
        }
        // Every test of the packages built, unless a part is narrower.
        if narrowed {
            selection.filter = Some(filters.join(" | "));
        }
    }

    let desktop_alone = args.words.iter().all(|word| word == "desktop");
    let mut steps = Vec::new();
    if all || !selection.packages.is_empty() {
        let extra: &[String] = if desktop_alone { &[] } else { &args.extra };
        steps.push(nextest(&selection, browsers, extra));
    }
    if all || asked("ig") {
        steps.push(ig_doc_tests());
    }
    if all || asked("desktop") {
        steps.push(desktop_tests(if desktop_alone { &args.extra } else { &[] }));
    }
    Ok(steps)
}

pub const TARGETS: [&str; 4] = ["cli", "mcp", "browser", "app"];

/// The steps of `cargo xtask verify [targets]`.
pub fn verify_steps(root: &Path, args: &Args) -> Result<Vec<Step>, String> {
    for word in &args.words {
        if !TARGETS.contains(&word.as_str()) {
            return Err(format!(
                "nothing to verify called `{word}` (verify: {})",
                TARGETS.join(", ")
            ));
        }
    }
    let asked =
        |target: &str| args.words.is_empty() || args.words.iter().any(|word| word == target);
    let app_alone = !args.words.is_empty() && args.words.iter().all(|word| word == "app");
    let extra: &[String] = if app_alone { &[] } else { &args.extra };

    let mut steps = Vec::new();
    let binary_level = "binary(sandbox) | binary(web)";
    let filter = match (asked("cli"), asked("mcp")) {
        (true, true) => Some(format!("package(snob-cli) & ({binary_level})")),
        (true, false) => Some(format!(
            "package(snob-cli) & ({binary_level}) & not ({})",
            mcp_filter(root)?
        )),
        (false, true) => Some(format!(
            "package(snob-cli) & ({binary_level}) & ({})",
            mcp_filter(root)?
        )),
        (false, false) => None,
    };
    if let Some(filter) = filter {
        let selection = Selection {
            packages: vec!["snob-cli"],
            filter: Some(filter),
            whole_workspace: false,
        };
        steps.push(nextest(&selection, Browsers::Skipped, extra));
    }
    if asked("browser") {
        let selection = Selection {
            packages: vec!["snob-cli"],
            filter: Some("package(snob-cli) & binary(headless)".to_string()),
            whole_workspace: false,
        };
        steps.push(nextest(&selection, Browsers::Required, extra));
    }
    if asked("app") {
        steps.push(harness(if app_alone { &args.extra } else { &[] })?);
    }
    Ok(steps)
}

/// What the harness is handed: the suites or scenarios named, else `quick`.
/// **Never a window on the screen**: `demo` and `--window` are refused, as
/// they are a person's to run with `cargo harness` itself.
pub fn harness_args(extra: &[String]) -> Result<Vec<String>, String> {
    let mut names_what_to_run = false;
    let mut words = extra.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "demo" | "--window" => {
                return Err(format!(
                    "`{word}` puts the app on the screen: run `cargo harness` in \
                     apps/desktop for that"
                ));
            }
            "--out" => {
                words.next();
            }
            flag if flag.starts_with('-') => {}
            _ => names_what_to_run = true,
        }
    }
    let mut args = Vec::new();
    if !names_what_to_run {
        args.push("quick".to_string());
    }
    args.extend(extra.iter().cloned());
    Ok(args)
}

/// `cargo harness quick` (or what `extra` names), the app's windows kept off
/// the screen wherever the harness can hide them, whatever
/// `SNOB_HARNESS_WINDOW` says.
pub fn harness(extra: &[String]) -> Result<Step, String> {
    let step = Step::cargo(Dir::Desktop, &["harness"]).with_args(&harness_args(extra)?);
    Ok(if cfg!(windows) {
        step.with_args(&["--window", "hidden"])
    } else {
        step
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Flag, parse};

    fn root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    }

    fn asked(words: &[&str]) -> Args {
        let words: Vec<String> = words.iter().map(|word| word.to_string()).collect();
        parse(&words, &[Flag::Browser]).unwrap()
    }

    fn shown(steps: &[Step]) -> Vec<String> {
        steps.iter().map(Step::shown).collect()
    }

    #[test]
    fn the_guards_are_the_source_reading_tests_of_snob_core_alone() {
        assert_eq!(
            shown(&test_steps(root(), &asked(&["guards"])).unwrap()),
            [
                "cargo nextest run -p snob-core --all-features --locked --profile agent \
              -E '(package(snob-core) & kind(test))'"
            ]
        );
    }

    #[test]
    fn a_whole_package_part_builds_that_package_and_filters_nothing() {
        assert_eq!(
            shown(&test_steps(root(), &asked(&["core", "engine"])).unwrap()),
            [
                "cargo nextest run -p snob-core -p snob-engine --all-features --locked --profile agent"
            ]
        );
    }

    #[test]
    fn ig_adds_its_doc_tests_which_nextest_does_not_run() {
        let steps = shown(&test_steps(root(), &asked(&["ig"])).unwrap());
        assert_eq!(
            steps,
            [
                "cargo nextest run -p snob-ig --all-features --locked --profile agent",
                "cargo test --doc -p snob-ig --locked",
            ]
        );
    }

    #[test]
    fn browser_tests_run_only_when_asked_and_then_must_find_a_browser() {
        let without = &test_steps(root(), &asked(&["engine"])).unwrap()[0];
        assert!(without.env.is_empty());
        assert!(without.shown().contains("--profile agent"));
        let with = &test_steps(root(), &asked(&["engine", "--browser"])).unwrap()[0];
        assert_eq!(with.env, [("SNOB_TEST_REQUIRE_BROWSER", "1")]);
        assert!(with.shown().contains("--profile ci"));
    }

    #[test]
    fn the_browser_part_is_the_browser_driven_tests_alone() {
        let steps = test_steps(root(), &asked(&["browser"])).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(
            steps[0].args[..6],
            ["nextest", "run", "-p", "snob-engine", "-p", "snob-cli"].map(String::from)
        );
        assert_eq!(
            steps[0].args.last().unwrap(),
            &format!("({BROWSER_FILTER})")
        );
    }

    #[test]
    fn mcp_is_the_server_and_the_command_line_tests_that_start_it() {
        let steps = test_steps(root(), &asked(&["mcp"])).unwrap();
        let filter = steps[0].args.last().unwrap();
        assert!(
            filter.starts_with("(package(snob-mcp) | (package(snob-cli) & (binary(mcp_lines) | "),
            "{filter}"
        );
        assert!(filter.contains("binary(sandbox) & test(/^("), "{filter}");
    }

    #[test]
    fn the_desktop_part_is_the_apps_own_cargo_and_takes_the_extra_arguments() {
        let mut args = asked(&["desktop"]);
        args.extra = vec!["scan".to_string()];
        assert_eq!(
            shown(&test_steps(root(), &args).unwrap()),
            ["(cd apps/desktop && cargo test --features testing --lib --tests --locked -- scan)"]
        );
    }

    #[test]
    fn beside_another_part_extra_arguments_reach_nextest_and_not_the_app() {
        let mut args = asked(&["core", "desktop"]);
        args.extra = vec!["--no-capture".to_string()];
        let steps = shown(&test_steps(root(), &args).unwrap());
        assert!(
            steps[0].ends_with("--profile agent --no-capture"),
            "{steps:?}"
        );
        assert!(steps[1].ends_with("--lib --tests --locked)"), "{steps:?}");
    }

    #[test]
    fn all_is_the_workspace_the_doc_tests_and_the_app() {
        assert_eq!(
            shown(&test_steps(root(), &asked(&["all"])).unwrap()),
            [
                "cargo nextest run --workspace --all-features --locked --profile agent",
                "cargo test --doc -p snob-ig --locked",
                "(cd apps/desktop && cargo test --features testing --lib --tests --locked)",
            ]
        );
    }

    #[test]
    fn a_profile_named_after_the_separator_replaces_the_flows_own() {
        let mut args = asked(&["core"]);
        args.extra = vec!["--profile".to_string(), "default".to_string()];
        let step = &test_steps(root(), &args).unwrap()[0];
        assert_eq!(
            step.shown(),
            "cargo nextest run -p snob-core --all-features --locked --profile default"
        );
    }

    #[test]
    fn an_unknown_part_or_none_is_refused() {
        assert!(test_steps(root(), &asked(&["everything"])).is_err());
        assert!(test_steps(root(), &asked(&[])).is_err());
    }

    #[test]
    fn verify_with_no_target_runs_the_binary_the_browser_and_the_app() {
        let steps = shown(&verify_steps(root(), &asked(&[])).unwrap());
        assert_eq!(steps.len(), 3, "{steps:?}");
        assert!(
            steps[0].ends_with("-E 'package(snob-cli) & (binary(sandbox) | binary(web))'"),
            "{steps:?}"
        );
        assert!(
            steps[1].starts_with("SNOB_TEST_REQUIRE_BROWSER=1 cargo nextest run -p snob-cli"),
            "{steps:?}"
        );
        assert!(
            steps[1].ends_with("-E 'package(snob-cli) & binary(headless)'"),
            "{steps:?}"
        );
        assert!(
            steps[2].starts_with("(cd apps/desktop && cargo harness quick"),
            "{steps:?}"
        );
    }

    #[test]
    fn verify_cli_leaves_out_what_verify_mcp_runs() {
        let cli = verify_steps(root(), &asked(&["cli"])).unwrap();
        let mcp = verify_steps(root(), &asked(&["mcp"])).unwrap();
        let (cli, mcp) = (cli[0].args.last().unwrap(), mcp[0].args.last().unwrap());
        let server = mcp
            .strip_prefix("package(snob-cli) & (binary(sandbox) | binary(web)) & ")
            .unwrap();
        assert_eq!(
            cli,
            &format!("package(snob-cli) & (binary(sandbox) | binary(web)) & not {server}")
        );
    }

    #[test]
    fn the_app_is_verified_with_its_windows_hidden_on_windows() {
        let shown = harness(&[]).unwrap().shown();
        if cfg!(windows) {
            assert_eq!(
                shown,
                "(cd apps/desktop && cargo harness quick --window hidden)"
            );
        } else {
            assert_eq!(shown, "(cd apps/desktop && cargo harness quick)");
        }
    }

    #[test]
    fn a_suite_or_scenario_named_for_the_harness_takes_the_place_of_quick() {
        let strings = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert_eq!(harness_args(&strings(&["behavior"])).unwrap(), ["behavior"]);
        assert_eq!(harness_args(&strings(&["scan"])).unwrap(), ["scan"]);
        assert_eq!(
            harness_args(&strings(&["--approve"])).unwrap(),
            ["quick", "--approve"]
        );
        assert_eq!(
            harness_args(&strings(&["--out", "target/x"])).unwrap(),
            ["quick", "--out", "target/x"]
        );
    }

    #[test]
    fn the_harness_is_never_asked_to_put_the_app_on_the_screen() {
        let strings = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        assert!(harness_args(&strings(&["demo"])).is_err());
        assert!(harness_args(&strings(&["quick", "--window", "shown"])).is_err());
        let mut args = asked(&["app"]);
        args.extra = strings(&["demo"]);
        assert!(verify_steps(root(), &args).is_err());
    }

    #[test]
    fn the_browser_filter_is_what_the_agent_profile_leaves_out() {
        let config = std::fs::read_to_string(root().join(".config/nextest.toml")).unwrap();
        let agent = config
            .split("[profile.agent]")
            .nth(1)
            .expect("an agent profile");
        let quoted = agent.split("\"\"\"").nth(1).expect("its default filter");
        let squeezed = |text: &str| text.split_whitespace().collect::<String>();
        assert_eq!(
            squeezed(quoted),
            squeezed(&format!("not ({BROWSER_FILTER})"))
        );
    }
}
