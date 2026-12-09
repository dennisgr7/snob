//! The walk the source-reading guards share, and their reader of test code.
//!
//! Four tests in this directory read the repository's own source rather than
//! calling into the library: `keyring.rs` checks that no test points at the
//! real keyring, `sandbox.rs` that the sandbox seam stays behind its feature,
//! `no_seen.rs` that no call reports what was viewed, and `language.rs` that
//! no Spanish and no punched-out sentence is left in anything shipped. None of
//! them can be done any other way — a runtime assertion cannot see a file that
//! was never compiled into this binary — and all of them need the same awkward
//! part: find the repository, walk it, skip the same directories, and name a
//! file the same way on every platform.
//!
//! One walk rather than a copy per guard: these functions decide what "the
//! source of this repository" means, and a copy that drifted would be a guard
//! quietly walking less than it says.
//!
//! **The allowlists stay where they are.** Each names files exempt from one
//! guard for that guard's own reason, and a shared list would read as though
//! the exemptions were about the file rather than about the rule.
//!
//! A `tests/common/mod.rs` is compiled separately into each binary that
//! declares it, so anything one of them does not touch is dead code there.
//! `allow` rather than `expect`, for the reason the CLI's copy records: whether
//! something is in fact unused differs per binary.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// Walks up from the manifest until the workspace root shows up, refusing to
/// read another checkout when this test binary was built for a different tree.
///
/// `None` from a packaged build, where there is no repository to walk and the
/// guard has nothing to say rather than something to fail about. When run from
/// an extracted `cargo nextest` archive (identified by `nextest/binaries-metadata.json`
/// beside the binary and `NEXTEST_WORKSPACE_ROOT`), the remapped workspace root
/// is used instead of treating the relocation as a stale shared `target`.
pub fn repo_root() -> Option<PathBuf> {
    let compiled_manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let nextest_root = std::env::var_os("NEXTEST_WORKSPACE_ROOT").map(PathBuf::from);
    let runtime_manifest = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
    let cwd = std::env::current_dir().ok();
    let from_archive = nextest_root.is_some()
        && std::env::current_exe().ok().is_some_and(|exe| {
            exe.ancestors()
                .any(|dir| dir.join("nextest").join("binaries-metadata.json").is_file())
        });
    match resolve_repo_root(
        compiled_manifest,
        nextest_root.as_deref(),
        runtime_manifest.as_deref(),
        cwd.as_deref(),
        from_archive,
    ) {
        Ok(root) => root,
        Err(why) => panic!("{why}"),
    }
}

fn resolve_repo_root(
    compiled_manifest: &Path,
    nextest_root: Option<&Path>,
    runtime_manifest: Option<&Path>,
    cwd: Option<&Path>,
    from_archive: bool,
) -> Result<Option<PathBuf>, String> {
    let compiled_root = find_repo_root(compiled_manifest);
    let caller_root = nextest_root
        .filter(|dir| is_repo_root(dir))
        .map(Path::to_path_buf)
        .or_else(|| runtime_manifest.and_then(find_repo_root))
        .or_else(|| cwd.and_then(caller_repo_root));

    if from_archive {
        return Ok(caller_root.or(compiled_root));
    }

    if let Some(caller) = &caller_root {
        let expected = compiled_root.as_deref().or_else(|| {
            // `crates/snob-core` -> repository root even if the original
            // worktree was removed while a shared `target` stayed behind.
            compiled_manifest.parent().and_then(Path::parent)
        });
        if let Some(compiled) = expected
            && !same_path(compiled, caller)
        {
            return Err(format!(
                "snob-core guard tests were built for {}, not {}: rebuild them in this tree \
                 (`cargo test -p snob-core --no-run --all-features --locked`, or touch \
                 `crates/snob-core/tests/common/mod.rs`) and do not share `target` across \
                 worktrees",
                compiled.display(),
                caller.display()
            ));
        }
    }

    Ok(compiled_root)
}

fn is_repo_root(dir: &Path) -> bool {
    dir.join("Cargo.lock").is_file()
        && dir
            .join("crates")
            .join("snob-core")
            .join("Cargo.toml")
            .is_file()
}

fn find_repo_root(start: &Path) -> Option<PathBuf> {
    for dir in start.ancestors() {
        if is_repo_root(dir) {
            return Some(dir.to_path_buf());
        }
        // Do not walk out of a build directory (`target/package/...` during
        // `cargo package`, or a test's scratch tree under `target/tmp/`).
        if dir.file_name().is_some_and(|name| name == "target") {
            return None;
        }
    }
    None
}

