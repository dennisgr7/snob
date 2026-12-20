mod common;
use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

const REACTION_FILES: [(&str, &str); 5] = [
    (
        "crates/snob-ig/src/error.rs",
        "defines Reaction and IgError::reaction",
    ),
    (
        "crates/snob-ig/src/pager.rs",
        "the single retry loop consulting IgError::reaction and Reaction::Retry",
    ),
    (
        "crates/snob-engine/src/actions/media/save.rs",
        "is_a_refusal stops multi-highlight downloads on any non-retryable refusal (never retries)",
    ),
    (
        "crates/snob-engine/src/foundations/exit.rs",
        "for_want_of_a_network classifies network-absence exit outcomes (never retries)",
    ),
    (
        "crates/snob-engine/src/telemetry/requests.rs",
        "maps IgError::reaction to telemetry's closed Reaction token (never retries)",
    ),
];

const PREDICATES: [&str; 4] = [
    "worth_a_second_route",
    "query_not_served",
    "is_login_tolerable",
    "stops_a_batch",
];

const PREDICATE_FILES: [(&str, &str, &str); 11] = [
    (
        "crates/snob-ig/src/error.rs",
        "worth_a_second_route",
        "defines the single-fallback predicate",
    ),
    (
        "crates/snob-ig/src/error.rs",
        "query_not_served",
        "defines the retired-query predicate",
    ),
    (
        "crates/snob-ig/src/error.rs",
        "is_login_tolerable",
        "defines the login-check tolerance predicate",
    ),
    (
        "crates/snob-ig/src/error.rs",
        "stops_a_batch",
        "defines the hard-stop predicate",
    ),
    (
        "crates/snob-ig/src/client/read.rs",
        "worth_a_second_route",
        "one search fallback when web_profile_info answers 400 for certain business accounts",
    ),
    (
        "crates/snob-engine/src/actions/posts/mod.rs",
        "worth_a_second_route",
        "open_link still fetches post info when comments fail with a non-push-back 4xx",
    ),
    (
        "crates/snob-ig/src/client/posts.rs",
        "query_not_served",
        "one REST likers fallback when the likers dialog query is not served",
    ),
    (
        "crates/snob-ig/src/login/mod.rs",
        "is_login_tolerable",
        "accepts a rate-limited session check during login without retrying",
    ),
    (
        "crates/snob-ig/src/client/media.rs",
        "stops_a_batch",
        "aborts page asset fetch immediately on push-back, cooldown, dead session, or cancel",
    ),
    (
        "crates/snob-engine/src/actions/media/save.rs",
        "stops_a_batch",
        "stops batch media downloads on first push-back, cooldown, or cancel",
    ),
    (
        "crates/snob-engine/src/reels/feed.rs",
        "stops_a_batch",
        "stops the Reels feed on push-back, cooldown, dead session, or cancel",
    ),
];

const CLIENT_CALLS: [&str; 8] = [
    "client.",
    "app.client()",
    "self.get(",
    "self.get_body(",
    "self.ask_page(",
    "self.rest_read(",
    "self.api.",
    "self.page(",
];

#[test]
fn reaction_authority_and_no_custom_retry_loops() {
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
        "retry authority was broken:\n{}\n\n\
         Never write a retry loop against Instagram: `IgError::reaction` in \
         `crates/snob-ig/src/pager.rs` is the single authority.",
        violations.join("\n")
    );
}

