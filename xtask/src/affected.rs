//! `affected`: formatting, optional scoped clippy (`--lint`), and the tests
//! the changed files can reach.
//!
//! Starts with `cargo fmt --all --check` (and `apps/desktop`'s when the app is
//! reached), then with `--lint` runs clippy on the reached crates with CI's
//! flags. In the repository's workspace, runs the reverse dependencies of each
//! changed crate (of a change to its integration tests alone, that crate's
//! tests) and the source-reading guards, then snob-ig's doc tests when it or
//! snob-core changed. **The app is a second workspace, so a second cargo**:
//! its tests run after the workspace's when a change is under `apps/desktop/`,
//! in a crate it links, or in what builds both. When only the app changed,
//! the workspace's run is fmt and the guards alone, snob-core built and
//! nothing else (they read the app's sources too), then the app's tests:
//! the harness's own alone when nothing of the app changed but the harness
//! and the pictures it compares, which neither its library nor its `tests/`
//! name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::args::Args;
use crate::git;
use crate::parts::{self, Browsers, Screen, Selection};
use crate::step::{Dir, Step};

/// Nextest filter matching the source-reading guards that walk the repository.
pub const GUARDS_FILTER: &str = "package(snob-core) & kind(test)";

/// The one test that reads `AGENTS.md`, beside the guards: its list of use
/// cases against `api::entries()`.
const AGENTS_MD_TEST: &str = "package(snob-engine) & test(agents_md_lists_every_use_case_there_is)";

/// The one test that reads `README.md`: the monitor's payload it publishes
/// against the body that goes out.
const README_TEST: &str =
    "package(snob-engine) & test(the_readme_publishes_the_body_that_goes_out)";

/// The tests that read snob's Agent Skills (`plugins/`): the tools and the
/// commands they name against `tools/list` and the command line.
const SKILLS_TEST: &str = "package(snob-cli) & binary(skills)";

/// Where the plugins and their skills are.
const PLUGINS_DIR: &str = "plugins/";

/// The marketplace files at the root, which point to the plugins and the
/// same tests hold.
const MARKETPLACE_FILES: [&str; 3] = [
    ".claude-plugin/marketplace.json",
    ".cursor-plugin/marketplace.json",
    ".agents/plugins/marketplace.json",
];

/// snob-core's tests, the guards among them: what a change to its
/// integration tests alone reaches.
const CORE_FILTER: &str = "package(snob-core)";

/// Root paths whose changes affect how the whole workspace builds or tests.
/// Not `deny.toml`: `cargo deny` reads it, and no test but the guards.
const BUILD_WIDE_FILES: [&str; 4] = [
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    ".config/nextest.toml",
];

/// Directory prefixes whose changes invalidate the whole workspace.
const BUILD_WIDE_PREFIXES: [&str; 2] = [".cargo/", "xtask/"];

/// What the app builds with from the root: the workspace's dependency table,
/// the compiler, and the build settings.
const BUILDS_THE_APP_TOO: [&str; 3] = ["Cargo.toml", "rust-toolchain.toml", ".cargo/"];

/// The workspace's crates the app links, directly or through another:
/// `apps/desktop/Cargo.toml`'s path dependencies and theirs, held to it by
/// a test.
const THE_APP_LINKS: [&str; 4] = ["snob-core", "snob-ig", "snob-engine", "snob-fake-ig"];

const APP_DIR: &str = "apps/desktop/";

/// What of the app only its harness reads: its sources, and the pictures its
/// visual suite compares.
const THE_HARNESS_ALONE: [&str; 2] = [
    "apps/desktop/examples/harness/",
    "apps/desktop/tests/approved/",
];

/// Which of the app's tests a set of changed paths reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    Untouched,
    /// The harness's own unit tests: nothing changed but [`THE_HARNESS_ALONE`].
    Harness,
    Whole,
}

impl App {
    pub fn reached(self) -> bool {
        self != App::Untouched
    }
}

/// Workspace directories that hold member crates (`crates/<dir>/` and
/// `testing/<dir>/`).
const PACKAGE_ROOTS: [&str; 2] = ["crates/", "testing/"];

/// A crate's integration tests, below its directory: each is a binary of
/// that crate alone, which nothing else builds on or reads but the guards.
const TESTS_DIR: &str = "tests/";

/// Which root-workspace crates `--lint` runs clippy on.
#[derive(Debug, PartialEq, Eq)]
pub enum Lint {
    None,
    Packages(Vec<String>),
    WholeWorkspace,
}

/// What a set of changed paths runs.
#[derive(Debug, PartialEq, Eq)]
pub struct Reach {
    /// The workspace's nextest filter, `None` when nothing changed.
    pub filter: Option<String>,
    /// Workspace packages to pass with `-p` to nextest (empty when
    /// `filter == Some("all()")` or `None`).
    pub packages: Vec<String>,
    /// Workspace packages to pass with `-p` to the `--lib --bins` step under
    /// `--fast` (omits `snob-core` when only its guards are needed).
    pub unit_packages: Vec<String>,
    /// Root crates reached for `--lint`.
    pub lint: Lint,
    /// snob-ig's compile-fail doc tests, which hold the line on what is
    /// marked as seen and which nextest does not run: when snob-ig or what
    /// it builds on changed.
    pub ig_doc_tests: bool,
    pub app: App,
}

/// The crates snob-ig's doc tests are built from.
const THE_IG_DOC_TESTS_BUILD_ON: [&str; 2] = ["snob-ig", "snob-core"];

/// Workspace package directories mapped to package names, together with each
/// package's transitive reverse dependencies (including itself).
pub struct Workspace {
    pub packages: BTreeMap<String, String>,
    pub rdeps: BTreeMap<String, BTreeSet<String>>,
}

pub fn steps(root: &Path, args: &Args, screen: Screen) -> Result<Vec<Step>, String> {
    if let Some(word) = args.words.first() {
        return Err(format!("affected takes no part (`{word}`); `test` does"));
    }
    let workspace = workspace_of(root)?;
    let changed = git::changed_files(root, args.base.as_deref())?;
    let refs: Vec<&str> = changed.iter().map(String::as_str).collect();
    let reach = reach_of(&refs, &workspace);
    Ok(parts::app_built_beside(
        steps_for_reach(&reach, args, screen)?,
        || parts::builds_apart(root),
    ))
}

