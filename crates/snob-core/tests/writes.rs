//! Only `crates/snob-ig/src/client/write.rs` sends a write, and every write
//! enters through the engine's write actions on a person's act alone, or an
//! agent's under the person's own setting in what agents may do
//! (docs/instagram.md, "Hard lines", "The write regime").
//!
//! **What this checks**, reading production code across the workspace and
//! `apps/desktop`:
//! - In `snob-ig`, no file outside `client/write.rs` posts through the HTTP
//!   client or constructs an [`Ask::Write`].
//! - Across the repository, `Mutation::` appears only in the files that
//!   define, allow, pace, or send the eight mutations, and `Ask::Write` only
//!   where it is constructed, validated, paced, built for the page, armed, or
//!   recorded.
//! - In `snob-engine`, the client's write entry points (`.follow(`,
//!   `.unfollow(`, `like_from_the_page(`, `post_from_the_page(`,
//!   `story_from_the_page(`) are called only from
//!   `crates/snob-engine/src/actions/writes/`.
//! - In the fronts (`snob-cli`, `snob-mcp`, `apps/desktop`),
//!   `api::writes::{Follow, Like, LikePost, LikeStory, SavePost, Repost}` and their request
//!   modules are named only at
//!   the listed person's-act call sites, so an automation, the monitor, a
//!   webhook, or a schedule cannot invoke a write.
//! - The engine builds no POST page request (`Method::Post`): a write is made
//!   from `snob-ig`'s `Ask::Write` alone.
//! - Every use case that sends writes names the actions of what agents may
//!   do (`agents_actions`), which the engine's door holds an agent's call to
//!   and refuses one that names none: an agent's write is asked, allowed or
//!   blocked as the person set it, on the MCP server alone.

mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

/// The sole file in `snob-ig` that sends writes or constructs `Ask::Write`.
const WRITER: &str = "crates/snob-ig/src/client/write.rs";

/// The engine directory that owns every call to the client's write methods.
const ENGINE_WRITES: &str = "crates/snob-engine/src/actions/writes/";

/// Every front's source root.
const FRONTS: [&str; 3] = [
    "crates/snob-cli/src/",
    "crates/snob-mcp/src/",
    "apps/desktop/src/",
];

/// HTTP write verbs forbidden in production `snob-ig` outside [`WRITER`].
const HTTP_WRITES: [&str; 9] = [
    ".post(",
    ".put(",
    ".delete(",
    ".patch(",
    ".request(",
    "Method::POST",
    "Method::PUT",
    "Method::DELETE",
    "Method::PATCH",
];

/// Files outside [`WRITER`] that may pattern-match `Ask::Write` (never
/// construct it), each with its reason.
const ASK_WRITE_READERS: [(&str, &str); 6] = [
    (
        "crates/snob-ig/src/allowlist/validate.rs",
        "validates a write ask against the allowlist",
    ),
    (
        "crates/snob-ig/src/client/ask.rs",
        "paces and names a write ask before sending",
    ),
    (
        "crates/snob-ig/src/observe.rs",
        "maps a write ask to its telemetry operation token",
    ),
    (
        "crates/snob-ig/src/web/relay.rs",
        "builds the Relay form of a write ask for the browser page",
    ),
    (
        "crates/snob-engine/src/browser/headless/answer.rs",
        "arms and dispatches a write ask in the headless tab",
    ),
    (
        "crates/snob-engine/src/browser/headless/live.rs",
        "checks that a feed like names a served reel, and a post's write a post the home feed served",
    ),
];