fn caller_repo_root(dir: &Path) -> Option<PathBuf> {
    if let Some(found) = find_repo_root(dir) {
        return Some(found);
    }
    // If `dir` sits inside a `target` directory, do not ask git about the
    // enclosing repository.
    if dir
        .components()
        .any(|part| part.as_os_str() == std::ffi::OsStr::new("target"))
    {
        return None;
    }
    let out = std::process::Command::new("git")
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
    (!trimmed.is_empty())
        .then(|| PathBuf::from(trimmed))
        .filter(|top| is_repo_root(top))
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

/// Directories the walk never descends into, and never takes a new file
/// from.
///
/// `target` and `.git` are the obvious ones. The rest are where a developer's
/// own files live, and with `json` in the extension list the walk reaches
/// things that are nobody's source: an editor's settings, and — the one that
/// matters — an Instagram data export or a `snob followers -o out.json` written
/// from the repository root. Those are full of real names with real accents,
/// so a guard would fail on them **and print them into the assertion
/// message**. That is the "permanent noise and someone switches it off"
/// outcome the language rule warns about, arriving with someone else's
/// personal data attached.
pub const SKIP_DIRS: [&str; 6] = ["target", ".git", ".claude", ".vscode", ".idea", "exports"];

/// Skipped at the repository's root alone: untracked notes of a local
/// investigation, in whatever language they were written. A directory of that
/// name anywhere deeper is source like any other, and what git tracks under
/// the root's is still read.
const NOTES_AT_THE_ROOT: &str = "research";

/// Every file of the repository at `root` whose extension is one of
/// `extensions`.
///
/// **What git would commit:** every tracked file, whatever `.gitignore` says,
/// and every new one it does not ignore. `.gitignore` names the scratch that
/// is nobody's source — the notes a developer keeps beside the docs, in
/// whatever language they were written — and a guard that read it would fail
/// on a file that is never shipped. Without git, a walk of the directory, which
/// knows the scratch only by name.
pub fn source_files(root: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    listed_by_git(root)
        .unwrap_or_else(|| walked(root))
        .into_iter()
        .filter(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| extensions.contains(&e))
        })
        .collect()
}

/// The tracked files and the new ones git does not ignore, or `None` where
/// git cannot say: not installed, or not a repository.
fn listed_by_git(root: &Path) -> Option<Vec<PathBuf>> {
    let list = |which: &[&str]| -> Option<Vec<String>> {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["ls-files", "-z"])
            .args(which)
            .output()
            .ok()?;
        out.status.success().then(|| {
            out.stdout
                .split(|b| *b == 0)
                .filter(|name| !name.is_empty())
                .map(|name| String::from_utf8_lossy(name).into_owned())
                .collect()
        })
    };
    let tracked = list(&["--cached"])?;
    // An editor's settings are not ignored everywhere, and are not source.
    let new = list(&["--others", "--exclude-standard"])?
        .into_iter()
        .filter(|name| !name.split('/').any(|part| SKIP_DIRS.contains(&part)))
        .filter(|name| name.split_once('/').map(|(top, _)| top) != Some(NOTES_AT_THE_ROOT));
    Some(
        tracked
            .into_iter()
            .chain(new)
            .map(|name| root.join(name))
            // A tracked file deleted in the working tree has nothing to read.
            .filter(|path| path.is_file())
            .collect(),
    )
}

/// Every file under `root`, skipping [`SKIP_DIRS`] and the notes directory
/// `.gitignore` declares at the root.
fn walked(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];

    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();

            if path.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str())
                    && path != root.join("docs")
                    && path != root.join(NOTES_AT_THE_ROOT)
                {
                    pending.push(path);
                }
            } else {
                found.push(path);
            }
        }
    }
    found
}

/// How a guard names a file: relative to the repository root, forward slashes
/// whichever platform it ran on.
///
/// Both halves matter. The allowlists are written with forward slashes, so on
/// Windows an unnormalized path matches none of them and every exempt file is
/// reported; and the assertion message is read by a person who wants a path
/// they can open, not one rooted at somebody's home directory.
pub fn relative(root: &Path, file: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .to_string_lossy()
        .replace('\\', "/")
}

// The reader of test code the guards that count names share
// (`fronts.rs`, `process_state.rs`, `documents.rs`): what a build
// without `cfg(test)` compiles, less its comments.

