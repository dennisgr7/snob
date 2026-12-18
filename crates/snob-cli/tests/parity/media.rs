//! Stories, a tray, its items, a picture, the downloads and `fetch`, against their tools.
//!
//! Each case runs the command with the arguments its tool asks its use case
//! with and compares the two documents. A download runs both fronts into one
//! directory, emptied between them, so `already` is the same on both; an
//! agent is never told the `directory`.

use std::path::Path;

use serde_json::Value;
use wiremock::matchers::{method, path as url_path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::client::{
    McpClient, PK, Row, agree, exit_token, fake_instagram, json, log_in, snob, stderr, stdout,
};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[
    Row {
        tool: "snob_pfp",
        at: "/pictures",
        why: "the agent is handed the picture itself as an image, and told of it under \
              pictures; the command's --json says its size alone",
    },
    Row {
        tool: "snob_post_download",
        at: "/pictures",
        why: "the agent is handed each photo saved as an image, and told of it under \
              pictures; the command names the files alone",
    },
    Row {
        tool: "snob_stories_download",
        at: "/pictures",
        why: "the agent is handed each photo saved as an image, and told of it under \
              pictures; the command names the files alone",
    },
    Row {
        tool: "snob_highlights_download",
        at: "/pictures",
        why: "the agent is handed each photo saved as an image, and told of it under \
              pictures; the command names the files alone",
    },
    Row {
        tool: "snob_pfp",
        at: "/saved/directory",
        why: "an agent is told the file's name and never where it is on this computer",
    },
];

/// What a download's document leaves out for an agent (`Saved::AGENT_DROPS`):
/// it is told the files' names and never where they are on this computer.
const AGENT_DROPS: &[&str] = &["directory"];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// What a picture of the fake's weighs, and what a clip of it does.
pub const PICTURE: &[u8] = b"\xff\xd8\xff\xe0 a picture";
pub const CLIP: &[u8] = b"\x00\x00\x00\x18ftypisom a clip";

/// The bound and the time an agent's download is held to
/// (`tools::content::SAVE_AT_MOST`, `SAVE_WITHIN`), as the command takes them.
const SAVE_AT_MOST: &str = "--save-at-most=1073741824";
const SAVE_WITHIN: &str = "--save-within=120s";

/// `value` with every address off instagram.com null but an account's own
/// link (`external_url`), as `answer::for_an_agent` hands any content answer
/// on. The harness's strip nulls the CDN's hosts alone; the fixtures here
/// serve their files from the fake's own address, which the agent is not
/// handed either.
pub fn off_the_site_nulled(value: &Value) -> Value {
    nulled(None, value.clone())
}

fn nulled(key: Option<&str>, value: Value) -> Value {
    match value {
        Value::String(text) if key != Some("external_url") && off_the_site(&text) => Value::Null,
        Value::Array(items) => Value::Array(items.into_iter().map(|v| nulled(None, v)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| {
                    let value = nulled(Some(&key), value);
                    (key, value)
                })
                .collect(),
        ),
        other => other,
    }
}

fn off_the_site(text: &str) -> bool {
    let Ok(address) = url::Url::parse(text) else {
        return false;
    };
    matches!(address.scheme(), "http" | "https")
        && !address
            .host_str()
            .is_some_and(|host| host == "instagram.com" || host.ends_with(".instagram.com"))
}

/// The command at `args`, which must succeed, and the document it printed.
pub fn printed(root: &Path, instagram: &MockServer, args: &[&str]) -> (Value, &'static str) {
    let out = snob(root, Some(instagram), args);
    assert!(
        out.status.success(),
        "{args:?}: {}{}",
        stdout(&out),
        stderr(&out)
    );
    (json(&out), exit_token(&out))
}

/// `tool` called with `arguments`, which must succeed, and what the agent was
/// handed.
pub async fn handed(client: &mut McpClient, tool: &str, arguments: Value) -> Value {
    let answer = client.call(tool, arguments).await;
    assert_eq!(answer["isError"], false, "{tool}: {answer}");
    answer["structuredContent"].clone()
}

/// A picture at `/big.jpg` and a clip at `/clip.mp4`, served by the fake
/// Instagram itself.
pub async fn serve_media(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path("/big.jpg"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(PICTURE.to_vec()))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path("/clip.mp4"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(CLIP.to_vec()))
        .mount(server)
        .await;
}

/// Two stories of `me` up, a photo and a clip, whose files the fake serves.
pub async fn with_stories(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"reels_media":[{{"items":[
                {{"pk":"1","media_type":1,"taken_at":1000,"expiring_at":99999999999,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/big.jpg","width":1080,"height":1920}}]}}}},
                {{"pk":"2","media_type":2,"taken_at":2000,"expiring_at":99999999999,
                 "video_versions":[
                    {{"url":"{base}/clip.mp4","width":720,"height":1280}}]}}
            ]}}]}}"#
        )))
        // Behind a highlight's items, which are asked under the same path.
        .with_priority(10)
        .mount(server)
        .await;
    serve_media(server).await;
}

