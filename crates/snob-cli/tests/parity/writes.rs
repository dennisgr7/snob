use serde_json::{Value, json};
use wiremock::matchers::{method, path as url_path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::client::{
    McpClient, PK, Row, SESSIONID, agree, exit_token, fake_instagram, json, paste, snob, stderr,
};

pub const DIFFERS: &[Row] = &[];

pub const KNOWN_DIVERGENCE: &[Row] = &[];

const PAGE: &str = r#"<html>{"define":[["DTSGInitData",[],{"token":"DTSG"},1],
    ["LSD",[],{"token":"LSD"},2],
    ["PolarisViewer",[],{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"},3]]}
    <script src="https://static.cdninstagram.com/rsrc.php/v4/a.js"></script></html>"#;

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
    let account = snob_engine::local::paths::AppPaths::rooted_at(root).account(PK);
    for (name, id) in [
        ("usePolarisFollowMutation", "26508036048874888"),
        ("usePolarisUnfollowMutation", "27789106940691111"),
    ] {
        snob_engine::fixtures::remember_at(&account, &format!("graphql.doc_id.{name}"), id)
            .expect("the sandbox database is writable");
    }
    instagram
}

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
    let out = snob(tmp.path(), Some(&instagram), &["follow", "user0", "-y"]);
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    assert!(
        stderr(&out).contains("nothing was asked or sent"),
        "{}",
        stderr(&out)
    );
    assert_eq!(posts(&instagram).await, 2, "one unfollow from each front");
}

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
