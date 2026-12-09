//! Consent is asked before enumerating someone else's lists, before the
//! account is resolved (AGENTS.md rule 8; docs/instagram.md, "Consent").
//!
//! **What this checks**, reading production code across the workspace and
//! `apps/desktop`:
//! - The list walkers (`friendships_page`, `mutual_followers_page`,
//!   `ListWalker`), the post-likers reader (`media_likers`) and the mutual
//!   list's walk (`profile::mutuals`) are named only in `snob-ig`, where they
//!   are defined, the engine modules that ask consent first
//!   (`actions/lists/walk.rs`, `actions/posts/likers.rs`), and the rows of
//!   [`EXCEPTIONS`]. A row whose reason starts with `under review` is a call
//!   that walks another account's followers with no consent and awaits a
//!   decision, not an approval.
//! - The list reads of the registry (`Rest::Followers`, `Rest::Following`,
//!   `Rest::MutualFollowers`) are named only in `snob-ig`.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// The methods and constructors that enumerate an account's lists or a post's
/// likers.
const WALKERS: [&str; 5] = [
    "friendships_page",
    "mutual_followers_page",
    "ListWalker",
    "media_likers",
    "profile::mutuals",
];

/// The registry's list reads, which only `snob-ig` builds.
const LIST_READS: [&str; 3] = [
    "Rest::Followers",
    "Rest::Following",
    "Rest::MutualFollowers",
];

/// The crate that defines the walkers and the list reads.
const IG: &str = "crates/snob-ig/src/";

/// Every production file outside `snob-ig` allowed to name a walker of
/// [`WALKERS`]: `(file, walker, reason)`.
const EXCEPTIONS: [(&str, &str, &str); 5] = [
    (
        "crates/snob-engine/src/actions/lists/walk.rs",
        "ListWalker",
        "runs a list walk only after actions::lists::consent checks consent before resolving",
    ),
    (
        "crates/snob-engine/src/actions/posts/likers.rs",
        "media_likers",
        "reads a post's likers only after api::content::Likers asks consent",
    ),
    (
        "crates/snob-engine/src/actions/profile.rs",
        "mutual_followers_page",
        "under review: `mutuals` walks up to MUTUAL_PAGE_CAP (10) pages of another account's followers that the viewer follows, for `snob profile`, MCP's profile and an automation's known-followers step, asking no consent (docs/instagram.md, \"Consent\")",
    ),
    (
        "crates/snob-engine/src/automation/automations/read.rs",
        "profile::mutuals",
        "under review: the known-followers step walks the mutual list, and `Step::walks_lists` leaves it out of the automation's consent check",
    ),
    (
        "crates/snob-cli/src/ui/profile.rs",
        "profile::mutuals",
        "under review: the terminal profile view walks the mutual list when a key asks for it, with no consent",
    ),
];

#[test]
fn list_walkers_are_confined_to_consent_gated_modules() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let files = rust_files(&root);
    assert!(
        files.len() > 150,
        "the walk read {} Rust files, so it is not reading the workspace",
        files.len()
    );
    let tests = test_modules(&files);
    let mut violations = Vec::new();
    for (name, contents) in &files {
        if is_test_file(name, &tests) || is_integration_test(name) {
            continue;
        }
        violations.extend(check_file(name, contents));
    }
    assert!(
        violations.is_empty(),
        "list walker called outside a consent-gated module (AGENTS.md rule 8):\n{}\n\n\
         Walk another account's lists only through `crates/snob-engine/src/actions/lists/` \
         (after `actions::lists::consent` asks before resolving) or `actions/posts/likers.rs`; \
         a call that cannot ask first needs a row in EXCEPTIONS with its reason.",
        violations.join("\n")
    );
}