/// A tray of two highlights of `me`, the first of a photo and a clip, the
/// second of a photo, whose files the fake serves.
pub async fn with_highlights(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("GET"))
        .and(url_path(format!(
            "/api/v1/highlights/{PK}/highlights_tray/"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"tray":[
                {"id":"highlight:100","title":"trip","media_count":2,
                 "created_at":1600000000,"updated_timestamp":1700000000},
                {"id":"highlight:200","title":"food","media_count":1}
            ],"status":"ok"}"#,
        ))
        .mount(server)
        .await;
    for (id, items) in [
        (
            "highlight:100",
            format!(
                r#"{{"pk":"1","media_type":1,"taken_at":1600000000,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/big.jpg","width":1080,"height":1920}}]}}}},
                {{"pk":"2","media_type":2,"taken_at":1600001000,
                 "video_versions":[
                    {{"url":"{base}/clip.mp4","width":720,"height":1280}}]}}"#
            ),
        ),
        (
            "highlight:200",
            format!(
                r#"{{"pk":"3","media_type":1,"taken_at":1600002000,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/big.jpg","width":1080,"height":1920}}]}}}}"#
            ),
        ),
    ] {
        Mock::given(method("GET"))
            .and(url_path("/api/v1/feed/reels_media/"))
            .and(query_param("reel_ids", id))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(format!(r#"{{"reels_media":[{{"items":[{items}]}}]}}"#)),
            )
            .mount(server)
            .await;
    }
    serve_media(server).await;
}

/// `stranger`, a private account `me` does not follow.
pub async fn with_a_stranger(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "stranger"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"data":{"user":{"id":"9002","username":"stranger","full_name":"A Stranger",
                "is_private":true,"followed_by_viewer":false,
                "edge_followed_by":{"count":10},"edge_follow":{"count":20},
                "edge_owner_to_timeline_media":{"count":5}}}}"#,
        ))
        // Ahead of the catch-all `fake_instagram` mounts for any username.
        .with_priority(1)
        .mount(server)
        .await;
}

/// `me`'s profile with its picture at its full size, served by the fake.
async fn with_a_picture(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"data":{{"user":{{"id":"{PK}","username":"me",
                "profile_pic_url_hd":"{base}/big.jpg",
                "edge_followed_by":{{"count":3}},"edge_follow":{{"count":2}}}}}}}}"#
        )))
        .with_priority(1)
        .mount(server)
        .await;
    serve_media(server).await;
}

/// What `dir` holds, by name, sorted.
fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Empties `dir`, so the next front saves what the one before saved.
fn emptied(dir: &Path) {
    for name in files_in(dir) {
        std::fs::remove_file(dir.join(name)).unwrap();
    }
}

