//! `status`, `account list` and `account use`, against their tools.
//!
//! Also [`settled`], how every file compares a document read off the clock.

use std::path::Path;

use serde_json::{Value, json};
use wiremock::MockServer;

use crate::client::{
    McpClient, PK, Row, agree, exit_token, fake_instagram, json, log_in, snob, stdout,
};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// The command run on both sides of the tool's call, until the two runs
/// agree but for the clock: a document that says when the budget frees or
/// when a session was checked moves with it, and on a loaded machine a run
/// takes longer than a second. A moment that moved by at most [`DRIFT`]
/// between the two runs ([`moments_apart`]) is null in the command's
/// document and in the tool's `structuredContent`; anything else that moved
/// runs all three again. The command's document, its exit and the tool's
/// answer.
pub async fn settled(
    root: &Path,
    instagram: &MockServer,
    args: &[&str],
    client: &mut McpClient,
    tool: &str,
    arguments: Value,
) -> (Value, &'static str, Value) {
    for _ in 0..5 {
        let before = snob(root, Some(instagram), args);
        let mut answer = client.call(tool, arguments.clone()).await;
        let after = snob(root, Some(instagram), args);
        if before.status.code() != after.status.code() {
            continue;
        }
        let (mut early, mut late) = (json(&before), json(&after));
        let Some(moved) = moments_apart(&early, &late) else {
            continue;
        };
        for pointer in moved {
            for side in [&mut early, &mut late, &mut answer["structuredContent"]] {
                if let Some(moment) = side.pointer_mut(&pointer) {
                    *moment = Value::Null;
                }
            }
        }
        if early == late {
            return (late, exit_token(&after), answer);
        }
    }
    panic!("{args:?} never printed the same twice in a row, but for the clock");
}

/// How far, in seconds, a moment may move between two runs of one command
/// and still be the clock.
const DRIFT: i64 = 120;

/// The pointers at which `early` and `late` hold moments the clock moved
/// (a key `at`, `until` or ending in `_at`, or under `eta_seconds`, with
/// integers at most [`DRIFT`] apart, as seconds or milliseconds), or `None`
/// when anything else differs.
fn moments_apart(early: &Value, late: &Value) -> Option<Vec<String>> {
    fn walk(early: &Value, late: &Value, at: &str, moved: &mut Vec<String>) -> bool {
        match (early, late) {
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter().all(|(key, value)| {
                        b.get(key)
                            .is_some_and(|other| walk(value, other, &format!("{at}/{key}"), moved))
                    })
            }
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .enumerate()
                        .all(|(n, (x, y))| walk(x, y, &format!("{at}/{n}"), moved))
            }
            (Value::Number(a), Value::Number(b)) if a != b => {
                let key = at.rsplit('/').next().unwrap_or_default();
                let a_moment = key == "at"
                    || key == "until"
                    || key.ends_with("_at")
                    || key == "eta_seconds"
                    || at.contains("/eta_seconds/");
                let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) else {
                    return false;
                };
                let apart = (x - y).abs();
                let near = apart <= DRIFT || (x > 1_000_000_000_000 && apart <= DRIFT * 1_000);
                if a_moment && near {
                    moved.push(at.to_owned());
                    true
                } else {
                    false
                }
            }
            _ => early == late,
        }
    }
    let mut moved = Vec::new();
    walk(early, late, "", &mut moved).then_some(moved)
}

async fn status_agrees(root: &Path, instagram: &MockServer, client: &mut McpClient) -> Value {
    let (cli, exit, answer) = settled(
        root,
        instagram,
        &["status", "--json"],
        client,
        "snob_status",
        json!({}),
    )
    .await;
    assert_eq!(answer["isError"], false, "{answer}");
    agree("snob_status", &cli, exit, &[], &answer["structuredContent"]);
    cli
}

/// `status --json` and `snob_status` are one document with nobody signed
/// in, signed in, in a cooldown and signed out here, the exit beside it
/// when it is not `ok`.
#[tokio::test]
async fn a_cli_and_an_mcp_status_agree_in_every_state() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let nobody = status_agrees(tmp.path(), &instagram, &mut client).await;
    assert_eq!(nobody["error"]["code"], "no_session", "{nobody}");

    log_in(tmp.path(), &instagram);
    let out = snob(tmp.path(), Some(&instagram), &["followers"]);
    assert_eq!(exit_token(&out), "ok");
    let signed_in = status_agrees(tmp.path(), &instagram, &mut client).await;
    assert_eq!(signed_in["session"]["pk"], PK.get(), "{signed_in}");

    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    snob_engine::session::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();
    let held = status_agrees(tmp.path(), &instagram, &mut client).await;
    assert_eq!(held["cooldown"]["active"], true, "{held}");
    let (cli, exit, answer) = settled(
        tmp.path(),
        &instagram,
        &["status", "--budget", "--lists", "--json"],
        &mut client,
        "snob_status",
        json!({ "sections": ["lists", "budget"] }),
    )
    .await;
    agree("snob_status", &cli, exit, &[], &answer["structuredContent"]);
    assert_eq!(exit, "rate_limited", "a cooldown is said whatever is named");
    let named: Vec<&String> = cli.as_object().unwrap().keys().collect();
    assert_eq!(named, ["budget", "lists", "viewer"], "{cli}");

    paths.sign_out().unwrap();
    let signed_out = status_agrees(tmp.path(), &instagram, &mut client).await;
    assert_eq!(signed_out["error"]["code"], "no_session", "{signed_out}");
}

