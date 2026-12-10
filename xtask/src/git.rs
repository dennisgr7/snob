//! The changed files `affected` reads from git.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

/// Collects every changed path relative to the workspace root (committed since
/// the merge base, staged, unstaged, and untracked).
pub fn changed_files(root: &Path, base: Option<&str>) -> Result<Vec<String>, String> {
    let merge_base = resolve_merge_base(root, base)?;
    let range = format!("{merge_base}..HEAD");

    let mut files = BTreeSet::new();
    for args in [
        vec!["diff", "--name-only", "--no-renames", &range],
        vec!["diff", "--name-only", "--no-renames", "--cached"],
        vec!["diff", "--name-only", "--no-renames"],
        vec!["ls-files", "--others", "--exclude-standard"],
    ] {
        let out = run_git(root, &args)?;
        for line in out.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                files.insert(trimmed.replace('\\', "/"));
            }
        }
    }
    Ok(files.into_iter().collect())
}

fn resolve_merge_base(root: &Path, explicit: Option<&str>) -> Result<String, String> {
    if let Some(rev) = explicit {
        return git_merge_base(root, rev);
    }
    git_merge_base(root, "origin/dev").or_else(|_| git_merge_base(root, "dev"))
}

/// What a person is told when `affected` is given no `--base` and the branch
/// has commits of its own: all of them count as changed, which on a long
/// branch reaches the whole workspace however small the change at hand.
pub fn default_base_note(root: &Path) -> Option<String> {
    let (name, sha) = ["origin/dev", "dev"]
        .into_iter()
        .find_map(|rev| Some((rev, git_merge_base(root, rev).ok()?)))?;
    let count = run_git(root, &["rev-list", "--count", &format!("{sha}..HEAD")]).ok()?;
    base_note(name, count.trim())
}

fn base_note(name: &str, commits: &str) -> Option<String> {
    (commits != "0").then(|| {
        format!(
            "affected counts the {commits} commits since {name} as changed; `--base HEAD` \
             takes only what is not committed, `--base <rev>` measures from there"
        )
    })
}

fn git_merge_base(root: &Path, rev: &str) -> Result<String, String> {
    let out = run_git(root, &["merge-base", "HEAD", rev])?;
    let sha = out.trim();
    if sha.is_empty() {
        return Err(format!("empty merge-base for {rev}"));
    }
    Ok(sha.to_string())
}

fn run_git<S: AsRef<OsStr>>(root: &Path, args: &[S]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git failed: {}", stderr.trim()));
    }
    String::from_utf8(output.stdout).map_err(|e| format!("non-UTF8 git output: {e}"))
}

#[cfg(test)]
mod tests {
    use super::base_note;

    #[test]
    fn a_branch_with_commits_of_its_own_is_told_how_to_narrow_the_base() {
        let note = base_note("origin/dev", "864").unwrap();
        assert!(note.contains("864 commits since origin/dev"));
        assert!(note.contains("--base HEAD"));
    }

    #[test]
    fn a_branch_at_its_base_is_told_nothing() {
        assert_eq!(base_note("origin/dev", "0"), None);
    }
}
