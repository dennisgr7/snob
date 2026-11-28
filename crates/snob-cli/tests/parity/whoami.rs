//! `whoami` and `snob_whoami`: no session, a session signed out here, a cooldown.

use crate::client::{McpClient, Row, agree, exit_token, fake_instagram, json, snob};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// With nothing stored, the command's document and the agent's are one, less
/// where the session file would be.
#[tokio::test]
async fn a_cli_and_an_mcp_whoami_agree_with_no_session() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;

    let out = snob(tmp.path(), Some(&instagram), &["whoami", "--json"]);
    assert_eq!(exit_token(&out), "no_session");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let answer = client.call("snob_whoami", serde_json::json!({})).await;
    assert_eq!(answer["isError"], false, "{answer}");

    agree(
        "snob_whoami",
        &json(&out),
        exit_token(&out),
        &["storage_path"],
        &answer["structuredContent"],
    );
}
