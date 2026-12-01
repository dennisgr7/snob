//! `affected`: the tests the changed files can reach.
//!
//! In the repository's workspace, the reverse dependencies of each changed
//! crate (of a change to its integration tests alone, that crate's tests)
//! and the source-reading guards, then snob-ig's doc tests when it or
//! snob-core changed. **The app is a second workspace, so a
//! second cargo**: its tests run after the workspace's when a change is under
//! `apps/desktop/`, in a crate it links, or in what builds both. When only the
//! app changed, the workspace's run is the guards alone, snob-core built and
//! nothing else (they read the app's sources too), then the app's tests.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use crate::args::Args;
use crate::git;
use crate::parts::{self, Browsers, Screen, Selection};
use crate::step::Step;

/// Nextest filter matching the source-reading guards that walk the repository.
pub const GUARDS_FILTER: &str = "package(snob-core) & kind(test)";

/// The one test that reads `AGENTS.md`, beside the guards: its list of use
/// cases against `api::entries()`.
const AGENTS_MD_TEST: &str = "package(snob-engine) & test(agents_md_lists_every_use_case_there_is)";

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

/// Workspace directories that hold member crates (`crates/<dir>/` and
/// `testing/<dir>/`).
const PACKAGE_ROOTS: [&str; 2] = ["crates/", "testing/"];

/// A crate's integration tests, below its directory: each is a binary of
/// that crate alone, which nothing else builds on or reads but the guards.
const TESTS_DIR: &str = "tests/";

/// What a set of changed paths runs.
#[derive(Debug, PartialEq, Eq)]
pub struct Reach {
    /// The workspace's nextest filter, `None` when nothing changed.
    pub filter: Option<String>,
    /// snob-ig's compile-fail doc tests, which hold the line on what is
    /// marked as seen and which nextest does not run: when snob-ig or what
    /// it builds on changed.
    pub ig_doc_tests: bool,
    pub app: bool,
}

/// The crates snob-ig's doc tests are built from.
const THE_IG_DOC_TESTS_BUILD_ON: [&str; 2] = ["snob-ig", "snob-core"];

