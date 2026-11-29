//! `follow`, `unfollow`, `like` and `unlike`, against their tools: one use
//! case each (`api::writes::Follow`, `api::writes::Like`), so one document.
//!
//! A like goes from snob's browser alone, which no run of this binary has:
//! here it is pinned as both fronts refuse it, with nothing sent. A like
//! that goes out is `headless.rs`'s, on the fake Instagram's reels.

use serde_json::{Value, json};
use wiremock::matchers::{method, path as url_path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::client::{
    McpClient, PK, Row, SESSIONID, agree, exit_token, fake_instagram, json, paste, snob, stderr,
};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// The account page a write reads its tokens from, as `sandbox.rs` serves it.
const PAGE: &str = r#"<html>{"define":[["DTSGInitData",[],{"token":"DTSG"},1],
    ["LSD",[],{"token":"LSD"},2],
    ["PolarisViewer",[],{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"},3]]}
    <script src="https://static.cdninstagram.com/rsrc.php/v4/a.js"></script></html>"#;

/// `username`'s profile, as Instagram answers it to the session.
async fn profile(instagram: &MockServer, username: &str, user: &str) {
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", username))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(format!(r#"{{"data":{{"user":{user}}}}}"#)),
        )
        .with_priority(1)
        .mount(instagram)
        .await;
}

/// An Instagram where `me` follows `someone`, whom an unfollow is answered
/// for, and not `stranger`; and a sandbox signed in to write to it.
async fn writable(root: &std::path::Path) -> MockServer {
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/someone/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(PAGE))
        .with_priority(1)
        .mount(&instagram)
        .await;
    Mock::given(method("POST"))
        .and(url_path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(r#"{"result":"unfollowed","status":"ok"}"#),
        )
        .mount(&instagram)
        .await;
    profile(
        &instagram,
        "someone",
        r#"{"id":"9001","username":"someone","followed_by_viewer":true}"#,
    )
    .await;
    profile(
        &instagram,
        "stranger",
        r#"{"id":"9002","username":"stranger","followed_by_viewer":false,"requested_by_viewer":false}"#,
    )
    .await;
    profile(
        &instagram,
        "user0",
        r#"{"id":"1000","username":"user0","followed_by_viewer":true}"#,
    )
    .await;

    let out = paste(
        root,
        &instagram,
        SESSIONID,
        &["--csrftoken", "SANDBOXTOKEN"],
    );
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let account = snob_engine::runtime::paths::AppPaths::rooted_at(root).account(PK);
    for (name, id) in [
        ("usePolarisFollowMutation", "26508036048874888"),
        ("usePolarisUnfollowMutation", "27789106940691111"),
    ] {
        snob_engine::fixtures::remember_at(&account, &format!("graphql.doc_id.{name}"), id)
            .expect("the sandbox database is writable");
    }
    instagram
}

/// A call answered after the yes the server asks for in the chat, or at
/// once when it asks none.
async fn answered(client: &mut McpClient, tool: &str, arguments: Value) -> Value {
    let asking = client.call(tool, arguments.clone()).await;
    let told = &asking["structuredContent"];
    if told["status"] != "confirmation_required" {
        return asking;
    }
    let mut yes = arguments;
    yes["confirmation"] = told["confirmation"].clone();
    client.call(tool, yes).await
}

async fn posts(instagram: &MockServer) -> usize {
    instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.method == wiremock::http::Method::POST)
        .count()
}

/// An unfollow that is sent, one that changes nothing, and a follow of an
/// account already followed say what happened in one document on both
/// fronts. Where nobody can be asked, both answer the follow from the stored
/// following list, with nothing asked or sent; only the unfollows that
/// changed something were sent.
#[tokio::test]
async fn a_write_is_told_in_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = writable(tmp.path()).await;
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["following", "--format", "json"],
    );
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let mut client = McpClient::start(tmp.path(), &instagram, &["--allow-writes"]).await;

    for (args, tool, target) in [
        (&["unfollow", "someone"][..], "snob_unfollow", "someone"),
        (&["unfollow", "stranger"], "snob_unfollow", "stranger"),
        (&["follow", "user0"], "snob_follow", "user0"),
    ] {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[args, &["-y", "--json"]].concat(),
        );
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = answered(&mut client, tool, json!({ "account": target })).await;
        assert_eq!(answer["isError"], false, "{answer}");
        if tool == "snob_follow" {
            assert_eq!(answer["structuredContent"]["would"], "nothing", "{answer}");
            assert_eq!(json(&out)["would"], "nothing");
            assert_eq!(json(&out)["outcome"], "already_following");
        }
        agree(
            tool,
            &json(&out),
            exit_token(&out),
            &[],
            &answer["structuredContent"],
        );
    }
    // Told as text, the follow answered from the stored list says nothing
    // was read, so a log does not sound as if Instagram was asked.
    let out = snob(tmp.path(), Some(&instagram), &["follow", "user0", "-y"]);
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    assert!(
        stderr(&out).contains("nothing was asked or sent"),
        "{}",
        stderr(&out)
    );
    assert_eq!(posts(&instagram).await, 2, "one unfollow from each front");
}

/// A like of a post's link and a like with no browser to send it from are
/// refused on both fronts in the same words, with nothing sent: the first
/// before anything is read (a command line clap refuses, exit 2, against
/// the server's `invalid_arguments`), the second before anybody is asked.
/// The rest of each failure's object is `failures.rs`'s.
#[tokio::test]
async fn a_like_is_refused_alike_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = writable(tmp.path()).await;
    let mut client = McpClient::start(tmp.path(), &instagram, &["--allow-writes"]).await;
    let before = instagram.received_requests().await.unwrap().len();

    for verb in ["like", "unlike"] {
        let tool = format!("snob_{verb}");
        let post = "https://www.instagram.com/p/ABCDEFG/";
        let out = snob(tmp.path(), Some(&instagram), &[verb, post, "-y", "--json"]);
        assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
        let answer = client.call(&tool, json!({ "reel": post })).await;
        let error = &answer["structuredContent"]["error"];
        assert_eq!(error["code"], "invalid_arguments", "{answer}");
        let message = error["message"].as_str().unwrap();
        assert!(message.starts_with("that is not a reel"), "{message}");
        assert!(stderr(&out).contains(message), "{}", stderr(&out));

        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[verb, "ABCDEFGHIJK", "-y", "--json"],
        );
        let printed: Value =
            serde_json::from_str(stderr(&out).lines().last().unwrap_or_default()).unwrap();
        let answer = client.call(&tool, json!({ "reel": "ABCDEFGHIJK" })).await;
        let told = &answer["structuredContent"];
        assert_eq!(told["exit"], exit_token(&out), "{answer}");
        assert_eq!(
            told["error"]["message"], printed["error"]["message"],
            "{answer}"
        );
        assert!(
            told["error"]["message"]
                .as_str()
                .unwrap()
                .contains("nothing was sent"),
            "{answer}"
        );
    }
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "nothing reached Instagram"
    );
}

/// A yes given through an agent's client is the server's to record, never a
/// flag of the person's command: the write commands take none.
#[test]
fn a_write_takes_no_agents_yes_on_the_command_line() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        &["follow", "someone", "-y", "--confirmed-via", "chat"][..],
        &["unfollow", "someone", "-y", "--confirmed-via=form"],
        &["like", "DAbCdEfGhIj", "-y", "--confirmed-via", "chat"],
        &["unlike", "DAbCdEfGhIj", "-y", "--confirmed-for", "a client"],
    ] {
        let out = snob(tmp.path(), None, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
    }
}
