//! `test` and `verify`: which tests each part is, and the commands that run
//! a set of parts.

use std::path::Path;

use crate::affected::GUARDS_FILTER;
use crate::args::{Args, chooses_a_profile, filtersets_of, ignores_the_default_filter};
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

/// The one binary whose tests open a browser window that is never headless
/// (the login window, `cdp::launch`). **On Windows it puts each on a desktop
/// of its own**, which nobody sees, and runs with the browser-driven tests
/// (`Screen::hides_the_login_window`); anywhere else it would open on the
/// screen, so no flow runs it there unless `--open-browser-window` says so.
/// The Linux container runs it on a display of its own (`tools/ci/ci.sh`).
pub const OPENS_A_WINDOW: &str = "binary(browser_pipe)";

/// The packages that hold a browser-driven test.
const BROWSER_PACKAGES: [&str; 2] = ["snob-engine", "snob-cli"];

/// Binary-level and process-spawning integration test binaries skipped by
/// `--fast` (alongside all other integration tests, since `--fast` compiles
/// `--lib --bins` only). Held to `.config/nextest.toml` and `crates/` by a
/// test so renamed or newly added slow binaries cannot drift silently.
pub const SLOW_BINARIES: [&str; 11] = [
    "browser_pipe",
    "crash",
    "ffmpeg_play",
    "headless",
    "layout",
    "login",
    "parity",
    "purge",
    "sandbox",
    "watch_tick",
    "web",
];

/// Nextest filter excluding every binary in [`SLOW_BINARIES`].
pub fn slow_binaries_filter() -> String {
    let terms: Vec<String> = SLOW_BINARIES
        .iter()
        .map(|name| format!("binary({name})"))
        .collect();
    format!("not ({})", terms.join(" | "))
}

pub const PARTS: [&str; 9] = [
    "guards", "core", "ig", "engine", "mcp", "cli", "desktop", "browser", "all",
];

/// What part of the root workspace's suite a set of parts asks nextest for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// Empty means the whole workspace.
    pub packages: Vec<String>,
    /// `None` runs every test of the packages built.
    pub filter: Option<String>,
    pub whole_workspace: bool,
    /// Build and run only `--lib --bins`, skipping integration test binaries.
    pub lib_and_bins_only: bool,
}