/// The lines of `contents` a build without `cfg(test)` compiles, less the
/// comments: each with its number.
pub fn production_lines(contents: &str) -> Vec<(usize, &str)> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut kept = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        if is_a_test_gate(line) {
            at += gated_len(&lines[at..]);
            continue;
        }
        if !line.trim_start().starts_with("//") {
            kept.push((at + 1, line));
        }
        at += 1;
    }
    kept
}

/// Whether `line` gates the next item for tests alone: `#[cfg(test)]` or
/// `#[cfg(all(test, ...))]`.
pub fn is_a_test_gate(line: &str) -> bool {
    let line = line.trim();
    line == "#[cfg(test)]" || line.starts_with("#[cfg(all(test,")
}

/// How many lines the gate at `rest[0]` covers: itself, the attributes and
/// comments after it, and the item, as rustfmt lays it out.
pub fn gated_len(rest: &[&str]) -> usize {
    let mut at = 1;
    while at < rest.len() {
        let line = rest[at].trim_start();
        if !(line.starts_with("#[") || line.starts_with("//")) {
            break;
        }
        at += 1;
    }
    at + item_len(&rest[at..])
}

/// How many lines the item at `rest[0]` spans: to its `;`, or to the line
/// closing its block at its own indentation.
pub fn item_len(rest: &[&str]) -> usize {
    let Some(first) = rest.first() else {
        return 0;
    };
    let indent = first.len() - first.trim_start().len();
    let mut opened = false;
    for (at, line) in rest.iter().enumerate() {
        let end = line.trim_end();
        if opened {
            let own = line.len() - line.trim_start().len() == indent;
            if own && line.trim_start().starts_with('}') {
                return at + 1;
            }
            continue;
        }
        let balanced = end.matches('{').count() == end.matches('}').count();
        if end.ends_with(';') || (at == 0 && end.ends_with(',')) || (end.ends_with('}') && balanced)
        {
            return at + 1;
        }
        opened = end.ends_with('{');
    }
    rest.len()
}

/// The files and directories that hold only test modules, from each
/// `#[cfg(test)] mod name;` in `files`.
pub fn test_modules(files: &[(String, String)]) -> Vec<String> {
    let mut found = Vec::new();
    for (name, contents) in files {
        let lines: Vec<&str> = contents.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            if !is_a_test_gate(line) {
                continue;
            }
            let Some(item) = lines[at + 1..]
                .iter()
                .find(|l| !l.trim_start().starts_with("#[") && !l.trim_start().starts_with("//"))
            else {
                continue;
            };
            let words: Vec<&str> = item
                .trim()
                .trim_end_matches(';')
                .split_whitespace()
                .collect();
            if !item.trim_end().ends_with(';') || words.len() < 2 || words[words.len() - 2] != "mod"
            {
                continue;
            }
            found.extend(child_paths(name, words[words.len() - 1]));
        }
    }
    found
}

/// Where the module `child` declared in the file `parent` lives: its file,
/// and its directory.
pub fn child_paths(parent: &str, child: &str) -> [String; 2] {
    let (dir, file) = parent.rsplit_once('/').unwrap_or(("", parent));
    let stem = file.trim_end_matches(".rs");
    let base = if ["mod", "lib", "main"].contains(&stem) {
        dir.to_string()
    } else {
        format!("{dir}/{stem}")
    };
    [format!("{base}/{child}.rs"), format!("{base}/{child}/")]
}

/// Whether the file `name` is test code by where it is: one of `tests` (the
/// paths [`test_modules`] found), or under one of them that is a directory.
pub fn is_test_file(name: &str, tests: &[String]) -> bool {
    tests
        .iter()
        .any(|test| name == test || (test.ends_with('/') && name.starts_with(test.as_str())))
}

/// The walk reaches this repository's own source, and stops where it says.
///
/// Every guard in this directory is worth exactly what the walk finds, and a
/// walk that finds nothing passes all of them in silence — which is the shape
/// of defect they exist to catch, arriving in the one place nothing was
/// watching. Every binary that includes this file runs it.
#[test]
fn the_walk_reaches_the_source_it_is_meant_to_read() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };

    let found: Vec<String> = source_files(&root, &["rs"])
        .iter()
        .map(|file| relative(&root, file))
        .collect();

    for anchor in [
        "crates/snob-core/src/lib.rs",
        // One anchor per crate, so adding a crate to the workspace and not to
        // this list is what fails rather than what goes unnoticed: every guard
        // that reads sources has to reach every crate, or it is checking part
        // of the tree.
        "crates/snob-engine/src/lib.rs",
        "crates/snob-mcp/src/lib.rs",
        "crates/snob-cli/src/main.rs",
        "crates/snob-ig/src/client/mod.rs",
        // The app is a workspace of its own and the guards that read it, the
        // seam's and the layers', are worth what this reaches.
        "apps/desktop/src/main.rs",
    ] {
        assert!(
            found.iter().any(|f| f == anchor),
            "the walk did not reach {anchor}, so it is not reading this repository"
        );
    }

    assert!(
        !found.iter().any(|f| f.starts_with("target/")),
        "the walk descended into a build directory"
    );

    // The extension filter is a filter rather than a suggestion.
    assert!(
        source_files(&root, &["rs"])
            .iter()
            .all(|f| f.extension().is_some_and(|e| e == "rs")),
        "the walk returned something that is not what was asked for"
    );
}