fn steps_for_reach(reach: &Reach, args: &Args, screen: Screen) -> Result<Vec<Step>, String> {
    if reach.filter.is_none() && !reach.app.reached() {
        return Ok(Vec::new());
    }
    let mut steps = vec![Step::cargo(Dir::Root, &["fmt", "--all", "--check"])];
    if reach.app.reached() {
        steps.push(Step::cargo(Dir::Desktop, &["fmt", "--check"]));
    }
    if args.lint {
        steps.extend(lint_steps(&reach.lint, reach.app.reached()));
    }
    if args.fast {
        let guards_alone = reach.filter.as_deref() == Some(GUARDS_FILTER) && !reach.app.reached();
        let guards_extra: &[String] = if guards_alone { &args.extra } else { &[] };
        steps.push(parts::guards_step(guards_extra, screen)?);
        if let Some(filter) = &reach.filter
            && filter != GUARDS_FILTER
        {
            let selection = selection_of(reach, true);
            steps.push(parts::nextest(
                &selection,
                Browsers::asked(args),
                &args.extra,
                screen,
            )?);
        }
    } else if reach.filter.is_some() {
        let selection = selection_of(reach, false);
        steps.push(parts::nextest(
            &selection,
            Browsers::asked(args),
            &args.extra,
            screen,
        )?);
    }
    if reach.ig_doc_tests {
        steps.push(parts::ig_doc_tests());
    }
    match reach.app {
        App::Untouched => {}
        App::Harness => steps.push(parts::desktop_harness_tests()),
        App::Whole if args.fast => steps.push(parts::desktop_tests_fast(&[])),
        App::Whole => steps.push(parts::desktop_tests(&[])),
    }
    Ok(steps)
}

/// Scoped clippy steps for `--lint`, with the flags CI uses.
fn lint_steps(lint: &Lint, app: bool) -> Vec<Step> {
    let mut steps = Vec::new();
    match lint {
        Lint::None => {}
        Lint::WholeWorkspace => {
            steps.push(Step::cargo(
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
            ));
            steps.push(cli_no_default_features_clippy());
        }
        Lint::Packages(packages) => {
            if !packages.is_empty() {
                let mut words = vec!["clippy".to_string()];
                for package in packages {
                    words.push("-p".to_string());
                    words.push(package.clone());
                }
                words.extend(
                    [
                        "--all-targets",
                        "--all-features",
                        "--locked",
                        "--",
                        "-D",
                        "warnings",
                    ]
                    .map(String::from),
                );
                steps.push(Step::cargo(Dir::Root, &words));
                if packages.iter().any(|package| package == "snob-cli") {
                    steps.push(cli_no_default_features_clippy());
                }
            }
        }
    }
    if app {
        steps.push(Step::cargo(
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
        ));
        steps.push(Step::cargo(
            Dir::Desktop,
            &[
                "clippy",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
        ));
    }
    steps
}

fn cli_no_default_features_clippy() -> Step {
    Step::cargo(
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
    )
}

/// What nextest builds for a reach: `-p` for every package the filter can
/// match, and `--workspace` only when the change is build-wide (`all()`).
fn selection_of(reach: &Reach, fast: bool) -> Selection {
    if reach.filter.as_deref() == Some("all()") {
        return Selection {
            packages: Vec::new(),
            filter: None,
            whole_workspace: true,
            lib_and_bins_only: fast,
        };
    }
    let packages = if fast {
        reach.unit_packages.clone()
    } else {
        reach.packages.clone()
    };
    Selection {
        packages,
        filter: reach.filter.clone(),
        whole_workspace: false,
        lib_and_bins_only: fast,
    }
}

/// Reads `Cargo.toml` under each workspace package root (`crates/<dir>/` and
/// `testing/<dir>/`) to map `<root><dir>` -> `[package].name` and build each
/// package's transitive reverse-dependency set (normal, dev, and build).
pub fn workspace_of(root: &Path) -> Result<Workspace, String> {
    let mut packages = BTreeMap::new();
    let mut manifests = BTreeMap::new();
    for prefix in PACKAGE_ROOTS {
        let dir_path = root.join(prefix.trim_end_matches('/'));
        let entries = fs::read_dir(&dir_path)
            .map_err(|e| format!("cannot read {}: {e}", dir_path.display()))?;

        for entry in entries {
            let entry = entry.map_err(|e| format!("reading {prefix} dir: {e}"))?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let manifest_path = path.join("Cargo.toml");
            if !manifest_path.is_file() {
                continue;
            }
            let dir = entry
                .file_name()
                .into_string()
                .map_err(|_| format!("non-UTF8 directory under {prefix}"))?;
            let manifest = fs::read_to_string(&manifest_path)
                .map_err(|e| format!("cannot read {}: {e}", manifest_path.display()))?;
            let name = package_name(&manifest)
                .ok_or_else(|| format!("missing [package].name in {}", manifest_path.display()))?;
            packages.insert(format!("{prefix}{dir}"), name.clone());
            manifests.insert(name, manifest);
        }
    }
    let known: BTreeSet<String> = manifests.keys().cloned().collect();
    let mut direct_rdeps: BTreeMap<String, BTreeSet<String>> =
        known.iter().map(|p| (p.clone(), BTreeSet::new())).collect();
    for (pkg, manifest) in &manifests {
        for dep in dependency_names(manifest) {
            if known.contains(&dep) {
                direct_rdeps.entry(dep).or_default().insert(pkg.clone());
            }
        }
    }
    let rdeps = transitive_rdeps(&known, &direct_rdeps);
    Ok(Workspace { packages, rdeps })
}

/// Reads `Cargo.toml` under each workspace package root (`crates/<dir>/` and
/// `testing/<dir>/`) to map `<root><dir>` -> `[package].name` without assuming
/// directory and package names match.
#[cfg(test)]
pub fn crate_packages(root: &Path) -> Result<BTreeMap<String, String>, String> {
    Ok(workspace_of(root)?.packages)
}

/// Dependency package names declared in any `dependencies`, `dev-dependencies`
/// or `build-dependencies` table (including target-specific ones).
fn dependency_names(manifest: &str) -> BTreeSet<String> {
    let mut deps = BTreeSet::new();
    let mut in_deps = false;
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let header = line[1..line.len() - 1].trim();
            in_deps = matches!(
                header,
                "dependencies" | "dev-dependencies" | "build-dependencies"
            ) || header.ends_with(".dependencies")
                || header.ends_with(".dev-dependencies")
                || header.ends_with(".build-dependencies");
            continue;
        }
        if !in_deps {
            continue;
        }
        if let Some((lhs, rhs)) = line.split_once('=') {
            if let Some(renamed) = inline_package_name(rhs) {
                deps.insert(renamed);
                continue;
            }
            let key = lhs.trim().split('.').next().unwrap_or("").trim();
            let key = key.trim_matches('"').trim_matches('\'');
            if !key.is_empty() {
                deps.insert(key.to_string());
            }
        }
    }
    deps
}

