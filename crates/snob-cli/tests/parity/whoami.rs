use std::path::Path;

use serde_json::Value;
use wiremock::MockServer;

use crate::client::{
    McpClient, PK, Row, agree, exit_token, fake_instagram, log_in, snob, told_as_a_failure,
};

pub const DIFFERS: &[Row] = &[];

pub const KNOWN_DIVERGENCE: &[Row] = &[];

const AGENT_DROPS: &[&str] = &["storage_path"];

#[tokio::test]
async fn a_cli_and_an_mcp_whoami_agree_with_no_session() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;

    let out = snob(tmp.path(), Some(&instagram), &["whoami", "--json"]);
    assert_eq!(exit_token(&out), "no_session");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let answer = client.call("snob_whoami", serde_json::json!({})).await;
    assert_eq!(answer["isError"], false, "{answer}");

    let envelope = told_as_a_failure(&out, &answer["structuredContent"]);
    assert_eq!(envelope["error"]["code"], "no_session", "{envelope}");
    assert_eq!(
        answer["structuredContent"]["exit"], "no_session",
        "{answer}"
    );
}

async fn whoami_agrees(
    root: &Path,
    instagram: &MockServer,
    client: &mut McpClient,
    offline: bool,
) -> Value {
    let (args, arguments): (&[&str], _) = if offline {
        (
            &["whoami", "--offline", "--json"],
            serde_json::json!({ "offline": true }),
        )
    } else {
        (&["whoami", "--json"], serde_json::json!({}))
    };
    let (cli, exit, answer) =
        crate::status::settled(root, instagram, args, client, "snob_whoami", arguments).await;
    assert_eq!(answer["isError"], false, "{answer}");
    agree(
        "snob_whoami",
        &cli,
        exit,
        AGENT_DROPS,
        &answer["structuredContent"],
    );
    cli
}

#[tokio::test]
async fn a_cli_and_an_mcp_whoami_agree_signed_in_in_a_cooldown_and_signed_out_here() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let live = whoami_agrees(tmp.path(), &instagram, &mut client, false).await;
    assert_eq!(live["alive"], true, "{live}");
    let stored = whoami_agrees(tmp.path(), &instagram, &mut client, true).await;
    assert_eq!(stored["not_checked"], "offline", "{stored}");

    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    snob_engine::session::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();
    let held = whoami_agrees(tmp.path(), &instagram, &mut client, false).await;
    assert_eq!(held["not_checked"], "cooldown", "{held}");

    paths.sign_out().unwrap();
    let out = snob(tmp.path(), Some(&instagram), &["whoami", "--json"]);
    assert_eq!(exit_token(&out), "no_session");
    let answer = client.call("snob_whoami", serde_json::json!({})).await;
    let gone = &answer["structuredContent"];
    assert_eq!(gone["not_checked"], "signed_out", "{gone}");
    let envelope = told_as_a_failure(&out, gone);
    assert_eq!(envelope["error"]["code"], "no_session", "{envelope}");
}