/// The stories up are one document on both fronts, their addresses aside.
#[tokio::test]
async fn the_stories_up_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_stories(&instagram).await;
    log_in(tmp.path(), &instagram);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["stories", "--format", "json", "--no-interactive"],
    );
    assert_eq!(cli["stories"].as_array().map(Vec::len), Some(2), "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(&mut client, "snob_stories", serde_json::json!({})).await;

    agree(
        "snob_stories",
        &off_the_site_nulled(&cli),
        exit,
        &[],
        &agent,
    );
}

/// No story up is one empty document on both fronts.
#[tokio::test]
async fn no_story_up_is_one_empty_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"reels_media":[]}"#))
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["stories", "me", "--format", "json", "--no-interactive"],
    );
    assert_eq!(cli["stories"], serde_json::json!([]), "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(
        &mut client,
        "snob_stories",
        serde_json::json!({ "account": "me" }),
    )
    .await;

    agree("snob_stories", &cli, exit, &[], &agent);
}

/// The tray of highlights, and what one of them holds, are one document each
/// on both fronts.
#[tokio::test]
async fn the_tray_and_a_highlights_items_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["highlights", "--format", "json", "--no-interactive"],
    );
    assert_eq!(cli["highlights"].as_array().map(Vec::len), Some(2), "{cli}");
    let agent = handed(&mut client, "snob_highlights", serde_json::json!({})).await;
    agree("snob_highlights", &cli, exit, &[], &agent);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "highlights",
            "me",
            "1",
            "--format",
            "json",
            "--no-interactive",
        ],
    );
    assert_eq!(cli["items"].as_array().map(Vec::len), Some(2), "{cli}");
    let agent = handed(
        &mut client,
        "snob_highlights",
        serde_json::json!({ "account": "me", "highlight": 1 }),
    )
    .await;
    agree(
        "snob_highlights",
        &off_the_site_nulled(&cli),
        exit,
        &[],
        &agent,
    );
}

/// A tray the account keeps back is null on both fronts, and an empty one
/// asked for a number is the empty tray on both.
#[tokio::test]
async fn a_hidden_and_an_empty_tray_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_stranger(&instagram).await;
    Mock::given(method("GET"))
        .and(url_path(format!(
            "/api/v1/highlights/{PK}/highlights_tray/"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"tray":[],"status":"ok"}"#))
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "highlights",
            "stranger",
            "--format",
            "json",
            "--no-interactive",
        ],
    );
    assert!(cli["highlights"].is_null(), "{cli}");
    let agent = handed(
        &mut client,
        "snob_highlights",
        serde_json::json!({ "account": "stranger" }),
    )
    .await;
    agree("snob_highlights", &cli, exit, &[], &agent);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "highlights",
            "me",
            "1",
            "--format",
            "json",
            "--no-interactive",
        ],
    );
    assert_eq!(cli["highlights"], serde_json::json!([]), "{cli}");
    let agent = handed(
        &mut client,
        "snob_highlights",
        serde_json::json!({ "account": "me", "highlight": 1 }),
    )
    .await;
    agree("snob_highlights", &cli, exit, &[], &agent);
}

/// A profile picture is one document on both fronts, looked at and saved,
/// but for the picture the agent is handed as an image.
#[tokio::test]
async fn a_profile_picture_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_picture(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("kept");
    std::fs::create_dir(&into).unwrap();
    let dir = into.to_str().unwrap();

    let (cli, exit) = printed(tmp.path(), &instagram, &["pfp", "me", "--json"]);
    assert_eq!(cli["bytes"], PICTURE.len(), "{cli}");
    let mut plain = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(
        &mut plain,
        "snob_pfp",
        serde_json::json!({ "account": "me" }),
    )
    .await;
    agree("snob_pfp", &cli, exit, &[], &agent);
    drop(plain);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["pfp", "me", "--json", &format!("--output={dir}")],
    );
    assert_eq!(cli["saved"]["already"], false, "{cli}");
    assert!(cli["saved"]["directory"].is_string(), "{cli}");
    emptied(&into);
    let mut saving = McpClient::start(tmp.path(), &instagram, &["--downloads-dir", dir]).await;
    let agent = handed(
        &mut saving,
        "snob_pfp",
        serde_json::json!({ "account": "me", "save": true }),
    )
    .await;
    assert_eq!(agent["saved"]["file"], cli["saved"]["file"], "{agent}");
    assert!(agent["saved"].get("directory").is_none(), "{agent}");
    agree("snob_pfp", &cli, exit, &[], &agent);
}