/// Files whose production code may name `Mutation::`, each with its reason.
const MUTATION_FILES: [(&str, &str); 8] = [
    (
        "crates/snob-ig/src/graphql.rs",
        "defines Mutation and builds its variables and form",
    ),
    (
        "crates/snob-ig/src/allowlist/ops.rs",
        "registers the twelve mutations in Operation",
    ),
    (
        "crates/snob-ig/src/allowlist/validate.rs",
        "checks Mutation::of_a_reel, of_a_post and of_a_story when validating a write",
    ),
    (
        "crates/snob-ig/src/client/ask.rs",
        "routes the likes, a post's save and a story's like to the person's pace",
    ),
    (
        "crates/snob-ig/src/client/write.rs",
        "sends the twelve writes",
    ),
    (
        "crates/snob-engine/src/actions/writes/like.rs",
        "reads remembered doc ids for LikeReel and UnlikeReel",
    ),
    (
        "crates/snob-engine/src/actions/writes/post.rs",
        "maps a post's verb to its mutation",
    ),
    (
        "crates/snob-engine/src/actions/writes/story.rs",
        "maps a story's verb to its mutation",
    ),
];

/// Engine files that name `Method::Post` to read a request the tab paused, not
/// to send one, each with its reason.
const ENGINE_POST_READERS: [(&str, &str); 1] = [(
    "crates/snob-engine/src/browser/headless/guard.rs",
    "describes a POST the page made to the allowlist, to let it go or fail it",
)];

/// Non-Instagram `.follow(` calls in `snob-engine` outside [`ENGINE_WRITES`]:
/// `(file, exact receiver call, reason)`.
const NON_WRITE_FOLLOW: [(&str, &str, &str); 3] = [
    (
        "crates/snob-engine/src/actions/lists/walk.rs",
        "awake.follow(",
        "KeepAwake tracks walk progress events, not Instagram accounts",
    ),
    (
        "crates/snob-engine/src/browser/headless/listen.rs",
        "self.follow(",
        "CDP response listener tracks an in-flight request id",
    ),
    (
        "crates/snob-engine/src/platform/update/github.rs",
        "attempt.follow()",
        "follows a GitHub release redirect during self-update",
    ),
];

/// Write use-case names confined to listed front call sites, including the
/// import forms that name no use case by its path (`api::writes::{Follow, Like}`,
/// a glob, a rename).
const FRONT_WRITE_NAMES: [&str; 16] = [
    "writes::Follow",
    "writes::Like",
    "writes::LikePost",
    "writes::LikeStory",
    "writes::SavePost",
    "writes::Repost",
    "api::writes::follow",
    "api::writes::like",
    "api::writes::like_post",
    "api::writes::like_story",
    "api::writes::save_post",
    "api::writes::repost",
    "api::writes::{",
    "api::writes::*",
    "api::writes as",
    "api::writes;",
];

/// Front files that may name `api::writes::{Follow, Like, LikePost, LikeStory,
/// SavePost, Repost}`, each tied to a person's act.
const FRONT_WRITE_SITES: [(&str, &str); 7] = [
    (
        "apps/desktop/src/backend/engine/feed.rs",
        "a person's press on one post of the app's home feed",
    ),
    (
        "apps/desktop/src/backend/engine/stories.rs",
        "a person's press of the heart on one story of a viewer opened from Home's tray",
    ),
    (
        "apps/desktop/src/backend/engine/profile.rs",
        "a person's press of the follow button on one profile",
    ),
    (
        "crates/snob-cli/src/commands/follow.rs",
        "typed `snob follow` / `snob unfollow` command",
    ),
    (
        "crates/snob-cli/src/commands/like.rs",
        "typed `snob like` / `snob unlike` command",
    ),
    (
        "crates/snob-mcp/src/tools/cases/writes/follow.rs",
        "MCP `snob_follow` / `snob_unfollow` behind `--allow-writes` and confirmation",
    ),
    (
        "crates/snob-mcp/src/tools/cases/writes/like.rs",
        "MCP `snob_like` / `snob_unlike` behind `--allow-writes` and confirmation",
    ),
];

#[test]
fn writes_are_confined_to_their_single_writer_and_call_sites() {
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
        "write confinement was broken:\n{}\n\n\
         Send writes only through `crates/snob-ig/src/client/write.rs`, invoke them \
         only from `crates/snob-engine/src/actions/writes/`, and name \
         `api::writes::{{Follow, Like}}` only from a listed person's-act call site.",
        violations.join("\n")
    );
}

