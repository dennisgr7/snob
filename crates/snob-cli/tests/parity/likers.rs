//! `likers`, against `snob_post_likers`.
//!
//! The command reads them after `-y`, the agent after a yes given in the
//! chat; the two documents are compared after that.

use serde_json::Value;
use wiremock::matchers::{method, path as url_path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::client::{
    McpClient, Row, agree, exit_token, fake_instagram, log_in, snob, stderr, stdout,
};
use crate::media::printed;
use crate::posts::{POST_CODE, POST_PK, with_a_post};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// Three of the twelve likers of the post [`with_a_post`] serves, the first
/// followed by the viewer, one with a picture of its own.
async fn with_its_likers(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/likers/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"users":[
                {{"pk":"5001","username":"close","full_name":"Close","is_private":false,
                 "profile_pic_url":"{base}/big.jpg",
                 "friendship_status":{{"following":true,"followed_by":true}}}},
                {{"pk":5002,"username":"other","friendship_status":{{"following":false,"followed_by":false}}}},
                {{"pk":"5003","username":"third​"}}],
               "user_count":12,"follow_ranking_token":"x","status":"ok"}}"#
        )))
        .mount(server)
        .await;
}

/// `tool` asked with `arguments` and called again with the token the
/// question handed out, as an agent does once the person said yes in the
/// chat: what that second call handed back.
async fn confirmed_in_chat(client: &mut McpClient, tool: &str, arguments: Value) -> Value {
    let asking = client.call(tool, arguments.clone()).await;
    let told = &asking["structuredContent"];
    assert_eq!(told["status"], "confirmation_required", "{asking}");
    let mut yes = arguments;
    yes["confirmation"] = told["confirmation"].clone();
    let done = client.call(tool, yes).await;
    assert_eq!(done["isError"], false, "{tool}: {done}");
    done["structuredContent"].clone()
}

/// A post's likers are one document on both fronts, their pictures aside.
#[tokio::test]
async fn a_posts_likers_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_its_likers(&instagram).await;
    log_in(tmp.path(), &instagram);
    let link = format!("https://www.instagram.com/p/{POST_CODE}/");

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["likers", &link, "-y", "--format", "json"],
    );
    assert_eq!(cli["shown"], 3, "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = confirmed_in_chat(
        &mut client,
        "snob_post_likers",
        serde_json::json!({ "link": POST_CODE }),
    )
    .await;

    // The command prints a liker's picture; an agent is never handed it.
    assert!(cli["accounts"][0]["pfp_url"].is_string(), "{cli}");
    let handed = agent["accounts"].as_array().expect("its likers");
    assert_eq!(handed.len(), 3, "{agent}");
    assert!(
        handed.iter().all(|liker| liker.get("pfp_url").is_none()),
        "no pfp_url in MCP's answer: {agent}"
    );

    agree(
        "snob_post_likers",
        &crate::media::off_the_site_nulled(&cli),
        exit,
        &[],
        &agent,
    );
}

/// The requests that reached the post or its likers.
async fn post_reads(server: &MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path().starts_with("/api/v1/media/"))
        .count()
}

/// With no terminal and no `-y`, the command is exit 130 with reason
/// `consent_required`; an agent with no yes is asked for one: **neither
/// sends a request**, and the yes is asked before the post is read.
#[tokio::test]
async fn likers_without_a_terminal_or_y_exit_130_and_send_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_its_likers(&instagram).await;
    log_in(tmp.path(), &instagram);
    let link = format!("https://www.instagram.com/p/{POST_CODE}/");

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["likers", &link, "--format", "json"],
    );
    assert_eq!(exit_token(&out), "interrupted", "{}", stderr(&out));
    let said = stderr(&out);
    let error: Value = serde_json::from_str(said.trim().lines().last().unwrap_or_default())
        .unwrap_or_else(|e| panic!("no error object ({e}): {said}"));
    assert_eq!(error["error"]["reason"], "consent_required", "{error}");
    assert!(
        said.contains(&format!(
            "reading the likers of {POST_CODE} needs confirmation"
        )),
        "{said}"
    );
    assert!(stdout(&out).is_empty(), "{}", stdout(&out));

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let asking = client
        .call("snob_post_likers", serde_json::json!({ "link": POST_CODE }))
        .await;
    let told = &asking["structuredContent"];
    assert_eq!(told["status"], "confirmation_required", "{asking}");
    assert!(
        told.to_string().contains(POST_CODE),
        "the question names the post: {told}"
    );
    drop(client);

    assert_eq!(post_reads(&instagram).await, 0, "nothing was sent");
}

/// A post whose owner hid its counts has its likers without a total on both
/// fronts.
#[tokio::test]
async fn likers_without_a_total_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"items":[{{"pk":"{POST_PK}","code":"{POST_CODE}","media_type":1,
                "user":{{"username":"me"}},"like_count":3,
                "like_and_view_counts_disabled":true}}],"status":"ok"}}"#
        )))
        .with_priority(1)
        .mount(&instagram)
        .await;
    with_a_post(&instagram).await;
    with_its_likers(&instagram).await;
    log_in(tmp.path(), &instagram);
    let link = format!("https://www.instagram.com/p/{POST_CODE}/");

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["likers", &link, "-y", "--format", "json"],
    );
    assert!(cli["likes"].is_null(), "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = confirmed_in_chat(
        &mut client,
        "snob_post_likers",
        serde_json::json!({ "link": POST_CODE }),
    )
    .await;

    agree(
        "snob_post_likers",
        &crate::media::off_the_site_nulled(&cli),
        exit,
        &[],
        &agent,
    );
}
