//! Rule 9 end to end: every MCP tool is called against a sandboxed fake
//! Instagram and **no answer carries a media address, a `pfp_url`, or a path
//! on this computer** (with the documented W5-DOWNLOADS deferral of the
//! `directory` key on successful `-d` downloads, whose errors still carry no
//! path).

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Value, json};
use wiremock::matchers::{method, path as url_path};
use wiremock::{Mock, ResponseTemplate};

use crate::client::{Jobs, McpClient, PK, fake_instagram, log_in, snob};
use crate::media::{with_highlights, with_stories};
use crate::posts::{POST_CODE, POST_PK, with_a_post};

const CDN: &str = "https://scontent-mad1-1.cdninstagram.com/v/t51/pfp.jpg?oe=1";

/// The three `-d` downloads whose `directory` key moves off the older path
/// in W5-DOWNLOADS; every other key of theirs, and every error, still carries
/// no path.
const DEFERRED_DOWNLOAD_DIRECTORY: &[&str] = &[
    "snob_post_download",
    "snob_stories_download",
    "snob_highlights_download",
];

fn names_a_media_host(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    ["cdninstagram.com", "fbcdn.net", "fbsbx.com"]
        .iter()
        .any(|host| lower.contains(host))
}

fn check_no_leak(
    tool: &str,
    value: &Value,
    root: &str,
    downloads: &str,
    allow_directory_key: bool,
    at: &str,
) {
    match value {
        Value::Object(fields) => {
            for (key, child) in fields {
                assert_ne!(
                    key, "pfp_url",
                    "{tool}: pfp_url leaked at {at}/{key}: {value}"
                );
                if allow_directory_key && key == "directory" {
                    continue;
                }
                check_no_leak(
                    tool,
                    child,
                    root,
                    downloads,
                    allow_directory_key,
                    &format!("{at}/{key}"),
                );
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                check_no_leak(
                    tool,
                    item,
                    root,
                    downloads,
                    allow_directory_key,
                    &format!("{at}/{index}"),
                );
            }
        }
        Value::String(text) => {
            assert!(
                !names_a_media_host(text),
                "{tool}: media host leaked at {at}: {text}"
            );
            assert!(
                !text.contains(root),
                "{tool}: sandbox path leaked at {at}: {text}"
            );
            assert!(
                !text.contains(downloads),
                "{tool}: downloads path leaked at {at}: {text}"
            );
        }
        _ => {}
    }
}

fn assert_clean(tool: &str, answer: &Value, root: &Path, downloads: &Path) {
    let root = root.to_str().expect("utf-8 temp dir");
    let downloads = downloads.to_str().expect("utf-8 downloads dir");
    let allow_dir =
        DEFERRED_DOWNLOAD_DIRECTORY.contains(&tool) && answer["isError"] == Value::Bool(false);
    // Check structuredContent (structured output) and every non-image text block.
    check_no_leak(
        tool,
        &answer["structuredContent"],
        root,
        downloads,
        allow_dir,
        "/structuredContent",
    );
    if let Some(blocks) = answer["content"].as_array() {
        for (index, block) in blocks.iter().enumerate() {
            if block["type"] == "image" {
                continue;
            }
            if let Some(text) = block["text"].as_str() {
                if allow_dir && let Ok(parsed) = serde_json::from_str::<Value>(text) {
                    check_no_leak(
                        tool,
                        &parsed,
                        root,
                        downloads,
                        true,
                        &format!("/content/{index}"),
                    );
                    continue;
                }
                check_no_leak(
                    tool,
                    &Value::String(text.to_string()),
                    root,
                    downloads,
                    false,
                    &format!("/content/{index}"),
                );
            }
        }
    }
}

async fn call_confirmed(client: &mut McpClient, tool: &str, arguments: Value) -> Value {
    let first = client.call(tool, arguments.clone()).await;
    let body = &first["structuredContent"];
    if body["status"] != "confirmation_required" {
        return first;
    }
    let mut confirmed = arguments;
    confirmed["confirmation"] = body["confirmation"].clone();
    client.call(tool, confirmed).await
}