pub fn steps(root: &Path, args: &Args, screen: Screen) -> Result<Vec<Step>, String> {
    if let Some(word) = args.words.first() {
        return Err(format!("affected takes no part (`{word}`); `test` does"));
    }
    let packages = crate_packages(root)?;
    let changed = git::changed_files(root, args.base.as_deref())?;
    let refs: Vec<&str> = changed.iter().map(String::as_str).collect();
    let reach = reach_of(&refs, &packages);
    let mut steps = Vec::new();
    if let Some(filter) = reach.filter {
        let selection = selection_of(filter);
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
    if reach.app {
        steps.push(parts::desktop_tests(&[]));
    }
    Ok(steps)
}

/// What nextest builds for a filter: the guards, or snob-core's tests, alone
/// are snob-core's, so only it is built; anything else may reach any crate.
fn selection_of(filter: String) -> Selection {
    if filter == GUARDS_FILTER || filter == CORE_FILTER {
        return Selection {
            packages: vec!["snob-core"],
            filter: Some(filter),
            whole_workspace: false,
        };
    }
    Selection {
        filter: (filter != "all()").then_some(filter),
        whole_workspace: true,
        ..Selection::default()
    }
}

/// Reads `Cargo.toml` under each workspace package root (`crates/<dir>/` and
/// `testing/<dir>/`) to map `<root><dir>` -> `[package].name` without assuming
/// directory and package names match.
pub fn crate_packages(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut map = BTreeMap::new();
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
            map.insert(format!("{prefix}{dir}"), name);
        }
    }
    Ok(map)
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
pub fn reach_of(paths: &[&str], packages: &BTreeMap<String, String>) -> Reach {
    let app = paths.iter().any(|path| {
        path.starts_with(APP_DIR)
            || BUILDS_THE_APP_TOO
                .iter()
                .any(|wide| path == wide || (wide.ends_with('/') && path.starts_with(wide)))
            || built_on(path, packages).is_some_and(|package| THE_APP_LINKS.contains(&package))
    });
    let filter = filter_for(paths, packages);
    let ig_doc_tests = filter.as_deref() == Some("all()")
        || paths.iter().any(|path| {
            built_on(path, packages)
                .is_some_and(|package| THE_IG_DOC_TESTS_BUILD_ON.contains(&package))
        });
    Reach {
        filter,
        ig_doc_tests,
        app,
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

/// Decides the nextest `-E` filter expression for a list of repository-relative paths.
/// Returns `None` when nothing changed.
fn filter_for(paths: &[&str], packages: &BTreeMap<String, String>) -> Option<String> {
    if paths.is_empty() {
        return None;
    }

    let mut affected = BTreeSet::new();
    let mut tests_alone = BTreeSet::new();
    let mut alone = Vec::new();
    for &path in paths {
        if BUILD_WIDE_FILES.contains(&path)
            || BUILD_WIDE_PREFIXES.iter().any(|p| path.starts_with(p))
        {
            return Some("all()".to_string());
        }
        // A test in snob-cli reads the README (the monitor's payload it
        // publishes).
        if path == "README.md"
            && let Some(cli) = packages.get("crates/snob-cli")
        {
            affected.insert(cli.as_str());
            continue;
        }
        // AGENTS.md lists the use cases, held to `api::entries()` by one test.
        if path == "AGENTS.md" {
            alone.push(AGENTS_MD_TEST);
            continue;
        }
        if let Some((prefix, rest)) = PACKAGE_ROOTS
            .iter()
            .find_map(|prefix| path.strip_prefix(prefix).map(|rest| (*prefix, rest)))
        {
            let Some((dir, _)) = rest.split_once('/') else {
                // Top-level files inside a package root do not belong to a known crate.
                return Some("all()".to_string());
            };
            let key = &path[..prefix.len() + dir.len()];
            let Some(pkg) = packages.get(key) else {
                // Unknown or removed crate directory: fall back safely.
                return Some("all()".to_string());
            };
            if in_tests_dir(path) {
                tests_alone.insert(pkg.as_str());
            } else {
                affected.insert(pkg.as_str());
            }
        }
    }

    if affected.is_empty() && tests_alone.is_empty() {
        let mut terms: Vec<String> = alone.iter().map(|term| format!("({term})")).collect();
        if terms.is_empty() {
            return Some(GUARDS_FILTER.to_string());
        }
        terms.push(format!("({GUARDS_FILTER})"));
        return Some(terms.join(" | "));
    }
    if affected.is_empty() && alone.is_empty() && tests_alone.iter().eq(["snob-core"].iter()) {
        return Some(CORE_FILTER.to_string());
    }

    let mut terms: Vec<String> = affected.iter().map(|p| format!("rdeps({p})")).collect();
    terms.extend(
        tests_alone
            .difference(&affected)
            .map(|p| format!("package({p})")),
    );
    terms.extend(alone.iter().map(|term| format!("({term})")));
    terms.push(format!("({GUARDS_FILTER})"));
    Some(terms.join(" | "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Flag, parse};

    fn sample_packages() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("crates/snob-core".into(), "snob-core".into()),
            ("crates/snob-ig".into(), "snob-ig".into()),
            ("crates/snob-engine".into(), "snob-engine".into()),
            ("crates/snob-mcp".into(), "snob-mcp".into()),
            ("crates/snob-cli".into(), "snob-cli".into()),
            ("crates/dir-alias".into(), "renamed-pkg".into()),
            ("testing/fake-ig".into(), "snob-fake-ig".into()),
        ])
    }

    #[test]
    fn no_changed_files_returns_no_filter() {
        assert_eq!(filter_for(&[], &sample_packages()), None);
        assert!(!reach_of(&[], &sample_packages()).app);
    }

    #[test]
    fn build_wide_files_select_the_whole_workspace() {
        let pkgs = sample_packages();
        for path in [
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".config/nextest.toml",
            ".cargo/config.toml",
            "xtask/src/main.rs",
        ] {
            assert_eq!(filter_for(&[path], &pkgs).as_deref(), Some("all()"));
        }
    }

    #[test]
    fn the_deny_configuration_reaches_the_guards_alone() {
        assert_eq!(
            reach_of(&["deny.toml"], &sample_packages()),
            Reach {
                filter: Some(GUARDS_FILTER.to_string()),
                ig_doc_tests: false,
                app: false,
            }
        );
    }

    #[test]
    fn a_crates_integration_test_reaches_that_crate_alone() {
        let pkgs = sample_packages();
        assert_eq!(
            reach_of(&["crates/snob-engine/tests/login.rs"], &pkgs),
            Reach {
                filter: Some(
                    "package(snob-engine) | (package(snob-core) & kind(test))".to_string()
                ),
                ig_doc_tests: false,
                app: false,
            }
        );
        // A guard changed: snob-core's tests, built as `test guards` does.
        let guard = reach_of(&["crates/snob-core/tests/fronts.rs"], &pkgs);
        assert_eq!(
            guard,
            Reach {
                filter: Some(CORE_FILTER.to_string()),
                ig_doc_tests: false,
                app: false,
            }
        );
        let selection = selection_of(guard.filter.unwrap());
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
                &pkgs
            )
            .as_deref(),
            Some("rdeps(snob-engine) | package(snob-cli) | (package(snob-core) & kind(test))")
        );
        // A crate's `src/tests/` is its sources, not its integration tests.
        assert_eq!(
            filter_for(&["crates/snob-ig/src/tests/x.rs"], &pkgs).as_deref(),
            Some("rdeps(snob-ig) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn crate_changes_select_reverse_dependencies_and_source_guards() {
        let pkgs = sample_packages();
        assert_eq!(
            filter_for(&["crates/snob-ig/src/lib.rs"], &pkgs).as_deref(),
            Some("rdeps(snob-ig) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn testing_crate_changes_select_reverse_dependencies_and_source_guards() {
        let pkgs = sample_packages();
        assert_eq!(
            filter_for(&["testing/fake-ig/src/world.rs"], &pkgs).as_deref(),
            Some("rdeps(snob-fake-ig) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn directory_maps_to_declared_package_name() {
        let pkgs = sample_packages();
        assert_eq!(
            filter_for(&["crates/dir-alias/src/lib.rs"], &pkgs).as_deref(),
            Some("rdeps(renamed-pkg) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn unknown_crate_directory_falls_back_to_all() {
        let pkgs = sample_packages();
        assert_eq!(
            filter_for(&["crates/deleted-crate/src/lib.rs"], &pkgs).as_deref(),
            Some("all()")
        );
        assert_eq!(
            filter_for(&["testing/deleted-helper/src/lib.rs"], &pkgs).as_deref(),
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
        let pkgs = sample_packages();
        let paths = [
            "docs/engine.md",
            ".github/workflows/ci.yml",
            "web/index.html",
        ];
        assert_eq!(
            reach_of(&paths, &pkgs),
            Reach {
                filter: Some("package(snob-core) & kind(test)".to_string()),
                ig_doc_tests: false,
                app: false,
            }
        );
    }

    #[test]
    fn snob_igs_doc_tests_run_when_it_or_what_it_builds_on_changed() {
        let pkgs = sample_packages();
        for path in [
            "crates/snob-ig/src/model/clips.rs",
            "crates/snob-core/src/lib.rs",
            "Cargo.lock",
            "xtask/src/main.rs",
            "crates/deleted-crate/src/lib.rs",
        ] {
            assert!(reach_of(&[path], &pkgs).ig_doc_tests, "{path}");
        }
        for path in [
            "crates/snob-engine/src/lib.rs",
            "crates/snob-cli/src/main.rs",
            "testing/fake-ig/src/world.rs",
            "apps/desktop/src/main.rs",
            "AGENTS.md",
        ] {
            assert!(!reach_of(&[path], &pkgs).ig_doc_tests, "{path}");
        }
    }

    #[test]
    fn mixed_crate_and_doc_changes_deduplicate_rdeps_and_keep_guards() {
        let pkgs = sample_packages();
        assert_eq!(
            filter_for(
                &[
                    "crates/snob-cli/src/main.rs",
                    "crates/snob-cli/README.md",
                    "crates/snob-ig/src/pace.rs",
                    "docs/engine.md",
                ],
                &pkgs,
            )
            .as_deref(),
            Some("rdeps(snob-cli) | rdeps(snob-ig) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn agents_md_reaches_the_test_that_holds_its_list_of_use_cases() {
        let pkgs = sample_packages();
        assert_eq!(
            filter_for(&["AGENTS.md"], &pkgs).as_deref(),
            Some(
                "(package(snob-engine) & test(agents_md_lists_every_use_case_there_is)) \
                 | (package(snob-core) & kind(test))"
            )
        );
        assert_eq!(
            filter_for(&["AGENTS.md", "crates/snob-cli/src/main.rs"], &pkgs).as_deref(),
            Some(
                "rdeps(snob-cli) \
                 | (package(snob-engine) & test(agents_md_lists_every_use_case_there_is)) \
                 | (package(snob-core) & kind(test))"
            )
        );
    }

    #[test]
    fn the_readme_reaches_the_test_that_reads_it() {
        let pkgs = sample_packages();
        assert_eq!(
            filter_for(&["README.md"], &pkgs).as_deref(),
            Some("rdeps(snob-cli) | (package(snob-core) & kind(test))")
        );
    }

    #[test]
    fn a_change_to_the_app_alone_runs_the_guards_then_the_apps_tests() {
        assert_eq!(
            reach_of(&["apps/desktop/src/ui/shell.rs"], &sample_packages()),
            Reach {
                filter: Some(GUARDS_FILTER.to_string()),
                ig_doc_tests: false,
                app: true,
            }
        );
    }

    #[test]
    fn a_change_to_a_crate_the_app_links_runs_the_apps_tests_too() {
        let pkgs = sample_packages();
        for path in [
            "crates/snob-core/src/lib.rs",
            "crates/snob-ig/src/pace.rs",
            "crates/snob-engine/src/reels/feed.rs",
            "testing/fake-ig/src/world.rs",
            "Cargo.toml",
            "rust-toolchain.toml",
            ".cargo/config.toml",
        ] {
            assert!(reach_of(&[path], &pkgs).app, "{path}");
        }
    }

    #[test]
    fn a_change_the_app_cannot_see_leaves_its_tests_out() {
        let pkgs = sample_packages();
        for path in [
            "crates/snob-cli/src/main.rs",
            "crates/snob-mcp/src/lib.rs",
            "Cargo.lock",
            "xtask/src/main.rs",
            ".config/nextest.toml",
            "apps/desktop-other/x.rs",
        ] {
            assert!(!reach_of(&[path], &pkgs).app, "{path}");
        }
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
        let reach = reach_of(&["apps/desktop/src/main.rs"], &sample_packages());
        let step = parts::nextest(
            &selection_of(reach.filter.unwrap()),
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
    fn a_crate_changed_builds_the_workspace_and_filters_to_what_it_reaches() {
        let reach = reach_of(&["crates/snob-ig/src/pace.rs"], &sample_packages());
        let selection = selection_of(reach.filter.unwrap());
        assert!(selection.whole_workspace);
        assert_eq!(
            selection.filter.as_deref(),
            Some("rdeps(snob-ig) | (package(snob-core) & kind(test))")
        );
        let everything = selection_of("all()".to_string());
        assert!(everything.whole_workspace);
        assert_eq!(everything.filter, None);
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
        let raw: Vec<String> = ["--base", "0144733", "--print", "--", "--profile", "agent"]
            .into_iter()
            .map(String::from)
            .collect();
        let parsed = parse(&raw, &[Flag::Base, Flag::Browser]).unwrap();
        assert_eq!(parsed.base.as_deref(), Some("0144733"));
        assert!(parsed.print);
        assert_eq!(parsed.extra, ["--profile", "agent"]);
    }
}