#[test]
fn every_retry_exception_row_exists_and_is_live() {
    let Some(root) = repo_root() else {
        return;
    };
    for (path, why) in REACTION_FILES {
        assert!(!why.trim().is_empty(), "{path}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        assert!(
            production_lines(&contents)
                .iter()
                .any(|(_, line)| line.contains(".reaction(") || line.contains("Reaction::")),
            "{path} no longer references .reaction() or Reaction::: remove its row from REACTION_FILES"
        );
    }
    for (path, predicate, why) in PREDICATE_FILES {
        assert!(!why.trim().is_empty(), "{path}: {predicate}");
        let contents = std::fs::read_to_string(root.join(path))
            .unwrap_or_else(|e| panic!("{path} missing: {e}"));
        assert!(
            production_lines(&contents)
                .iter()
                .any(|(_, line)| line.contains(predicate)),
            "{path} no longer references `{predicate}`: remove its row from PREDICATE_FILES"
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

    let reaction_allowed = REACTION_FILES.iter().any(|(p, _)| *p == name)
        || name.starts_with("crates/snob-core/src/telemetry/");
    if !reaction_allowed {
        for &(num, line) in &lines {
            if line.contains(".reaction(") || line.contains("Reaction::") {
                found.push(format!(
                    "{name}:{num}: `.reaction()` / `Reaction::` outside REACTION_FILES: {}",
                    line.trim()
                ));
            }
        }
    }

    for &(num, line) in &lines {
        for predicate in PREDICATES {
            if !line.contains(predicate) {
                continue;
            }
            let allowed = PREDICATE_FILES
                .iter()
                .any(|(p, pred, _)| *p == name && *pred == predicate);
            if !allowed {
                found.push(format!(
                    "{name}:{num}: `{predicate}` outside PREDICATE_FILES: {}",
                    line.trim()
                ));
            }
        }
    }

    let check_loops = (name.starts_with("crates/snob-ig/src/")
        || name.starts_with("crates/snob-engine/src/"))
        && name != "crates/snob-ig/src/pager.rs"
        && name != "crates/snob-ig/src/pace.rs";
    if check_loops {
        for (start, end) in loop_blocks(&lines) {
            let body = &lines[start..=end];
            let sleep_line = body.iter().find(|(_, l)| calls_sleep(l));
            let client_line = body
                .iter()
                .find(|(_, l)| CLIENT_CALLS.iter().any(|c| l.contains(c)));
            if let (Some((s_num, s_line)), Some((c_num, c_line))) = (sleep_line, client_line) {
                found.push(format!(
                    "{name}:{}: loop combines a client call (line {c_num}: `{}`) with a sleep (line {s_num}: `{}`)",
                    lines[start].0,
                    c_line.trim(),
                    s_line.trim()
                ));
            }
        }
    }

    found
}

fn calls_sleep(line: &str) -> bool {
    line.match_indices("sleep(").any(|(at, _)| {
        let before = line[..at].chars().next_back();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

fn loop_blocks(lines: &[(usize, &str)]) -> Vec<(usize, usize)> {
    let mut blocks = Vec::new();
    for (start, &(_, line)) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let is_loop = trimmed.starts_with("loop ")
            || trimmed == "loop {"
            || trimmed.starts_with("while ")
            || trimmed.starts_with("for ")
            || trimmed.contains("= loop {")
            || trimmed.contains(": loop {")
            || trimmed.contains(": while ")
            || trimmed.contains(": for ");
        if !is_loop {
            continue;
        }
        let mut depth: i32 = 0;
        let mut opened = false;
        let mut end = start;
        for (idx, &(_, l)) in lines[start..].iter().enumerate() {
            for ch in l.chars() {
                match ch {
                    '{' => {
                        depth += 1;
                        opened = true;
                    }
                    '}' => depth -= 1,
                    _ => {}
                }
            }
            if opened && depth <= 0 {
                end = start + idx;
                break;
            }
        }
        if opened {
            blocks.push((start, end));
        }
    }
    blocks
}

#[test]
fn planted_retry_loops_and_reaction_misuse_are_caught_and_clean_code_passes() {
    let bad_reaction = "\
fn retry(err: &IgError) -> bool {
    err.reaction() == Reaction::Retry
}
";
    assert_eq!(
        check_file("crates/snob-engine/src/actions/profile.rs", bad_reaction).len(),
        1
    );
    assert!(check_file("crates/snob-ig/src/pager.rs", bad_reaction).is_empty());

    let bad_pred = "    if err.worth_a_second_route() { return retry().await; }\n";
    assert_eq!(
        check_file("crates/snob-engine/src/actions/profile.rs", bad_pred).len(),
        1
    );

    let bad_loop = "\
async fn fetch_with_retry(app: &Acting, name: &str) -> Result<Profile> {
    loop {
        match app.client().web_profile_info(name).await {
            Ok(p) => return Ok(p),
            Err(_) => {
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        }
    }
}
";
    assert_eq!(
        check_file("crates/snob-engine/src/actions/profile.rs", bad_loop).len(),
        1
    );

    let ok_poll = "\
async fn wait_for_socket(path: &Path) {
    for _ in 0..10 {
        if path.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}
";
    assert!(check_file("crates/snob-engine/src/browser/owner/mod.rs", ok_poll).is_empty());

    let ok_pages = "\
async fn read_pages(app: &Acting) {
    for _ in 0..5 {
        app.client().step_between(&pace).await;
        app.client().media_comments(pk, None, &page).await?;
    }
}
";
    assert!(check_file("crates/snob-engine/src/actions/posts/comments.rs", ok_pages).is_empty());
}