/// Extracts `package = "..."` from an inline dependency table, if present.
fn inline_package_name(rhs: &str) -> Option<String> {
    let inside = rhs.trim().strip_prefix('{')?.strip_suffix('}')?;
    for entry in inside.split(',') {
        if let Some((key, val)) = entry.split_once('=')
            && key.trim() == "package"
        {
            let trimmed = val.trim();
            if let Some(unquoted) = trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| {
                    trimmed
                        .strip_prefix('\'')
                        .and_then(|s| s.strip_suffix('\''))
                })
            {
                return Some(unquoted.to_string());
            }
        }
    }
    None
}

fn transitive_rdeps(
    known: &BTreeSet<String>,
    direct: &BTreeMap<String, BTreeSet<String>>,
) -> BTreeMap<String, BTreeSet<String>> {
    let mut out = BTreeMap::new();
    for pkg in known {
        let mut seen = BTreeSet::new();
        let mut stack = vec![pkg.clone()];
        while let Some(cur) = stack.pop() {
            if !seen.insert(cur.clone()) {
                continue;
            }
            if let Some(parents) = direct.get(&cur) {
                for parent in parents {
                    if !seen.contains(parent) {
                        stack.push(parent.clone());
                    }
                }
            }
        }
        out.insert(pkg.clone(), seen);
    }
    out
}

/// Extracts `name` from the `[package]` table of a `Cargo.toml`.
fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for raw in manifest.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_package = line[1..line.len() - 1].trim() == "package";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some((key, val)) = line.split_once('=')
            && key.trim() == "name"
        {
            let trimmed = val.trim();
            if let Some(unquoted) = trimmed
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| {
                    trimmed
                        .strip_prefix('\'')
                        .and_then(|s| s.strip_suffix('\''))
                })
            {
                return Some(unquoted.to_string());
            }
        }
    }
    None
}

/// What a list of repository-relative paths runs.
pub fn reach_of(paths: &[&str], workspace: &Workspace) -> Reach {
    let packages = &workspace.packages;
    let reaching: Vec<&str> = paths
        .iter()
        .copied()
        .filter(|path| {
            path.starts_with(APP_DIR)
                || BUILDS_THE_APP_TOO
                    .iter()
                    .any(|wide| *path == *wide || (wide.ends_with('/') && path.starts_with(wide)))
                || built_on(path, packages).is_some_and(|package| THE_APP_LINKS.contains(&package))
        })
        .collect();
    let app = if reaching.is_empty() {
        App::Untouched
    } else if reaching
        .iter()
        .all(|path| THE_HARNESS_ALONE.iter().any(|dir| path.starts_with(dir)))
    {
        App::Harness
    } else {
        App::Whole
    };
    let plan = plan_for(paths, workspace);
    let ig_doc_tests = plan.filter.as_deref() == Some("all()")
        || paths.iter().any(|path| {
            built_on(path, packages)
                .is_some_and(|package| THE_IG_DOC_TESTS_BUILD_ON.contains(&package))
        });
    Reach {
        filter: plan.filter,
        packages: plan.packages,
        unit_packages: plan.unit_packages,
        lint: plan.lint,
        ig_doc_tests,
        app,
    }
}

struct Plan {
    filter: Option<String>,
    packages: Vec<String>,
    unit_packages: Vec<String>,
    lint: Lint,
}

impl Plan {
    fn none() -> Self {
        Self {
            filter: None,
            packages: Vec::new(),
            unit_packages: Vec::new(),
            lint: Lint::None,
        }
    }

    fn all() -> Self {
        Self {
            filter: Some("all()".to_string()),
            packages: Vec::new(),
            unit_packages: Vec::new(),
            lint: Lint::WholeWorkspace,
        }
    }
}

/// The package a path under a package root belongs to.
fn package_of<'a>(path: &str, packages: &'a BTreeMap<String, String>) -> Option<&'a str> {
    let (prefix, rest) = PACKAGE_ROOTS
        .iter()
        .find_map(|prefix| path.strip_prefix(prefix).map(|rest| (*prefix, rest)))?;
    let (dir, _) = rest.split_once('/')?;
    packages
        .get(&path[..prefix.len() + dir.len()])
        .map(String::as_str)
}

/// The package a path belongs to when what depends on that package builds
/// on it: anywhere in it but its integration tests.
fn built_on<'a>(path: &str, packages: &'a BTreeMap<String, String>) -> Option<&'a str> {
    package_of(path, packages).filter(|_| !in_tests_dir(path))
}

/// Whether a path is in a package's integration tests (`<root><dir>/tests/`).
fn in_tests_dir(path: &str) -> bool {
    PACKAGE_ROOTS
        .iter()
        .find_map(|prefix| path.strip_prefix(prefix))
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, inside)| inside.starts_with(TESTS_DIR))
}