impl Selection {
    fn add(&mut self, packages: &[&str]) {
        for package in packages {
            if !self.packages.iter().any(|existing| existing == package) {
                self.packages.push((*package).to_string());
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
    /// that does not start failing the run instead of skipping it; without
    /// `browser_pipe` where nothing hides its window.
    Required,
    /// `Required`, and `browser_pipe` too wherever it runs
    /// (`--open-browser-window`).
    WithWindow,
}

impl Browsers {
    pub fn asked(args: &Args) -> Self {
        if args.browser_window {
            Browsers::WithWindow
        } else if args.browser {
            Browsers::Required
        } else {
            Browsers::Skipped
        }
    }
}

/// One filterset matching what every one given matches. **nextest runs
/// what any one `-E` matches**, so a flow hands it one, never several.
pub fn all_of(filtersets: &[String]) -> Option<String> {
    joined(filtersets, " & ")
}

/// Several filtersets joined, each in parentheses of its own, which is
/// never wrong: telling one already in a pair would mean parsing its
/// regexes.
fn joined(filtersets: &[String], with: &str) -> Option<String> {
    match filtersets {
        [] => None,
        [one] => Some(one.clone()),
        many => Some(
            many.iter()
                .map(|filterset| format!("({filterset})"))
                .collect::<Vec<_>>()
                .join(with),
        ),
    }
}

/// The nextest command of a selection. **A filterset in `extra` narrows the
/// flow's filter** (`(<flow>) & (<theirs>)`, several of theirs being what
/// any of them matches, as nextest reads them), and `browser_pipe` stays
/// out unless `Browsers::WithWindow` or the `screen` hides its window,
/// **whatever packages the selection or `extra` names** (`-- -p
/// snob-engine` builds it too).
pub fn nextest(
    selection: &Selection,
    browsers: Browsers,
    extra: &[String],
    screen: Screen,
) -> Result<Step, String> {
    let (theirs, extra) = filtersets_of(extra)?;
    let mut args = vec!["nextest".to_string(), "run".to_string()];
    if selection.whole_workspace {
        args.push("--workspace".to_string());
    } else {
        for package in &selection.packages {
            args.push("-p".to_string());
            args.push(package.to_string());
        }
    }
    if selection.lib_and_bins_only {
        args.extend(["--lib", "--bins"].map(String::from));
    }
    args.extend(["--all-features", "--locked"].map(String::from));
    let profile_chosen = chooses_a_profile(&extra);
    if !profile_chosen {
        args.push("--profile".to_string());
        args.push(
            match browsers {
                Browsers::Skipped => "agent",
                Browsers::Required | Browsers::WithWindow => "ci",
            }
            .to_string(),
        );
    }
    // The `agent` profile's default filter leaves it out already.
    let the_profile_leaves_it_out =
        browsers == Browsers::Skipped && !profile_chosen && !ignores_the_default_filter(&extra);
    let mut filtersets: Vec<String> = selection.filter.iter().cloned().collect();
    if selection.lib_and_bins_only {
        filtersets.push(slow_binaries_filter());
    }
    if browsers != Browsers::WithWindow
        && !screen.hides_the_login_window()
        && !the_profile_leaves_it_out
    {
        filtersets.push(format!("not {OPENS_A_WINDOW}"));
    }
    filtersets.extend(joined(&theirs, " | "));
    if let Some(filter) = all_of(&filtersets) {
        args.push("-E".to_string());
        args.push(filter);
    }
    args.extend(extra);
    let step = Step::cargo(Dir::Root, &args);
    Ok(match browsers {
        Browsers::Skipped => step,
        Browsers::Required | Browsers::WithWindow => {
            step.with_env("SNOB_TEST_REQUIRE_BROWSER", "1")
        }
    })
}

/// The source-reading guards in `snob-core`: always run even under `--fast`.
pub fn guards_step(extra: &[String], screen: Screen) -> Result<Step, String> {
    let selection = Selection {
        packages: vec!["snob-core".to_string()],
        filter: Some(GUARDS_FILTER.to_string()),
        whole_workspace: false,
        lib_and_bins_only: false,
    };
    nextest(&selection, Browsers::Skipped, extra, screen)
}

/// snob-ig's compile-fail doc tests, which nextest does not run.
pub fn ig_doc_tests() -> Step {
    Step::cargo(Dir::Root, &["test", "--doc", "-p", "snob-ig", "--locked"])
}

/// The app's in-process tests, as the harness's `logic` suite runs them:
/// GPUI's test platform, which opens no window; and the harness's own unit
/// tests, which start nothing. Every test binary runs, so one run reports
/// every failure, as nextest's do; each passing test is a dot, not a line.
pub fn desktop_tests(extra: &[String]) -> Step {
    let step = Step::cargo(
        Dir::Desktop,
        &[
            "test",
            "--features",
            "testing",
            "--lib",
            "--tests",
            "--example",
            "harness",
            "--no-fail-fast",
            "--locked",
        ],
    );
    step.with_args(&["--", "--format", "terse"])
        .with_args(extra)
}

/// The harness's own unit tests alone: all a change to nothing of the app
/// but its harness can reach.
pub fn desktop_harness_tests() -> Step {
    Step::cargo(
        Dir::Desktop,
        &[
            "test",
            "--features",
            "testing",
            "--example",
            "harness",
            "--no-fail-fast",
            "--locked",
        ],
    )
    .with_args(&["--", "--format", "terse"])
}

/// The app's library unit tests alone (`--fast`): skips `tests/` and the
/// harness example while iterating.
pub fn desktop_tests_fast(extra: &[String]) -> Step {
    let step = Step::cargo(
        Dir::Desktop,
        &[
            "test",
            "--features",
            "testing",
            "--lib",
            "--no-fail-fast",
            "--locked",
        ],
    );
    step.with_args(&["--", "--format", "terse"])
        .with_args(extra)
}

/// What `cargo harness` builds before it runs: its alias in
/// `apps/desktop/.cargo/config.toml`, built and not run.
fn harness_build() -> Step {
    Step::cargo(
        Dir::Desktop,
        &[
            "build",
            "--locked",
            "--features",
            "testing",
            "--example",
            "harness",
        ],
    )
}

/// The flow with the app's test build started beside the build of the
/// workspace's last tests before the app's, **when the two cannot wait on
/// each other** (`apart`, asked only then): built side by side after a
/// change to snob-engine, the two took 81 to 84 s where one after the other
/// took 127 to 135 (one Windows PC, other builds beside, 2026-12-15). The
/// tests themselves still run one after the other, as they did: the app's
/// are slowed by load, and nextest takes every thread.
pub fn app_built_beside(mut steps: Vec<Step>, apart: impl FnOnce() -> bool) -> Vec<Step> {
    let Some(app) = steps.iter().position(|step| {
        step.dir == Dir::Desktop
            && matches!(
                step.args.first().map(String::as_str),
                Some("test" | "harness")
            )
    }) else {
        return steps;
    };
    let Some(workspace) = steps[..app].iter().rposition(|step| {
        step.dir == Dir::Root
            && step
                .args
                .starts_with(&["nextest".to_string(), "run".to_string()])
    }) else {
        return steps;
    };
    if !apart() {
        return steps;
    }
    let build = if steps[app].args[0] == "harness" {
        harness_build()
    } else {
        let mut build = steps[app].clone();
        if let Some(end) = build.args.iter().position(|arg| arg == "--") {
            build.args.truncate(end);
        }
        build.with_args(&["--no-run"])
    };
    let mut tests_built = steps[workspace].clone();
    tests_built.args.insert(2, "--no-run".to_string());
    steps.insert(workspace, tests_built.beside(build));
    steps
}

/// Whether the workspace and the app build in target directories of their
/// own, so neither waits for the other's lock: not where `CARGO_TARGET_DIR`
/// or a configuration names one for both, as in the Linux container. Cargo
/// is asked, as it alone knows what its configuration says.
pub fn builds_apart(root: &Path) -> bool {
    let directories = |dir: &Path| -> Option<(String, Option<String>)> {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let out = std::process::Command::new(cargo)
            .args(["metadata", "--no-deps", "--format-version", "1", "--locked"])
            .current_dir(dir)
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        let said = String::from_utf8(out.stdout).ok()?;
        out.status.success().then_some(())?;
        Some((
            json_string(&said, "target_directory")?,
            json_string(&said, "build_directory"),
        ))
    };
    let (Some(workspace), Some(app)) = (
        directories(root),
        directories(&root.join("apps").join("desktop")),
    ) else {
        return false;
    };
    workspace.0 != app.0 && (workspace.1.is_none() || workspace.1 != app.1)
}

/// The string `key` holds at the top of a JSON object, as written: its
/// escapes left in, which is enough to compare two of cargo's.
fn json_string(json: &str, key: &str) -> Option<String> {
    let start = json.find(&format!("\"{key}\":\""))? + key.len() + 4;
    let mut escaped = false;
    let end = json[start..].char_indices().find_map(|(at, c)| {
        let ends = c == '"' && !escaped;
        escaped = c == '\\' && !escaped;
        ends.then_some(at)
    })?;
    Some(json[start..start + end].to_string())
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
pub fn test_steps(root: &Path, args: &Args, screen: Screen) -> Result<Vec<Step>, String> {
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
    let browsers = match Browsers::asked(args) {
        Browsers::Skipped if asked("browser") => Browsers::Required,
        browsers => browsers,
    };

    let mut selection = Selection {
        lib_and_bins_only: args.fast,
        ..Selection::default()
    };
    let mut filters: Vec<String> = Vec::new();
    let mut narrowed = false;
    if all {
        selection.whole_workspace = true;
    } else {
        for word in &args.words {
            if args.fast && word == "guards" {
                continue;
            }
            let (packages, expression, narrows): (&[&'static str], String, bool) =
                match word.as_str() {
                    "guards" => (&["snob-core"], GUARDS_FILTER.to_string(), true),
                    "core" => (&["snob-core"], "package(snob-core)".to_string(), false),
                    "ig" => (&["snob-ig"], "package(snob-ig)".to_string(), false),
                    "engine" => (&["snob-engine"], "package(snob-engine)".to_string(), false),
                    "cli" => (&["snob-cli"], "package(snob-cli)".to_string(), false),
                    "mcp" => (&["snob-mcp", "snob-cli"], mcp_filter(root)?, true),
                    "browser" => (&BROWSER_PACKAGES, BROWSER_FILTER.to_string(), true),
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
            selection.filter = joined(&filters, " | ");
        }
    }

    let desktop_alone = args.words.iter().all(|word| word == "desktop");
    let guards_alone = args.words.iter().all(|word| word == "guards");
    let mut steps = Vec::new();
    if args.fast {
        let guards_extra: &[String] = if guards_alone { &args.extra } else { &[] };
        steps.push(guards_step(guards_extra, screen)?);
    }
    if all || !selection.packages.is_empty() {
        let extra: &[String] = if desktop_alone { &[] } else { &args.extra };
        steps.push(nextest(&selection, browsers, extra, screen)?);
    }
    if all || asked("ig") {
        steps.push(ig_doc_tests());
    }
    if all || asked("desktop") {
        let desktop_extra: &[String] = if desktop_alone { &args.extra } else { &[] };
        steps.push(if args.fast {
            desktop_tests_fast(desktop_extra)
        } else {
            desktop_tests(desktop_extra)
        });
    }
    Ok(steps)
}

pub const TARGETS: [&str; 4] = ["cli", "mcp", "browser", "app"];

/// The tests `verify cli` and `verify mcp` share out between them.
const BINARY_LEVEL: &str = "binary(sandbox) | binary(web)";

/// The steps of `cargo xtask verify [targets]`.
pub fn verify_steps(root: &Path, args: &Args, screen: Screen) -> Result<Vec<Step>, String> {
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
    let filter = match (asked("cli"), asked("mcp")) {
        (true, true) => Some(format!("package(snob-cli) & ({BINARY_LEVEL})")),
        (true, false) => Some(format!(
            "package(snob-cli) & ({BINARY_LEVEL}) & not ({})",
            mcp_filter(root)?
        )),
        (false, true) => Some(format!(
            "package(snob-cli) & ({BINARY_LEVEL}) & ({})",
            mcp_filter(root)?
        )),
        (false, false) => None,
    };
    if let Some(filter) = filter {
        let selection = Selection {
            packages: vec!["snob-cli".to_string()],
            filter: Some(filter),
            ..Selection::default()
        };
        steps.push(nextest(&selection, Browsers::Skipped, extra, screen)?);
    }
    if asked("browser") {
        let selection = Selection {
            packages: vec!["snob-cli".to_string()],
            filter: Some("package(snob-cli) & binary(headless)".to_string()),
            ..Selection::default()
        };
        steps.push(nextest(&selection, Browsers::Required, extra, screen)?);
    }
    if asked("app") {
        steps.push(harness(if app_alone { &args.extra } else { &[] }, screen)?);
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

/// How this system keeps the harness's windows off the person's screen, and
/// `browser_pipe`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// The harness hides them itself (`--window hidden`), and `browser_pipe`
    /// puts its login window on a desktop of its own.
    Windows,
    /// The harness cannot hide them: they go to a display that exists
    /// nowhere, when `xvfb-run` is installed, with a window manager on it
    /// when openbox and xprop are, which focuses each window as it opens
    /// (`tools/ci/with-a-window-manager.sh`).
    Linux {
        xvfb_run: bool,
        window_manager: bool,
    },
    /// Nothing hides them.
    Other,
}

impl Screen {
    /// Whether `browser_pipe` keeps its login window off the screen itself.
    pub fn hides_the_login_window(self) -> bool {
        self == Screen::Windows
    }

    pub fn this() -> Self {
        if cfg!(windows) {
            Screen::Windows
        } else if cfg!(target_os = "linux") {
            Screen::Linux {
                xvfb_run: on_the_path("xvfb-run"),
                window_manager: on_the_path("openbox") && on_the_path("xprop"),
            }
        } else {
            Screen::Other
        }
    }
}

fn on_the_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// `cargo harness quick` (or what `extra` names), **the app's windows kept
/// off the screen or the harness refused**: hidden on Windows whatever
/// `SNOB_HARNESS_WINDOW` says, on a display of their own under `xvfb-run`
/// on Linux (Wayland's taken away, which GPUI would choose first) with
/// openbox on it, as CI runs it, and refused elsewhere, where nothing can
/// hide them. Without a window manager no window is focused and the app
/// plays no reel, so the reels scenarios would fail: refused too, saying
/// what to install.
pub fn harness(extra: &[String], screen: Screen) -> Result<Step, String> {
    let step = Step::cargo(Dir::Desktop, &["harness"]).with_args(&harness_args(extra)?);
    match screen {
        Screen::Windows => Ok(step.with_args(&["--window", "hidden"])),
        Screen::Linux {
            xvfb_run: true,
            window_manager: true,
        } => Ok(step.without_env("WAYLAND_DISPLAY").under(&[
            "xvfb-run",
            "-a",
            "bash",
            "../../tools/ci/with-a-window-manager.sh",
        ])),
        Screen::Linux {
            xvfb_run: true,
            window_manager: false,
        } => Err(
            "the harness's display needs a window manager, which focuses the app's \
             window as it opens, or its reels play nothing: install openbox and xprop \
             (Debian's `openbox x11-utils`), or run `cargo xtask docker desktop`"
                .to_string(),
        ),
        Screen::Linux {
            xvfb_run: false, ..
        } => Err("the harness would put the app's window on \
             this display: install xvfb-run (Debian's `xvfb`) to give it a display of its \
             own, or run `cargo xtask docker desktop`"
            .to_string()),
        Screen::Other => Err("on this system nothing keeps the harness's window off the \
             screen: run `cargo harness` in apps/desktop at a moment it may open, or `cargo \
             xtask docker desktop`"
            .to_string()),
    }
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
        parse(&words, &[Flag::Browser, Flag::BrowserWindow, Flag::Fast]).unwrap()
    }

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    /// The steps of `test` where nothing hides `browser_pipe`'s window.
    fn nothing_hides(args: &Args) -> Result<Vec<Step>, String> {
        test_steps(root(), args, Screen::Other)
    }

    fn shown(steps: &[Step]) -> Vec<String> {
        steps.iter().map(Step::shown).collect()
    }

    fn filter_of(step: &Step) -> &str {
        let at = step.args.iter().position(|arg| arg == "-E").expect("a -E");
        &step.args[at + 1]
    }

    #[test]
    fn the_guards_are_the_source_reading_tests_of_snob_core_alone() {
        assert_eq!(
            shown(&nothing_hides(&asked(&["guards"])).unwrap()),
            [
                "cargo nextest run -p snob-core --all-features --locked --profile agent \
              -E 'package(snob-core) & kind(test)'"
            ]
        );
    }

    #[test]
    fn a_whole_package_part_builds_that_package_and_filters_nothing() {
        assert_eq!(
            shown(&nothing_hides(&asked(&["core", "engine"])).unwrap()),
            [
                "cargo nextest run -p snob-core -p snob-engine --all-features --locked --profile agent"
            ]
        );
    }

    #[test]
    fn ig_adds_its_doc_tests_which_nextest_does_not_run() {
        let steps = shown(&nothing_hides(&asked(&["ig"])).unwrap());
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
        let without = &nothing_hides(&asked(&["engine"])).unwrap()[0];
        assert!(without.env.is_empty());
        assert!(without.shown().contains("--profile agent"));
        let with = &nothing_hides(&asked(&["engine", "--browser"])).unwrap()[0];
        assert_eq!(with.env, [("SNOB_TEST_REQUIRE_BROWSER", "1")]);
        assert!(with.shown().contains("--profile ci"));
    }

    #[test]
    fn the_browser_part_is_the_browser_driven_tests_alone() {
        let steps = nothing_hides(&asked(&["browser"])).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(
            steps[0].args[..6],
            ["nextest", "run", "-p", "snob-engine", "-p", "snob-cli"].map(String::from)
        );
        assert_eq!(
            filter_of(&steps[0]),
            format!("({BROWSER_FILTER}) & (not binary(browser_pipe))")
        );
    }

    #[test]
    fn on_windows_the_login_window_runs_hidden_with_the_browser_driven_tests() {
        let on_windows = |args: &Args| test_steps(root(), args, Screen::Windows).unwrap();
        let browser = &on_windows(&asked(&["browser"]))[0];
        assert_eq!(filter_of(browser), BROWSER_FILTER);
        assert_eq!(browser.env, [("SNOB_TEST_REQUIRE_BROWSER", "1")]);
        let engine = &on_windows(&asked(&["engine", "--browser"]))[0];
        assert!(
            !engine.args.contains(&"-E".to_string()),
            "{}",
            engine.shown()
        );
        // Without `--browser` the `agent` profile leaves it out, with every
        // other browser-driven test.
        let agent = &on_windows(&asked(&["engine"]))[0];
        assert!(
            agent.shown().contains("--profile agent"),
            "{}",
            agent.shown()
        );
        assert!(!agent.args.contains(&"-E".to_string()), "{}", agent.shown());
        let linux = Screen::Linux {
            xvfb_run: true,
            window_manager: true,
        };
        for elsewhere in [linux, Screen::Other] {
            assert!(!elsewhere.hides_the_login_window(), "{elsewhere:?}");
        }
    }

    #[test]
    fn where_nothing_hides_the_login_window_no_flow_opens_it_unless_told_to() {
        let leaves_it_out = |step: &Step| {
            filter_of(step).ends_with("(not binary(browser_pipe))")
                || filter_of(step) == "not binary(browser_pipe)"
        };
        for words in [
            &["browser"][..],
            &["engine", "--browser"],
            &["all", "--browser"],
            &["browser", "engine"],
            &["cli", "--browser"],
            &["core", "--browser"],
            &["ig", "--browser"],
        ] {
            let step = &nothing_hides(&asked(words)).unwrap()[0];
            assert!(leaves_it_out(step), "{words:?}: {}", step.shown());
        }
        // Whatever packages the arguments after the separator build.
        for (words, extra) in [
            (&["cli", "--browser"][..], &["-p", "snob-engine"][..]),
            (&["cli", "--browser"], &["--workspace"]),
            (&["core"], &["--profile", "ci", "-p", "snob-engine"]),
            (&["ig"], &["--ignore-default-filter", "--workspace"]),
        ] {
            let mut args = asked(words);
            args.extra = strings(extra);
            let step = &nothing_hides(&args).unwrap()[0];
            assert!(leaves_it_out(step), "{words:?} {extra:?}: {}", step.shown());
        }
        // The `agent` profile leaves it out by itself, until a profile or
        // its filter is set aside.
        let agent = &nothing_hides(&asked(&["engine"])).unwrap()[0];
        assert!(!agent.args.contains(&"-E".to_string()), "{}", agent.shown());
        for set_aside in [&["--profile", "default"][..], &["--ignore-default-filter"]] {
            let mut args = asked(&["engine"]);
            args.extra = strings(set_aside);
            let step = &nothing_hides(&args).unwrap()[0];
            assert_eq!(filter_of(step), "not binary(browser_pipe)", "{set_aside:?}");
        }
        let window = &nothing_hides(&asked(&["browser", "--open-browser-window"])).unwrap()[0];
        assert_eq!(filter_of(window), BROWSER_FILTER);
        assert!(window.shown().contains("--profile ci"));
        let engine = &nothing_hides(&asked(&["engine", "--open-browser-window"])).unwrap()[0];
        assert!(
            !engine.args.contains(&"-E".to_string()),
            "{}",
            engine.shown()
        );
    }

    #[test]
    fn a_filterset_after_the_separator_narrows_the_flows_and_never_widens_it() {
        let mut args = asked(&["guards"]);
        args.extra = strings(&["-E", "test(scan)", "--no-capture"]);
        assert_eq!(
            shown(&nothing_hides(&args).unwrap()),
            [
                "cargo nextest run -p snob-core --all-features --locked --profile agent \
                 -E '(package(snob-core) & kind(test)) & (test(scan))' --no-capture"
            ]
        );
        let mut two = asked(&["browser"]);
        two.extra = strings(&["-E", "test(a)", "--filterset=test(b)"]);
        assert_eq!(
            filter_of(&nothing_hides(&two).unwrap()[0]),
            format!("({BROWSER_FILTER}) & (not binary(browser_pipe)) & ((test(a)) | (test(b)))")
        );
        let mut whole = asked(&["core"]);
        whole.extra = strings(&["-E", "test(scan)"]);
        let step = &nothing_hides(&whole).unwrap()[0];
        assert_eq!(filter_of(step), "test(scan)");
        assert_eq!(step.args.iter().filter(|arg| *arg == "-E").count(), 1);
    }

    #[test]
    fn mcp_is_the_server_and_the_command_line_tests_that_start_it() {
        let steps = nothing_hides(&asked(&["mcp"])).unwrap();
        let filter = steps[0].args.last().unwrap();
        assert!(
            filter.starts_with("package(snob-mcp) | (package(snob-cli) & (binary(mcp_lines) | "),
            "{filter}"
        );
        assert!(filter.contains("binary(sandbox) & test(/^("), "{filter}");
    }

    #[test]
    fn the_desktop_part_is_the_apps_own_cargo_and_takes_the_extra_arguments() {
        let mut args = asked(&["desktop"]);
        args.extra = vec!["scan".to_string()];
        assert_eq!(
            shown(&nothing_hides(&args).unwrap()),
            [
                "(cd apps/desktop && cargo test --features testing --lib --tests --example harness --no-fail-fast --locked -- --format terse scan)"
            ]
        );
    }

    #[test]
    fn beside_another_part_extra_arguments_reach_nextest_and_not_the_app() {
        let mut args = asked(&["core", "desktop"]);
        args.extra = vec!["--no-capture".to_string()];
        let steps = shown(&nothing_hides(&args).unwrap());
        assert!(
            steps[0].ends_with("--profile agent --no-capture"),
            "{steps:?}"
        );
        assert!(
            steps[1].ends_with("--no-fail-fast --locked -- --format terse)"),
            "{steps:?}"
        );
    }

    #[test]
    fn all_is_the_workspace_the_doc_tests_and_the_app() {
        assert_eq!(
            shown(&nothing_hides(&asked(&["all"])).unwrap()),
            [
                "cargo nextest run --workspace --all-features --locked --profile agent",
                "cargo test --doc -p snob-ig --locked",
                "(cd apps/desktop && cargo test --features testing --lib --tests --example harness --no-fail-fast --locked -- --format terse)",
            ]
        );
    }

    #[test]
    fn a_profile_named_after_the_separator_replaces_the_flows_own() {
        let mut args = asked(&["core"]);
        args.extra = vec!["--profile".to_string(), "default".to_string()];
        let step = &nothing_hides(&args).unwrap()[0];
        assert_eq!(
            step.shown(),
            "cargo nextest run -p snob-core --all-features --locked \
             -E 'not binary(browser_pipe)' --profile default"
        );
    }

    #[test]
    fn an_unknown_part_or_none_is_refused() {
        assert!(nothing_hides(&asked(&["everything"])).is_err());
        assert!(nothing_hides(&asked(&[])).is_err());
    }

    #[test]
    fn verify_with_no_target_runs_the_binary_the_browser_and_the_app() {
        let steps = shown(&verify_steps(root(), &asked(&[]), Screen::Windows).unwrap());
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
        let elsewhere = verify_steps(root(), &asked(&["browser"]), Screen::Other).unwrap();
        assert!(
            elsewhere[0].shown().ends_with(
                "-E '(package(snob-cli) & binary(headless)) & (not binary(browser_pipe))'"
            ),
            "{}",
            elsewhere[0].shown()
        );
    }

    #[test]
    fn verify_cli_leaves_out_what_verify_mcp_runs() {
        let cli = verify_steps(root(), &asked(&["cli"]), Screen::Windows).unwrap();
        let mcp = verify_steps(root(), &asked(&["mcp"]), Screen::Windows).unwrap();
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
    fn the_harness_keeps_the_apps_windows_off_the_screen_or_is_refused() {
        assert_eq!(
            harness(&[], Screen::Windows).unwrap().shown(),
            "(cd apps/desktop && cargo harness quick --window hidden)"
        );
        let linux = |xvfb_run, window_manager| Screen::Linux {
            xvfb_run,
            window_manager,
        };
        assert_eq!(
            harness(&[], linux(true, true)).unwrap().shown(),
            "(cd apps/desktop && env -u WAYLAND_DISPLAY xvfb-run -a bash \
             ../../tools/ci/with-a-window-manager.sh cargo harness quick)"
        );
        let no_window_manager = harness(&[], linux(true, false)).unwrap_err();
        assert!(no_window_manager.contains("openbox"), "{no_window_manager}");
        assert!(harness(&[], linux(false, true)).is_err());
        assert!(harness(&[], Screen::Other).is_err());
        assert!(verify_steps(root(), &asked(&["app"]), Screen::Other).is_err());
        assert!(verify_steps(root(), &asked(&["cli"]), Screen::Other).is_ok());
    }

    #[test]
    fn a_suite_or_scenario_named_for_the_harness_takes_the_place_of_quick() {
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
        assert!(harness_args(&strings(&["demo"])).is_err());
        assert!(harness_args(&strings(&["quick", "--window", "shown"])).is_err());
        let mut args = asked(&["app"]);
        args.extra = strings(&["demo"]);
        assert!(verify_steps(root(), &args, Screen::Windows).is_err());
    }

    #[test]
    fn what_is_built_beside_for_the_harness_is_what_its_alias_runs() {
        let config =
            std::fs::read_to_string(root().join("apps/desktop/.cargo/config.toml")).unwrap();
        let alias = config
            .lines()
            .find_map(|line| line.strip_prefix("harness = \""))
            .and_then(|line| line.strip_suffix(" --\""))
            .unwrap();
        let mut ran: Vec<&str> = alias.split(' ').filter(|word| *word != "--quiet").collect();
        assert_eq!(ran.remove(0), "run");
        let build = harness_build();
        let mut built: Vec<&str> = build.args.iter().map(String::as_str).collect();
        assert_eq!(built.remove(0), "build");
        ran.sort_unstable();
        built.sort_unstable();
        assert_eq!(ran, built);
    }

    #[test]
    fn the_app_is_built_beside_only_where_there_are_tests_of_both() {
        let never = || -> bool { panic!("asked with nothing to build beside") };
        let guards = guards_step(&[], Screen::Other).unwrap();
        for steps in [
            vec![guards.clone()],
            vec![desktop_tests(&[])],
            vec![desktop_tests(&[]), guards.clone()],
            vec![ig_doc_tests(), desktop_tests(&[])],
        ] {
            assert_eq!(app_built_beside(steps.clone(), never), steps);
        }
        let steps = vec![guards.clone(), desktop_harness_tests()];
        assert_eq!(app_built_beside(steps.clone(), || false), steps);
        let beside = app_built_beside(steps.clone(), || true);
        assert_eq!(beside[1..], steps);
        assert_eq!(
            beside[0].shown(),
            "cargo nextest run --no-run -p snob-core --all-features --locked --profile agent \
             -E 'package(snob-core) & kind(test)'"
        );
        assert_eq!(
            beside[0].beside.as_deref().map(Step::shown).as_deref(),
            Some(
                "(cd apps/desktop && cargo test --features testing --example harness \
                 --no-fail-fast --locked --no-run)"
            )
        );
    }

    #[test]
    fn a_string_of_cargos_metadata_is_read_with_its_escapes() {
        let said =
            r#"{"packages":[],"target_directory":"C:\\a \"b\"\\target","build_directory":"x"}"#;
        assert_eq!(
            json_string(said, "target_directory").as_deref(),
            Some(r#"C:\\a \"b\"\\target"#)
        );
        assert_eq!(json_string(said, "build_directory").as_deref(), Some("x"));
        assert_eq!(json_string(said, "workspace_root"), None);
    }

    #[test]
    fn filtersets_joined_are_each_in_parentheses_of_their_own() {
        assert_eq!(
            all_of(&strings(&["x", r"(test(/\(/)) | (test(/\)/))"])).as_deref(),
            Some(r"(x) & ((test(/\(/)) | (test(/\)/)))")
        );
        assert_eq!(
            all_of(&strings(&["a", "(b)"])).as_deref(),
            Some("(a) & ((b))")
        );
        assert_eq!(all_of(&strings(&["a | b"])).as_deref(), Some("a | b"));
        assert_eq!(all_of(&[]), None);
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

    #[test]
    fn fast_runs_the_guards_and_only_lib_and_bins_without_slow_binaries() {
        let steps = shown(&nothing_hides(&asked(&["engine", "--fast"])).unwrap());
        assert_eq!(steps.len(), 2, "{steps:?}");
        assert_eq!(
            steps[0],
            "cargo nextest run -p snob-core --all-features --locked --profile agent \
             -E 'package(snob-core) & kind(test)'"
        );
        assert!(
            steps[1].contains("-p snob-engine --lib --bins"),
            "{steps:?}"
        );
        assert!(steps[1].contains(&slow_binaries_filter()), "{steps:?}");

        // `guards --fast` runs guards alone once.
        let guards = shown(&nothing_hides(&asked(&["guards", "--fast"])).unwrap());
        assert_eq!(guards.len(), 1, "{guards:?}");
        assert_eq!(guards[0], steps[0]);

        // `desktop --fast` runs guards plus the app's `--lib` unit tests alone.
        let desktop = shown(&nothing_hides(&asked(&["desktop", "--fast"])).unwrap());
        assert_eq!(desktop.len(), 2, "{desktop:?}");
        assert_eq!(desktop[0], steps[0]);
        assert_eq!(
            desktop[1],
            "(cd apps/desktop && cargo test --features testing --lib --no-fail-fast --locked \
             -- --format terse)"
        );
    }

    #[test]
    fn slow_binaries_matches_real_integration_binaries_and_nextest_config() {
        use std::collections::BTreeSet;

        let mut on_disk = BTreeSet::new();
        for prefix in ["crates", "testing"] {
            for entry in std::fs::read_dir(root().join(prefix)).unwrap() {
                let crate_dir = entry.unwrap().path();
                if crate_dir.file_name().and_then(|n| n.to_str()) == Some("snob-core") {
                    continue;
                }
                let tests_dir = crate_dir.join("tests");
                if !tests_dir.is_dir() {
                    continue;
                }
                for item in std::fs::read_dir(&tests_dir).unwrap() {
                    let path = item.unwrap().path();
                    if path.is_file() && path.extension().is_some_and(|e| e == "rs") {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            on_disk.insert(stem.to_string());
                        }
                    } else if path.is_dir()
                        && path.join("main.rs").is_file()
                        && let Some(name) = path.file_name().and_then(|s| s.to_str())
                    {
                        on_disk.insert(name.to_string());
                    }
                }
            }
        }
        let listed: BTreeSet<String> = SLOW_BINARIES.iter().map(|s| (*s).to_string()).collect();
        let stale: Vec<&String> = listed.difference(&on_disk).collect();
        assert!(stale.is_empty(), "stale in SLOW_BINARIES: {stale:?}");

        // Every integration binary singled out in `.config/nextest.toml`
        // (keyring writers, browser-driven or retried binary-level tests)
        // must appear in SLOW_BINARIES so new ones are never missed.
        let config = std::fs::read_to_string(root().join(".config/nextest.toml")).unwrap();
        let mut in_nextest = BTreeSet::new();
        for line in config.lines() {
            let code = line.split('#').next().unwrap_or("");
            let mut rest = code;
            while let Some(at) = rest.find("binary(") {
                let tail = &rest[at + "binary(".len()..];
                let Some(end) = tail.find(')') else {
                    break;
                };
                in_nextest.insert(tail[..end].trim().to_string());
                rest = &tail[end + 1..];
            }
        }
        let missing: Vec<&String> = in_nextest.difference(&listed).collect();
        assert!(
            missing.is_empty(),
            "binary named in .config/nextest.toml missing from SLOW_BINARIES: {missing:?}"
        );
    }
}