/// A post's files saved are one document on both fronts.
#[tokio::test]
async fn a_posts_download_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    crate::posts::with_a_post(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("kept");
    std::fs::create_dir(&into).unwrap();
    let dir = into.to_str().unwrap();
    let link = format!("https://www.instagram.com/p/{}/", crate::posts::POST_CODE);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "post",
            &link,
            "--download=all",
            &format!("--output={dir}"),
            "--quality=compat",
            "--json",
            SAVE_AT_MOST,
            SAVE_WITHIN,
        ],
    );
    assert_eq!(cli["saved"].as_array().map(Vec::len), Some(2), "{cli}");
    emptied(&into);
    let mut client = McpClient::start(tmp.path(), &instagram, &["--downloads-dir", dir]).await;
    let agent = handed(
        &mut client,
        "snob_post_download",
        serde_json::json!({ "link": crate::posts::POST_CODE }),
    )
    .await;

    agree(
        "snob_post_download",
        &off_the_site_nulled(&cli),
        exit,
        AGENT_DROPS,
        &agent,
    );
    assert!(agent.get("directory").is_none(), "{agent}");
    assert_eq!(files_in(&into).len(), 2);
}

/// The stories saved, all and some, are one document on both fronts.
#[tokio::test]
async fn a_stories_download_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("kept");
    std::fs::create_dir(&into).unwrap();
    let dir = into.to_str().unwrap();
    let mut client = McpClient::start(tmp.path(), &instagram, &["--downloads-dir", dir]).await;

    for (items, arguments) in [
        ("all", serde_json::json!({})),
        ("2", serde_json::json!({ "items": [2] })),
    ] {
        emptied(&into);
        let (cli, exit) = printed(
            tmp.path(),
            &instagram,
            &[
                "stories",
                &format!("--download={items}"),
                &format!("--output={dir}"),
                "--json",
                SAVE_AT_MOST,
                SAVE_WITHIN,
                "--quality=compat",
            ],
        );
        assert!(!cli["saved"].as_array().unwrap().is_empty(), "{cli}");
        emptied(&into);
        let agent = handed(&mut client, "snob_stories_download", arguments).await;
        agree(
            "snob_stories_download",
            &off_the_site_nulled(&cli),
            exit,
            AGENT_DROPS,
            &agent,
        );
    }
}

