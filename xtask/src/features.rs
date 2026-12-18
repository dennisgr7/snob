//! Holds `testing/test-features` to what it is for: a test build gives its
//! dependencies the same features whichever crates it is asked for, so
//! `test engine`, `affected` and `ci` build one tokio, one `snob-engine`.
//! Nothing else says when its generated list is stale; a build only gets
//! slower.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The crates whose tests are built alone by a flow and name
/// `snob-test-features`. `snob-core` is left out on purpose: its tests are the
/// source-reading guards, which build 54 crates and must not wait for 290.
const UNIFIED: [&str; 5] = [
    "snob-ig",
    "snob-engine",
    "snob-mcp",
    "snob-cli",
    "snob-fake-ig",
];

/// Each crate of another's making a test build of `selection` compiles, with
/// the features it is given, on this system.
fn dependencies_of(root: &Path, selection: &[&str]) -> BTreeSet<String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let said = Command::new(cargo)
        .current_dir(root)
        .args(["tree", "--locked", "--all-features"])
        .args(["--edges", "normal,build,dev", "--prefix", "none"])
        .args(["--format", "{p} [{f}]"])
        .args(selection)
        .output()
        .expect("cargo starts");
    assert!(
        said.status.success(),
        "the tree of {selection:?}: {}",
        String::from_utf8_lossy(&said.stderr)
    );
    String::from_utf8_lossy(&said.stdout)
        .lines()
        .map(|line| line.trim_end_matches(" (*)").replace(" (proc-macro)", ""))
        .filter(|line| !line.starts_with("snob-") && !line.starts_with("xtask "))
        .collect()
}

#[test]
fn a_crates_tests_build_their_dependencies_as_the_workspaces_do() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let workspace = dependencies_of(root, &["--workspace"]);
    let mut stale = Vec::new();
    for krate in UNIFIED {
        let alone = dependencies_of(root, &["--package", krate]);
        let other: Vec<&String> = alone.difference(&workspace).collect();
        if !other.is_empty() {
            stale.push(format!("-p {krate} builds {other:?}"));
        }
    }
    assert!(
        stale.is_empty(),
        "testing/test-features no longer gives every test build the workspace's features, so \
         these are compiled twice; run `cargo hakari generate` (cargo-hakari, \
         docs/testing.md):\n{}",
        stale.join("\n")
    );
}