/// Calls every tool `tools/list` advertises (all 32) plus failure paths that
/// handle local directories, update errors, and sign-out warnings, and checks
/// Rule 9 on every answer.
#[tokio::test]
async fn every_mcp_tool_keeps_media_addresses_and_local_paths_out_of_its_answers() {
    let tmp = tempfile::tempdir().unwrap();
    let downloads = tmp.path().join("agent-downloads");
    std::fs::create_dir(&downloads).unwrap();

    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_stories(&instagram).await;
    with_highlights(&instagram).await;
    // Profile with a CDN pfp_url and likers with a CDN pfp_url.
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/likers/")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "users": [{
                "pk": 9,
                "username": "close",
                "full_name": "Close Friend",
                "is_private": true,
                "is_verified": false,
                "profile_pic_url": CDN,
                "friendship_status": { "following": true, "followed_by": false },
            }],
            "user_count": 1,
            "status": "ok",
        })))
        .mount(&instagram)
        .await;
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/users/{PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "user": {
                "username": "me",
                "hd_profile_pic_url_info": {
                    "url": format!("{}/big.jpg", instagram.uri()),
                    "width": 320,
                    "height": 320,
                }
            }
        })))
        .mount(&instagram)
        .await;
    Mock::given(method("POST"))
        .and(url_path("/api/v1/friendships/create/42/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "friendship_status": { "following": true, "outgoing_request": false },
            "status": "ok",
        })))
        .mount(&instagram)
        .await;
    Mock::given(method("POST"))
        .and(url_path("/api/v1/friendships/destroy/42/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "friendship_status": { "following": false, "outgoing_request": false },
            "status": "ok",
        })))
        .mount(&instagram)
        .await;

    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };

    // Seed an update.json with a local path in its error message and by_hand.
    let paths = snob_engine::runtime::paths::AppPaths::rooted_at(tmp.path());
    std::fs::create_dir_all(paths.data_dir()).unwrap();
    let bad_path = tmp.path().join("staged-snob.deb");
    std::fs::write(
        paths.data_dir().join("update.json"),
        serde_json::to_string(&json!({
            "schema": 1,
            "checked_at": 1_773_576_000,
            "error": {
                "at": 1_773_576_000,
                "message": format!("could not write {}: permission denied", bad_path.display()),
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // Seed one scan so history tools (`snob_snapshots`, `snob_scans`, `snob_changes`) have data.
    let scanned = snob(tmp.path(), Some(&instagram), &["scan", "--format", "json"]);
    assert!(scanned.status.success());

    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &[
            "--allow-writes",
            "--any-account",
            "--downloads-dir",
            downloads.to_str().unwrap(),
        ],
    )
    .await;

    let listed = client.ask("tools/list", json!({})).await;
    let advertised: BTreeSet<String> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        advertised.len(),
        32,
        "expected all 32 tools: {advertised:?}"
    );

    let mut called = BTreeSet::new();
    let mut exercise = async |client: &mut McpClient, tool: &str, arguments: Value| -> Value {
        called.insert(tool.to_string());
        let first = client.call(tool, arguments.clone()).await;
        assert_clean(tool, &first, tmp.path(), &downloads);
        let body = &first["structuredContent"];
        if body["status"] == "confirmation_required" {
            let mut confirmed = arguments;
            confirmed["confirmation"] = body["confirmation"].clone();
            let second = client.call(tool, confirmed).await;
            assert_clean(tool, &second, tmp.path(), &downloads);
            return second;
        }
        first
    };

    let status = exercise(&mut client, "snob_status", json!({})).await;
    assert_eq!(status["isError"], false, "{status}");
    exercise(&mut client, "snob_whoami", json!({ "offline": true })).await;
    exercise(&mut client, "snob_accounts", json!({})).await;
    exercise(&mut client, "snob_account_use", json!({ "account": "me" })).await;
    exercise(&mut client, "snob_automations", json!({})).await;
    exercise(&mut client, "snob_automation_run", json!({ "id": "watch" })).await;
    exercise(
        &mut client,
        "snob_list",
        json!({ "list": "followers", "mode": "stored" }),
    )
    .await;
    let scan_ans = exercise(&mut client, "snob_scan", json!({ "mode": "stored" })).await;
    assert_eq!(scan_ans["isError"], false, "{scan_ans}");
    exercise(&mut client, "snob_jobs", json!({ "all": true })).await;
    let fake_job = format!("j{}", "0".repeat(26));
    exercise(&mut client, "snob_job", json!({ "job_id": fake_job })).await;
    exercise(
        &mut client,
        "snob_job_cancel",
        json!({ "job_id": fake_job }),
    )
    .await;
    exercise(&mut client, "snob_snapshots", json!({})).await;
    exercise(&mut client, "snob_scans", json!({})).await;
    exercise(&mut client, "snob_changes", json!({})).await;
    exercise(&mut client, "snob_profile", json!({})).await;
    exercise(&mut client, "snob_posts", json!({})).await;
    exercise(&mut client, "snob_post", json!({ "link": POST_CODE })).await;
    exercise(
        &mut client,
        "snob_post_likers",
        json!({ "link": POST_CODE }),
    )
    .await;
    exercise(&mut client, "snob_stories", json!({})).await;
    exercise(&mut client, "snob_highlights", json!({})).await;
    exercise(
        &mut client,
        "snob_pfp",
        json!({ "account": "me", "save": true }),
    )
    .await;
    exercise(
        &mut client,
        "snob_fetch",
        json!({ "address": format!("{}/big.jpg", instagram.uri()) }),
    )
    .await;
    exercise(
        &mut client,
        "snob_post_download",
        json!({ "link": POST_CODE }),
    )
    .await;
    exercise(&mut client, "snob_stories_download", json!({})).await;
    exercise(
        &mut client,
        "snob_highlights_download",
        json!({ "account": "me", "highlight": 1 }),
    )
    .await;
    exercise(&mut client, "snob_follow", json!({ "account": "me" })).await;
    exercise(&mut client, "snob_unfollow", json!({ "account": "me" })).await;
    exercise(&mut client, "snob_like", json!({ "reel": POST_CODE })).await;
    exercise(&mut client, "snob_unlike", json!({ "reel": POST_CODE })).await;

    // Replace the downloads directory with a regular file so every download
    // path fails on create_dir_all / is_dir and must not leak its path.
    std::fs::remove_dir_all(&downloads).unwrap();
    std::fs::write(&downloads, b"blocking file").unwrap();
    for (tool, args) in [
        ("snob_pfp", json!({ "account": "me", "save": true })),
        (
            "snob_fetch",
            json!({ "address": format!("{}/big.jpg", instagram.uri()) }),
        ),
        ("snob_post_download", json!({ "link": POST_CODE })),
        ("snob_stories_download", json!({})),
        (
            "snob_highlights_download",
            json!({ "account": "me", "highlight": 1 }),
        ),
    ] {
        let failed = call_confirmed(&mut client, tool, args).await;
        assert_eq!(failed["isError"], true, "{tool}: {failed}");
        assert_clean(tool, &failed, tmp.path(), &downloads);
    }

    // Sign-out and purge run last since they clear the session and sandbox data.
    exercise(&mut client, "snob_logout", json!({ "account": "me" })).await;
    log_in(tmp.path(), &instagram);
    exercise(&mut client, "snob_logout_all", json!({})).await;
    log_in(tmp.path(), &instagram);
    exercise(&mut client, "snob_purge", json!({})).await;

    assert_eq!(
        called, advertised,
        "every advertised MCP tool must be exercised by the Rule 9 test"
    );
}
