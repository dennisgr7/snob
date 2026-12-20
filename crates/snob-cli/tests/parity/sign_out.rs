use std::path::Path;

use serde_json::{Value, json};
use wiremock::MockServer;

use crate::client::{McpClient, PK, Row, exit_token, fake_instagram, log_in, snob, stderr, stdout};

pub const DIFFERS: &[Row] = &[Row {
    tool: "snob_purge",
    at: "/removes",
    why: "the command line lists the paths it is about to delete before it says Done; an \
          agent is handed no path, so it is told the last line alone",
}];

pub const KNOWN_DIVERGENCE: &[Row] = &[];

async fn confirmed(client: &mut McpClient, tool: &str, arguments: Value) -> Value {
    let asking = client.call(tool, arguments.clone()).await;
    let told = &asking["structuredContent"];
    assert_eq!(told["status"], "confirmation_required", "{asking}");
    let mut yes = arguments;
    yes["confirmation"] = told["confirmation"].clone();
    client.call(tool, yes).await
}

fn said_alike(by_hand: &Path, out: &std::process::Output, by_agent: &Path, answer: &Value) {
    assert_eq!(exit_token(out), "ok", "{}", stderr(out));
    assert_eq!(answer["isError"], false, "{answer}");
    let told = &answer["structuredContent"];
    assert_eq!(told["text"], json!(stdout(out).trim_end()), "{answer}");
    assert_eq!(
        told["had_session"],
        json!(stdout(out).starts_with("Session deleted.")),
        "{answer}"
    );
    assert_eq!(told["jobs_stopped"], 0, "{answer}");
    for root in [by_hand, by_agent] {
        let account = snob_engine::local::paths::AppPaths::rooted_at(root).account(PK);
        assert!(!account.session_file().exists(), "{}", root.display());
    }
}

async fn two_signed_in() -> (tempfile::TempDir, tempfile::TempDir, MockServer) {
    let instagram = fake_instagram(3, 2).await;
    let (by_hand, by_agent) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    log_in(by_hand.path(), &instagram);
    log_in(by_agent.path(), &instagram);
    (by_hand, by_agent, instagram)
}

#[tokio::test]
async fn a_sign_out_is_said_alike_on_both_fronts() {
    let (by_hand, by_agent, instagram) = two_signed_in().await;
    let mut client = McpClient::start(by_agent.path(), &instagram, &["--any-account"]).await;

    let out = snob(by_hand.path(), Some(&instagram), &["logout"]);
    let answer = confirmed(&mut client, "snob_logout", json!({ "account": "me" })).await;
    said_alike(by_hand.path(), &out, by_agent.path(), &answer);

    log_in(by_hand.path(), &instagram);
    log_in(by_agent.path(), &instagram);
    let out = snob(by_hand.path(), Some(&instagram), &["logout", "--all"]);
    let answer = confirmed(&mut client, "snob_logout_all", json!({})).await;
    said_alike(by_hand.path(), &out, by_agent.path(), &answer);

    let out = snob(by_hand.path(), Some(&instagram), &["logout", "--all"]);
    let answer = confirmed(&mut client, "snob_logout_all", json!({})).await;
    said_alike(by_hand.path(), &out, by_agent.path(), &answer);
    assert_eq!(
        answer["structuredContent"]["text"],
        "There was no session stored."
    );
}

#[tokio::test]
async fn a_purge_ends_alike_on_both_fronts() {
    let (by_hand, by_agent, instagram) = two_signed_in().await;
    let mut client = McpClient::start(by_agent.path(), &instagram, &["--any-account"]).await;

    for again in [false, true] {
        let out = snob(by_hand.path(), Some(&instagram), &["purge", "--yes"]);
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = if again {
            client.call("snob_purge", json!({})).await
        } else {
            confirmed(&mut client, "snob_purge", json!({})).await
        };
        assert_eq!(answer["isError"], false, "{answer}");
        let printed = stdout(&out);
        let last = printed.trim_end().lines().last().unwrap_or_default();
        let told = &answer["structuredContent"];
        assert_eq!(told["text"], json!(last), "{printed}");
        assert_eq!(told["removed"], json!(!again), "{answer}");
        assert!(told.get("removes").is_none(), "no path: {answer}");
        for root in [by_hand.path(), by_agent.path()] {
            let account = snob_engine::local::paths::AppPaths::rooted_at(root).account(PK);
            assert!(!account.session_file().exists(), "{}", root.display());
        }
    }
}
