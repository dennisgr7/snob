//! One failure, said as the command line's error object and as an agent's error.

use serde_json::{Value, json};
use wiremock::matchers::{method, path as url_path, query_param};
use wiremock::{Mock, ResponseTemplate};

use crate::client::{McpClient, Row, exit_token, fake_instagram, log_in, snob, stderr};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// The command's error object, the last line of its standard error.
pub(crate) fn printed(out: &std::process::Output) -> Value {
    let said = stderr(out);
    let last = said.trim().lines().last().unwrap_or_default();
    serde_json::from_str(last).unwrap_or_else(|e| panic!("no error object ({e}): {said}"))
}

/// Requires the agent's error to carry the command's reason, outcome,
/// message and moments: its `code` is the reason, else the outcome, its
/// message the command's made printable, and a key the command prints as
/// `null` is one the agent is not handed.
pub(crate) fn one_reading(what: &str, cli: &Value, agent: &Value) {
    let error = &cli["error"];
    let told = &agent["structuredContent"];
    assert_eq!(agent["isError"], true, "{what}: {agent}");
    assert_eq!(told["exit"], error["code"], "{what}: {cli} / {told}");
    let code = match &error["reason"] {
        Value::Null => &error["code"],
        reason => reason,
    };
    assert_eq!(&told["error"]["code"], code, "{what}: {cli} / {told}");
    let message = error["message"].as_str().unwrap_or_default();
    assert_eq!(
        told["error"]["message"],
        snob_core::model::printable(message),
        "{what}: {cli} / {told}"
    );
    for key in ["reason", "url", "cooldown_until", "retry_at"] {
        assert_eq!(
            told["error"].get(key).unwrap_or(&Value::Null),
            &error[key],
            "{what}: {key}: {cli} / {told}"
        );
    }
}

/// A reason a refusal carries (`nothing_stored`), one the engine reads off
/// what Instagram said (`no_such_account`) and none (no session) come out
/// of each front as the one reading of the error.
#[tokio::test]
async fn the_cli_and_mcp_take_one_reason_from_one_error() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "--offline", "--format", "json"],
    );
    assert_eq!(exit_token(&out), "no_session", "{}", stderr(&out));
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = client
        .call(
            "snob_list",
            json!({ "list": "followers", "mode": "stored" }),
        )
        .await;
    one_reading("no session", &printed(&out), &agent);
    drop(client);

    log_in(tmp.path(), &instagram);
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "ghost"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":{"user":null}}"#))
        .with_priority(1)
        .mount(&instagram)
        .await;

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    for (what, args, tool, arguments, reason) in [
        (
            "nothing stored",
            &["followers", "--offline", "--format", "json"][..],
            "snob_list",
            json!({ "list": "followers", "mode": "stored" }),
            "nothing_stored",
        ),
        (
            "no such account",
            &["profile", "ghost", "--format", "json", "--no-interactive"][..],
            "snob_profile",
            json!({ "account": "ghost" }),
            "no_such_account",
        ),
    ] {
        let out = snob(tmp.path(), Some(&instagram), args);
        let cli = printed(&out);
        assert_eq!(cli["error"]["reason"], reason, "{what}: {cli}");
        let agent = client.call(tool, arguments).await;
        one_reading(what, &cli, &agent);
    }
}

/// A name the viewer is shown no profile at, read through the browser, is
/// looked at as anybody signed out is shown it: an account shown there
/// blocks the viewer, and a name shown to nobody is no account. Each front
/// says so, as the one reading of the error.
#[tokio::test]
async fn an_account_that_blocks_the_viewer_is_said_to_on_both_fronts() {
    use snob_fake_ig::world::{self as ig, World};

    use crate::client::SESSIONID;
    use crate::posts::{a_browser_starts, through_the_browser};

    if !a_browser_starts() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let world = World::new();
    world.blocks_the_viewer(ig::SOMEONE);
    let instagram = world.serve_web().await;
    let login = through_the_browser(
        tmp.path(),
        &instagram,
        &["login", "--paste"],
        Some(&format!(
            "{SESSIONID}
"
        )),
    );
    assert!(login.status.success(), "{}", stderr(&login));
    let (root, base) = (tmp.path().to_str().unwrap(), instagram.uri());
    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &[
            "--sandbox-root",
            root,
            "--ig-base-url",
            &base,
            "--through-the-browser",
        ],
    )
    .await;
    for (name, reason) in [
        ("someone", "blocks_viewer"),
        ("nobody.at.all", "no_such_account"),
    ] {
        let out = through_the_browser(
            tmp.path(),
            &instagram,
            &["profile", name, "--format", "json", "--no-interactive"],
            None,
        );
        let cli = printed(&out);
        assert_eq!(cli["error"]["reason"], reason, "{name}: {cli}");
        let agent = client
            .call("snob_profile", json!({ "account": name }))
            .await;
        one_reading(name, &cli, &agent);
    }
}