/// A directory of the test's own, removed when it ends.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("snob-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch directory");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The walk reads what git would commit: a tracked file even where
/// `.gitignore` covers it, and a new one it does not ignore, but not the
/// ignored notes nor an editor's settings.
#[test]
fn the_walk_reads_what_git_would_commit() {
    let scratch = Scratch::new("walk");
    let root = scratch.0.as_path();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .output()
            .is_ok_and(|out| out.status.success())
    };
    if !git(&["init", "--quiet"]) {
        return; // no git here, so the directory walk is what runs
    }
    for (name, text) in [
        (".gitignore", "/docs/\n/tracked.rs\n"),
        ("docs/notes.rs", ""),
        ("tracked.rs", ""),
        ("src/new.rs", ""),
        (".vscode/settings.rs", ""),
        ("research/notes.rs", ""),
        ("src/research/new.rs", ""),
    ] {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(&path, text).expect("a file");
    }
    assert!(git(&["add", "--force", "tracked.rs"]));

    let mut found: Vec<String> = source_files(root, &["rs"])
        .iter()
        .map(|file| relative(root, file))
        .collect();
    found.sort();
    assert_eq!(found, ["src/new.rs", "src/research/new.rs", "tracked.rs"]);
}

/// Guards refuse to validate a different checkout when a shared `target` hands
/// them a stale binary, while still working on the same tree, in a packaged
/// build, or when explicitly relocated by a `cargo nextest` archive.
#[test]
fn guards_refuse_another_worktree_unless_relocated_by_a_nextest_archive() {
    let first = Scratch::new("tree-a");
    let second = Scratch::new("tree-b");
    for tree in [&first.0, &second.0] {
        std::fs::create_dir_all(tree.join("crates/snob-core")).expect("a crate dir");
        std::fs::write(tree.join("Cargo.lock"), "").expect("a lockfile");
        std::fs::write(
            tree.join("crates/snob-core/Cargo.toml"),
            "[package]\nname = \"snob-core\"\n",
        )
        .expect("a manifest");
    }
    let compiled = first.0.join("crates/snob-core");
    let other_manifest = second.0.join("crates/snob-core");

    // Same tree passes.
    assert!(
        resolve_repo_root(
            &compiled,
            Some(&first.0),
            Some(&compiled),
            Some(&first.0),
            false
        )
        .is_ok()
    );

    // Another tree via runtime CARGO_MANIFEST_DIR, NEXTEST_WORKSPACE_ROOT, or cwd fails.
    for (nextest, runtime, cwd) in [
        (Some(second.0.as_path()), None, None),
        (None, Some(other_manifest.as_path()), None),
        (None, None, Some(second.0.as_path())),
    ] {
        let err = resolve_repo_root(&compiled, nextest, runtime, cwd, false).unwrap_err();
        assert!(err.contains("cargo test -p snob-core"), "{err}");
    }

    // Relocated nextest archive uses the remapped tree without failing.
    let remapped = resolve_repo_root(
        &compiled,
        Some(&second.0),
        Some(&other_manifest),
        Some(&other_manifest),
        true,
    )
    .expect("archive remap passes")
    .expect("remapped root");
    assert!(same_path(&remapped, &second.0));

    // Packaged build (neither compiled nor runtime is a repository root) returns None.
    let packaged = Scratch::new("tree-pkg");
    let pkg_manifest = packaged.0.join("snob-core-0.9.0");
    std::fs::create_dir_all(&pkg_manifest).expect("a packaged dir");
    assert_eq!(
        resolve_repo_root(
            &pkg_manifest,
            None,
            Some(&pkg_manifest),
            Some(&pkg_manifest),
            false
        )
        .unwrap(),
        None
    );
}