/// Decides the nextest `-E` filter, the exact `-p` package set, and `--lint`
/// crates for a list of repository-relative paths.
fn plan_for(paths: &[&str], workspace: &Workspace) -> Plan {
    if paths.is_empty() {
        return Plan::none();
    }

    let packages = &workspace.packages;
    let mut affected = BTreeSet::new();
    let mut tests_alone = BTreeSet::new();
    let mut alone: Vec<(&'static str, &'static str)> = Vec::new();
    for &path in paths {
        if BUILD_WIDE_FILES.contains(&path)
            || BUILD_WIDE_PREFIXES.iter().any(|p| path.starts_with(p))
        {
            return Plan::all();
        }
        // One test in snob-engine reads the README (the monitor's payload it
        // publishes).
        if path == "README.md" {
            alone.push((README_TEST, "snob-engine"));
            continue;
        }
        // AGENTS.md lists the use cases, held to `api::entries()` by one test.
        if path == "AGENTS.md" {
            alone.push((AGENTS_MD_TEST, "snob-engine"));
            continue;
        }
        if path.starts_with(PLUGINS_DIR) || MARKETPLACE_FILES.contains(&path) {
            if !alone.contains(&(SKILLS_TEST, "snob-cli")) {
                alone.push((SKILLS_TEST, "snob-cli"));
            }
            continue;
        }
        if let Some((prefix, rest)) = PACKAGE_ROOTS
            .iter()
            .find_map(|prefix| path.strip_prefix(prefix).map(|rest| (*prefix, rest)))
        {
            let Some((dir, _)) = rest.split_once('/') else {
                // Top-level files inside a package root do not belong to a known crate.
                return Plan::all();
            };
            let key = &path[..prefix.len() + dir.len()];
            let Some(pkg) = packages.get(key) else {
                // Unknown or removed crate directory: fall back safely.
                return Plan::all();
            };
            if in_tests_dir(path) {
                tests_alone.insert(pkg.as_str());
            } else {
                affected.insert(pkg.as_str());
            }
        }
    }

    if affected.is_empty() && tests_alone.is_empty() {
        let mut terms: Vec<String> = alone.iter().map(|(term, _)| format!("({term})")).collect();
        if terms.is_empty() {
            return Plan {
                filter: Some(GUARDS_FILTER.to_string()),
                packages: vec!["snob-core".to_string()],
                unit_packages: Vec::new(),
                lint: Lint::None,
            };
        }
        let mut unit_pkgs = BTreeSet::new();
        for (_, pkg) in &alone {
            unit_pkgs.insert((*pkg).to_string());
        }
        let mut full_pkgs = unit_pkgs.clone();
        full_pkgs.insert("snob-core".to_string());
        terms.push(format!("({GUARDS_FILTER})"));
        return Plan {
            filter: Some(terms.join(" | ")),
            packages: full_pkgs.into_iter().collect(),
            unit_packages: unit_pkgs.into_iter().collect(),
            lint: Lint::None,
        };
    }

    let mut lint_pkgs = BTreeSet::new();
    for pkg in &affected {
        if let Some(reached) = workspace.rdeps.get(*pkg) {
            lint_pkgs.extend(reached.iter().cloned());
        } else {
            lint_pkgs.insert((*pkg).to_string());
        }
    }
    for pkg in &tests_alone {
        lint_pkgs.insert((*pkg).to_string());
    }
    let mut unit_pkgs = lint_pkgs.clone();
    for (_, pkg) in &alone {
        unit_pkgs.insert((*pkg).to_string());
    }
    let mut full_pkgs = unit_pkgs.clone();
    full_pkgs.insert("snob-core".to_string());
    let lint = Lint::Packages(lint_pkgs.into_iter().collect());

    if affected.is_empty() && alone.is_empty() && tests_alone.iter().eq(["snob-core"].iter()) {
        return Plan {
            filter: Some(CORE_FILTER.to_string()),
            packages: vec!["snob-core".to_string()],
            unit_packages: vec!["snob-core".to_string()],
            lint,
        };
    }

    let mut terms: Vec<String> = affected.iter().map(|p| format!("rdeps({p})")).collect();
    terms.extend(
        tests_alone
            .difference(&affected)
            .map(|p| format!("package({p})")),
    );
    terms.extend(alone.iter().map(|(term, _)| format!("({term})")));
    terms.push(format!("({GUARDS_FILTER})"));
    Plan {
        filter: Some(terms.join(" | ")),
        packages: full_pkgs.into_iter().collect(),
        unit_packages: unit_pkgs.into_iter().collect(),
        lint,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Flag, parse};

    fn sample_workspace() -> Workspace {
        let packages = BTreeMap::from([
            ("crates/snob-core".into(), "snob-core".into()),
            ("crates/snob-ig".into(), "snob-ig".into()),
            ("crates/snob-engine".into(), "snob-engine".into()),
            ("crates/snob-mcp".into(), "snob-mcp".into()),
            ("crates/snob-cli".into(), "snob-cli".into()),
            ("crates/dir-alias".into(), "renamed-pkg".into()),
            ("testing/fake-ig".into(), "snob-fake-ig".into()),
        ]);
        let set = |names: &[&str]| names.iter().map(|s| (*s).to_string()).collect();
        let rdeps = BTreeMap::from([
            (
                "snob-core".into(),
                set(&[
                    "snob-core",
                    "snob-ig",
                    "snob-engine",
                    "snob-mcp",
                    "snob-cli",
                    "snob-fake-ig",
                ]),
            ),
            (
                "snob-ig".into(),
                set(&[
                    "snob-ig",
                    "snob-engine",
                    "snob-mcp",
                    "snob-cli",
                    "snob-fake-ig",
                ]),
            ),
            (
                "snob-engine".into(),
                set(&["snob-engine", "snob-mcp", "snob-cli"]),
            ),
            ("snob-mcp".into(), set(&["snob-mcp", "snob-cli"])),
            ("snob-cli".into(), set(&["snob-cli"])),
            ("renamed-pkg".into(), set(&["renamed-pkg"])),
            (
                "snob-fake-ig".into(),
                set(&["snob-fake-ig", "snob-engine", "snob-mcp", "snob-cli"]),
            ),
        ]);
        Workspace { packages, rdeps }
    }

    fn filter_for(paths: &[&str], ws: &Workspace) -> Option<String> {
        plan_for(paths, ws).filter
    }

    fn strs(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn no_changed_files_returns_no_filter() {
        let ws = sample_workspace();
        assert_eq!(filter_for(&[], &ws), None);
        assert!(!reach_of(&[], &ws).app.reached());
        let steps = steps_for_reach(&reach_of(&[], &ws), &Args::default(), Screen::Other).unwrap();
        assert!(steps.is_empty());
    }

    #[test]
    fn build_wide_files_select_the_whole_workspace() {
        let ws = sample_workspace();
        for path in [
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".config/nextest.toml",
            ".cargo/config.toml",
            "xtask/src/main.rs",
        ] {
            let reach = reach_of(&[path], &ws);
            assert_eq!(reach.filter.as_deref(), Some("all()"));
            assert_eq!(reach.lint, Lint::WholeWorkspace);
        }
    }

    #[test]
    fn the_deny_configuration_reaches_the_guards_alone() {
        assert_eq!(
            reach_of(&["deny.toml"], &sample_workspace()),
            Reach {
                filter: Some(GUARDS_FILTER.to_string()),
                packages: strs(&["snob-core"]),
                unit_packages: Vec::new(),
                lint: Lint::None,
                ig_doc_tests: false,
                app: App::Untouched,
            }
        );
    }

    #[test]
    fn a_crates_integration_test_reaches_that_crate_alone() {
        let ws = sample_workspace();
        assert_eq!(
            reach_of(&["crates/snob-engine/tests/login.rs"], &ws),
            Reach {
                filter: Some(
                    "package(snob-engine) | (package(snob-core) & kind(test))".to_string()
                ),
                packages: strs(&["snob-core", "snob-engine"]),
                unit_packages: strs(&["snob-engine"]),
                lint: Lint::Packages(strs(&["snob-engine"])),
                ig_doc_tests: false,
                app: App::Untouched,
            }
        );
        // A guard changed: snob-core's tests, built as `test guards` does.
        let guard = reach_of(&["crates/snob-core/tests/fronts.rs"], &ws);
        assert_eq!(
            guard,
            Reach {
                filter: Some(CORE_FILTER.to_string()),
                packages: strs(&["snob-core"]),
                unit_packages: strs(&["snob-core"]),
                lint: Lint::Packages(strs(&["snob-core"])),
                ig_doc_tests: false,
                app: App::Untouched,
            }
        );
        let selection = selection_of(&guard, false);
        assert_eq!(selection.packages, ["snob-core"]);
        assert!(!selection.whole_workspace);
        // Its sources beside still reach what depends on it.
        assert_eq!(
            filter_for(
                &[
                    "crates/snob-cli/tests/common/mod.rs",
                    "crates/snob-engine/tests/layout.rs",
                    "crates/snob-engine/src/lib.rs",
                ],
                &ws
            )
            .as_deref(),
            Some("rdeps(snob-engine) | package(snob-cli) | (package(snob-core) & kind(test))")
        );
        // A crate's `src/tests/` is its sources, not its integration tests.
        assert_eq!(
            filter_for(&["crates/snob-ig/src/tests/x.rs"], &ws).as_deref(),
            Some("rdeps(snob-ig) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn crate_changes_select_reverse_dependencies_and_source_guards() {
        let ws = sample_workspace();
        assert_eq!(
            filter_for(&["crates/snob-ig/src/lib.rs"], &ws).as_deref(),
            Some("rdeps(snob-ig) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn testing_crate_changes_select_reverse_dependencies_and_source_guards() {
        let ws = sample_workspace();
        assert_eq!(
            filter_for(&["testing/fake-ig/src/world.rs"], &ws).as_deref(),
            Some("rdeps(snob-fake-ig) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn directory_maps_to_declared_package_name() {
        let ws = sample_workspace();
        assert_eq!(
            filter_for(&["crates/dir-alias/src/lib.rs"], &ws).as_deref(),
            Some("rdeps(renamed-pkg) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn unknown_crate_directory_falls_back_to_all() {
        let ws = sample_workspace();
        assert_eq!(
            filter_for(&["crates/deleted-crate/src/lib.rs"], &ws).as_deref(),
            Some("all()")
        );
        assert_eq!(
            filter_for(&["testing/deleted-helper/src/lib.rs"], &ws).as_deref(),
            Some("all()")
        );
    }

    #[test]
    fn crate_packages_discovers_crates_and_testing_members() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let pkgs = crate_packages(root).unwrap();
        assert_eq!(
            pkgs.get("crates/snob-core").map(String::as_str),
            Some("snob-core")
        );
        assert_eq!(
            pkgs.get("crates/snob-cli").map(String::as_str),
            Some("snob-cli")
        );
        assert_eq!(
            pkgs.get("testing/fake-ig").map(String::as_str),
            Some("snob-fake-ig")
        );
    }

    #[test]
    fn docs_and_non_crate_files_run_only_source_reading_guards() {
        let ws = sample_workspace();
        let paths = [
            "docs/engine.md",
            ".github/workflows/ci.yml",
            "web/index.html",
        ];
        assert_eq!(
            reach_of(&paths, &ws),
            Reach {
                filter: Some("package(snob-core) & kind(test)".to_string()),
                packages: strs(&["snob-core"]),
                unit_packages: Vec::new(),
                lint: Lint::None,
                ig_doc_tests: false,
                app: App::Untouched,
            }
        );
    }

    #[test]
    fn snob_igs_doc_tests_run_when_it_or_what_it_builds_on_changed() {
        let ws = sample_workspace();
        for path in [
            "crates/snob-ig/src/model/clips.rs",
            "crates/snob-core/src/lib.rs",
            "Cargo.lock",
            "xtask/src/main.rs",
            "crates/deleted-crate/src/lib.rs",
        ] {
            assert!(reach_of(&[path], &ws).ig_doc_tests, "{path}");
        }
        for path in [
            "crates/snob-engine/src/lib.rs",
            "crates/snob-cli/src/main.rs",
            "testing/fake-ig/src/world.rs",
            "apps/desktop/src/main.rs",
            "AGENTS.md",
        ] {
            assert!(!reach_of(&[path], &ws).ig_doc_tests, "{path}");
        }
    }

    #[test]
    fn mixed_crate_and_doc_changes_deduplicate_rdeps_and_keep_guards() {
        let ws = sample_workspace();
        assert_eq!(
            filter_for(
                &[
                    "crates/snob-cli/src/main.rs",
                    "crates/snob-cli/README.md",
                    "crates/snob-ig/src/pace.rs",
                    "docs/engine.md",
                ],
                &ws,
            )
            .as_deref(),
            Some("rdeps(snob-cli) | rdeps(snob-ig) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn agents_md_reaches_the_test_that_holds_its_list_of_use_cases() {
        let ws = sample_workspace();
        assert_eq!(
            filter_for(&["AGENTS.md"], &ws).as_deref(),
            Some(
                "(package(snob-engine) & test(agents_md_lists_every_use_case_there_is)) \
                 | (package(snob-core) & kind(test))"
            )
        );
        assert_eq!(
            filter_for(&["AGENTS.md", "crates/snob-cli/src/main.rs"], &ws).as_deref(),
            Some(
                "rdeps(snob-cli) \
                 | (package(snob-engine) & test(agents_md_lists_every_use_case_there_is)) \
                 | (package(snob-core) & kind(test))"
            )
        );
    }

    #[test]
    fn the_readme_reaches_the_test_that_reads_it() {
        let ws = sample_workspace();
        assert_eq!(
            filter_for(&["README.md"], &ws).as_deref(),
            Some(
                "(package(snob-engine) & test(the_readme_publishes_the_body_that_goes_out)) \
                 | (package(snob-core) & kind(test))"
            )
        );
    }

    #[test]
    fn a_skill_reaches_the_tests_that_hold_it_to_the_tools_and_the_commands() {
        let ws = sample_workspace();
        assert_eq!(
            filter_for(
                &[
                    "plugins/snob/skills/snob/SKILL.md",
                    "plugins/snob/skills/snob-setup/references/tunnels.md"
                ],
                &ws
            )
            .as_deref(),
            Some("(package(snob-cli) & binary(skills)) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn a_marketplace_file_reaches_the_tests_that_hold_the_plugin() {
        let ws = sample_workspace();
        for file in MARKETPLACE_FILES {
            assert_eq!(
                filter_for(&[file], &ws).as_deref(),
                Some("(package(snob-cli) & binary(skills)) | (package(snob-core) & kind(test))"),
                "{file}"
            );
        }
    }

    #[test]
    fn a_change_to_the_app_alone_runs_the_guards_then_the_apps_tests() {
        assert_eq!(
            reach_of(&["apps/desktop/src/ui/shell.rs"], &sample_workspace()),
            Reach {
                filter: Some(GUARDS_FILTER.to_string()),
                packages: strs(&["snob-core"]),
                unit_packages: Vec::new(),
                lint: Lint::None,
                ig_doc_tests: false,
                app: App::Whole,
            }
        );
    }

    #[test]
    fn a_change_to_the_harness_alone_runs_the_harnesss_own_tests_alone() {
        let ws = sample_workspace();
        let app = |paths: &[&str]| reach_of(paths, &ws).app;
        for paths in [
            &["apps/desktop/examples/harness/suites.rs"][..],
            &["apps/desktop/tests/approved/windows/home.dark.png"],
            &[
                "apps/desktop/examples/harness/main.rs",
                "apps/desktop/tests/approved/linux/home.png",
            ],
            // What the app cannot see leaves its step as narrow.
            &[
                "apps/desktop/examples/harness/scenarios.rs",
                "docs/app.md",
                "crates/snob-cli/src/main.rs",
            ],
        ] {
            assert_eq!(app(paths), App::Harness, "{paths:?}");
        }
        for paths in [
            &[
                "apps/desktop/examples/harness/suites.rs",
                "apps/desktop/src/control.rs",
            ][..],
            &[
                "apps/desktop/examples/harness/suites.rs",
                "apps/desktop/tests/app/home.rs",
            ],
            &[
                "apps/desktop/tests/approved/windows/home.dark.png",
                "apps/desktop/Cargo.toml",
            ],
            &[
                "apps/desktop/examples/harness/suites.rs",
                "crates/snob-engine/src/lib.rs",
            ],
            &["apps/desktop/examples/harness/suites.rs", "Cargo.toml"],
            &["apps/desktop/examples/harness.rs"],
            &["apps/desktop/tests/approved.rs"],
        ] {
            assert_eq!(app(paths), App::Whole, "{paths:?}");
        }

        let shown = |paths: &[&str], args: &Args| {
            steps_for_reach(&reach_of(paths, &ws), args, Screen::Other)
                .unwrap()
                .iter()
                .map(Step::shown)
                .collect::<Vec<_>>()
        };
        let harness = "(cd apps/desktop && cargo test --features testing --example harness \
                       --no-fail-fast --locked -- --format terse)";
        let plain = shown(
            &["apps/desktop/examples/harness/suites.rs"],
            &Args::default(),
        );
        assert_eq!(
            plain,
            [
                "cargo fmt --all --check",
                "(cd apps/desktop && cargo fmt --check)",
                "cargo nextest run -p snob-core --all-features --locked --profile agent \
                 -E 'package(snob-core) & kind(test)'",
                harness,
            ]
        );
        let fast = Args {
            fast: true,
            ..Args::default()
        };
        assert_eq!(
            shown(&["apps/desktop/examples/harness/suites.rs"], &fast).last(),
            Some(&harness.to_string())
        );
        // The lints stay whole: clippy reads every target either way.
        let lint = Args {
            lint: true,
            ..Args::default()
        };
        let linted = shown(&["apps/desktop/examples/harness/suites.rs"], &lint);
        assert_eq!(
            linted[2..4],
            [
                "(cd apps/desktop && cargo clippy --all-targets --features testing --locked -- -D warnings)",
                "(cd apps/desktop && cargo clippy --all-targets --locked -- -D warnings)",
            ]
        );
    }

    #[test]
    fn the_apps_tests_are_built_beside_the_workspaces_and_run_after_them_as_before() {
        let ws = sample_workspace();
        let engine = reach_of(&["crates/snob-engine/src/lib.rs"], &ws);
        for (args, app_build) in [
            (
                Args::default(),
                "(cd apps/desktop && cargo test --features testing --lib --tests --example \
                 harness --no-fail-fast --locked --no-run)",
            ),
            (
                Args {
                    fast: true,
                    ..Args::default()
                },
                "(cd apps/desktop && cargo test --features testing --lib --no-fail-fast \
                 --locked --no-run)",
            ),
        ] {
            let serial = steps_for_reach(&engine, &args, Screen::Other).unwrap();
            let beside = parts::app_built_beside(serial.clone(), || true);
            let at = serial.len() - 2;
            assert_eq!(beside[..at], serial[..at]);
            assert_eq!(beside[at + 1..], serial[at..]);
            assert_eq!(
                beside[at].shown(),
                serial[at]
                    .shown()
                    .replacen("nextest run ", "nextest run --no-run ", 1)
            );
            assert_eq!(
                beside[at].beside.as_deref().map(Step::shown).as_deref(),
                Some(app_build)
            );
        }
    }

    #[test]
    fn a_change_to_a_crate_the_app_links_runs_the_apps_tests_too() {
        let ws = sample_workspace();
        for path in [
            "crates/snob-core/src/lib.rs",
            "crates/snob-ig/src/pace.rs",
            "crates/snob-engine/src/reels/feed.rs",
            "testing/fake-ig/src/world.rs",
            "Cargo.toml",
            "rust-toolchain.toml",
            ".cargo/config.toml",
        ] {
            assert_eq!(reach_of(&[path], &ws).app, App::Whole, "{path}");
        }
    }

    #[test]
    fn a_change_the_app_cannot_see_leaves_its_tests_out() {
        let ws = sample_workspace();
        for path in [
            "crates/snob-cli/src/main.rs",
            "crates/snob-mcp/src/lib.rs",
            "Cargo.lock",
            "xtask/src/main.rs",
            ".config/nextest.toml",
            "apps/desktop-other/x.rs",
        ] {
            assert_eq!(reach_of(&[path], &ws).app, App::Untouched, "{path}");
        }
    }

    #[test]
    fn affected_starts_with_fmt_and_adds_scoped_clippy_with_lint() {
        let ws = sample_workspace();
        let shown = |steps: Vec<Step>| steps.iter().map(Step::shown).collect::<Vec<_>>();

        // Docs-only: root fmt, no desktop fmt, no clippy even with --lint.
        let docs = reach_of(&["docs/testing.md"], &ws);
        let lint_args = Args {
            lint: true,
            ..Args::default()
        };
        assert_eq!(
            shown(steps_for_reach(&docs, &lint_args, Screen::Other).unwrap()),
            [
                "cargo fmt --all --check",
                "cargo nextest run -p snob-core --all-features --locked --profile agent \
                 -E 'package(snob-core) & kind(test)'",
            ]
        );

        // Engine change without --lint: root + desktop fmt, then tests.
        let engine = reach_of(&["crates/snob-engine/src/lib.rs"], &ws);
        let plain = shown(steps_for_reach(&engine, &Args::default(), Screen::Other).unwrap());
        assert_eq!(plain[0], "cargo fmt --all --check");
        assert_eq!(plain[1], "(cd apps/desktop && cargo fmt --check)");
        assert!(plain[2].starts_with("cargo nextest run "), "{plain:?}");
        assert!(
            plain[3].starts_with("(cd apps/desktop && cargo test "),
            "{plain:?}"
        );
        assert_eq!(plain.len(), 4);

        // Engine change with --lint: root + desktop fmt, scoped clippy + cli no-default-features + desktop clippy, then tests.
        let linted = shown(steps_for_reach(&engine, &lint_args, Screen::Other).unwrap());
        assert_eq!(
            linted[..6],
            [
                "cargo fmt --all --check",
                "(cd apps/desktop && cargo fmt --check)",
                "cargo clippy -p snob-cli -p snob-engine -p snob-mcp --all-targets --all-features \
                 --locked -- -D warnings",
                "cargo clippy -p snob-cli --all-targets --no-default-features --locked -- -D warnings",
                "(cd apps/desktop && cargo clippy --all-targets --features testing --locked -- -D warnings)",
                "(cd apps/desktop && cargo clippy --all-targets --locked -- -D warnings)",
            ]
        );

        // Integration test in snob-engine alone: clippy only on snob-engine, no snob-cli, no desktop.
        let test_only = reach_of(&["crates/snob-engine/tests/login.rs"], &ws);
        let test_linted = shown(steps_for_reach(&test_only, &lint_args, Screen::Other).unwrap());
        assert_eq!(
            test_linted[..2],
            [
                "cargo fmt --all --check",
                "cargo clippy -p snob-engine --all-targets --all-features --locked -- -D warnings",
            ]
        );
        assert_eq!(test_linted.len(), 3);

        // Desktop-only with --lint: root + desktop fmt, desktop clippy only, guards + desktop tests.
        let app_only = reach_of(&["apps/desktop/src/ui/shell.rs"], &ws);
        let app_linted = shown(steps_for_reach(&app_only, &lint_args, Screen::Other).unwrap());
        assert_eq!(
            app_linted[..4],
            [
                "cargo fmt --all --check",
                "(cd apps/desktop && cargo fmt --check)",
                "(cd apps/desktop && cargo clippy --all-targets --features testing --locked -- -D warnings)",
                "(cd apps/desktop && cargo clippy --all-targets --locked -- -D warnings)",
            ]
        );
    }

    #[test]
    fn affected_fast_keeps_guards_and_runs_only_lib_and_bins_without_slow_binaries() {
        let ws = sample_workspace();
        let shown = |steps: Vec<Step>| steps.iter().map(Step::shown).collect::<Vec<_>>();
        let fast = Args {
            fast: true,
            ..Args::default()
        };

        // Engine change: fmt (root + desktop), guards, --lib --bins without slow binaries, desktop --lib.
        let engine = reach_of(&["crates/snob-engine/src/lib.rs"], &ws);
        let steps = shown(steps_for_reach(&engine, &fast, Screen::Other).unwrap());
        assert_eq!(steps.len(), 5, "{steps:?}");
        assert_eq!(steps[0], "cargo fmt --all --check");
        assert_eq!(steps[1], "(cd apps/desktop && cargo fmt --check)");
        assert_eq!(
            steps[2],
            "cargo nextest run -p snob-core --all-features --locked --profile agent \
             -E 'package(snob-core) & kind(test)'"
        );
        assert!(steps[3].contains("--lib --bins"), "{steps:?}");
        assert!(
            steps[3].contains(&parts::slow_binaries_filter()),
            "{steps:?}"
        );
        assert_eq!(
            steps[4],
            "(cd apps/desktop && cargo test --features testing --lib --no-fail-fast --locked \
             -- --format terse)"
        );

        // Docs-only: fmt + guards once (no empty --lib --bins step).
        let docs = reach_of(&["docs/testing.md"], &ws);
        let docs_steps = shown(steps_for_reach(&docs, &fast, Screen::Other).unwrap());
        assert_eq!(docs_steps.len(), 2, "{docs_steps:?}");
        assert_eq!(docs_steps[0], "cargo fmt --all --check");
        assert_eq!(docs_steps[1], steps[2]);
    }

    #[test]
    fn workspace_rdeps_matches_real_manifests() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let ws = workspace_of(root).unwrap();
        let set = |names: &[&str]| names.iter().map(|s| (*s).to_string()).collect();
        assert_eq!(ws.rdeps["snob-cli"], set(&["snob-cli"]));
        assert_eq!(ws.rdeps["snob-mcp"], set(&["snob-cli", "snob-mcp"]));
        assert_eq!(
            ws.rdeps["snob-engine"],
            set(&["snob-cli", "snob-engine", "snob-mcp"])
        );
        assert_eq!(
            ws.rdeps["snob-fake-ig"],
            set(&["snob-cli", "snob-engine", "snob-fake-ig", "snob-mcp"])
        );
        assert_eq!(
            ws.rdeps["snob-ig"],
            set(&[
                "snob-cli",
                "snob-engine",
                "snob-fake-ig",
                "snob-ig",
                "snob-mcp"
            ])
        );
        assert_eq!(
            ws.rdeps["snob-core"],
            set(&[
                "snob-cli",
                "snob-core",
                "snob-engine",
                "snob-fake-ig",
                "snob-ig",
                "snob-mcp"
            ])
        );
    }

    #[test]
    fn the_crates_the_app_links_are_what_its_manifest_names_and_what_they_name() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let dir_of: BTreeMap<String, String> = crate_packages(root)
            .unwrap()
            .into_iter()
            .map(|(dir, name)| (name, dir))
            .collect();
        let mut reached = BTreeSet::new();
        let mut manifests = vec![root.join("apps/desktop/Cargo.toml")];
        while let Some(manifest) = manifests.pop() {
            let text = fs::read_to_string(&manifest).unwrap();
            for line in text.lines() {
                let key = line.split(['=', '.', ' ']).next().unwrap_or("");
                // Named by the crates for their own tests, which the app
                // never builds.
                if key == "snob-test-features" {
                    continue;
                }
                let Some(dir) = dir_of.get(key) else {
                    continue;
                };
                if reached.insert(key.to_string()) {
                    manifests.push(root.join(dir).join("Cargo.toml"));
                }
            }
        }
        let named: BTreeSet<String> = THE_APP_LINKS.iter().map(|name| name.to_string()).collect();
        assert_eq!(reached, named);
    }

    #[test]
    fn the_guards_alone_build_snob_core_alone_as_test_guards_does() {
        let reach = reach_of(&["apps/desktop/src/main.rs"], &sample_workspace());
        let step = parts::nextest(
            &selection_of(&reach, false),
            Browsers::Skipped,
            &[],
            Screen::Other,
        )
        .unwrap();
        assert_eq!(
            step.shown(),
            "cargo nextest run -p snob-core --all-features --locked --profile agent \
             -E 'package(snob-core) & kind(test)'"
        );
    }

    #[test]
    fn a_crate_changed_builds_only_its_reached_packages_and_build_wide_builds_the_workspace() {
        let ws = sample_workspace();
        let reach = reach_of(&["crates/snob-ig/src/pace.rs"], &ws);
        let selection = selection_of(&reach, false);
        assert!(!selection.whole_workspace);
        assert_eq!(
            selection.packages,
            strs(&[
                "snob-cli",
                "snob-core",
                "snob-engine",
                "snob-fake-ig",
                "snob-ig",
                "snob-mcp",
            ])
        );
        assert_eq!(
            selection.filter.as_deref(),
            Some("rdeps(snob-ig) | (package(snob-core) & kind(test))")
        );

        // AGENTS.md builds snob-core and snob-engine alone, never the whole workspace.
        let agents = reach_of(&["AGENTS.md"], &ws);
        let agents_sel = selection_of(&agents, false);
        assert!(!agents_sel.whole_workspace);
        assert_eq!(agents_sel.packages, strs(&["snob-core", "snob-engine"]));
        // Under --fast, snob-core guards run separately so the unit step builds snob-engine alone.
        let agents_fast = selection_of(&agents, true);
        assert_eq!(agents_fast.packages, strs(&["snob-engine"]));

        let everything = selection_of(&reach_of(&["Cargo.toml"], &ws), false);
        assert!(everything.whole_workspace);
        assert_eq!(everything.filter, None);
    }

    #[test]
    fn the_packages_passed_with_p_match_the_rdeps_and_package_filter_terms() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let ws = workspace_of(root).unwrap();

        let extract_calls = |filter: &str, prefix: &str| -> Vec<String> {
            let mut found = Vec::new();
            let mut rest = filter;
            while let Some(at) = rest.find(prefix) {
                let tail = &rest[at + prefix.len()..];
                let Some(end) = tail.find(')') else {
                    break;
                };
                found.push(tail[..end].trim().to_string());
                rest = &tail[end + 1..];
            }
            found
        };

        for paths in [
            &["docs/engine.md"][..],
            &["AGENTS.md"],
            &["README.md"],
            &["crates/snob-cli/src/main.rs"],
            &["crates/snob-mcp/src/lib.rs"],
            &["crates/snob-engine/src/lib.rs"],
            &["crates/snob-ig/src/pace.rs"],
            &["crates/snob-core/src/lib.rs"],
            &["crates/snob-core/tests/fronts.rs"],
            &["crates/snob-engine/tests/login.rs"],
            &["testing/fake-ig/src/world.rs"],
            &["apps/desktop/src/main.rs"],
            &["AGENTS.md", "crates/snob-cli/src/main.rs"],
            &[
                "crates/snob-engine/tests/login.rs",
                "crates/snob-mcp/src/lib.rs",
            ],
        ] {
            let reach = reach_of(paths, &ws);
            let selection = selection_of(&reach, false);
            assert!(!selection.whole_workspace, "{paths:?}");
            let filter = selection.filter.as_deref().unwrap();

            let mut expected = BTreeSet::new();
            for pkg in extract_calls(filter, "rdeps(") {
                expected.extend(ws.rdeps[&pkg].iter().cloned());
            }
            for pkg in extract_calls(filter, "package(") {
                expected.insert(pkg);
            }
            let built: BTreeSet<String> = selection.packages.into_iter().collect();
            assert_eq!(built, expected, "{paths:?}: filter={filter}");
        }
    }

    #[test]
    fn package_name_reads_only_the_package_table() {
        let manifest = r#"
[workspace]
name = "wrong"

[package] # comment
# name = "ignored"
version = "0.1.0"
name = "snob-example" # inline

[dependencies]
name = "also-wrong"
"#;
        assert_eq!(package_name(manifest).as_deref(), Some("snob-example"));
    }

    #[test]
    fn args_parser_handles_base_print_and_extra_nextest_args() {
        let raw: Vec<String> = [
            "--base",
            "0144733",
            "--lint",
            "--print",
            "--",
            "--profile",
            "agent",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let parsed = parse(&raw, &[Flag::Base, Flag::Lint, Flag::Browser]).unwrap();
        assert_eq!(parsed.base.as_deref(), Some("0144733"));
        assert!(parsed.lint);
        assert!(parsed.print);
        assert_eq!(parsed.extra, ["--profile", "agent"]);
    }
}
