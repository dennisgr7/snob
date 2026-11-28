//! `profile`, against `snob_profile`.

use crate::client::{McpClient, Row, agree, fake_instagram, log_in};
use crate::media::{handed, printed, with_a_stranger, with_highlights, with_stories};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[Row {
    tool: "snob_profile",
    at: "/read_at",
    why: "the moment each front read the profile, one run after the other",
}];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// The account's own profile, with its highlights and its stories up, is one
/// document on both fronts.
#[tokio::test]
async fn the_own_profile_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_highlights(&instagram).await;
    with_stories(&instagram).await;
    log_in(tmp.path(), &instagram);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["profile", "--format", "json", "--no-interactive"],
    );
    assert_eq!(cli["username"], "me", "{cli}");
    assert_eq!(cli["highlights"].as_array().map(Vec::len), Some(2), "{cli}");
    assert_eq!(cli["stories_up"], 2, "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(&mut client, "snob_profile", serde_json::json!({})).await;

    agree("snob_profile", &cli, exit, &[], &agent);
}

/// A private account the viewer does not follow is the same document kept
/// back on both fronts.
#[tokio::test]
async fn a_profile_kept_back_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_stranger(&instagram).await;
    log_in(tmp.path(), &instagram);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "profile",
            "stranger",
            "--format",
            "json",
            "--no-interactive",
        ],
    );
    assert_eq!(cli["hidden"], true, "{cli}");
    assert!(cli["highlights"].is_null(), "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(
        &mut client,
        "snob_profile",
        serde_json::json!({ "account": "stranger" }),
    )
    .await;

    agree("snob_profile", &cli, exit, &[], &agent);
}