/// A download with one file the CDN refuses keeps its document on both
/// fronts: the command prints it and exits 1, an agent is handed it as its
/// error's `partial` with the reason `not_all_saved`, and both say which
/// file was saved, which failed and why, in words that name no path.
#[tokio::test]
async fn one_failed_file_keeps_the_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_stories(&instagram).await;
    Mock::given(method("GET"))
        .and(url_path("/clip.mp4"))
        .respond_with(ResponseTemplate::new(404))
        .with_priority(1)
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("kept");
    std::fs::create_dir(&into).unwrap();
    let dir = into.to_str().unwrap();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &[
            "stories",
            "--download=all",
            &format!("--output={dir}"),
            "--json",
            SAVE_AT_MOST,
            SAVE_WITHIN,
            "--quality=compat",
        ],
    );
    assert_eq!(exit_token(&out), "error", "{}", stderr(&out));
    let cli = json(&out);
    assert_eq!(cli["saved"][0]["item"], 1, "{cli}");
    assert_eq!(cli["failed"][0]["item"], 2, "{cli}");
    assert!(
        stderr(&out).contains("1 of 2 files could not be downloaded"),
        "{}",
        stderr(&out)
    );

    emptied(&into);
    let mut client = McpClient::start(tmp.path(), &instagram, &["--downloads-dir", dir]).await;
    let answer = client
        .call("snob_stories_download", serde_json::json!({}))
        .await;
    assert_eq!(answer["isError"], true, "{answer}");
    let told = &answer["structuredContent"];
    assert_eq!(told["exit"], "error", "{told}");
    assert_eq!(told["error"]["code"], "not_all_saved", "{told}");
    assert_eq!(
        told["error"]["message"], "1 of 2 files could not be downloaded",
        "{told}"
    );
    let partial = &told["error"]["partial"];
    assert!(partial.get("directory").is_none(), "{partial}");
    assert!(!told.to_string().contains(dir), "{told}");

    let mut expected = off_the_site_nulled(&cli);
    expected.as_object_mut().unwrap().remove("directory");
    assert_eq!(partial, &expected);
    assert_eq!(files_in(&into).len(), 1);
}

/// What a highlight holds, saved, is one document on both fronts, and so is
/// the tray kept back of an account that does not show it.
#[tokio::test]
async fn a_highlights_download_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_highlights(&instagram).await;
    with_a_stranger(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("kept");
    std::fs::create_dir(&into).unwrap();
    let dir = into.to_str().unwrap();

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "highlights",
            "me",
            "1",
            "--download=all",
            &format!("--output={dir}"),
            "--json",
            SAVE_AT_MOST,
            SAVE_WITHIN,
        ],
    );
    assert_eq!(cli["saved"].as_array().map(Vec::len), Some(2), "{cli}");
    emptied(&into);
    let mut client = McpClient::start(tmp.path(), &instagram, &["--downloads-dir", dir]).await;
    let agent = handed(
        &mut client,
        "snob_highlights_download",
        serde_json::json!({ "account": "me", "highlight": 1 }),
    )
    .await;

    agree(
        "snob_highlights_download",
        &off_the_site_nulled(&cli),
        exit,
        AGENT_DROPS,
        &agent,
    );

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "highlights",
            "stranger",
            "1",
            "--download=all",
            &format!("--output={dir}"),
            "--json",
            SAVE_AT_MOST,
            SAVE_WITHIN,
        ],
    );
    assert!(cli["highlights"].is_null(), "{cli}");
    let agent = handed(
        &mut client,
        "snob_highlights_download",
        serde_json::json!({ "account": "stranger", "highlight": 1 }),
    )
    .await;
    agree("snob_highlights_download", &cli, exit, AGENT_DROPS, &agent);
}

/// One file fetched from the CDN is one document on both fronts.
#[tokio::test]
async fn a_fetch_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    serve_media(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("kept");
    std::fs::create_dir(&into).unwrap();
    let dir = into.to_str().unwrap();
    let clip = format!("{}/clip.mp4", instagram.uri());

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["fetch", &clip, &format!("--into={dir}"), "--json"],
    );
    assert!(cli["saved"].is_string(), "{cli}");
    assert_eq!(cli["file"], "clip.mp4", "{cli}");
    assert_eq!(std::fs::read(into.join("clip.mp4")).unwrap(), CLIP);
    emptied(&into);
    let mut client = McpClient::start(tmp.path(), &instagram, &["--downloads-dir", dir]).await;
    let agent = handed(
        &mut client,
        "snob_fetch",
        serde_json::json!({ "address": clip }),
    )
    .await;

    // An agent is told the file's name, never where it is on this computer.
    assert_eq!(agent, serde_json::json!({ "file": "clip.mp4" }));
    agree("snob_fetch", &cli, exit, &["saved"], &agent);
}
