mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

const WRITER: &str = "crates/snob-ig/src/client/write.rs";

const ENGINE_WRITES: &str = "crates/snob-engine/src/actions/writes/";

const FRONTS: [&str; 3] = [
    "crates/snob-cli/src/",
    "crates/snob-mcp/src/",
    "apps/desktop/src/",
];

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

const ENGINE_POST_READERS: [(&str, &str); 1] = [(
    "crates/snob-engine/src/browser/headless/guard.rs",
    "describes a POST the page made to the allowlist, to let it go or fail it",
)];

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
        return;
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
    let bad_post = "    self.api.post(url).send().await?;\n";
    assert_eq!(
        check_file("crates/snob-ig/src/client/read.rs", bad_post).len(),
        1
    );
    assert!(check_file(WRITER, bad_post).is_empty());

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

    let bad_mutation = "    let m = Mutation::LikeReel;\n";
    assert_eq!(
        check_file(
            "crates/snob-engine/src/automation/monitor/tick.rs",
            bad_mutation
        )
        .len(),
        1
    );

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

    assert_eq!(
        check_file(
            "crates/snob-engine/src/automation/monitor/tick.rs",
            "    let request = Request { method: Method::Post, ..base };\n"
        )
        .len(),
        1
    );

    let doc_ok = "    let _ = snob_core::doc::writes::Followed { outcome: writes::FollowOutcome::Declined };\n";
    assert!(check_file("crates/snob-mcp/src/lib.rs", doc_ok).is_empty());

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

#[test]
fn every_use_case_that_writes_names_what_agents_may_do() {
    let Some(root) = repo_root() else {
        return;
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