#[test]
fn every_consent_exception_row_exists_and_is_live() {
    let Some(root) = repo_root() else {
        return;
    };
    for (path, walker, why) in EXCEPTIONS {
        assert!(!why.trim().is_empty(), "{path}: {walker}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        let hits = production_lines(&contents)
            .iter()
            .any(|(_, line)| names_token(line, walker));
        assert!(
            hits,
            "{path} no longer contains `{walker}`: remove its row from EXCEPTIONS"
        );
    }
}

fn rust_files(root: &std::path::Path) -> Vec<(String, String)> {
    source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            if !(name.starts_with("crates/") || name.starts_with("apps/desktop/src/")) {
                return None;
            }
            Some((name, std::fs::read_to_string(&file).ok()?))
        })
        .collect()
}

fn is_integration_test(name: &str) -> bool {
    name.contains("/tests/") || name.contains("/examples/") || name.contains("/benches/")
}

fn check_file(name: &str, contents: &str) -> Vec<String> {
    let mut found = Vec::new();
    if name.starts_with(IG) {
        return found;
    }
    for (num, line) in production_lines(contents) {
        for read in LIST_READS {
            if names_token(line, read) {
                found.push(format!(
                    "{name}:{num}: `{read}` outside {IG}: {}",
                    line.trim()
                ));
            }
        }
        for walker in WALKERS {
            if !names_token(line, walker) {
                continue;
            }
            let allowed = EXCEPTIONS
                .iter()
                .any(|(path, allowed, _)| *path == name && *allowed == walker);
            if !allowed {
                found.push(format!(
                    "{name}:{num}: `{walker}` outside consent-gated modules: {}",
                    line.trim()
                ));
            }
        }
    }
    found
}

fn names_token(line: &str, token: &str) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let starts = token.starts_with(ident);
    let ends = token.ends_with(ident);
    line.match_indices(token).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + token.len()..].chars().next();
        !(starts && before.is_some_and(ident)) && !(ends && after.is_some_and(ident))
    })
}

#[test]
fn planted_unconsented_list_walkers_are_caught_and_gated_callers_pass() {
    for (file, line) in [
        (
            "crates/snob-engine/src/automation/monitor/tick.rs",
            "    let page = client.friendships_page(pk, name, dir, 12, None).await?;\n",
        ),
        (
            "crates/snob-engine/src/actions/stories.rs",
            "    let page = client.mutual_followers_page(pk, name, None).await?;\n",
        ),
        (
            "crates/snob-engine/src/automation/automations/read.rs",
            "    let walker = ListWalker::new(client);\n",
        ),
        (
            "crates/snob-engine/src/actions/posts/mod.rs",
            "    let page = client.media_likers(post.pk, &post.page()).await?;\n",
        ),
        (
            "crates/snob-engine/src/automation/monitor/tick.rs",
            "    let people = crate::actions::profile::mutuals(app, pk, name, 3, vec![]).await?;\n",
        ),
        (
            "crates/snob-engine/src/actions/stories.rs",
            "    let read = Rest::Followers(pk);\n",
        ),
    ] {
        assert_eq!(
            check_file(file, line).len(),
            1,
            "unconsented list walker missed: {file}: {line}"
        );
    }

    assert!(
        check_file(
            "crates/snob-engine/src/actions/lists/walk.rs",
            "    let walker = ListWalker::new(client);\n"
        )
        .is_empty()
    );
    assert!(
        check_file(
            "crates/snob-ig/src/client/read.rs",
            "    pub async fn friendships_page(&self) { let _ = Rest::Followers(pk); }\n"
        )
        .is_empty()
    );
    assert!(
        check_file(
            "crates/snob-engine/src/actions/posts/likers.rs",
            "    let page = app.client().media_likers(post.pk, &post.page()).await?;\n"
        )
        .is_empty()
    );

    let ignored = "\
// Never call friendships_page directly.
#[cfg(test)]
mod tests {
    fn t() { let _ = ListWalker::new(client); }
}
";
    assert!(check_file("crates/snob-engine/src/actions/stories.rs", ignored).is_empty());
}
