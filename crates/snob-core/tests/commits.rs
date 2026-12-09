//! `tools/ci/commits.sh`, the check of AGENTS.md rule 16 on commit messages,
//! passes the messages it is meant to pass and fails the ones it is meant to
//! fail.
//!
//! The script judges a message by its subject (a sentence, capitalized, no
//! `type:` prefix, no final period) and by its trailers (no Co-Authored-By, no
//! "Generated with"), and leaves a merge commit alone. A check that cannot fail
//! is worth nothing, so this runs it on samples, then on a scratch repository
//! with each kind of commit in it. Nothing here installs a git hook.
//!
//! Skipped where there is no `bash`, as on a bare Windows without Git for
//! Windows; CI runs the script itself before this.

mod common;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::repo_root;

/// The `bash` that runs the script: the one on the path, except on Windows,
/// where that may be the subsystem for Linux's, which takes no Windows path,
/// so the one beside Git is used.
fn bash_program() -> PathBuf {
    if !cfg!(windows) {
        return PathBuf::from("bash");
    }
    let exec = Command::new("git")
        .arg("--exec-path")
        .output()
        .ok()
        .map(|out| PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()));
    exec.iter()
        .flat_map(|path| path.ancestors())
        .flat_map(|dir| [dir.join("bin/bash.exe"), dir.join("usr/bin/bash.exe")])
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| PathBuf::from("bash"))
}

fn bash(dir: &Path, script: &Path, args: &[&str]) -> Option<Output> {
    Command::new(bash_program())
        .current_dir(dir)
        .arg(script.to_string_lossy().replace('\\', "/"))
        .args(args)
        .output()
        .ok()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Tester",
            "-c",
            "user.email=tester@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A directory of the test's own, removed when it ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn commit(dir: &Path, message: &str) {
    std::fs::write(dir.join("file.txt"), message).expect("a file");
    git(dir, &["add", "file.txt"]);
    git(dir, &["commit", "-q", "-m", message]);
}

#[test]
fn the_script_passes_and_fails_its_own_samples() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to run
    };
    let script = root.join("tools/ci/commits.sh");
    let Some(out) = bash(&root, &script, &["--self-test"]) else {
        return; // no bash here
    };
    assert!(
        out.status.success(),
        "tools/ci/commits.sh --self-test failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_range_is_judged_commit_by_commit_and_merges_are_left_alone() {
    let Some(root) = repo_root() else {
        return;
    };
    let script = root.join("tools/ci/commits.sh");
    if bash(&root, &script, &["--self-test"]).is_none() {
        return; // no bash here
    }

    let scratch =
        Scratch(std::env::temp_dir().join(format!("snob-commits-{}", std::process::id())));
    let dir = scratch.0.as_path();
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).expect("a scratch directory");
    git(dir, &["init", "-q", "-b", "main"]);
    commit(dir, "fix: a base the check never reads.");
    let base = git(dir, &["rev-parse", "HEAD"]);

    // Right: passes, and says how many it read.
    commit(dir, "Offer the list to the person who asked for it");
    let out = bash(dir, &script, &[&base]).expect("bash runs");
    assert!(
        out.status.success(),
        "a right message was refused:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Each way to break the rule is named, by its commit.
    for (message, what) in [
        ("fix(ig): handle a push-back", "type prefix"),
        ("Handle a push-back.", "period"),
        ("handle a push-back", "capital"),
        (
            "Handle a push-back\n\nCo-Authored-By: Someone <someone@example.invalid>",
            "Co-Authored-By",
        ),
        (
            "Handle a push-back\n\nGenerated with a tool",
            "Generated with",
        ),
    ] {
        commit(dir, message);
        let sha = git(dir, &["rev-parse", "--short", "HEAD"]);
        let out = bash(dir, &script, &[&base]).expect("bash runs");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{what} was accepted:\n{stderr}");
        assert!(
            stderr.contains(&sha) && stderr.contains(what),
            "{what}: its commit {sha} was not named:\n{stderr}"
        );
        git(dir, &["reset", "-q", "--hard", "HEAD~1"]);
    }

    // A merge commit is exempt whatever its subject says.
    git(dir, &["switch", "-q", "-c", "side"]);
    std::fs::write(dir.join("side.txt"), "side").expect("a file");
    git(dir, &["add", "side.txt"]);
    git(dir, &["commit", "-q", "-m", "Add a thing on the side"]);
    git(dir, &["switch", "-q", "main"]);
    commit(dir, "Add a thing on the main line");
    git(
        dir,
        &["merge", "-q", "--no-ff", "-m", "merge side.", "side"],
    );
    let out = bash(dir, &script, &[&base]).expect("bash runs");
    assert!(
        out.status.success(),
        "a merge commit was judged:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
