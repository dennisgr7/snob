//! `profile`, against `snob_profile`: one use case, `api::content::Profile`.

use serde_json::Value;

use crate::client::{
    McpClient, PK, Row, agree, exit_token, fake_instagram, log_in, snob, stderr, stdout,
};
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

/// In a cooldown a profile is refused on both fronts before anything is
/// sent, as the one error: its outcome, its words and when the cooldown
/// lifts. The app's read is held to the same in the engine
/// (`api::content::profile`'s test of the same name).
#[tokio::test]
async fn in_a_cooldown_a_profile_read_sends_nothing_on_every_front() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_stranger(&instagram).await;
    log_in(tmp.path(), &instagram);
    let paths = snob_engine::runtime::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    snob_engine::runtime::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();
    let sent = instagram.received_requests().await.unwrap().len();
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    for (args, arguments) in [
        (
            &["profile", "--format", "json", "--no-interactive"][..],
            serde_json::json!({}),
        ),
        (
            &[
                "profile",
                "stranger",
                "--format",
                "json",
                "--no-interactive",
            ][..],
            serde_json::json!({ "account": "stranger" }),
        ),
    ] {
        let out = snob(tmp.path(), Some(&instagram), args);
        assert_eq!(
            exit_token(&out),
            "rate_limited",
            "{args:?}: {}",
            stderr(&out)
        );
        assert_eq!(stdout(&out), "", "{args:?}");
        let said = stderr(&out);
        let printed: Value = serde_json::from_str(said.trim().lines().last().unwrap_or_default())
            .unwrap_or_else(|e| panic!("no error object ({e}): {said}"));
        let error = &printed["error"];
        assert!(
            error["message"]
                .as_str()
                .is_some_and(|message| message.ends_with("no request can be made")),
            "{printed}"
        );

        let answer = client.call("snob_profile", arguments.clone()).await;
        assert_eq!(answer["isError"], true, "{arguments}: {answer}");
        let told = &answer["structuredContent"];
        assert_eq!(told["exit"], "rate_limited", "{told}");
        assert_eq!(told["error"]["code"], "rate_limited", "{told}");
        assert_eq!(
            told["error"]["message"],
            snob_core::model::printable(error["message"].as_str().unwrap()),
            "{told}"
        );
        assert_eq!(
            told["error"]["cooldown_until"], error["cooldown_until"],
            "{told}"
        );
    }
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        sent,
        "nothing was sent in the cooldown"
    );
}