/// `account list --json` and `snob_accounts` are one document with nobody
/// signed in and with an account, and `account use` says in words what
/// `snob_account_use` hands back as its text, beside its document.
#[tokio::test]
async fn the_accounts_here_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut client = McpClient::start(tmp.path(), &instagram, &["--any-account"]).await;
    let listed = async |client: &mut McpClient| {
        let (cli, exit, answer) = settled(
            tmp.path(),
            &instagram,
            &["account", "list", "--json"],
            client,
            "snob_accounts",
            json!({}),
        )
        .await;
        assert_eq!(answer["isError"], false, "{answer}");
        agree(
            "snob_accounts",
            &cli,
            exit,
            &[],
            &answer["structuredContent"],
        );
        cli
    };
    assert_eq!(listed(&mut client).await["accounts"], json!([]));

    log_in(tmp.path(), &instagram);
    let some = listed(&mut client).await;
    assert_eq!(some["accounts"][0]["pk"], PK.get(), "{some}");

    let out = snob(tmp.path(), Some(&instagram), &["account", "use", "me"]);
    assert_eq!(exit_token(&out), "ok");
    let asking = client
        .call("snob_account_use", json!({ "account": "me" }))
        .await;
    let mut yes = json!({ "account": "me" });
    yes["confirmation"] = asking["structuredContent"]["confirmation"].clone();
    let answer = client.call("snob_account_use", yes).await;
    assert_eq!(answer["isError"], false, "{answer}");
    assert_eq!(
        answer["structuredContent"],
        json!({
            "text": stdout(&out).trim_end(),
            "active": { "pk": PK.get(), "username": "me" },
            "previous": null,
            "has_session": true,
        }),
        "{answer}"
    );
}

/// `snob_status` carries the updater's state, as `status --json` does when
/// no section is named: one document, `update` and all, with nobody signed
/// in and signed in, **a sandbox's told it never updates itself**.
#[tokio::test]
async fn snob_status_carries_update() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    for signed_in in [false, true] {
        if signed_in {
            log_in(tmp.path(), &instagram);
        }
        let cli = status_agrees(tmp.path(), &instagram, &mut client).await;
        let update = &cli["update"];
        assert!(update.is_object(), "{cli}");
        assert_eq!(update["enabled"], false, "{update}");
        assert_eq!(update["applies"], "never", "{update}");
        let named = snob(
            tmp.path(),
            Some(&instagram),
            &["status", "--budget", "--json"],
        );
        assert!(json(&named).get("update").is_none(), "a section named");
    }
}

/// [`settled`]'s rule: moments a few seconds apart are the clock, and any
/// other difference, a moment far apart included, is not.
#[test]
fn a_moment_the_clock_moved_is_told_apart_from_a_change() {
    let early = json!({
        "budget": { "day": { "free_at": 1_795_917_314, "left": 1980 } },
        "jobs": [{ "eta_seconds": { "least": 7 }, "progress": { "at": 1_795_917_314_000_i64 } }],
    });
    let late = json!({
        "budget": { "day": { "free_at": 1_795_917_316, "left": 1980 } },
        "jobs": [{ "eta_seconds": { "least": 5 }, "progress": { "at": 1_795_917_316_500_i64 } }],
    });
    assert_eq!(
        moments_apart(&early, &late),
        Some(vec![
            "/budget/day/free_at".to_owned(),
            "/jobs/0/eta_seconds/least".to_owned(),
            "/jobs/0/progress/at".to_owned(),
        ])
    );

    let mut counted = late.clone();
    counted["budget"]["day"]["left"] = json!(1979);
    assert_eq!(moments_apart(&early, &counted), None);
    let mut far = late;
    far["budget"]["day"]["free_at"] = json!(1_795_920_000);
    assert_eq!(moments_apart(&early, &far), None);
}
