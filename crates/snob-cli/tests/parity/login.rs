use std::path::Path;

use serde_json::{Value, json};

use crate::client::{
    McpClient, PK, Row, SESSIONID, exit_token, fake_instagram, json as printed, snob, snob_with,
    stderr, stdout,
};

pub const DIFFERS: &[Row] = &[
    Row {
        tool: "snob_login",
        at: "/status",
        why: "the command waits for the person as long as they take; a call is bounded by \
              its client, so it answers that it is still waiting and is called again",
    },
    Row {
        tool: "snob_login",
        at: "/text",
        why: "the command names the file a session is kept in where no keyring answers; an \
              agent is handed no path, so its sentence stops at one",
    },
];

pub const KNOWN_DIVERGENCE: &[Row] = &[];

const SIGNS_IN: (&str, &str) = ("SNOB_TEST_LOGIN", SESSIONID);

fn signed_in(root: &Path) -> bool {
    snob_engine::local::paths::AppPaths::rooted_at(root)
        .account(PK)
        .session_file()
        .exists()
}

fn acts(root: &Path, instagram: &wiremock::MockServer) -> Vec<Value> {
    let out = snob(root, Some(instagram), &["status", "--agents", "--json"]);
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    printed(&out)["agents"]["acts"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

#[tokio::test]
async fn a_sign_in_ends_alike_on_both_fronts() {
    let instagram = fake_instagram(3, 2).await;
    let (by_hand, by_agent) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());

    let out = snob_with(
        by_hand.path(),
        Some(&instagram),
        &[SIGNS_IN],
        &["login", "--remote"],
    );
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    assert!(signed_in(by_hand.path()));

    let mut client = McpClient::start_in(by_agent.path(), &instagram, &[], &[SIGNS_IN]).await;
    let answer = client.call("snob_login", json!({})).await;
    assert_eq!(answer["isError"], false, "{answer}");
    let told = &answer["structuredContent"];
    assert_eq!(told["account"], json!({ "pk": 42, "username": "me" }));
    assert_eq!(told["check"], "confirmed", "{answer}");
    assert_eq!(told["accounts"], 1, "{answer}");
    assert_eq!(told["previous"], Value::Null, "{answer}");
    assert!(signed_in(by_agent.path()));
    let said = |text: &str| text.split(" in the file ").next().unwrap().to_string();
    let text = told["text"].as_str().unwrap();
    assert_eq!(said(text), said(&stdout(&out)), "{answer}");
    assert_eq!(said(text), "Session stored for @me");
    assert!(text.ends_with(" in the file <path>"), "{answer}");
    let whole = answer.to_string();
    assert!(
        !whole.contains(SESSIONID) && !whole.contains("http"),
        "{whole}"
    );

    let recorded = acts(by_agent.path(), &instagram);
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert_eq!(recorded[0]["action"], "login");
    assert_eq!(recorded[0]["via"], "person");
    assert_eq!(recorded[0]["write"], false);
    assert!(
        acts(by_hand.path(), &instagram).is_empty(),
        "a person's own"
    );

    let out = snob_with(
        by_hand.path(),
        Some(&instagram),
        &[SIGNS_IN],
        &["login", "--remote", "--account", "me"],
    );
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let asking = client.call("snob_login", json!({ "account": "me" })).await;
    let asked = &asking["structuredContent"];
    assert_eq!(asked["status"], "confirmation_required", "{asking}");
    assert!(
        asked["question"].as_str().unwrap().contains("@me"),
        "{asking}"
    );
    let answer = client
        .call(
            "snob_login",
            json!({ "account": "me", "confirmation": asked["confirmation"] }),
        )
        .await;
    assert_eq!(answer["isError"], false, "{answer}");
    assert_eq!(
        said(answer["structuredContent"]["text"].as_str().unwrap()),
        said(&stdout(&out)),
        "{answer}"
    );
    let recorded = acts(by_agent.path(), &instagram);
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert_eq!(recorded[1]["via"], "chat");
}

#[tokio::test]
async fn a_call_stops_waiting_and_the_next_is_told_how_it_ended() {
    let instagram = fake_instagram(3, 2).await;
    let root = tempfile::tempdir().unwrap();
    let slowly = [SIGNS_IN, ("SNOB_TEST_LOGIN_AFTER_MS", "2000")];
    let mut client = McpClient::start_in(root.path(), &instagram, &[], &slowly).await;

    let waiting = client
        .call("snob_login", json!({ "wait_seconds": 0 }))
        .await;
    assert_eq!(waiting["isError"], false, "{waiting}");
    let told = &waiting["structuredContent"];
    assert_eq!(told["status"], "waiting", "{waiting}");
    assert_eq!(told["where"], "window", "{waiting}");
    assert!(!signed_in(root.path()));

    let ended = client.call("snob_login", json!({})).await;
    assert_eq!(ended["isError"], false, "{ended}");
    assert_eq!(ended["structuredContent"]["account"]["pk"], 42, "{ended}");
    assert!(signed_in(root.path()));
    assert_eq!(acts(root.path(), &instagram).len(), 1, "one sign-in");
}

#[tokio::test]
async fn nobody_signing_in_stores_nothing() {
    let instagram = fake_instagram(3, 2).await;
    let (by_hand, by_agent) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let closed = [("SNOB_TEST_LOGIN", "closed")];

    let out = snob_with(
        by_hand.path(),
        Some(&instagram),
        &closed,
        &["login", "--remote"],
    );
    assert_eq!(exit_token(&out), "error", "{}", stderr(&out));
    let mut client = McpClient::start_in(by_agent.path(), &instagram, &[], &closed).await;
    let answer = client.call("snob_login", json!({})).await;
    assert_eq!(answer["isError"], true, "{answer}");
    assert_eq!(answer["structuredContent"]["exit"], "error", "{answer}");
    assert!(!signed_in(by_hand.path()) && !signed_in(by_agent.path()));

    for handed in ["password", "sessionid", "code"] {
        let refused = client.call("snob_login", json!({ handed: "x" })).await;
        assert_eq!(
            refused["structuredContent"]["error"]["code"], "invalid_arguments",
            "{refused}"
        );
    }
    let unknown = client
        .call("snob_login", json!({ "account": "nobody" }))
        .await;
    assert_eq!(unknown["isError"], true, "{unknown}");
    assert!(!signed_in(by_agent.path()));
}