#[test]
fn every_write_exception_row_exists_and_is_live() {
    let Some(root) = repo_root() else {
        return;
    };
    for (path, why) in ASK_WRITE_READERS {
        assert!(!why.trim().is_empty(), "{path}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        assert!(
            production_lines(&contents)
                .iter()
                .any(|(_, line)| line.contains("Ask::Write")),
            "{path} no longer names Ask::Write: remove its row from ASK_WRITE_READERS"
        );
    }
    for (path, why) in MUTATION_FILES {
        assert!(!why.trim().is_empty(), "{path}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        assert!(
            production_lines(&contents)
                .iter()
                .any(|(_, line)| line.contains("Mutation::")),
            "{path} no longer names Mutation::: remove its row from MUTATION_FILES"
        );
    }
    for (path, why) in ENGINE_POST_READERS {
        assert!(!why.trim().is_empty(), "{path}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        assert!(
            production_lines(&contents)
                .iter()
                .any(|(_, line)| line.contains("Method::Post")),
            "{path} no longer names Method::Post: remove its row from ENGINE_POST_READERS"
        );
    }
    for (path, call, why) in NON_WRITE_FOLLOW {
        assert!(!why.trim().is_empty(), "{path}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        assert!(
            production_lines(&contents)
                .iter()
                .any(|(_, line)| line.contains(call)),
            "{path} no longer contains `{call}`: remove its row from NON_WRITE_FOLLOW"
        );
    }
    for (path, why) in FRONT_WRITE_SITES {
        assert!(!why.trim().is_empty(), "{path}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        assert!(
            production_lines(&contents).iter().any(|(_, line)| {
                FRONT_WRITE_NAMES
                    .iter()
                    .any(|token| names_token(line, token))
            }),
            "{path} no longer names a write use case: remove its row from FRONT_WRITE_SITES"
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

/// Checks one production file's lines against every write confinement rule.
fn check_file(name: &str, contents: &str) -> Vec<String> {
    let lines = production_lines(contents);
    let mut found = Vec::new();

    if name.starts_with("crates/snob-ig/src/") && name != WRITER {
        for &(num, line) in &lines {
            for verb in HTTP_WRITES {
                if line.contains(verb) {
                    found.push(format!(
                        "{name}:{num}: HTTP write `{verb}` outside {WRITER}: {}",
                        line.trim()
                    ));
                }
            }
        }
    }

    let may_read_ask_write = name == WRITER || ASK_WRITE_READERS.iter().any(|(p, _)| *p == name);
    for (idx, &(num, line)) in lines.iter().enumerate() {
        if !line.contains("Ask::Write") {
            continue;
        }
        if !may_read_ask_write {
            found.push(format!(
                "{name}:{num}: `Ask::Write` outside {WRITER} and ASK_WRITE_READERS: {}",
                line.trim()
            ));
        } else if name != WRITER && looks_like_ask_write_constructor(&lines, idx) {
            found.push(format!(
                "{name}:{num}: `Ask::Write` constructed outside {WRITER}: {}",
                line.trim()
            ));
        }
    }

    if !MUTATION_FILES.iter().any(|(p, _)| *p == name) {
        for &(num, line) in &lines {
            if line.contains("Mutation::") {
                found.push(format!(
                    "{name}:{num}: `Mutation::` outside MUTATION_FILES: {}",
                    line.trim()
                ));
            }
        }
    }

    if name.starts_with("crates/snob-engine/src/")
        && !ENGINE_POST_READERS.iter().any(|(p, _)| *p == name)
    {
        for &(num, line) in &lines {
            if line.contains("Method::Post") {
                found.push(format!(
                    "{name}:{num}: the engine builds no POST page request; writes are made in \
                     snob-ig: {}",
                    line.trim()
                ));
            }
        }
    }

    if name.starts_with("crates/snob-engine/src/") && !name.starts_with(ENGINE_WRITES) {
        for &(num, line) in &lines {
            for call in [
                ".unfollow(",
                "like_from_the_page(",
                "post_from_the_page(",
                "story_from_the_page(",
            ] {
                if line.contains(call) {
                    found.push(format!(
                        "{name}:{num}: write method `{call}` outside {ENGINE_WRITES}: {}",
                        line.trim()
                    ));
                }
            }
            if line.contains(".follow(") {
                let allowed = NON_WRITE_FOLLOW
                    .iter()
                    .any(|(p, call, _)| *p == name && line.contains(call));
                if !allowed {
                    found.push(format!(
                        "{name}:{num}: `.follow(` outside {ENGINE_WRITES}: {}",
                        line.trim()
                    ));
                }
            }
        }
    }

    if FRONTS.iter().any(|front| name.starts_with(front))
        && !FRONT_WRITE_SITES.iter().any(|(p, _)| *p == name)
    {
        for &(num, line) in &lines {
            for token in FRONT_WRITE_NAMES {
                if names_token(line, token) {
                    found.push(format!(
                        "{name}:{num}: write use case `{token}` outside FRONT_WRITE_SITES: {}",
                        line.trim()
                    ));
                }
            }
        }
    }

    found
}

/// Whether the `Ask::Write` at `lines[idx]` looks like a struct constructor
/// rather than a `match`, `if let`, or `matches!` pattern.
fn looks_like_ask_write_constructor(lines: &[(usize, &str)], idx: usize) -> bool {
    let trimmed = lines[idx].1.trim();
    if trimmed.starts_with("if let ")
        || trimmed.starts_with("matches!(")
        || trimmed.contains("matches!(")
    {
        return false;
    }
    if idx > 0 {
        let prev = lines[idx - 1].1.trim();
        if prev.starts_with("matches!(") || prev.ends_with("matches!(") {
            return false;
        }
        if prev.starts_with("let ") && prev.contains("matches!(") {
            return false;
        }
    }
    // Walk forward character-by-character from `Ask::Write` until its matching
    // `}` closes, then inspect what follows that `}`. A match arm closes with
    // `=>`, `if ... =>`, or `| ...` (inside `matches!`).
    let mut depth: i32 = 0;
    let mut saw_open = false;
    for (offset, &(_, line)) in lines[idx..].iter().enumerate() {
        let slice = if offset == 0 {
            let start = line.find("Ask::Write").unwrap_or(0);
            &line[start..]
        } else {
            line
        };
        for (byte_pos, ch) in slice.char_indices() {
            match ch {
                '{' => {
                    depth += 1;
                    saw_open = true;
                }
                '}' => {
                    depth -= 1;
                    if saw_open && depth == 0 {
                        let after_close = slice[byte_pos + 1..].trim();
                        let is_pattern = after_close.contains("=>")
                            || after_close.starts_with("if ")
                            || after_close.starts_with('|')
                            || (after_close.is_empty()
                                && lines
                                    .get(idx + offset + 1)
                                    .is_some_and(|(_, next)| next.trim_start().starts_with('|')));
                        return !is_pattern;
                    }
                }
                _ => {}
            }
        }
    }
    true
}

/// Whether `line` names `token` at identifier boundaries (`writes::Follow` does
/// not match `writes::FollowVerb` or `writes::Followed`).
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
fn planted_write_violations_are_caught_and_clean_code_passes() {
    // 1. Direct POST in snob-ig outside write.rs.
    let bad_post = "    self.api.post(url).send().await?;\n";
    assert_eq!(
        check_file("crates/snob-ig/src/client/read.rs", bad_post).len(),
        1
    );
    assert!(check_file(WRITER, bad_post).is_empty());

    // 2. Constructing Ask::Write outside write.rs, even inside a reader file.
    let bad_ask = "\
fn sneaky() -> Ask {
    let ask = Ask::Write {
        mutation: Mutation::Follow,
        variables: String::new(),
        doc_id: String::new(),
        route: String::new(),
    };
    ask
}
";
    assert!(
        check_file("crates/snob-ig/src/client/ask.rs", bad_ask)
            .iter()
            .any(|msg| msg.contains("constructed outside")),
        "constructing Ask::Write inside a reader must be caught"
    );
    let ok_match = "\
fn route(ask: &Ask) {
    match ask {
        Ask::Write {
            mutation,
            ..
        } => {
            let _ = mutation;
        }
        _ => {}
    }
}
";
    assert!(
        check_file("crates/snob-ig/src/client/ask.rs", ok_match).is_empty(),
        "pattern-matching Ask::Write in a reader must pass"
    );

    // 3. Mutation:: outside MUTATION_FILES.
    let bad_mutation = "    let m = Mutation::LikeReel;\n";
    assert_eq!(
        check_file(
            "crates/snob-engine/src/automation/monitor/tick.rs",
            bad_mutation
        )
        .len(),
        1
    );

    // 4. Engine calling client write methods outside actions/writes/.
    for bad in [
        "    app.client().follow(pk, name, &ids).await?;\n",
        "    app.client().unfollow(pk, name, &ids).await?;\n",
        "    app.client().like_from_the_page(&reel, true, addr, &[], &ids).await?;\n",
    ] {
        assert_eq!(
            check_file("crates/snob-engine/src/automation/monitor/tick.rs", bad).len(),
            1,
            "engine write outside actions/writes/ missed: {bad}"
        );
        assert!(
            check_file("crates/snob-engine/src/actions/writes/follow.rs", bad).is_empty(),
            "actions/writes/ is allowed: {bad}"
        );
    }

    // 5. Front naming api::writes::{Follow, Like} from a schedule or automation.
    for (file, line) in [
        (
            "crates/snob-cli/src/commands/watch/scheduled.rs",
            "    engine.run::<snob_engine::api::writes::Like>(call, req).await?;\n",
        ),
        (
            "crates/snob-cli/src/commands/watch/deliver.rs",
            "    engine.run::<api::writes::Follow>(call, req).await?;\n",
        ),
        (
            "apps/desktop/src/ui/screens/automations.rs",
            "    let _ = snob_engine::api::writes::Like;\n",
        ),
    ] {
        assert_eq!(
            check_file(file, line).len(),
            1,
            "front write outside FRONT_WRITE_SITES missed: {file}: {line}"
        );
    }

    // Import forms that name no use case by its path are caught too.
    for line in [
        "use snob_engine::api::writes::{Follow, Like};\n",
        "use snob_engine::api::writes::*;\n",
        "use snob_engine::api::writes as w;\n",
        "use snob_engine::api::writes;\n",
    ] {
        assert_eq!(
            check_file("crates/snob-cli/src/commands/watch/scheduled.rs", line).len(),
            1,
            "front import missed: {line}"
        );
    }

    // The engine builds no POST page request.
    assert_eq!(
        check_file(
            "crates/snob-engine/src/automation/monitor/tick.rs",
            "    let request = Request { method: Method::Post, ..base };\n"
        )
        .len(),
        1
    );

    // Document types like `writes::Followed` / `writes::Liked` are not use cases.
    let doc_ok = "    let _ = snob_core::doc::writes::Followed { outcome: writes::FollowOutcome::Declined };\n";
    assert!(check_file("crates/snob-mcp/src/lib.rs", doc_ok).is_empty());

    // Comments and #[cfg(test)] blocks are ignored.
    let comment_and_test = "\
// self.api.post(url)
#[cfg(test)]
mod tests {
    fn t() {
        let _ = Mutation::Follow;
    }
}
";
    assert!(check_file("crates/snob-ig/src/client/read.rs", comment_and_test).is_empty());
}

/// Each file of `crates/snob-engine/src/api/` whose use case sends writes
/// names its actions of what agents may do.
#[test]
fn every_use_case_that_writes_names_what_agents_may_do() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let mut writing = 0;
    let mut wrong = Vec::new();
    for (name, contents) in rust_files(&root) {
        if !name.starts_with("crates/snob-engine/src/api/")
            || !contents.contains("sends: Sends::Writes")
            || name.ends_with("run.rs")
        {
            continue;
        }
        writing += 1;
        if !contents.contains("fn agents_actions(") {
            wrong.push(name);
        }
    }
    assert!(
        writing >= 6,
        "the write use cases were not found: {writing}"
    );
    assert!(
        wrong.is_empty(),
        "a use case that sends writes names no action of what agents may do: {wrong:?}"
    );
}
