use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

const UNIFIED: [&str; 5] = [
    "snob-ig",
    "snob-engine",
    "snob-mcp",
    "snob-cli",
    "snob-fake-ig",
];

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
