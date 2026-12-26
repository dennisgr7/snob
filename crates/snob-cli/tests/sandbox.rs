#![cfg(feature = "testing")]

use std::path::Path;
use std::process::{Command, Output};

use snob_core::Pk;
use wiremock::matchers::{method, path as url_path, path_regex, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

mod common;

const SESSIONID: &str = "42%3Asandbox%3A17";

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

const PK: Pk = Pk::new(42);

fn command(root: &Path, instagram: Option<&MockServer>) -> Command {
    command_of(Path::new(env!("CARGO_BIN_EXE_snob")), root, instagram)
}

fn command_of(program: &Path, root: &Path, instagram: Option<&MockServer>) -> Command {
    let mut command = Command::new(program);
    command.arg("--sandbox-root").arg(root);
    if let Some(server) = instagram {
        command.arg("--ig-base-url").arg(server.uri());
    }
    command.env("NO_COLOR", "1");
    command.env("SNOB_FFMPEG", root.join("no-ffmpeg-here"));
    for inherited in [
        "SNOB_ACCOUNT",
        "SNOB_CSRFTOKEN",
        "SNOB_SIGNING_KEY",
        "SNOB_MCP_KEY",
        "SNOB_MCP_TOKEN",
        "SNOB_IGNORE_COOLDOWN",
        "SNOB_LOG",
        "SSH_CONNECTION",
        "SSH_CLIENT",
        "SSH_TTY",
        "SNOB_TEST_UPDATE_ORIGIN",
    ] {
        command.env_remove(inherited);
    }
    for recording in snob_engine::telemetry::setting::VARIABLES {
        command.env_remove(recording);
    }
    command
}

fn snob(root: &Path, instagram: Option<&MockServer>, args: &[&str]) -> Output {
    snob_with(root, instagram, &[], args)
}

fn snob_with(
    root: &Path,
    instagram: Option<&MockServer>,
    env: &[(&str, &str)],
    args: &[&str],
) -> Output {
    command(root, instagram)
        .args(args)
        .envs(env.iter().copied())
        .output()
        .expect("the binary runs")
}

fn snob_typing(root: &Path, instagram: &MockServer, args: &[&str], typed: &str) -> Output {
    use std::io::Write;

    let mut child = command(root, Some(instagram))
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the binary runs");
    child
        .stdin
        .as_mut()
        .expect("stdin was piped")
        .write_all(typed.as_bytes())
        .expect("the binary reads what it is given");
    child.wait_with_output().expect("the binary finishes")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_str(&stdout(output))
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}{}", stdout(output), stderr(output)))
}

fn failure(output: &Output) -> serde_json::Value {
    assert_eq!(
        stdout(output),
        "",
        "a failure prints nothing on standard output"
    );
    let said = stderr(output);
    let told: serde_json::Value = serde_json::from_str(said.trim())
        .unwrap_or_else(|e| panic!("not the error object alone ({e}): {said}"));
    assert_eq!(
        told["error"]["exit"],
        output.status.code().unwrap(),
        "{told}"
    );
    told
}

fn here(tmp: &tempfile::TempDir) -> std::path::PathBuf {
    let here = tmp.path().join("here");
    std::fs::create_dir(&here).unwrap();
    here
}

async fn fake_instagram(followers: u64, following: u64) -> MockServer {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/friendships/{PK}/following/")))
        .and(query_param("count", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"users":[]}"#))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/users/{PK}/info/")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"user":{"pk":42,"username":"me","full_name":"Me"}}"#),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"data":{{"user":{{"id":"{PK}","username":"me",
                "edge_followed_by":{{"count":{followers}}},
                "edge_follow":{{"count":{following}}}}}}}}}"#
        )))
        .mount(&server)
        .await;

    for (kind, count) in [("followers", followers), ("following", following)] {
        let users: Vec<String> = (0..count)
            .map(|n| format!(r#"{{"pk":{},"username":"user{n}"}}"#, 1_000 + n))
            .collect();
        Mock::given(method("GET"))
            .and(path_regex(format!(r"^/api/v1/friendships/\d+/{kind}/$")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(format!(r#"{{"users":[{}]}}"#, users.join(","))),
            )
            .mount(&server)
            .await;
    }

    server
}

fn log_in(root: &Path, instagram: &MockServer) {
    let out = paste(root, instagram, SESSIONID, &[]);
    assert!(
        out.status.success(),
        "the sandbox could not log in: {}{}",
        stdout(&out),
        stderr(&out)
    );
}

fn a_day_passes(root: &Path) {
    snob_engine::fixtures::shift_snapshot_times_at(&database(root), None, None, 90_000)
        .expect("the captures can be moved");
}

fn database(root: &Path) -> std::path::PathBuf {
    snob_engine::local::paths::AppPaths::rooted_at(root)
        .account(PK)
        .db_file()
}

fn configure(root: &Path, body: &str) {
    let dir = root.join("config");
    std::fs::create_dir_all(&dir).expect("the sandbox is writable");
    std::fs::write(dir.join("watch.toml"), body).expect("the sandbox is writable");
}

fn configure_webhook(root: &Path, receiver: &MockServer) {
    configure(
        root,
        &format!(
            "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"{}/webhook/snob\"\n",
            receiver.uri()
        ),
    );
}

async fn receiver(status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(url_path("/webhook/snob"))
        .respond_with(ResponseTemplate::new(status))
        .mount(&server)
        .await;
    server
}

async fn posted(server: &MockServer) -> Vec<Request> {
    server.received_requests().await.unwrap_or_default()
}

#[tokio::test]
async fn a_sandbox_run_keeps_its_session_in_the_sandbox() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);

    let stored = snob_engine::local::paths::AppPaths::rooted_at(tmp.path())
        .account(PK)
        .session_file();
    assert!(
        stored.is_file(),
        "the session has to land in the sandbox, not in the keyring"
    );

    let out = snob(tmp.path(), Some(&instagram), &["whoami", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["pk"], PK.get(), "{said}");
    assert_eq!(
        said["storage"], "file",
        "a sandbox run must not reach the operating system's store: {said}"
    );
    assert_eq!(
        said["storage_path"].as_str().map(std::path::Path::new),
        Some(stored.as_path()),
        "and it says where, which is the line somebody checks: {said}"
    );
}

#[tokio::test]
async fn a_push_back_names_its_endpoint_and_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "busy"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("Retry-After", "30")
                .set_body_string(r#"{"message":"Please wait a few minutes","status":"fail"}"#),
        )
        .with_priority(1)
        .mount(&instagram)
        .await;

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["profile", "busy", "--no-interactive"],
    );
    let said = stderr(&out);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("Instagram pushed back"), "{said}");
    assert!(said.contains("/api/v1/users/web_profile_info/"), "{said}");
    assert!(said.contains("429"), "{said}");
    assert!(said.contains("retry_after=\"30\""), "{said}");
    assert!(said.contains("Please wait a few minutes"), "{said}");
    assert!(
        !said.contains("username=busy"),
        "only the path, as the query can carry a name: {said}"
    );
}

#[tokio::test]
async fn a_push_back_in_json_ends_with_the_error_object() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "busy"))
        .respond_with(
            ResponseTemplate::new(429)
                .set_body_string(r#"{"message":"Please wait a few minutes","status":"fail"}"#),
        )
        .with_priority(1)
        .mount(&instagram)
        .await;

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["profile", "busy", "--format", "json"],
    );
    let said = stderr(&out);
    assert_eq!(out.status.code(), Some(5), "{said}");
    assert!(said.contains("Instagram pushed back"), "{said}");
    let last = said
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    let told: serde_json::Value =
        serde_json::from_str(last).expect("the last line of standard error is the error object");
    assert_eq!(told["error"]["code"], "rate_limited", "{said}");
    assert_eq!(told["error"]["exit"], 5, "{said}");
    assert_eq!(
        stdout(&out),
        "",
        "nothing on standard output to mistake for a result"
    );
}

#[tokio::test]
async fn logging_the_same_account_in_again_does_not_ask_its_name() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let asked = |requests: Vec<Request>| {
        requests
            .iter()
            .filter(|r| r.url.path() == format!("/api/v1/users/{PK}/info/"))
            .count()
    };

    log_in(tmp.path(), &instagram);
    let first = asked(instagram.received_requests().await.unwrap());
    assert_eq!(first, 1, "the first login learns the name");

    log_in(tmp.path(), &instagram);
    let second = asked(instagram.received_requests().await.unwrap());
    assert_eq!(second, first, "the second one already knew it");

    let out = snob(tmp.path(), Some(&instagram), &["whoami", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["username"], "me", "{said}");
}

#[tokio::test]
async fn the_probe_answers_for_a_machine_that_would_work() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let n8n = receiver(200).await;
    log_in(tmp.path(), &instagram);
    configure_webhook(tmp.path(), &n8n);

    let out = snob(tmp.path(), Some(&instagram), &["watch", "check", "--json"]);
    let said = json(&out);
    assert!(
        out.status.success(),
        "a machine that would run is not a failure: {said}\n{}",
        stderr(&out)
    );

    let checks = said["checks"].as_array().expect("there are checks");
    for what in ["schedule", "session", "account", "webhook"] {
        assert!(
            checks.iter().any(|c| c["what"] == what),
            "nothing checked the {what}: {said}"
        );
    }

    let sent = posted(&n8n).await;
    assert_eq!(sent.len(), 1, "the probe posts exactly one preflight");
    let body: serde_json::Value = serde_json::from_slice(&sent[0].body).expect("the body is JSON");
    assert_eq!(body["event"], "watch.preflight", "{body}");
    assert_eq!(body["schema"], 1, "{body}");
    assert!(body["run"]["id"].as_str().is_some(), "{body}");
    assert!(body["run"]["at"].as_i64().is_some(), "{body}");
}

#[tokio::test]
async fn a_change_reaches_the_receiver_signed_and_only_once() {
    let tmp = tempfile::tempdir().unwrap();
    let n8n = receiver(200).await;
    let first = fake_instagram(3, 2).await;
    log_in(tmp.path(), &first);
    configure_webhook(tmp.path(), &n8n);

    let out = snob(tmp.path(), Some(&first), &["watch", "once"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        posted(&n8n).await.is_empty(),
        "the first run lays a baseline and has nothing to report"
    );

    a_day_passes(tmp.path());
    let second = fake_instagram(2, 2).await;
    let key = "a-shared-secret-of-at-least-32-characters";
    let out = snob(
        tmp.path(),
        Some(&second),
        &["watch", "once", "--sign-with", key],
    );
    assert!(out.status.success(), "{}", stderr(&out));

    let sent = posted(&n8n).await;
    assert_eq!(sent.len(), 1, "a change is reported once");
    let signature = sent[0]
        .headers
        .get("x-snob-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    assert_eq!(
        signature,
        snob_core::watch::sign::sign(
            std::str::from_utf8(&sent[0].body).expect("the body is text"),
            &snob_core::secret::Secret::new(key)
        ),
        "the signature is the HMAC of the bytes sent"
    );
    assert!(signature.starts_with("sha256="), "{signature}");
    let body: serde_json::Value = serde_json::from_slice(&sent[0].body).expect("the body is JSON");
    assert_eq!(body["event"], "watch.changes", "{body}");
    assert_eq!(body["counts"]["followers_lost"], 1, "{body}");
    assert_eq!(
        sent[0]
            .headers
            .get("x-snob-event")
            .map(|v| v.to_str().unwrap_or_default()),
        Some("watch.changes"),
        "the header has to agree with the body"
    );
    assert!(
        sent[0].headers.contains_key("x-snob-delivery"),
        "delivery is at-least-once, so a receiver needs the id to deduplicate on"
    );

    let out = snob(tmp.path(), Some(&second), &["watch", "once"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        posted(&n8n).await.len(),
        1,
        "nothing changed, so nothing is sent"
    );
}

#[tokio::test]
async fn an_empty_signing_key_reports_unsigned_and_a_short_one_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let n8n = receiver(200).await;
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure_webhook(tmp.path(), &n8n);

    let out = snob_with(
        tmp.path(),
        Some(&instagram),
        &[("SNOB_SIGNING_KEY", "")],
        &["watch", "check", "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let sent = posted(&n8n).await;
    assert_eq!(sent.len(), 1, "the probe posts its preflight");
    assert!(
        !sent[0].headers.contains_key("x-snob-signature"),
        "no key, no signature"
    );

    let out = snob_with(
        tmp.path(),
        Some(&instagram),
        &[("SNOB_SIGNING_KEY", "short")],
        &["watch", "check"],
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("at least 32 characters"),
        "{}",
        stderr(&out)
    );
}

#[tokio::test]
async fn changes_between_two_captures_name_who_left_and_who_was_renamed() {
    let tmp = tempfile::tempdir().unwrap();
    let first = fake_instagram(3, 2).await;
    log_in(tmp.path(), &first);
    let out = snob(tmp.path(), Some(&first), &["followers", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    a_day_passes(tmp.path());

    let second = fake_instagram(2, 2).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"users":[{"pk":1000,"username":"renamed0"},{"pk":1001,"username":"user1"}]}"#,
        ))
        .with_priority(1)
        .mount(&second)
        .await;
    let out = snob(
        tmp.path(),
        Some(&second),
        &["followers", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));

    let out = snob(tmp.path(), None, &["snapshots", "--list", "followers"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let listed = json(&out);
    assert_eq!(listed.as_array().map(Vec::len), Some(2), "{listed}");
    assert_eq!(listed[0]["accounts"], 2, "newest first: {listed}");

    let out = snob(tmp.path(), None, &["changes", "--list", "followers"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let changes = json(&out);
    let list = &changes["lists"][0];
    assert_eq!(list["list"], "followers", "{changes}");
    assert_eq!(
        list["gained"].as_array().map(Vec::len),
        Some(0),
        "{changes}"
    );
    assert_eq!(list["lost"][0]["username"], "user2", "{changes}");
    assert_eq!(list["renamed"][0]["from"], "user0", "{changes}");
    assert_eq!(list["renamed"][0]["to"], "renamed0", "{changes}");
    assert!(
        stderr(&out).contains("0 gained, 1 lost, 1 renamed"),
        "{}",
        stderr(&out)
    );

    for (flag, at, missing) in [
        ("--from", 0, "no whole capture newer than"),
        ("--to", 1, "no whole capture older than"),
    ] {
        let id = listed[at]["id"].to_string();
        let out = snob(
            tmp.path(),
            None,
            &["changes", flag, &id, "--format", "json"],
        );
        assert!(out.status.success(), "{}", stderr(&out));
        assert_eq!(json(&out)["lists"][0]["from"], serde_json::Value::Null);
        assert!(stderr(&out).contains(missing), "{flag}: {}", stderr(&out));
    }

    let out = snob(
        tmp.path(),
        None,
        &["changes", "--from", "99", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("no_such_snapshot"),
        "{}",
        stderr(&out)
    );
}

#[tokio::test]
async fn a_report_a_receiver_refused_is_owed_to_its_own_address_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let down = receiver(500).await;
    let first = fake_instagram(3, 2).await;
    log_in(tmp.path(), &first);
    configure_webhook(tmp.path(), &down);

    snob(tmp.path(), Some(&first), &["watch", "once"]);
    a_day_passes(tmp.path());
    let second = fake_instagram(2, 2).await;
    let out = snob(tmp.path(), Some(&second), &["watch", "once"]);
    assert_eq!(
        out.status.code(),
        Some(1),
        "a report left undelivered is not a 0: {}",
        stderr(&out)
    );
    assert!(
        stderr(&out).contains("did not reach the webhook"),
        "{}",
        stderr(&out)
    );
    let refused = posted(&down).await;
    assert_eq!(refused.len(), 1, "it was tried once and queued");

    let said = json(&snob(tmp.path(), None, &["watch", "status", "--json"]));
    assert_eq!(
        said["deliveries"]["waiting"], 1,
        "what is owed is what a run could post: {said}"
    );
    assert_eq!(
        said["deliveries"]["elsewhere"], 0,
        "and it is addressed here: {said}"
    );
    assert!(
        said.get("pending_deliveries").is_none(),
        "the queue is told once, under `deliveries`: {said}"
    );

    let up = MockServer::start().await;
    drop(down);
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&up)
        .await;
    configure_webhook(tmp.path(), &up);

    let said = json(&snob(tmp.path(), None, &["watch", "status", "--json"]));
    assert_eq!(
        said["deliveries"]["elsewhere"], 1,
        "a report made for one address is not owed to another: {said}"
    );
    assert_eq!(said["deliveries"]["waiting"], 0, "{said}");
    assert!(
        posted(&up).await.is_empty(),
        "and nothing was sent to the new address"
    );
}

#[tokio::test]
async fn an_ntfy_webhook_is_sent_the_summary_as_plain_text() {
    let tmp = tempfile::tempdir().unwrap();
    let ntfy = receiver(200).await;
    let first = fake_instagram(3, 2).await;
    log_in(tmp.path(), &first);
    configure(
        tmp.path(),
        &format!(
            "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"{}/webhook/snob\"\nformat = \"ntfy\"\n",
            ntfy.uri()
        ),
    );
    let out = snob(tmp.path(), Some(&first), &["watch", "once"]);
    assert!(out.status.success(), "{}", stderr(&out));
    a_day_passes(tmp.path());
    let second = fake_instagram(2, 2).await;
    let out = snob(tmp.path(), Some(&second), &["watch", "once"]);
    assert!(out.status.success(), "{}", stderr(&out));

    let sent = posted(&ntfy).await;
    assert_eq!(sent.len(), 1);
    let header = |name: &str| {
        sent[0]
            .headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    assert!(
        header("content-type").starts_with("text/plain"),
        "{}",
        header("content-type")
    );
    assert_eq!(header("x-snob-event"), "watch.changes");
    let body = String::from_utf8_lossy(&sent[0].body);
    assert!(body.starts_with("Changes for"), "{body}");
    assert!(body.contains("followers lost: 1"), "{body}");
}

#[tokio::test]
async fn watch_deliver_sends_what_is_owed_and_nothing_to_instagram() {
    let tmp = tempfile::tempdir().unwrap();
    let hook = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&hook)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&hook)
        .await;
    let first = fake_instagram(3, 2).await;
    log_in(tmp.path(), &first);
    configure(
        tmp.path(),
        &format!(
            "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"{}/webhook/snob\"\nformat = \"text\"\n",
            hook.uri()
        ),
    );
    snob(tmp.path(), Some(&first), &["watch", "once"]);
    a_day_passes(tmp.path());
    let second = fake_instagram(2, 2).await;
    let out = snob(tmp.path(), Some(&second), &["watch", "once"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let asked = second.received_requests().await.unwrap_or_default().len();

    let out = snob(tmp.path(), Some(&second), &["watch", "deliver", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["tried"], 1, "{said}");
    assert_eq!(said["waiting"], 0, "{said}");
    assert_eq!(
        second.received_requests().await.unwrap_or_default().len(),
        asked,
        "delivering asks Instagram nothing"
    );
    let sent = posted(&hook).await;
    assert_eq!(sent.len(), 2, "refused once, delivered once");
    assert_eq!(sent[0].body, sent[1].body, "the same bytes, as queued");
    assert!(String::from_utf8_lossy(&sent[1].body).starts_with("Changes for"));

    let out = snob(tmp.path(), Some(&second), &["watch", "deliver", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(json(&out)["tried"], 0);
    assert_eq!(posted(&hook).await.len(), 2);
}

#[tokio::test]
async fn a_run_asked_for_before_it_is_due_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure(tmp.path(), "schema = 1\nevery = \"6h\"\n");
    let asked = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .len();

    let said = json(&snob(tmp.path(), None, &["watch", "status", "--json"]));
    assert_eq!(said["next_run"]["at"], serde_json::Value::Null, "{said}");
    assert_eq!(said["next_run"]["due_now"], false, "{said}");

    for _ in 0..2 {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &["watch", "once", "--when-due"],
        );
        assert!(out.status.success(), "{}", stderr(&out));
        assert!(!stderr(&out).contains("Not due yet"), "{}", stderr(&out));
    }

    let said = json(&snob(tmp.path(), None, &["watch", "status", "--json"]));
    let at = said["next_run"]["at"].as_i64().expect("a moment now");
    let in_six_hours = snob_core::clock::now().get() + 6 * 3_600;
    assert!((in_six_hours - at).abs() < 120, "{said}");
    assert_eq!(
        instagram
            .received_requests()
            .await
            .unwrap_or_default()
            .len(),
        asked,
        "nothing was asked of Instagram"
    );

    configure(tmp.path(), "schema = 1\n");
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--when-due"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        !stderr(&out).contains("how often should this run"),
        "{}",
        stderr(&out)
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--when-due", "friend"],
    );
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("how often should this run"),
        "{}",
        stderr(&out)
    );
}

#[tokio::test]
async fn a_timer_with_nothing_set_up_succeeds_quietly() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let kept = paths.config_dir().join("automations");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join("abcd5678.json.new.lock"), "").unwrap();
    let before = instagram.received_requests().await.unwrap().len();

    for _ in 0..2 {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &["watch", "once", "--when-due"],
        );
        assert!(out.status.success(), "{}", stderr(&out));
        assert!(!stderr(&out).contains("error"), "{}", stderr(&out));
    }
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "nothing was sent"
    );
}

#[tokio::test]
async fn a_due_automation_runs_when_the_monitor_has_no_schedule() {
    use snob_core::automation::{Account, Automation, Read, Step};

    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());

    let now = snob_core::clock::now().get();
    let moment = jiff::tz::TimeZone::system()
        .to_datetime(jiff::Timestamp::from_second(now - 15 * 60).unwrap());
    let mut automation = Automation::new("abcd5678", "Fans, daily");
    let trigger = automation.insert(
        Step::Schedule {
            when: snob_core::watch::schedule::Spec {
                at: vec![format!("{:02}:{:02}", moment.hour(), moment.minute())],
                ..Default::default()
            },
        },
        (0, 0),
    );
    let action = automation.insert(
        Step::Read {
            account: Some(Account::own(Some(PK))),
            what: Read::Fans,
            changes: None,
        },
        (300, 0),
    );
    automation.connect(trigger, action).unwrap();
    snob_engine::fixtures::save_automation_file(&paths, &automation).unwrap();
    snob_engine::fixtures::shared_ask_since(&paths, snob_core::Epoch::new(now - 45 * 60)).unwrap();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--when-due"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let runs =
        snob_engine::automation::automations::runs(&paths, "abcd5678", 10, snob_core::clock::now())
            .unwrap();
    assert_eq!(runs.len(), 1, "{}", stderr(&out));
    assert_eq!(runs[0].outcome.as_deref(), Some("ok"));
}

#[tokio::test]
async fn a_calendar_never_run_is_due_at_the_timers_next_look() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);

    let now = snob_core::clock::now().get();
    let moment = jiff::tz::TimeZone::system()
        .to_datetime(jiff::Timestamp::from_second(now - 15 * 60).unwrap());
    configure(
        tmp.path(),
        &format!(
            "schema = 2\nat = [\"{:02}:{:02}\"]\n",
            moment.hour(),
            moment.minute()
        ),
    );
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    snob_engine::fixtures::shared_ask_since(&paths, snob_core::Epoch::new(now - 45 * 60)).unwrap();

    let said = json(&snob(tmp.path(), None, &["watch", "status", "--json"]));
    assert_eq!(said["next_run"]["due_now"], true, "{said}");

    let before = instagram.received_requests().await.unwrap().len();
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--when-due"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let ran = instagram.received_requests().await.unwrap().len();
    assert!(ran > before, "the run was due, and asked: {}", stderr(&out));

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--when-due"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        ran,
        "not due, so nothing is sent"
    );
}

#[tokio::test]
async fn a_run_that_failed_is_not_run_again_at_the_next_look() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "ghost"))
        .respond_with(ResponseTemplate::new(404).set_body_string("<html></html>"))
        .with_priority(1)
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);
    configure(
        tmp.path(),
        "schema = 2\nevery = \"6h\"\n\n[[account]]\ntarget = \"ghost\"\n\n\
         [account.consent]\nagreed_at = 1700000000\n",
    );
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let now = snob_core::clock::now().get();
    snob_engine::fixtures::shared_seed_interval(&paths, snob_core::Epoch::new(now - 7 * 3_600))
        .unwrap();

    let before = instagram.received_requests().await.unwrap().len();
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--when-due"],
    );
    assert!(!out.status.success(), "{}", stderr(&out));
    let after_the_run = instagram.received_requests().await.unwrap().len();
    assert!(after_the_run > before, "the run asked about the account");

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--when-due"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        after_the_run,
        "the next look sends nothing"
    );
}

#[tokio::test]
async fn watch_status_says_when_an_accounts_posts_were_last_read() {
    use snob_engine::fixtures::{WatchPostsCommit, WatchPostsSeen};

    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure(
        tmp.path(),
        "schema = 2\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\nlists = false\n\
         [account.posts]\n",
    );
    {
        let db_path = database(tmp.path());
        snob_engine::fixtures::ensure_user_at(&db_path, PK).unwrap();
        snob_engine::fixtures::upsert_account_at(&db_path, PK, true).unwrap();
        let seen = |pk: u64, taken_at: i64| WatchPostsSeen {
            media_pk: pk,
            code: format!("C{pk}"),
            taken_at: snob_core::Epoch::new(taken_at),
            pinned: false,
        };
        let commit = |posts: &WatchPostsCommit, at: i64| {
            snob_engine::fixtures::commit_watch_posts_report_at(
                &db_path,
                PK,
                snob_core::Epoch::new(at),
                posts,
            )
            .unwrap();
        };
        commit(
            &WatchPostsCommit {
                seen: vec![seen(1, 100)],
                floor: snob_core::Epoch::new(100),
                has_files: true,
                ..Default::default()
            },
            1_700_000_000,
        );
        commit(
            &WatchPostsCommit {
                seen: vec![seen(2, 200)],
                news: vec![2],
                floor: snob_core::Epoch::new(200),
                has_files: true,
                ..Default::default()
            },
            1_700_003_600,
        );
    }

    let said = json(&snob(tmp.path(), None, &["watch", "status", "--json"]));
    let posts = &said["posts"][0];
    assert_eq!(posts["pk"], 42, "{said}");
    assert_eq!(posts["baseline_at"], 1_700_000_000, "{said}");
    assert_eq!(posts["read_at"], 1_700_003_600, "{said}");
    assert_eq!(posts["last_reported_at"], 1_700_003_600, "{said}");
    assert_eq!(posts["owed_files"], 1, "{said}");

    let out = snob(tmp.path(), None, &["watch", "status"]);
    let text = stdout(&out);
    assert!(text.contains("posts seen since"), "{text}");
    assert!(text.contains("1 still owes a file"), "{text}");

    let checked = json(&snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "check", "--json", "--no-webhook"],
    ));
    let line = checked["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|check| check["what"] == "posts")
        .unwrap_or_else(|| panic!("a line for the posts: {checked}"))
        .clone();
    assert_eq!(line["verdict"], "warning", "{checked}");
    assert!(
        line["problem"]
            .as_str()
            .unwrap_or_default()
            .contains("SNOB_NO_BROWSER"),
        "{checked}"
    );
    assert!(
        !checked["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|check| check["what"] == "baseline"),
        "the lists are not watched, so their baseline is not asked about: {checked}"
    );
}

#[tokio::test]
async fn a_run_that_began_late_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure(tmp.path(), "schema = 2\nevery = \"6h\"\n");
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let now = snob_core::clock::now().get();
    snob_engine::fixtures::shared_seed_interval(&paths, snob_core::Epoch::new(now - 9 * 3_600))
        .unwrap();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--when-due", "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let line = json(&out);
    let due = line["run"]["due_at"].as_i64().expect("a due moment");
    assert!((due - (now - 3 * 3_600)).abs() < 120, "{line}");
    assert_eq!(line["run"]["late"], true, "{line}");
    assert!(
        line["run"]["late_by"].as_i64().unwrap() >= 3 * 3_600 - 120,
        "{line}"
    );
    assert!(line["run"]["began_at"].as_i64().is_some(), "{line}");
    assert!(line["run"]["ended_at"].as_i64().is_some(), "{line}");

    let said = json(&snob(tmp.path(), None, &["watch", "status", "--json"]));
    let last = &said["last_runs"][0];
    assert_eq!(last["late"], true, "{said}");
    assert_eq!(last["due_at"], due, "{said}");
    assert!(
        said["health"]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note
                .as_str()
                .unwrap_or_default()
                .contains("after the moment it was due for")),
        "{said}"
    );
    let text = stdout(&snob(tmp.path(), None, &["watch", "status"]));
    assert!(text.contains("It was due on"), "{text}");

    let out = snob(tmp.path(), Some(&instagram), &["watch", "once", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let line = json(&out);
    assert_eq!(line["run"]["due_at"], serde_json::Value::Null, "{line}");
    assert_eq!(line["run"]["late"], false, "{line}");
}

#[tokio::test]
async fn the_monitors_own_subcommands_need_no_active_account() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure(tmp.path(), "schema = 2\nevery = \"6h\"\n");
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    snob_engine::session::account::register_for_test(&paths, Pk::new(7), "other", false).unwrap();
    snob_engine::session::account::clear_active_for_test(&paths).unwrap();

    for args in [&["watch", "status"][..], &["watch", "unit", "cron"][..]] {
        let out = snob(tmp.path(), None, args);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
    }
    let out = snob(tmp.path(), None, &["watch", "deliver"]);
    assert!(
        stderr(&out).contains("nowhere to deliver to"),
        "it got as far as the webhook: {}",
        stderr(&out)
    );
}

#[tokio::test]
async fn watch_unit_prints_the_windows_task_and_warns_without_a_webhook() {
    let tmp = tempfile::tempdir().unwrap();
    configure(tmp.path(), "schema = 2\nevery = \"6h\"\n");
    let out = snob(tmp.path(), None, &["watch", "unit", "schtasks"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let printed = stdout(&out);
    assert!(
        printed.contains("Register-ScheduledTask -TaskName 'snob watch'"),
        "{printed}"
    );
    assert!(
        printed.contains("-Argument 'watch once --when-due'"),
        "{printed}"
    );
    assert!(
        stderr(&out).contains("names no [webhook]"),
        "{}",
        stderr(&out)
    );
}

#[tokio::test]
async fn an_unattended_run_refuses_a_stranger_nobody_answered_for() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure(
        tmp.path(),
        "schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"@stranger\"\n",
    );

    let before = posted(&instagram).await.len();
    let out = snob(tmp.path(), Some(&instagram), &["watch", "once"]);
    assert!(!out.status.success(), "it has to refuse: {}", stdout(&out));

    let said = stderr(&out);
    assert!(
        said.contains("stranger"),
        "the refusal has to name the account: {said}"
    );
    assert_eq!(
        posted(&instagram).await.len(),
        before,
        "and it refuses before spending anything"
    );
}

#[tokio::test]
async fn the_scheduled_stream_is_one_json_line_a_tick() {
    use std::io::BufRead;

    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);

    let first = snob(tmp.path(), Some(&instagram), &["watch", "once"]);
    assert!(first.status.success(), "{}", stderr(&first));
    {
        snob_engine::fixtures::shift_watch_runs_at(&database(tmp.path()), 3600)
            .expect("the run log is writable");
        snob_engine::fixtures::shift_shared_monitor_started_at(
            &snob_engine::local::paths::AppPaths::rooted_at(tmp.path()),
            3600,
        )
        .expect("shared.db is writable");
    }

    let mut child = command(tmp.path(), Some(&instagram))
        .args(["watch", "--cron", "*/15 * * * *", "--json", "--no-progress"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the binary runs");

    let out = child.stdout.take().expect("stdout was piped");
    let (say, heard) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if say.send(line).is_err() {
                return;
            }
        }
    });

    let first = heard.recv_timeout(std::time::Duration::from_secs(30));
    let _ = child.kill();
    let rest = child.wait_with_output().expect("the binary finishes");
    let said_aloud = String::from_utf8_lossy(&rest.stderr).to_string();

    let first =
        first.unwrap_or_else(|_| panic!("the loop wrote nothing in thirty seconds: {said_aloud}"));
    let said: serde_json::Value = serde_json::from_str(&first)
        .unwrap_or_else(|e| panic!("the stream wrote a line jq cannot read: {first:?} ({e})"));
    assert_eq!(said["schema"], 2, "{said}");
    assert!(
        said["run"]["at"].as_i64().is_some(),
        "a file like this is queried by time, so every line needs one: {said}"
    );
    assert!(
        said["run"]["lists"]
            .as_array()
            .is_some_and(|l| l.len() == 2),
        "and it says which lists it read, so a refusal is not a quiet run: {said}"
    );

    assert!(
        said_aloud.contains("missed while this was not running"),
        "a machine that was off has to be told what it missed: {said_aloud}"
    );
    assert!(
        !said_aloud.contains("1 scheduled runs were"),
        "and the sentence has to agree with its own number: {said_aloud}"
    );
}

#[tokio::test]
async fn a_run_that_could_not_see_is_not_a_run_that_saw_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure(tmp.path(), "schema = 1\nevery = \"6h\"\n");

    let blind = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&blind)
        .await;

    let out = snob(tmp.path(), Some(&blind), &["watch", "once", "--json"]);
    let said: serde_json::Value = serde_json::from_str(&stdout(&out))
        .unwrap_or_else(|e| panic!("{:?} ({e})\n{}", stdout(&out), stderr(&out)));

    assert_eq!(
        said["counts"]["followers_lost"], 0,
        "a blind run and a quiet one have the same counts, which is the problem: {said}"
    );
    assert_eq!(
        said["run"]["looked"], false,
        "and this is what tells them apart: {said}"
    );
    let lists = said["run"]["lists"]
        .as_array()
        .expect("both lists are named");
    assert!(
        lists.iter().all(|l| !l["skipped"].is_null()),
        "neither list was read, and each has to say so: {said}"
    );
    assert!(
        !out.status.success(),
        "a run that saw nothing is not a run that succeeded: {said}"
    );
}

#[tokio::test]
async fn a_hard_stop_is_obeyed_by_the_process_after_it() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure(tmp.path(), "schema = 1\nevery = \"6h\"\n");

    let throttled = MockServer::start().await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(429).set_body_string(r#"{"message":"","spam":true}"#))
        .mount(&throttled)
        .await;

    let refused = snob(tmp.path(), Some(&throttled), &["watch", "once", "--json"]);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    let said: serde_json::Value = serde_json::from_str(&stdout(&refused)).unwrap_or_else(|e| {
        panic!(
            "a tick that failed still leaves a line: {:?} ({e})\n{}",
            stdout(&refused),
            stderr(&refused)
        )
    });
    let lists = said["run"]["lists"]
        .as_array()
        .expect("both lists are named");
    assert!(
        lists.iter().all(|l| !l["skipped"].is_null()),
        "a throttled run read nothing, and every list has to say so: {said}"
    );
    let spent = posted(&throttled).await.len();
    assert_eq!(spent, 1, "the first push-back is the last request");

    let again = snob(tmp.path(), Some(&throttled), &["watch", "once"]);
    assert_eq!(
        again.status.code(),
        Some(5),
        "a cooldown is exit 5: {}",
        stderr(&again)
    );
    assert_eq!(
        posted(&throttled).await.len(),
        spent,
        "the run after a hard stop knocks again: {}",
        stderr(&again)
    );
}

#[tokio::test]
async fn the_probe_tells_unconfigured_from_unstartable() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);

    let bare = snob(tmp.path(), Some(&instagram), &["watch", "check"]);
    assert!(
        bare.status.success(),
        "nothing configured is not broken: {}",
        stderr(&bare)
    );

    configure(tmp.path(), "schema = 1\nevery = \"5m\"\n");
    let unstartable = snob(tmp.path(), Some(&instagram), &["watch", "check"]);
    assert!(
        !unstartable.status.success(),
        "a schedule no run can be built from stops every run: {}{}",
        stdout(&unstartable),
        stderr(&unstartable)
    );
}

async fn with_stories(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"reels_media":[{"items":[
                {"pk":"1","media_type":1,"taken_at":1000,"expiring_at":99999999999,
                 "image_versions2":{"candidates":[
                    {"url":"https://scontent.cdninstagram.com/small.jpg","width":320,"height":320},
                    {"url":"https://scontent.cdninstagram.com/big.jpg","width":1080,"height":1920}]}},
                {"pk":"2","media_type":2,"taken_at":2000,"expiring_at":99999999999,
                 "video_versions":[
                    {"url":"https://scontent.cdninstagram.com/clip.mp4","width":720,"height":1280}]}
            ]}]}"#,
        ))
        .mount(server)
        .await;
}

#[tokio::test]
async fn stories_are_listed_with_the_numbers_download_takes() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_stories(&instagram).await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["stories", "me", "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));

    let listed = json(&out);
    let stories = listed["stories"].as_array().expect("an array");
    assert_eq!(stories.len(), 2);
    assert_eq!(stories[0]["number"], 1);
    assert_eq!(stories[0]["kind"], "photo");
    assert_eq!(stories[1]["kind"], "video");
    assert_eq!(
        stories[0]["url"], "https://scontent.cdninstagram.com/big.jpg",
        "the largest candidate wins, not the first"
    );
}

#[tokio::test]
async fn listing_stories_sends_nothing_that_marks_them_seen() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_stories(&instagram).await;
    log_in(tmp.path(), &instagram);

    snob(tmp.path(), Some(&instagram), &["stories", "me"]);

    assert_nothing_marks_seen(&instagram, "stories").await;
}

async fn assert_nothing_marks_seen(instagram: &MockServer, what: &str) {
    for request in posted(instagram).await {
        assert!(
            !request.url.path().contains("seen"),
            "a request went to {} while only reading {what}",
            request.url.path()
        );
        assert_eq!(
            request.method,
            wiremock::http::Method::GET,
            "reading {what} sent a {} to {}",
            request.method,
            request.url.path()
        );
    }
}

#[tokio::test]
async fn a_story_number_nobody_has_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_stories(&instagram).await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["stories", "me", "--download", "0"],
    );
    assert_eq!(
        out.status.code(),
        Some(2),
        "zero is a parse error, answered before anything was spent"
    );
    assert!(
        stderr(&out).contains("the listing starts at 1"),
        "{}",
        stderr(&out)
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["stories", "me", "--download", "9"],
    );
    assert!(
        !out.status.success(),
        "story 9 should not have been downloaded"
    );
    assert!(
        stderr(&out).contains("there is no story"),
        "{}",
        stderr(&out)
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["stories", "me", "--download", "1,9"],
    );
    assert!(!out.status.success(), "1,9 should refuse as a whole");
    assert!(
        stderr(&out).contains("there is no story 9"),
        "{}",
        stderr(&out)
    );
    assert!(
        !stderr(&out).contains("Saved") && !stdout(&out).contains("Saved"),
        "nothing may be saved when part of the set is refused"
    );
}

async fn with_downloadable_stories(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"reels_media":[{{"items":[
                {{"pk":"1","media_type":1,"taken_at":1000,"expiring_at":99999999999,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/big.jpg","width":1080,"height":1920}}]}}}},
                {{"pk":"2","media_type":2,"taken_at":2000,"expiring_at":99999999999,
                 "video_versions":[
                    {{"url":"{base}/clip.mp4","width":720,"height":1280}}]}}
            ]}}]}}"#
        )))
        .mount(server)
        .await;
    serve_media(server).await;
}

async fn serve_media(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path("/big.jpg"))
        .respond_with(
            ResponseTemplate::new(200).set_body_bytes(b"\xff\xd8\xff\xe0 a picture".to_vec()),
        )
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path("/clip.mp4"))
        .respond_with(
            ResponseTemplate::new(200).set_body_bytes(b"\x00\x00\x00\x18ftypisom a clip".to_vec()),
        )
        .mount(server)
        .await;
}

async fn with_downloadable_highlights(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("GET"))
        .and(url_path(format!(
            "/api/v1/highlights/{PK}/highlights_tray/"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"tray":[
                {"id":"highlight:100","title":"trip","media_count":2,
                 "created_at":1600000000,"updated_timestamp":1700000000},
                {"id":"highlight:200","title":"food","media_count":1}
            ],"status":"ok"}"#,
        ))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .and(query_param("reel_ids", "highlight:100"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"reels_media":[{{"items":[
                {{"pk":"1","media_type":1,"taken_at":1600000000,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/big.jpg","width":1080,"height":1920}}]}}}},
                {{"pk":"2","media_type":2,"taken_at":1600001000,
                 "video_versions":[
                    {{"url":"{base}/clip.mp4","width":720,"height":1280}}]}}
            ]}}]}}"#
        )))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .and(query_param("reel_ids", "highlight:200"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"reels_media":[{{"items":[
                {{"pk":"3","media_type":1,"taken_at":1600002000,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/big.jpg","width":1080,"height":1920}}]}}}}
            ]}}]}}"#
        )))
        .mount(server)
        .await;
    serve_media(server).await;
}

#[tokio::test]
async fn the_tray_is_listed_with_the_numbers_the_command_takes() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["highlights", "me", "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));

    let listed = json(&out);
    let tray = listed["highlights"].as_array().expect("an array");
    assert_eq!(tray.len(), 2);
    assert_eq!(tray[0]["number"], 1);
    assert_eq!(tray[0]["title"], "trip");
    assert_eq!(tray[0]["items"], 2);
    assert_eq!(
        tray[0]["id"], "highlight:100",
        "the id keeps the tray's own spelling, the one the items are fetched with"
    );
    let opened = posted(&instagram)
        .await
        .iter()
        .filter(|r| r.url.path().contains("reels_media"))
        .count();
    assert_eq!(opened, 0, "listing the tray opened a highlight");
}

#[tokio::test]
async fn a_highlight_item_is_saved_under_both_numbers() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["highlights", "me", "1", "--download", "2"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert_eq!(
        std::fs::read(here.join("me-highlight-2.mp4"))
            .expect("item 2 of highlight 1, written here"),
        b"\x00\x00\x00\x18ftypisom a clip"
    );

    let again = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["highlights", "me", "1", "--download", "2"],
    );
    assert!(
        again.status.success(),
        "{}{}",
        stdout(&again),
        stderr(&again)
    );
    assert!(
        stderr(&again).contains("Already saved"),
        "{}",
        stderr(&again)
    );
}

#[tokio::test]
async fn a_whole_highlight_is_saved_by_its_tray_number() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["highlights", "me", "--download", "1"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert_eq!(
        std::fs::read(here.join("me-highlight-1.jpg")).expect("the photo"),
        b"\xff\xd8\xff\xe0 a picture"
    );
    assert_eq!(
        std::fs::read(here.join("me-highlight-2.mp4")).expect("the video"),
        b"\x00\x00\x00\x18ftypisom a clip"
    );
    assert!(
        !here.join("me-highlight-3.jpg").exists(),
        "highlight 2 was not asked for and must not be fetched"
    );
}

#[tokio::test]
async fn a_highlight_number_nobody_has_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);

    for args in [
        &["highlights", "me", "9"][..],
        &["highlights", "me", "--download", "9"][..],
    ] {
        let out = snob(tmp.path(), Some(&instagram), args);
        assert!(!out.status.success(), "{args:?} should have been refused");
        assert!(
            stderr(&out).contains("there is no highlight 9"),
            "{args:?}: {}",
            stderr(&out)
        );
    }
    let opened = posted(&instagram)
        .await
        .iter()
        .filter(|r| r.url.path().contains("reels_media"))
        .count();
    assert_eq!(opened, 0, "a refused number still opened a highlight");
}

#[tokio::test]
async fn an_item_number_nobody_has_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["highlights", "me", "1", "-d", "1,9"],
    );
    assert!(!out.status.success(), "item 9 should have been refused");
    assert!(
        stderr(&out).contains("there is no item 9: highlight 1 of @me holds 2 items"),
        "{}",
        stderr(&out)
    );
    let media = posted(&instagram)
        .await
        .iter()
        .filter(|r| r.url.path() == "/big.jpg" || r.url.path() == "/clip.mp4")
        .count();
    assert_eq!(media, 0, "a refused set still fetched media");
}

#[tokio::test]
async fn stories_saved_as_a_document_are_named_after_their_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);
    let args = ["stories", "me", "-d", "all", "--json", "-o", "kept"];

    let out = snob_from(&here, tmp.path(), &instagram, &args);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let told = json(&out);
    assert_eq!(told["username"], "me");
    let saved = told["saved"].as_array().expect("what was saved");
    assert_eq!(saved.len(), 2, "{told}");
    assert_eq!(saved[0]["file"], "me-story-1.jpg");
    assert_eq!(saved[0]["pk"], "1");
    assert_eq!(saved[0]["kind"], "photo");
    assert_eq!(saved[0]["already"], false);
    assert_eq!(saved[1]["file"], "me-story-2.mp4");
    assert_eq!(told["failed"], serde_json::json!([]));
    assert_eq!(told["left"], serde_json::json!([]));
    assert_eq!(
        std::fs::read(here.join("kept").join("me-story-1.jpg")).unwrap(),
        b"\xff\xd8\xff\xe0 a picture"
    );

    let again = json(&snob_from(&here, tmp.path(), &instagram, &args));
    assert_eq!(again["saved"][0]["already"], true, "{again}");
    assert_eq!(again["bytes"], 0, "{again}");

    let bounded = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &[
            "stories",
            "me",
            "-d",
            "1,2",
            "--json",
            "--save-at-most=1",
            "-o",
            "bounded",
        ],
    );
    assert!(
        bounded.status.success(),
        "{}{}",
        stdout(&bounded),
        stderr(&bounded)
    );
    let told = json(&bounded);
    assert_eq!(told["saved"].as_array().map(Vec::len), Some(1), "{told}");
    assert_eq!(told["left"][0]["item"], 2, "{told}");
    assert_eq!(told["left"][0]["why"], "bytes", "{told}");

    let refused = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "-d", "1", "--json", "-o", "-"],
    );
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("cannot go there too"),
        "{}",
        stderr(&refused)
    );
}

#[tokio::test]
async fn highlight_items_saved_as_a_document_are_named_after_their_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["highlights", "me", "1", "-d", "2", "--json", "-o", "kept"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let told = json(&out);
    assert_eq!(told["highlight"]["number"], 1, "{told}");
    assert_eq!(told["highlight"]["id"], "highlight:100", "{told}");
    assert_eq!(told["saved"][0]["item"], 2, "{told}");
    assert_eq!(told["saved"][0]["file"], "me-highlight-2.mp4", "{told}");
    assert_eq!(
        std::fs::read(here.join("kept").join("me-highlight-2.mp4")).unwrap(),
        b"\x00\x00\x00\x18ftypisom a clip"
    );

    let whole = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["highlights", "me", "-d", "all", "--json", "-o", "kept"],
    );
    assert!(!whole.status.success());
    assert!(
        stderr(&whole).contains("give its number"),
        "{}",
        stderr(&whole)
    );

    let none = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["highlights", "me", "9", "-d", "all", "--json", "-o", "kept"],
    );
    assert!(!none.status.success());
    assert!(
        stderr(&none).contains("there is no highlight 9"),
        "{}",
        stderr(&none)
    );
}

#[tokio::test]
async fn one_story_goes_to_the_file_that_was_named() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    for _ in 0..2 {
        let out = snob_from(
            &here,
            tmp.path(),
            &instagram,
            &["stories", "me", "-d", "1", "-o", "one.jpg"],
        );
        assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
        assert!(stderr(&out).contains("Saved one.jpg"), "{}", stderr(&out));
        assert!(!stderr(&out).contains("Already"), "{}", stderr(&out));
        assert_eq!(
            std::fs::read(here.join("one.jpg")).unwrap(),
            b"\xff\xd8\xff\xe0 a picture"
        );
        std::fs::write(here.join("one.jpg"), b"replaced by the next run").unwrap();
    }
    assert!(
        !here.join("me-story-1.jpg").exists(),
        "the story also landed under the listing's name"
    );
}

#[tokio::test]
async fn one_highlight_item_goes_to_the_file_that_was_named() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    for _ in 0..2 {
        let out = snob_from(
            &here,
            tmp.path(),
            &instagram,
            &["highlights", "me", "1", "-d", "2", "-o", "one.mp4"],
        );
        assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
        assert!(stderr(&out).contains("Saved one.mp4"), "{}", stderr(&out));
        assert!(!stderr(&out).contains("Already"), "{}", stderr(&out));
        assert_eq!(
            std::fs::read(here.join("one.mp4")).unwrap(),
            b"\x00\x00\x00\x18ftypisom a clip"
        );
        std::fs::write(here.join("one.mp4"), b"replaced by the next run").unwrap();
    }
    assert!(
        !here.join("me-highlight-2.mp4").exists(),
        "the item also landed under the listing's name"
    );
}

#[tokio::test]
async fn a_highlight_is_listed_with_the_entry_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["highlights", "me", "1", "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));

    let listed = json(&out);
    let base = instagram.uri();
    assert_eq!(
        listed,
        serde_json::json!({
            "username": "me",
            "highlight": {"number": 1, "id": "highlight:100", "title": "trip"},
            "items": [
                {"number": 1, "pk": "1", "kind": "photo", "taken_at": 1_600_000_000,
                 "mentions": [], "url": format!("{base}/big.jpg")},
                {"number": 2, "pk": "2", "kind": "video", "taken_at": 1_600_001_000,
                 "mentions": [], "url": format!("{base}/clip.mp4")},
            ],
        })
    );
}

#[tokio::test]
async fn a_cooldown_stops_every_read_of_one_account() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);

    let throttled = MockServer::start().await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(429).set_body_string(r#"{"message":"","spam":true}"#))
        .mount(&throttled)
        .await;
    let first = snob(tmp.path(), Some(&throttled), &["profile", "someone"]);
    assert!(!first.status.success(), "{}", stderr(&first));
    let spent = posted(&throttled).await.len();
    assert_eq!(spent, 1, "the push-back is the last request");

    for command in ["profile", "pfp", "stories", "highlights"] {
        let out = snob(tmp.path(), Some(&throttled), &[command, "someone"]);
        assert_eq!(
            out.status.code(),
            Some(5),
            "{command} during a cooldown: {}",
            stderr(&out)
        );
        assert!(
            stderr(&out).contains("no request can be made"),
            "{command}: {}",
            stderr(&out)
        );
        assert_eq!(
            posted(&throttled).await.len(),
            spent,
            "{command} spent a request during a cooldown"
        );
    }

    for args in [
        &["profile", "someone", "--format", "json"][..],
        &["followers", "--format", "json"][..],
    ] {
        let out = snob(tmp.path(), Some(&throttled), args);
        let said = stderr(&out);
        assert_eq!(out.status.code(), Some(5), "{args:?}: {said}");
        let last = said
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        let told: serde_json::Value = serde_json::from_str(last)
            .expect("the last line of standard error is the error object");
        assert_eq!(told["error"]["code"], "rate_limited", "{args:?}: {said}");
        assert!(
            told["error"]["cooldown_until"].as_i64().is_some(),
            "{args:?}: {said}"
        );
    }
    assert_eq!(posted(&throttled).await.len(), spent);
}

#[tokio::test]
async fn reading_highlights_sends_nothing_that_marks_them_seen() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    snob(tmp.path(), Some(&instagram), &["highlights", "me"]);
    snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["highlights", "me", "2", "-d", "all"],
    );

    assert_nothing_marks_seen(&instagram, "highlights").await;
}

const POST_CODE: &str = "DTYHCKvDNxy";
const POST_PK: &str = "3807824420233075826";

async fn with_a_post(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"items":[{{"pk":"{POST_PK}","code":"{POST_CODE}","media_type":8,"taken_at":1790000000,
                "user":{{"username":"me"}},"caption":{{"text":"a day with @friend"}},
                "like_count":12,"comment_count":1,"top_likers":["close"],
                "carousel_media":[
                  {{"pk":"1","media_type":1,"image_versions2":{{"candidates":[
                     {{"url":"{base}/big.jpg","width":1080,"height":1350}}]}}}},
                  {{"pk":"2","media_type":2,"video_versions":[
                     {{"url":"{base}/clip.mp4","width":720,"height":1280}}]}}
                ]}}],"status":"ok"}}"#
        )))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/comments/")))
        .and(query_param("can_support_threading", "true"))
        .and(query_param("permalink_enabled", "false"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"comments":[{"pk":"1","text":"lovely","created_at":1790000100,
                "user":{"username":"friend"},"comment_like_count":2,"child_comment_count":0}],
               "comment_count":1,"has_more_comments":false,"has_more_headload_comments":false,
               "status":"ok"}"#,
        ))
        .mount(server)
        .await;
    serve_media(server).await;
}

async fn asked_about_the_post(server: &MockServer) -> Vec<(String, String, String)> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.url.path().starts_with("/api/v1/media/"))
        .map(|r| {
            (
                r.url.path().to_string(),
                r.url.query().unwrap_or_default().to_string(),
                r.headers
                    .get("referer")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_string(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_post_is_read_by_its_link_and_saved_under_its_code() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let link =
        format!("https://www.instagram.com/p/{POST_CODE}/?utm_source=ig_web_copy_link&igsh=x");
    let out = snob_from(&here, tmp.path(), &instagram, &["post", &link, "-d", "all"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert_eq!(
        std::fs::read(here.join(format!("me-{POST_CODE}-1.jpg"))).expect("the photo, here"),
        b"\xff\xd8\xff\xe0 a picture"
    );
    assert_eq!(
        std::fs::read(here.join(format!("me-{POST_CODE}-2.mp4"))).expect("the clip, here"),
        b"\x00\x00\x00\x18ftypisom a clip"
    );
    let asked = asked_about_the_post(&instagram).await;
    assert_eq!(asked.len(), 2, "its comments and the info: {asked:?}");
    assert_eq!(asked[0].0, format!("/api/v1/media/{POST_PK}/comments/"));
    assert_eq!(asked[1].0, format!("/api/v1/media/{POST_PK}/info/"));
    assert_eq!(asked[1].1, "", "nothing of the link's query is sent");
    assert!(
        asked[0].2.ends_with(&format!("/p/{POST_CODE}/")),
        "{}",
        asked[0].2
    );

    let again = snob_from(&here, tmp.path(), &instagram, &["post", &link, "-d", "2"]);
    assert!(
        again.status.success(),
        "{}{}",
        stdout(&again),
        stderr(&again)
    );
    assert!(
        stderr(&again).contains("Already saved"),
        "{}",
        stderr(&again)
    );
}

#[tokio::test]
async fn a_reel_is_listed_with_what_it_says_and_its_comments() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    log_in(tmp.path(), &instagram);

    let link = format!("instagram.com/reel/{POST_CODE}");
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["reel", &link, "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let listed = json(&out);
    assert_eq!(listed["post"]["code"], POST_CODE);
    assert_eq!(listed["post"]["owner"], "me");
    assert_eq!(listed["post"]["mentions"][0], "friend");
    assert_eq!(listed["post"]["liked_by"]["name"], "close");
    assert_eq!(listed["post"]["liked_by"]["others"], 11);
    assert_eq!(listed["post"]["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(listed["comments"][0]["author"], "friend");
    assert_eq!(listed["more_comments"], false);
    let asked = asked_about_the_post(&instagram).await;
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked
            .iter()
            .all(|(_, _, referer)| referer.ends_with(&format!("/reel/{POST_CODE}/"))),
        "{asked:?}"
    );

    let table = snob(
        tmp.path(),
        Some(&instagram),
        &["post", POST_CODE, "--format", "table"],
    );
    assert!(table.status.success(), "{}", stderr(&table));
    let text = stdout(&table);
    assert!(text.contains("@me · 2 items"), "{text}");
    assert!(text.contains("Mentions: @friend"), "{text}");
    assert!(text.contains("Liked by close and 11 others"), "{text}");
}

const SECOND_PAGE: &str = r#"{"cached_comments_cursor":"15","bifilter_token":"QVFB"}"#;
const THIRD_PAGE: &str = r#"{"cached_comments_cursor":"30","bifilter_token":"QVFC"}"#;

async fn with_comment_pages(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"items":[{{"pk":"{POST_PK}","code":"{POST_CODE}","media_type":1,
                "user":{{"username":"me"}},"comment_count":3}}],"status":"ok"}}"#
        )))
        .mount(server)
        .await;
    let page = |n: u32, next: Option<&str>| {
        let mut body = serde_json::json!({
            "comments": [{"pk": n.to_string(), "text": format!("comment {n}"),
                          "created_at": 1_790_000_100, "user": {"username": "friend"}}],
            "comment_count": 3,
            "has_more_comments": false,
            "has_more_headload_comments": next.is_some(),
            "status": "ok",
        });
        if let Some(next) = next {
            body["next_min_id"] = serde_json::json!(next);
        }
        ResponseTemplate::new(200).set_body_json(body)
    };
    let comments = format!("/api/v1/media/{POST_PK}/comments/");
    Mock::given(method("GET"))
        .and(url_path(comments.clone()))
        .and(query_param("permalink_enabled", "false"))
        .respond_with(page(1, Some(SECOND_PAGE)))
        .mount(server)
        .await;
    for (n, cursor, next) in [(2, SECOND_PAGE, Some(THIRD_PAGE)), (3, THIRD_PAGE, None)] {
        Mock::given(method("GET"))
            .and(url_path(comments.clone()))
            .and(query_param("can_support_threading", "true"))
            .and(query_param("min_id", cursor))
            .and(query_param("sort_order", "popular"))
            .respond_with(page(n, next))
            .mount(server)
            .await;
    }
}

async fn with_threads(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"items":[{{"pk":"{POST_PK}","code":"{POST_CODE}","media_type":1,
                "user":{{"username":"me"}},"comment_count":4}}],"status":"ok"}}"#
        )))
        .mount(server)
        .await;
    let comment = |pk: &str, count: u64, previews: usize| {
        serde_json::json!({
            "pk": pk, "text": format!("comment {pk}"), "created_at": 1_790_000_100,
            "user": {"username": "friend"}, "child_comment_count": count,
            "preview_child_comments": (0..previews)
                .map(|n| serde_json::json!({"pk": format!("1{n}"), "text": "a preview", "user": {"username": "owner"}}))
                .collect::<Vec<_>>(),
        })
    };
    let comments = format!("/api/v1/media/{POST_PK}/comments/");
    Mock::given(method("GET"))
        .and(url_path(comments.clone()))
        .and(query_param("permalink_enabled", "false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "comments": [
                comment("18000000000000001", 3, 1),
                comment("18000000000000002", 9, 0),
                comment("18000000000000003", 1, 1),
            ],
            "comment_count": 4, "has_more_comments": false,
            "has_more_headload_comments": true, "next_min_id": SECOND_PAGE, "status": "ok",
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path(comments))
        .and(query_param("min_id", SECOND_PAGE))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "comments": [comment("18000000000000004", 2, 0)],
            "comment_count": 4, "has_more_comments": false,
            "has_more_headload_comments": false, "status": "ok",
        })))
        .mount(server)
        .await;
    for (comment, on, handed) in [
        ("18000000000000001", POST_PK, 2),
        ("18000000000000002", POST_PK, 7),
        ("18000000000000004", POST_PK, 1),
        ("18000000000000099", "3807824420233075999", 1),
    ] {
        let replies: Vec<_> = (0..handed)
            .map(|n| {
                serde_json::json!({
                    "pk": format!("181{n:014}"), "text": format!("reply {n} to {comment}"),
                    "created_at": 1_790_000_200, "user": {"pk": 42 + n, "username": format!("replier{n}")},
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(url_path(format!(
                "/api/v1/media/{POST_PK}/comments/{comment}/child_comments/"
            )))
            .and(query_param("min_id", ""))
            .and(query_param("is_chronological", "true"))
            .and(query_param("paging_direction", "view_more"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "child_comment_count": handed + 2, "child_comments": replies,
                "has_more_head_child_comments": false, "has_more_tail_child_comments": false,
                "parent_comment": {"pk": comment, "media_id": on}, "status": "ok",
            })))
            .mount(server)
            .await;
    }
    Mock::given(method("GET"))
        .and(path_regex(r"/comments/18000000000000077/child_comments/$"))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_string(r#"{"message":"Comment not found","status":"fail"}"#),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn replies_are_read_under_their_comments_and_by_their_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_threads(&instagram).await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &[
            "post",
            POST_CODE,
            "--comments",
            "2",
            "--replies",
            "3",
            "--replies-of",
            "18000000000000099",
            "--replies-of",
            "18000000000000077",
            "--replies-of",
            "18000000000000002",
            "--format",
            "json",
        ],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let listed = json(&out);
    let comments = listed["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 4, "{listed}");
    let shown = |c: &serde_json::Value| c["shown_replies"].as_array().map(Vec::len);
    assert_eq!(shown(&comments[0]), Some(2));
    assert_eq!(comments[0]["more_replies"], false);
    assert_eq!(comments[0]["replies"], 3, "the count stays Instagram's");
    assert_eq!(shown(&comments[1]), Some(7));
    assert_eq!(comments[1]["pk"], "18000000000000002");
    assert_eq!(
        comments[1]["shown_replies"][0]["pk"], "18100000000000000",
        "a reply carries its id"
    );
    assert_eq!(comments[1]["shown_replies"][0]["author_pk"], "42");
    assert_eq!(shown(&comments[2]), Some(1), "its preview, not asked for");
    assert_eq!(comments[2]["more_replies"], serde_json::Value::Null);
    assert_eq!(shown(&comments[3]), Some(1));

    let named = listed["replies_of"].as_array().unwrap();
    let found: Vec<_> = named
        .iter()
        .map(|t| {
            (
                t["comment_pk"].as_str().unwrap(),
                t["found"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("18000000000000099", false),
            ("18000000000000077", false),
            ("18000000000000002", true),
        ]
    );
    assert!(named[0]["replies"].as_array().unwrap().is_empty());
    assert_eq!(named[2]["replies"].as_array().map(Vec::len), Some(7));
    assert_eq!(named[2]["count"], 9);

    let asked = asked_about_the_post(&instagram).await;
    let threads: Vec<&str> = asked
        .iter()
        .filter(|(path, _, _)| path.ends_with("/child_comments/"))
        .map(|(path, query, _)| {
            assert_eq!(
                query, "min_id=&is_chronological=true&paging_direction=view_more",
                "{path}"
            );
            path.split('/').nth(6).unwrap()
        })
        .collect();
    assert_eq!(
        threads,
        [
            "18000000000000001",
            "18000000000000002",
            "18000000000000004",
            "18000000000000099",
            "18000000000000077",
        ],
        "each thread once, the named ones after"
    );
    assert_eq!(asked.len(), 3 + 5, "the info, two pages and five threads");
    let page = format!("/p/{POST_CODE}/");
    assert!(asked.iter().all(|(_, _, referer)| referer.ends_with(&page)));

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["post", POST_CODE, "--replies", "1"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("reply 1 to 18000000000000001"),
        "{}",
        stdout(&out)
    );
}

#[tokio::test]
async fn an_agent_reads_a_posts_comments_and_their_replies() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_threads(&instagram).await;
    log_in(tmp.path(), &instagram);
    let threads_asked = |requests: Vec<wiremock::Request>| {
        requests
            .iter()
            .filter(|r| r.url.path().ends_with("/child_comments/"))
            .count()
    };

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let first = client
        .call("snob_post", serde_json::json!({ "link": POST_CODE }))
        .await;
    assert_eq!(first["isError"], false, "{first}");
    let comments = first["structuredContent"]["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 3, "{first}");
    assert_eq!(comments[1]["pk"], "18000000000000002");
    assert_eq!(comments[1]["replies"], 9);
    assert_eq!(comments[1]["more_replies"], serde_json::Value::Null);
    let sent = instagram.received_requests().await.unwrap_or_default();
    assert_eq!(threads_asked(sent), 0);

    let read = client
        .call(
            "snob_post",
            serde_json::json!({
                "link": POST_CODE,
                "comments": 2,
                "replies": 1,
                "replies_of": ["18000000000000004", "18000000000000099"],
            }),
        )
        .await;
    assert_eq!(read["isError"], false, "{read}");
    let told = &read["structuredContent"];
    assert_eq!(told["comments"].as_array().map(Vec::len), Some(4), "{read}");
    assert_eq!(
        told["comments"][0]["shown_replies"]
            .as_array()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(told["comments"][0]["more_replies"], false);
    assert_eq!(
        told["comments"][3]["shown_replies"][0]["pk"],
        "18100000000000000"
    );
    let named: Vec<(&str, bool)> = told["replies_of"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["comment_pk"].as_str().unwrap(),
                t["found"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        named,
        [("18000000000000004", true), ("18000000000000099", false)]
    );
    assert!(told.get("cut").is_none(), "{read}");
    let sent = instagram.received_requests().await.unwrap_or_default();
    assert_eq!(threads_asked(sent), 3, "the first, then the two named");

    for wrong in [
        serde_json::json!({ "link": POST_CODE, "replies_of": ["abc"] }),
        serde_json::json!({ "link": POST_CODE, "replies_of": [18000000000000004u64] }),
        serde_json::json!({ "link": POST_CODE, "replies": 8, "replies_of": ["1", "2", "3"] }),
        serde_json::json!({ "link": POST_CODE, "comments": 21 }),
        serde_json::json!({ "link": POST_CODE, "thread": "1" }),
    ] {
        let refused = client.call("snob_post", wrong.clone()).await;
        assert_eq!(
            refused["structuredContent"]["error"]["code"], "invalid_arguments",
            "{wrong}: {refused}"
        );
    }
    let sent = instagram.received_requests().await.unwrap_or_default();
    assert_eq!(threads_asked(sent), 3, "nothing more was sent");
}

#[tokio::test]
async fn replies_are_asked_for_by_digits_and_ten_at_most() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_threads(&instagram).await;
    log_in(tmp.path(), &instagram);

    for refused in [
        &["--replies-of", "abc"][..],
        &["--replies-of", "0"],
        &["--replies-of", "-1"],
        &["--replies-of", "123456789012345678901"],
        &["--replies", "11"],
        &["--replies", "0"],
        &["--replies", "1", "-d", "1"],
        &["--replies-of", "1", "-i"],
    ] {
        let mut args = vec!["post", POST_CODE];
        args.extend_from_slice(refused);
        let out = snob(tmp.path(), Some(&instagram), &args);
        assert_eq!(out.status.code(), Some(2), "{refused:?}: {}", stderr(&out));
    }
    let mut args = vec!["post", POST_CODE, "--replies", "9"];
    args.extend([
        "--replies-of",
        "18000000000000001",
        "--replies-of",
        "18000000000000002",
    ]);
    let out = snob(tmp.path(), Some(&instagram), &args);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("11 threads"), "{}", stderr(&out));
    assert!(asked_about_the_post(&instagram).await.is_empty());
}

#[tokio::test]
async fn comments_are_read_a_page_after_another_as_far_as_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_comment_pages(&instagram).await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["post", POST_CODE, "--comments", "2", "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let listed = json(&out);
    let texts: Vec<&str> = listed["comments"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["text"].as_str())
        .collect();
    assert_eq!(texts, ["comment 1", "comment 2"]);
    assert_eq!(listed["more_comments"], true);
    let asked = asked_about_the_post(&instagram).await;
    assert_eq!(asked.len(), 3, "the info and two pages: {asked:?}");
    assert!(asked[2].1.contains("min_id="), "{asked:?}");

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["post", POST_CODE, "--comments", "20", "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let listed = json(&out);
    assert_eq!(listed["comments"].as_array().map(Vec::len), Some(3));
    assert_eq!(listed["more_comments"], false);
    assert_eq!(
        asked_about_the_post(&instagram).await.len(),
        3 + 4,
        "no fourth page"
    );

    for refused in [&["--comments", "21"][..], &["--comments", "2", "-d", "1"]] {
        let mut args = vec!["post", POST_CODE];
        args.extend_from_slice(refused);
        let out = snob(tmp.path(), Some(&instagram), &args);
        assert_eq!(out.status.code(), Some(2), "{refused:?}: {}", stderr(&out));
    }
}

#[tokio::test]
async fn pages_of_comments_count_in_the_sitting_and_pay_its_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_comment_pages(&instagram).await;
    log_in(tmp.path(), &instagram);
    let sitting = || snob_engine::fixtures::sitting_at(&database(tmp.path())).unwrap();
    snob_engine::fixtures::seed_sitting_at(
        &database(tmp.path()),
        39,
        snob_core::clock::now_ms(),
        None,
    )
    .expect("the sitting can be written");

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["post", POST_CODE, "--comments", "3", "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(
        stderr(&out).contains("between sittings before the next page of the comments"),
        "{}",
        stderr(&out)
    );
    assert_eq!(
        sitting().map(|s| (s.pages, s.rest_until)),
        Some((2, None)),
        "the first page filled the sitting, and the two after the rest began the next"
    );
}

#[tokio::test]
async fn a_link_that_names_no_post_costs_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let before = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .len();
    for link in [
        "https://example.com/p/DTYHCKvDNxy/",
        "https://www.instagram.com/someone/",
    ] {
        let out = snob(tmp.path(), Some(&instagram), &["post", link]);
        assert_eq!(out.status.code(), Some(1), "{link}: {}", stderr(&out));
    }
    let after = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .len();
    assert_eq!(before, after, "nothing was asked");
}

async fn with_its_likers(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/likers/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"users":[
                {"pk":"5001","username":"close","full_name":"Close","is_private":false,
                 "friendship_status":{"following":true,"followed_by":true}},
                {"pk":5002,"username":"other","friendship_status":{"following":false,"followed_by":false}},
                {"pk":"5003","username":"third\u200b"}],
               "user_count":12,"follow_ranking_token":"x","status":"ok"}"#,
        ))
        .mount(server)
        .await;
}

#[tokio::test]
async fn likers_without_a_terminal_or_y_exit_6_and_send_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_its_likers(&instagram).await;
    log_in(tmp.path(), &instagram);
    let before = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .len();
    let out = snob(tmp.path(), Some(&instagram), &["likers", POST_CODE]);
    assert_eq!(out.status.code(), Some(6), "{}", stderr(&out));
    assert!(stderr(&out).contains("Pass -y"), "{}", stderr(&out));
    let after = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .len();
    assert_eq!(before, after, "nothing was asked");
}

#[tokio::test]
async fn the_likers_are_the_post_then_its_likers_and_charged_to_the_day() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_its_likers(&instagram).await;
    log_in(tmp.path(), &instagram);
    let before = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .len();

    let link = format!("https://www.instagram.com/p/{POST_CODE}/liked_by/?igsh=x");
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["likers", &link, "-y", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["code"], POST_CODE);
    assert_eq!(said["likes"], 12);
    assert_eq!(said["shown"], 3);
    assert_eq!(said["complete"], false);
    let accounts = said["accounts"].as_array().unwrap();
    assert_eq!(accounts[0]["username"], "close");
    assert_eq!(accounts[0]["you_follow"], true);
    assert_eq!(accounts[1]["pk"], 5002);
    assert_eq!(accounts[1]["follows_you"], false);
    assert_eq!(accounts[2]["username"], "third", "{said}");
    assert_eq!(accounts[2]["you_follow"], serde_json::Value::Null);
    assert!(
        stderr(&out).contains("3 of the 12 accounts that liked it"),
        "{}",
        stderr(&out)
    );

    let sent: Vec<String> = instagram.received_requests().await.unwrap_or_default()[before..]
        .iter()
        .map(|r| r.url.path().to_string())
        .collect();
    assert_eq!(
        sent,
        [
            format!("/api/v1/media/{POST_PK}/info/"),
            format!("/api/v1/media/{POST_PK}/likers/"),
        ]
    );
    let asked = asked_about_the_post(&instagram).await;
    assert!(
        asked.iter().all(|(_, query, referer)| query.is_empty()
            && referer.ends_with(&format!("/p/{POST_CODE}/"))),
        "{asked:?}"
    );

    let status = snob(tmp.path(), Some(&instagram), &["status", "--json"]);
    assert_eq!(json(&status)["budget"]["accounts_left"], 2_000 - 3);

    let table = snob(
        tmp.path(),
        Some(&instagram),
        &["likers", POST_CODE, "-y", "--format", "csv"],
    );
    assert!(table.status.success(), "{}", stderr(&table));
    assert!(
        stdout(&table).starts_with("pk,username,"),
        "{}",
        stdout(&table)
    );
}

#[tokio::test]
async fn hidden_counts_withhold_the_likers_total() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"items":[{{"pk":"{POST_PK}","code":"{POST_CODE}","media_type":1,
                "user":{{"username":"me"}},"like_count":3,
                "like_and_view_counts_disabled":true}}],"status":"ok"}}"#
        )))
        .with_priority(1)
        .mount(&instagram)
        .await;
    with_a_post(&instagram).await;
    with_its_likers(&instagram).await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["likers", POST_CODE, "-y", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["likes"], serde_json::Value::Null, "{said}");
    assert_eq!(said["complete"], false);
    let line = stderr(&out);
    assert!(line.contains("the owner hid how many there are"), "{line}");
    assert!(!line.contains(" of the "), "{line}");
}

const PROGRESSIVE: &[u8] = b"\x00\x00\x00\x18ftypisom a clip";
const BEST_VIDEO: &[u8] = b"\x00\x00\x00\x18ftypdash the picture";
const BEST_AUDIO: &[u8] = b"\x00\x00\x00\x18ftypdash the sound";

async fn with_a_reel_at_its_best(server: &MockServer) {
    let base = server.uri();
    let manifest = format!(
        concat!(
            r#"<?xml version="1.0"?><MPD><Period><AdaptationSet contentType="video">"#,
            r#"<Representation bandwidth="900" mimeType="video/mp4" width="720" height="1280" FBContentLength="9">"#,
            r#"<BaseURL>{base}/low-video?a=1&amp;b=2</BaseURL></Representation>"#,
            r#"<Representation bandwidth="3000" codecs="vp09.00.40.08" mimeType="video/mp4" width="1080" height="1920" FBContentLength="30">"#,
            r#"<BaseURL>{base}/best-video?a=1&amp;b=2</BaseURL></Representation></AdaptationSet>"#,
            r#"<AdaptationSet contentType="audio"><Representation bandwidth="64" mimeType="audio/mp4" FBContentLength="20">"#,
            r#"<BaseURL>{base}/best-audio?a=1&amp;b=2</BaseURL></Representation></AdaptationSet></Period></MPD>"#
        ),
        base = base
    );
    let info = serde_json::json!({
        "items": [{
            "pk": POST_PK, "code": POST_CODE, "media_type": 2, "product_type": "clips",
            "taken_at": 1_790_000_000, "user": { "username": "me" },
            "video_versions": [{ "url": format!("{base}/clip.mp4"), "width": 720, "height": 1280 }],
            "video_dash_manifest": manifest,
        }],
        "status": "ok",
    });
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(info.to_string()))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/comments/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"comments":[],"comment_count":0,"has_more_comments":false,
               "has_more_headload_comments":false,"status":"ok"}"#,
        ))
        .mount(server)
        .await;
    for (path, body) in [
        ("/clip.mp4", PROGRESSIVE),
        ("/best-video", BEST_VIDEO),
        ("/best-audio", BEST_AUDIO),
    ] {
        Mock::given(method("GET"))
            .and(url_path(path))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.to_vec()))
            .mount(server)
            .await;
    }
}

fn parts_in(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".part"))
        .collect()
}

#[tokio::test]
async fn a_reel_is_saved_from_its_best_tracks_as_one_mp4() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_reel_at_its_best(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);
    let ffmpeg = common::fake_ffmpeg(tmp.path(), false);

    let out = command(tmp.path(), Some(&instagram))
        .args(["reel", POST_CODE, "-d", "1"])
        .env("SNOB_FFMPEG", &ffmpeg)
        .current_dir(&here)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let saved = std::fs::read(here.join(format!("me-{POST_CODE}.mp4"))).expect("the reel, here");
    assert_eq!(saved, [BEST_VIDEO, BEST_AUDIO].concat());
    assert!(parts_in(&here).is_empty(), "{:?}", parts_in(&here));
    let fetched: Vec<String> = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|r| r.url.path().to_string())
        .filter(|p| p.contains("video") || p.contains("audio") || p.ends_with(".mp4"))
        .collect();
    assert_eq!(fetched, ["/best-video", "/best-audio"], "{fetched:?}");
    let listed = command(tmp.path(), Some(&instagram))
        .args(["reel", POST_CODE, "--format", "json"])
        .output()
        .unwrap();
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let best = &listed["post"]["items"][0]["best"];
    assert_eq!(best["width"], 1080, "{listed}");
    assert_eq!(best["bytes"], 50);
    assert!(
        best["video_url"]
            .as_str()
            .unwrap()
            .ends_with("/best-video?a=1&b=2"),
        "{best}"
    );
}

#[tokio::test]
async fn without_ffmpeg_the_progressive_file_is_saved_and_the_hint_said_once() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_reel_at_its_best(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["reel", POST_CODE, "-d", "1"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let saved = std::fs::read(here.join(format!("me-{POST_CODE}.mp4"))).unwrap();
    assert_eq!(saved, PROGRESSIVE);
    assert_eq!(
        stderr(&out).matches("ffmpeg installed").count(),
        1,
        "{}",
        stderr(&out)
    );
}

#[tokio::test]
async fn quality_best_without_ffmpeg_fails_before_any_request() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_reel_at_its_best(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["reel", POST_CODE, "-d", "1", "--quality", "best"],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("ffmpeg"), "{}", stderr(&out));
    assert!(asked_about_the_post(&instagram).await.is_empty());

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["reel", POST_CODE, "-d", "1", "--quality", "compat"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stderr(&out).contains("ffmpeg"), "{}", stderr(&out));
    assert_eq!(
        std::fs::read(here.join(format!("me-{POST_CODE}.mp4"))).unwrap(),
        PROGRESSIVE
    );
}

#[tokio::test]
async fn standard_output_gets_the_progressive_file() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_reel_at_its_best(&instagram).await;
    log_in(tmp.path(), &instagram);
    let ffmpeg = common::fake_ffmpeg(tmp.path(), false);

    let out = command(tmp.path(), Some(&instagram))
        .args(["reel", POST_CODE, "-d", "1", "-o", "-"])
        .env("SNOB_FFMPEG", &ffmpeg)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(out.stdout, PROGRESSIVE);

    let refused = command(tmp.path(), Some(&instagram))
        .args(["reel", POST_CODE, "-d", "1", "-o", "-", "--quality", "best"])
        .env("SNOB_FFMPEG", &ffmpeg)
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1), "{}", stderr(&refused));
    assert!(refused.stdout.is_empty());
}

#[tokio::test]
async fn a_join_that_fails_leaves_no_part_file() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_reel_at_its_best(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);
    let ffmpeg = common::fake_ffmpeg(tmp.path(), true);

    let out = command(tmp.path(), Some(&instagram))
        .args(["reel", POST_CODE, "-d", "1"])
        .env("SNOB_FFMPEG", &ffmpeg)
        .current_dir(&here)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert_eq!(
        std::fs::read(here.join(format!("me-{POST_CODE}.mp4"))).unwrap(),
        PROGRESSIVE
    );
    assert!(stderr(&out).contains("smaller file"), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("the input is not a video"),
        "{}",
        stderr(&out)
    );
    assert!(parts_in(&here).is_empty(), "{:?}", parts_in(&here));
}

async fn with_a_story_at_its_best(server: &MockServer) {
    let base = server.uri();
    let manifest = format!(
        concat!(
            r#"<?xml version="1.0"?><MPD><Period><AdaptationSet contentType="video">"#,
            r#"<Representation bandwidth="900" mimeType="video/mp4" width="720" height="1280" FBContentLength="9">"#,
            r#"<BaseURL>{base}/low-video?a=1&amp;b=2</BaseURL></Representation>"#,
            r#"<Representation bandwidth="3000" codecs="vp09.00.40.08" mimeType="video/mp4" width="1080" height="1920" FBContentLength="30">"#,
            r#"<BaseURL>{base}/best-video?a=1&amp;b=2</BaseURL></Representation></AdaptationSet>"#,
            r#"<AdaptationSet contentType="audio"><Representation bandwidth="64" mimeType="audio/mp4" FBContentLength="20">"#,
            r#"<BaseURL>{base}/best-audio?a=1&amp;b=2</BaseURL></Representation></AdaptationSet></Period></MPD>"#
        ),
        base = base
    );
    let reel = serde_json::json!({
        "reels_media": [{ "items": [{
            "pk": "7", "media_type": 2, "taken_at": 2000, "expiring_at": 99_999_999_999u64,
            "video_versions": [{ "url": format!("{base}/clip.mp4"), "width": 720, "height": 1280 }],
            "video_dash_manifest": manifest,
        }]}],
    });
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(reel.to_string()))
        .mount(server)
        .await;
    for (path, body) in [
        ("/clip.mp4", PROGRESSIVE),
        ("/best-video", BEST_VIDEO),
        ("/best-audio", BEST_AUDIO),
    ] {
        Mock::given(method("GET"))
            .and(url_path(path))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body.to_vec()))
            .mount(server)
            .await;
    }
}

async fn videos_fetched(instagram: &MockServer) -> Vec<String> {
    instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|r| r.url.path().to_string())
        .filter(|p| p.contains("video") || p.contains("audio") || p.ends_with(".mp4"))
        .collect()
}

#[tokio::test]
async fn a_story_video_is_saved_from_its_best_tracks_as_a_post_is() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_story_at_its_best(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);
    let ffmpeg = common::fake_ffmpeg(tmp.path(), false);

    let out = command(tmp.path(), Some(&instagram))
        .args(["stories", "me", "-d", "1"])
        .env("SNOB_FFMPEG", &ffmpeg)
        .current_dir(&here)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let saved = std::fs::read(here.join("me-story-7.mp4")).expect("the story, here");
    assert_eq!(saved, [BEST_VIDEO, BEST_AUDIO].concat());
    assert!(parts_in(&here).is_empty(), "{:?}", parts_in(&here));
    assert_eq!(
        videos_fetched(&instagram).await,
        ["/best-video", "/best-audio"]
    );

    let out = command(tmp.path(), Some(&instagram))
        .args(["stories", "me", "-d", "1", "--json", "-o", "kept"])
        .env("SNOB_FFMPEG", &ffmpeg)
        .current_dir(&here)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let told = json(&out);
    assert_eq!(told["saved"][0]["file"], "me-story-7.mp4", "{told}");
    assert_eq!(told["saved"][0]["note"], serde_json::Value::Null, "{told}");
    assert!(told["saved"][0].get("note").is_some(), "{told}");
    assert_eq!(told["bytes"], BEST_VIDEO.len() + BEST_AUDIO.len(), "{told}");

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "-d", "1", "-o", "plain"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(std::fs::read(here.join("plain")).unwrap(), PROGRESSIVE);
    assert_eq!(
        stderr(&out).matches("ffmpeg installed").count(),
        1,
        "{}",
        stderr(&out)
    );

    let out = command(tmp.path(), Some(&instagram))
        .args([
            "stories",
            "me",
            "-d",
            "1",
            "--quality",
            "compat",
            "-o",
            "compat",
        ])
        .env("SNOB_FFMPEG", &ffmpeg)
        .current_dir(&here)
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(std::fs::read(here.join("compat")).unwrap(), PROGRESSIVE);

    let before = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .len();
    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "-d", "1", "--quality", "best"],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("ffmpeg"), "{}", stderr(&out));
    assert_eq!(
        instagram
            .received_requests()
            .await
            .unwrap_or_default()
            .len(),
        before,
        "refused before anything was asked"
    );
}

fn snob_from(cwd: &Path, root: &Path, instagram: &MockServer, args: &[&str]) -> Output {
    command(root, Some(instagram))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("the binary runs")
}

#[cfg(unix)]
#[tokio::test]
async fn a_walk_asked_to_stop_by_the_system_stops_as_for_ctrl_c() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(120)))
        .with_priority(1)
        .mount(&instagram)
        .await;
    let walks = || async {
        instagram
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path().ends_with("/followers/"))
            .count()
    };

    for signal in [libc::SIGTERM, libc::SIGHUP] {
        let before = walks().await;
        let mut child = command(tmp.path(), Some(&instagram))
            .arg("followers")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the binary runs");
        let asked = std::time::Instant::now();
        while walks().await == before {
            assert!(
                asked.elapsed() < std::time::Duration::from_secs(30),
                "the walk never started"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let pid = libc::pid_t::try_from(child.id()).unwrap();
        // SAFETY: `pid` is this test's own child, still running: it has not
        // been waited for.
        assert_eq!(unsafe { libc::kill(pid, signal) }, 0);

        let stopped = std::time::Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            assert!(
                stopped.elapsed() < std::time::Duration::from_secs(15),
                "signal {signal} did not stop the walk"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        };
        assert_eq!(status.code(), Some(130), "signal {signal}");
    }
}

#[tokio::test]
async fn a_walk_stops_as_for_ctrl_c_when_its_stdin_closes() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(120)))
        .with_priority(1)
        .mount(&instagram)
        .await;
    let walks = || async {
        instagram
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path().ends_with("/followers/"))
            .count()
    };

    let mut child = command(tmp.path(), Some(&instagram))
        .args(["followers", "--stop-when-stdin-closes"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the binary runs");
    let asked = std::time::Instant::now();
    while walks().await == 0 {
        assert!(
            asked.elapsed() < std::time::Duration::from_secs(30),
            "the walk never started"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    drop(child.stdin.take());

    let stopped = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            stopped.elapsed() < std::time::Duration::from_secs(15),
            "closing standard input did not stop the walk"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    assert_eq!(status.code(), Some(130));
}

#[tokio::test]
async fn the_whole_tool_end_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let here = here(&tmp);
    let run = |args: &[&str]| snob_from(&here, tmp.path(), &instagram, args);
    let names = |value: &serde_json::Value| -> Vec<String> {
        value
            .as_array()
            .expect("a list")
            .iter()
            .map(|u| u["username"].as_str().unwrap().to_string())
            .collect()
    };

    let out = run(&["followers"]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));

    log_in(tmp.path(), &instagram);

    let out = run(&["whoami", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(json(&out)["username"], "me");

    let out = run(&["followers"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(names(&json(&out)), ["user0", "user1", "user2"]);
    let out = run(&["following"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(names(&json(&out)), ["user0", "user1"]);

    let out = run(&["unfollowers", "--cache"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(names(&json(&out)).is_empty(), "{}", stdout(&out));
    let out = run(&["fans", "--cache"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(names(&json(&out)), ["user2"]);
    let out = run(&["friends", "--cache"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(names(&json(&out)), ["user0", "user1"]);

    let out = run(&["scan", "--cache", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let scan = json(&out);
    assert_eq!(scan["counts"]["followers"], 3, "{scan}");
    assert_eq!(scan["counts"]["following"], 2, "{scan}");
    assert_eq!(scan["counts"]["fans"], 1, "{scan}");
    assert_eq!(scan["counts"]["friends"], 2, "{scan}");
    assert_eq!(scan["counts"]["unfollowers"], 0, "{scan}");
    assert_eq!(scan["lists"]["followers"]["source"], "cached", "{scan}");

    let out = run(&["followers", "--cache", "--limit", "1"]);
    assert_eq!(names(&json(&out)), ["user0"]);
    std::fs::write(here.join("skip.txt"), "@ user1\n# a comment\nUSER0\n").unwrap();
    let out = run(&["followers", "--cache", "--exclude-list", "skip.txt"]);
    assert_eq!(names(&json(&out)), ["user2"], "{}", stderr(&out));

    for (file, expect) in [
        ("list.csv", "user0"),
        ("list.md", "| [user0](https://www.instagram.com/user0/)"),
        ("list.ndjson", "\"username\":\"user0\""),
        ("list.json", "\"username\": \"user0\""),
    ] {
        let out = run(&["followers", "--cache", "-o", file]);
        assert!(out.status.success(), "{file}: {}", stderr(&out));
        let written = std::fs::read_to_string(here.join(file)).expect(file);
        assert!(written.contains(expect), "{file}: {written}");
        assert_eq!(
            stdout(&out),
            "",
            "{file}: the result went to the file, not the screen"
        );
    }
    let out = run(&["followers", "--cache", "-o", "list.xlsx"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let workbook = std::fs::read(here.join("list.xlsx")).unwrap();
    assert_eq!(&workbook[..2], b"PK", "an xlsx is a zip");
    assert!(
        run(&["followers", "--cache", "-o", "list.csv"])
            .status
            .success()
    );

    let out = run(&["logout"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("Session deleted"), "{}", stdout(&out));
    let out = run(&["followers", "--cache"]);
    assert_eq!(out.status.code(), Some(3));

    let out = run(&["purge", "--dry-run"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Nothing was deleted"),
        "{}",
        stdout(&out)
    );
    assert!(
        tmp.path().join("data").is_dir(),
        "a dry run deletes nothing"
    );
    let out = run(&["purge"]);
    assert_eq!(
        out.status.code(),
        Some(6),
        "a question nobody could answer is not a yes: {}",
        stderr(&out)
    );
    assert!(tmp.path().join("data").is_dir());
    let out = run(&["purge", "--yes"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(
        !tmp.path().join("data").exists(),
        "purge left the data directory behind"
    );
    assert!(here.join("list.csv").is_file());
}

#[test]
fn a_failure_is_json_when_the_answer_would_have_been() {
    let tmp = tempfile::tempdir().unwrap();

    let out = snob(tmp.path(), None, &["followers", "--format", "json"]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    let told: serde_json::Value =
        serde_json::from_str(stderr(&out).trim()).expect("standard error is one JSON object");
    assert_eq!(told["error"]["code"], "no_session");
    assert_eq!(told["error"]["exit"], 3);
    assert_eq!(told["error"]["message"], "no session is stored");
    assert_eq!(told["error"]["hint"], "run \"snob login\"");
    assert_eq!(
        stdout(&out),
        "",
        "nothing on standard output to mistake for a result"
    );

    let out = snob(tmp.path(), None, &["followers", "--format", "md"]);
    assert_eq!(out.status.code(), Some(3));
    let said = stderr(&out);
    assert!(said.contains("error: no session is stored"), "{said}");
    assert!(said.contains("hint:  run \"snob login\""), "{said}");
}

#[test]
fn logout_removes_every_browser_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let profiles = data.join("browser-profile");
    let seeded = [
        profiles.join("42").join("Default").join("Cookies"),
        profiles.join("43").join("Local State"),
        profiles.join("login-7").join("Local State"),
        data.join("browser-profile.moving").join("Local State"),
    ];
    for file in &seeded {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"x").unwrap();
    }

    let out = snob(tmp.path(), None, &["logout"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("Browser profiles deleted"),
        "{}",
        stdout(&out)
    );
    assert!(!profiles.exists());
    assert!(!data.join("browser-profile.moving").exists());
}

#[test]
fn a_closed_pipe_ends_the_output_and_not_the_program() {
    use std::process::Stdio;

    let tmp = tempfile::tempdir().unwrap();
    let mut child = command(tmp.path(), None)
        .args(["watch", "status"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("the binary finishes");

    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!said.contains("panicked"), "{said}");
    assert!(
        out.status.code().is_some_and(|code| code <= 1),
        "a closed pipe exited {:?}: {said}",
        out.status
    );
}

#[tokio::test]
async fn a_story_is_downloaded_under_the_name_the_listing_implies() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "--download", "1"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert_eq!(
        std::fs::read(here.join("me-story-1.jpg"))
            .expect("the story was written where the command ran"),
        b"\xff\xd8\xff\xe0 a picture"
    );

    let fetched_before = instagram
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/big.jpg")
        .count();
    let again = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "--download", "1"],
    );
    assert!(
        again.status.success(),
        "{}{}",
        stdout(&again),
        stderr(&again)
    );
    assert!(
        stderr(&again).contains("Already saved"),
        "{}",
        stderr(&again)
    );
    let fetched_after = instagram
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/big.jpg")
        .count();
    assert_eq!(
        fetched_before, fetched_after,
        "the story was fetched again for a file already on disk"
    );
    assert_eq!(
        std::fs::read(here.join("me-story-1.jpg")).unwrap(),
        b"\xff\xd8\xff\xe0 a picture",
        "the file on disk was left alone"
    );
}

#[tokio::test]
async fn a_leftover_part_file_is_replaced_and_never_taken_for_the_story() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);
    let leftover = here.join("me-story-1.part");
    std::fs::write(&leftover, b"half of").unwrap();
    let stale = std::time::SystemTime::now() - std::time::Duration::from_secs(7 * 60 * 60);
    std::fs::File::options()
        .write(true)
        .open(&leftover)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(stale))
        .unwrap();

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "--download", "1"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(
        !here.join("me-story-1.part").exists(),
        "the leftover was not cleaned up"
    );
    assert_eq!(
        std::fs::read(here.join("me-story-1.jpg")).unwrap(),
        b"\xff\xd8\xff\xe0 a picture"
    );
    assert!(
        stderr(&out).contains("Saved ") && !stderr(&out).contains("Already"),
        "{}",
        stderr(&out)
    );
}

#[tokio::test]
async fn all_stories_land_in_the_directory_that_was_named() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "--all", "-o", "saved"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(here.join("saved").join("me-story-1.jpg").is_file());
    assert!(here.join("saved").join("me-story-2.mp4").is_file());
    assert!(
        !here.join("me-story-1.jpg").exists(),
        "a story leaked into the working directory"
    );

    let fetched_before = instagram.received_requests().await.unwrap().len();
    let again = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "--all", "-o", "saved"],
    );
    assert!(again.status.success(), "{}", stderr(&again));
    let said = stderr(&again);
    assert_eq!(
        said.matches("Already saved").count(),
        2,
        "both stories should be reported as already saved: {said}"
    );
    let fetched_after = instagram.received_requests().await.unwrap().len();
    assert!(
        fetched_after - fetched_before <= 2,
        "media was fetched again for files already on disk: {} requests",
        fetched_after - fetched_before
    );
    assert!(
        !instagram
            .received_requests()
            .await
            .unwrap()
            .iter()
            .skip(fetched_before)
            .any(|r| r.url.path() == "/big.jpg" || r.url.path() == "/clip.mp4"),
        "a media URL was requested on the second run"
    );
}

#[tokio::test]
async fn a_failed_story_is_reported_by_number_among_the_saved_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let base = instagram.uri();
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"reels_media":[{{"items":[
                {{"pk":"1","media_type":1,"taken_at":1000,"expiring_at":99999999999,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/one.jpg","width":1080,"height":1920}}]}}}},
                {{"pk":"2","media_type":1,"taken_at":2000,"expiring_at":99999999999,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/gone.jpg","width":1080,"height":1920}}]}}}},
                {{"pk":"3","media_type":1,"taken_at":3000,"expiring_at":99999999999,
                 "image_versions2":{{"candidates":[
                    {{"url":"{base}/three.jpg","width":1080,"height":1920}}]}}}}
            ]}}]}}"#
        )))
        .mount(&instagram)
        .await;
    for name in ["/one.jpg", "/three.jpg"] {
        Mock::given(method("GET"))
            .and(url_path(name))
            .respond_with(
                ResponseTemplate::new(200).set_body_bytes(b"\xff\xd8\xff\xe0 a picture".to_vec()),
            )
            .mount(&instagram)
            .await;
    }
    Mock::given(method("GET"))
        .and(url_path("/gone.jpg"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "-d", "all"],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let said = stderr(&out);
    assert!(here.join("me-story-1.jpg").is_file(), "{said}");
    assert!(here.join("me-story-3.jpg").is_file(), "{said}");
    assert!(!here.join("me-story-2.jpg").exists());
    assert!(
        !here.join("me-story-2.part").exists(),
        "a refused download left its partial behind: {said}"
    );
    assert!(
        said.contains("1 of 3 stories could not be downloaded"),
        "{said}"
    );
    assert!(
        said.contains("\\n2: ") || said.contains("\n2: "),
        "the failure is named by number: {said}"
    );
    assert!(
        said.contains("Saved 1: ") && said.contains("Saved 3: "),
        "{said}"
    );
}

fn log_in_writing(root: &Path, instagram: &MockServer) {
    let out = paste(root, instagram, SESSIONID, &["--csrftoken", "SANDBOXTOKEN"]);
    assert!(
        out.status.success(),
        "the sandbox could not log in to write: {}{}",
        stdout(&out),
        stderr(&out)
    );
}

#[tokio::test]
async fn a_write_without_a_csrf_token_never_reaches_instagram() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let before = posted(&instagram).await.len();

    let out = snob(tmp.path(), Some(&instagram), &["unfollow", "someone", "-y"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("CSRF"), "{}", stderr(&out));
    assert_eq!(
        posted(&instagram).await.len(),
        before,
        "the refusal must happen before any request goes out"
    );
}

#[tokio::test]
async fn a_write_nobody_could_confirm_is_not_made() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "someone"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"data":{"user":{"id":"9001","username":"someone","followed_by_viewer":false}}}"#,
        ))
        .with_priority(1)
        .mount(&instagram)
        .await;
    log_in_writing(tmp.path(), &instagram);

    let out = snob(tmp.path(), Some(&instagram), &["follow", "someone"]);
    assert_eq!(
        out.status.code(),
        Some(6),
        "{}{}",
        stdout(&out),
        stderr(&out)
    );
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["follow", "someone", "--json"],
    );
    assert_eq!(out.status.code(), Some(6), "{}", stderr(&out));
    let told: serde_json::Value =
        serde_json::from_str(stderr(&out).lines().last().unwrap_or_default())
            .expect("the last line of standard error is JSON");
    assert_eq!(told["error"]["code"], "interrupted", "{told}");
    assert!(
        posted(&instagram)
            .await
            .iter()
            .all(|r| r.method != wiremock::http::Method::POST),
        "nothing may be sent without an answer"
    );
}

#[tokio::test]
async fn a_confirmed_unfollow_sends_one_post() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    serve_an_unfollow(&instagram).await;
    log_in_writing(tmp.path(), &instagram);
    common::remember_doc_ids(tmp.path());

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["unfollow", "someone", "-y", "--json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let told = json(&out);
    assert_eq!(told["action"], "unfollow", "{told}");
    assert_eq!(told["outcome"], "unfollowed", "{told}");
    assert_eq!(told["changed"], true, "{told}");
    assert_eq!(told["target"]["username"], "someone", "{told}");

    let writes: Vec<_> = posted(&instagram)
        .await
        .into_iter()
        .filter(|r| r.method == wiremock::http::Method::POST)
        .collect();
    assert_eq!(writes.len(), 1, "one account, one write");
    assert_eq!(writes[0].url.path(), "/api/graphql");
    assert_eq!(
        writes[0].headers.get("x-csrftoken").unwrap(),
        "SANDBOXTOKEN"
    );
    let sent = String::from_utf8_lossy(&writes[0].body);
    assert!(
        sent.contains("fb_api_req_friendly_name=usePolarisUnfollowMutation"),
        "{sent}"
    );
    assert!(sent.contains("fb_dtsg=DTSG"), "{sent}");
    assert!(sent.contains("target_user_id"), "{sent}");
}

#[tokio::test]
async fn a_follow_that_became_a_request_is_written_down_as_one() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/private.one/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<html>{"define":[["DTSGInitData",[],{"token":"DTSG"},1],
               ["LSD",[],{"token":"LSD"},2],
               ["PolarisViewer",[],{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"},3]]}
               <script src="https://static.cdninstagram.com/rsrc.php/v4/a.js"></script></html>"#,
        ))
        .with_priority(1)
        .mount(&instagram)
        .await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "private.one"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"data":{"user":{"id":"9003","username":"private.one","is_private":true,"followed_by_viewer":false,"requested_by_viewer":false}}}"#,
        ))
        .with_priority(1)
        .mount(&instagram)
        .await;
    Mock::given(method("POST"))
        .and(url_path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(r#"{"result":"requested","status":"ok"}"#),
        )
        .with_priority(1)
        .mount(&instagram)
        .await;
    log_in_writing(tmp.path(), &instagram);
    common::remember_doc_ids(tmp.path());

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["follow", "private.one", "-y", "--json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert_eq!(json(&out)["outcome"], "requested");

    let written = snob_engine::fixtures::own_writes_at(&database(tmp.path())).unwrap();
    assert_eq!(written, [(Pk::new(9003), "request".to_string())]);
}

#[tokio::test]
async fn unfollowing_somebody_you_do_not_follow_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "stranger"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"data":{"user":{"id":"9002","username":"stranger","followed_by_viewer":false,"requested_by_viewer":false}}}"#,
        ))
        .with_priority(1)
        .mount(&instagram)
        .await;
    log_in_writing(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["unfollow", "stranger", "-y"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(stderr(&out).contains("do not follow"), "{}", stderr(&out));

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["unfollow", "stranger", "-y", "--json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let told = json(&out);
    assert_eq!(told["outcome"], "not_following", "{told}");
    assert_eq!(told["changed"], false, "{told}");

    assert!(
        posted(&instagram)
            .await
            .iter()
            .all(|r| r.method != wiremock::http::Method::POST),
        "nothing needed changing, so nothing should have been sent"
    );
}

#[tokio::test]
async fn an_empty_story_tray_prints_its_empty_document() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"reels_media":[]}"#))
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["stories", "me", "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let listed = json(&out);
    assert_eq!(listed["username"], "me");
    assert_eq!(listed["stories"], serde_json::json!([]));
}

#[tokio::test]
async fn a_hidden_highlight_tray_is_null_in_json() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "stranger"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"data":{"user":{"id":"9002","username":"stranger","is_private":true,"followed_by_viewer":false}}}"#,
        ))
        .with_priority(1)
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["highlights", "stranger", "--format", "json"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let listed = json(&out);
    assert_eq!(listed["username"], "stranger");
    assert!(listed["highlights"].is_null(), "{listed}");
}

#[tokio::test]
async fn a_refusal_stops_the_highlight_downloads_with_its_own_code() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path(format!(
            "/api/v1/highlights/{PK}/highlights_tray/"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"tray":[
                {"id":"highlight:100","title":"a","media_count":1},
                {"id":"highlight:200","title":"b","media_count":1},
                {"id":"highlight:300","title":"c","media_count":1}
            ],"status":"ok"}"#,
        ))
        .mount(&instagram)
        .await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/feed/reels_media/"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_string(r#"{"message":"login_required","status":"fail"}"#),
        )
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["highlights", "me", "-d", "all"],
    );
    assert_eq!(
        out.status.code(),
        Some(3),
        "{}{}",
        stdout(&out),
        stderr(&out)
    );
    let said = stderr(&out);
    assert!(said.contains("3 of 3 highlights"), "{said}");
    assert!(said.contains("not tried after that: 2, 3"), "{said}");
    let opened = posted(&instagram)
        .await
        .iter()
        .filter(|r| r.url.path().contains("reels_media"))
        .count();
    assert_eq!(
        opened, 1,
        "every entry after the refusal was asked for anyway"
    );
}

#[tokio::test]
async fn an_old_layout_moves_under_its_account() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let first = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "--format", "json"],
    );
    assert!(first.status.success(), "{}", stderr(&first));

    let data = tmp.path().join("data");
    let mine = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    for name in ["snob.db", "snob.db-wal", "snob.db-shm", "session.json"] {
        let from = mine.dir().join(name);
        if from.exists() {
            std::fs::rename(&from, data.join(name)).unwrap();
        }
    }
    std::fs::remove_file(data.join("accounts.toml")).unwrap();

    let out = snob(tmp.path(), None, &["whoami", "--offline", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["pk"], PK.get(), "{said}");
    assert_eq!(
        said["storage_path"].as_str().map(Path::new),
        Some(mine.session_file().as_path())
    );
    assert!(!data.join("snob.db").exists() && !data.join("session.json").exists());
    assert!(mine.db_file().exists());

    let out = snob(
        tmp.path(),
        None,
        &["followers", "--offline", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
}

#[tokio::test]
async fn the_account_is_named_by_the_flag_or_the_environment() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;

    let nobody = snob(tmp.path(), None, &["followers", "--account", "me"]);
    assert_eq!(nobody.status.code(), Some(3), "{}", stderr(&nobody));

    log_in(tmp.path(), &instagram);
    let whoami = |env: &[(&str, &str)], args: &[&str]| {
        let mut all = vec!["whoami", "--offline", "--json"];
        all.extend_from_slice(args);
        snob_with(tmp.path(), None, env, &all)
    };

    for (env, args) in [
        (&[][..], &["--account", "42"][..]),
        (&[][..], &["--account", "ME"][..]),
        (&[("SNOB_ACCOUNT", "me")][..], &[][..]),
        (&[("SNOB_ACCOUNT", "nobody")][..], &["--account", "me"][..]),
    ] {
        let out = whoami(env, args);
        assert!(out.status.success(), "{env:?} {args:?}: {}", stderr(&out));
        let said = json(&out);
        assert_eq!(said["pk"], PK.get(), "{said}");
    }

    for (env, args) in [
        (&[][..], &["--account", "nobody"][..]),
        (&[("SNOB_ACCOUNT", "nobody")][..], &[][..]),
    ] {
        let out = whoami(env, args);
        assert_eq!(out.status.code(), Some(1), "{env:?} {args:?}");
        let told: serde_json::Value = serde_json::from_str(stderr(&out).trim())
            .expect("the refusal is JSON, as the answer would have been");
        assert!(
            told["error"]["message"]
                .as_str()
                .is_some_and(|m| m.contains("@nobody")),
            "{told}"
        );
    }
}

#[tokio::test]
async fn push_backs_on_two_accounts_stop_every_account() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);

    const OTHER: Pk = Pk::new(7);
    const THIRD: Pk = Pk::new(8);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    snob_engine::session::account::register_for_test(&paths, OTHER, "other", false).unwrap();
    snob_engine::session::account::register_for_test(&paths, THIRD, "third", false).unwrap();
    let now = snob_core::clock::now_ms();
    let hour = std::time::Duration::from_secs(3600);
    snob_engine::fixtures::shared_record_pushback(&paths, OTHER, now, now + hour, "429").unwrap();
    snob_engine::fixtures::shared_record_pushback(&paths, THIRD, now, now + 2 * hour, "429")
        .unwrap();
    let asked = instagram.received_requests().await.unwrap().len();

    let out = snob(tmp.path(), Some(&instagram), &["followers"]);
    assert_eq!(out.status.code(), Some(5), "{}", stderr(&out));
    let said = stderr(&out);
    assert!(said.contains("every account is paused until"), "{said}");
    assert!(said.contains("@other and @third"), "{said}");

    let out = snob(tmp.path(), Some(&instagram), &["whoami"]);
    let said = stderr(&out);
    assert!(said.contains("Every account is paused until"), "{said}");

    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        asked,
        "nothing is sent while the brake stands"
    );
}

#[tokio::test]
async fn the_active_account_is_listed_and_moved() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;

    let empty = snob(tmp.path(), None, &["account", "list", "--json"]);
    assert!(empty.status.success(), "{}", stderr(&empty));
    let said = json(&empty);
    assert_eq!(said["accounts"], serde_json::json!([]), "{said}");

    log_in(tmp.path(), &instagram);
    const SIGNED_OUT: Pk = Pk::new(7);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    snob_engine::session::account::register_for_test(&paths, SIGNED_OUT, "gone", false).unwrap();

    let list = |args: &[&str]| {
        let mut all = vec!["account", "list", "--json"];
        all.extend_from_slice(args);
        let out = snob(tmp.path(), None, &all);
        assert!(out.status.success(), "{}", stderr(&out));
        json(&out)
    };
    let said = list(&[]);
    assert_eq!(said["active"], PK.get(), "{said}");
    assert_eq!(said["viewer"]["pk"], PK.get(), "{said}");
    let accounts = said["accounts"].as_array().unwrap();
    let me = &accounts[0];
    assert_eq!((&me["pk"], &me["active"]), (&PK.get().into(), &true.into()));
    assert_eq!(me["session"], "file", "{said}");
    assert!(me["last_used"].is_i64(), "{said}");
    let other = &accounts[1];
    assert_eq!(other["username"], "gone");
    assert!(
        other["session"].is_null() && other["last_used"].is_null(),
        "{said}"
    );
    let said = list(&["--account", "gone"]);
    assert_eq!(
        (said["viewer"]["pk"].clone(), said["active"].clone()),
        (SIGNED_OUT.get().into(), PK.get().into())
    );

    let prose = snob(tmp.path(), None, &["account", "list"]);
    let table = stdout(&prose);
    assert!(
        table.lines().any(|line| line.starts_with("* @me ")),
        "{table}"
    );
    assert!(
        table
            .lines()
            .any(|line| line.starts_with("  @gone ") && line.contains("no session")),
        "{table}"
    );

    let moved = snob(tmp.path(), None, &["account", "use", "@GONE"]);
    assert!(moved.status.success(), "{}", stderr(&moved));
    assert_eq!(stdout(&moved).trim(), "Active account: @gone (was @me)");
    assert!(stderr(&moved).contains("no session"), "{}", stderr(&moved));
    assert_eq!(list(&[])["active"], SIGNED_OUT.get());
    let whoami = snob(tmp.path(), None, &["whoami", "--offline"]);
    assert_eq!(whoami.status.code(), Some(3), "{}", stderr(&whoami));

    let back = snob(tmp.path(), None, &["account", "use", "42"]);
    assert_eq!(stdout(&back).trim(), "Active account: @me (was @gone)");
    assert!(!stderr(&back).contains("no session"), "{}", stderr(&back));

    let nobody = snob(tmp.path(), None, &["account", "use", "nobody"]);
    assert_eq!(nobody.status.code(), Some(1), "{}", stderr(&nobody));
    assert!(
        stderr(&nobody).contains("snob account list"),
        "{}",
        stderr(&nobody)
    );
    assert_eq!(list(&[])["active"], PK.get());
}

const OTHER: Pk = Pk::new(43);
const OTHER_SESSIONID: &str = "43%3Asandbox%3A17";

async fn knows_the_other_account(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/users/{OTHER}/info/")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"{"user":{"pk":43,"username":"other","full_name":"Other"}}"#),
        )
        .mount(server)
        .await;
}

fn paste(root: &Path, instagram: &MockServer, sessionid: &str, args: &[&str]) -> Output {
    let mut all = vec!["login", "--paste", "--user-agent", UA];
    all.extend_from_slice(args);
    snob_typing(root, instagram, &all, &format!("{sessionid}\n"))
}

async fn two_accounts(root: &Path) -> MockServer {
    let instagram = fake_instagram(3, 2).await;
    knows_the_other_account(&instagram).await;
    log_in(root, &instagram);
    let out = paste(root, &instagram, OTHER_SESSIONID, &[]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let paths = snob_engine::local::paths::AppPaths::rooted_at(root);
    for pk in [PK, OTHER] {
        let profile = paths.browser_profile_for(pk);
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("Local State"), b"x").unwrap();
    }
    instagram
}

fn budget(db: &Path) -> String {
    let rows: Vec<String> = snob_engine::fixtures::rate_budget_rows_at(db)
        .unwrap()
        .into_iter()
        .map(|(bucket, tat_ms)| format!("{bucket}={tat_ms}"))
        .collect();
    rows.join(",")
}

#[tokio::test]
async fn a_second_account_signs_in_beside_the_first() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    knows_the_other_account(&instagram).await;
    log_in(tmp.path(), &instagram);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let mine = budget(&paths.account(PK).db_file());

    let out = paste(tmp.path(), &instagram, OTHER_SESSIONID, &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        !stderr(&out).contains("already a session"),
        "{}",
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("Active account: @other (was @me)"),
        "{}",
        stdout(&out)
    );

    assert_eq!(budget(&paths.account(PK).db_file()), mine);
    assert!(!budget(&paths.account(OTHER).db_file()).is_empty());

    let out = snob(tmp.path(), None, &["whoami", "--offline", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["pk"], OTHER.get(), "{said}");
    assert_eq!(said["viewer"]["pk"], OTHER.get(), "{said}");
    assert_eq!(said["viewer"]["username"], "other", "{said}");
    let out = snob(
        tmp.path(),
        None,
        &["--account", "me", "whoami", "--offline", "--json"],
    );
    let said = json(&out);
    assert_eq!(said["viewer"]["pk"], PK.get(), "{said}");

    let out = paste(tmp.path(), &instagram, OTHER_SESSIONID, &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stdout(&out).contains("Active account"), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("already a session for @other"),
        "{}",
        stderr(&out)
    );
}

#[tokio::test]
async fn a_login_is_for_the_account_named_or_for_a_new_one() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;

    let out = paste(tmp.path(), &instagram, SESSIONID, &["--account", "me"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("already a session for @me"),
        "{}",
        stderr(&out)
    );
    assert!(
        stdout(&out).contains("Active account: @me (was @other)"),
        "{}",
        stdout(&out)
    );

    let out = paste(tmp.path(), &instagram, OTHER_SESSIONID, &["--add"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("already a session for @other"),
        "{}",
        stderr(&out)
    );

    for both in [
        &["login", "--add", "--account", "me"][..],
        &["--account", "me", "login", "--add"][..],
    ] {
        let out = snob(tmp.path(), None, both);
        assert_eq!(out.status.code(), Some(2), "{both:?}: {}", stderr(&out));
    }
}

#[tokio::test]
async fn logging_one_account_out_leaves_the_other() {
    let tmp = tempfile::tempdir().unwrap();
    let _instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let (me, other) = (paths.account(PK), paths.account(OTHER));

    let out = snob(tmp.path(), None, &["logout"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("Session deleted"), "{}", stdout(&out));
    assert!(!other.session_file().exists() && !other.browser_profile().exists());
    assert!(other.db_file().exists());
    assert!(me.session_file().exists() && me.browser_profile().exists());

    let out = snob(tmp.path(), None, &["account", "list", "--json"]);
    let said = json(&out);
    assert_eq!(said["active"], OTHER.get(), "{said}");
    assert!(said["accounts"][1]["session"].is_null(), "{said}");
    assert_eq!(said["accounts"][0]["session"], "file", "{said}");

    let out = snob(tmp.path(), None, &["whoami", "--offline", "--json"]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    let said = failure(&out);
    assert_eq!(said["viewer"]["pk"], OTHER.get(), "{said}");

    let out = snob(tmp.path(), None, &["logout", "--all"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!me.session_file().exists());
    assert!(!paths.browser_profile().exists());
    assert!(me.db_file().exists() && other.db_file().exists());
}

#[tokio::test]
async fn a_logout_with_no_account_resolved_takes_every_session() {
    let tmp = tempfile::tempdir().unwrap();
    let _instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    std::fs::remove_file(paths.registry_file()).unwrap();

    let out = snob(tmp.path(), None, &["logout"]);

    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("Session deleted"), "{}", stdout(&out));
    for pk in [PK, OTHER] {
        assert!(!paths.account(pk).session_file().exists(), "{pk}");
    }
    assert!(!paths.browser_profile().exists());
}

#[tokio::test]
async fn a_logout_naming_an_account_never_takes_every_session() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    std::fs::remove_file(paths.registry_file()).unwrap();
    let all_kept = || {
        [PK, OTHER]
            .iter()
            .all(|pk| paths.account(*pk).session_file().exists())
            && paths.browser_profile().exists()
    };

    for out in [
        snob(tmp.path(), None, &["--account", "me", "logout"]),
        snob_with(tmp.path(), None, &[("SNOB_ACCOUNT", "43")], &["logout"]),
    ] {
        assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
        assert!(
            stderr(&out).contains("nothing was signed out"),
            "{}",
            stderr(&out)
        );
        assert!(all_kept());
    }

    #[cfg(feature = "mcp")]
    {
        let mut client = McpClient::start(tmp.path(), &instagram, &["--any-account"]).await;
        let refused = client
            .call("snob_logout", serde_json::json!({ "account": "me" }))
            .await;
        assert_eq!(refused["isError"], true, "{refused}");
        assert_eq!(
            refused["structuredContent"]["error"]["code"], "no_such_account",
            "asked nothing: {refused}"
        );
        assert!(all_kept());
    }
    let _ = instagram;
}

#[tokio::test]
async fn a_login_with_none_active_adds_its_account() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    snob_engine::session::account::clear_active_for_test(&paths).unwrap();

    let out = paste(tmp.path(), &instagram, OTHER_SESSIONID, &[]);

    assert!(out.status.success(), "{}", stderr(&out));
    let registry = snob_engine::session::account::load_registry(&paths).unwrap();
    assert_eq!(registry.active, Some(OTHER));
}

#[tokio::test]
async fn purging_one_account_leaves_the_other() {
    let tmp = tempfile::tempdir().unwrap();
    let _instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let (me, other) = (paths.account(PK), paths.account(OTHER));
    configure(
        tmp.path(),
        "schema = 2\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\nviewer = 43\n",
    );

    let everything = snob_with(
        tmp.path(),
        None,
        &[("SNOB_ACCOUNT", "other")],
        &["purge", "--dry-run"],
    );
    assert!(everything.status.success(), "{}", stderr(&everything));
    let data = paths.data_dir().display().to_string();
    assert!(
        stdout(&everything).lines().any(|line| line.trim() == data),
        "{}",
        stdout(&everything)
    );

    let out = snob(tmp.path(), None, &["--account", "other", "purge", "--yes"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(stderr(&out).contains("watch.toml"), "{}", stderr(&out));
    assert!(!other.dir().exists() && !other.browser_profile().exists());
    assert!(me.session_file().exists() && me.db_file().exists());
    assert!(me.browser_profile().exists());
    assert!(tmp.path().join("config").join("watch.toml").exists());

    let registry = snob_engine::session::account::load_registry(&paths).unwrap();
    assert!(registry.get(OTHER).is_none() && registry.get(PK).is_some());
    let out = snob(tmp.path(), None, &["whoami", "--offline", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(
        said["pk"],
        PK.get(),
        "the one account left is the one in use"
    );

    let unknown = snob(tmp.path(), None, &["--account", "other", "purge", "--yes"]);
    assert_eq!(unknown.status.code(), Some(1), "{}", stderr(&unknown));
}

#[test]
fn status_with_no_session_exits_three() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [&["status", "--json"][..], &["status", "--budget", "--json"]] {
        let out = snob(tmp.path(), None, args);
        assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
        let said = failure(&out);
        assert_eq!(said["error"]["code"], "no_session", "{said}");
        assert_eq!(said["error"]["hint"], "run \"snob login\"", "{said}");
    }
}

#[tokio::test]
async fn a_session_signed_out_of_here_is_said_as_such_and_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    snob_engine::local::paths::AppPaths::rooted_at(tmp.path())
        .account(PK)
        .sign_out()
        .unwrap();
    let before = instagram.received_requests().await.unwrap().len();
    let here = |said: &str| said.contains("signed out on this computer");

    for args in [&["status", "--json"][..], &["whoami", "--json"]] {
        let out = snob(tmp.path(), Some(&instagram), args);
        assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
        let said = failure(&out);
        assert_eq!(said["error"]["code"], "no_session", "{said}");
        assert!(here(said["error"]["message"].as_str().unwrap()), "{said}");
    }
    let out = snob(tmp.path(), Some(&instagram), &["whoami"]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    assert!(
        stdout(&out).contains("signed out on this computer"),
        "{}",
        stdout(&out)
    );

    let out = snob(tmp.path(), Some(&instagram), &["followers", "--refresh"]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    let said = stderr(&out);
    assert!(here(&said), "{said}");
    assert!(said.contains("snob login"), "{said}");
    assert!(!said.contains("expired"), "{said}");

    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "nothing was sent"
    );
}

#[tokio::test]
async fn status_reports_the_budget_and_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let before = instagram.received_requests().await.unwrap().len();

    let out = snob(tmp.path(), Some(&instagram), &["status", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let said = json(&out);
    for section in ["session", "budget", "cooldown", "lists", "watch"] {
        assert!(said.get(section).is_some(), "{section} missing: {said}");
    }
    assert_eq!(said["session"]["pk"], PK.get());
    assert_eq!(
        said["session"]["storage"], "file",
        "where the session was found, which a sandbox keeps in a file"
    );
    assert_eq!(said["budget"]["writes"]["left"], 3);
    assert_eq!(said["budget"]["accounts_left"], 2_000);
    assert_eq!(said["cooldown"]["active"], false);
    assert_eq!(
        said["lists"]["followers"]["taken_at"],
        serde_json::Value::Null
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["status", "--budget", "--json"],
    );
    let said = json(&out);
    let keys: Vec<&String> = said.as_object().unwrap().keys().collect();
    assert_eq!(keys, vec!["budget", "viewer"]);

    let text = snob(tmp.path(), Some(&instagram), &["status"]);
    assert!(text.status.success(), "{}", stderr(&text));
    assert!(stdout(&text).contains("Requests"), "{}", stdout(&text));

    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "status sent a request"
    );
}

#[tokio::test]
async fn status_says_how_long_the_answers_of_a_walk_took() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);

    let out = snob(tmp.path(), Some(&instagram), &["followers"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let before = instagram.received_requests().await.unwrap().len();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["status", "--answers", "--json"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let said = json(&out);
    let keys: Vec<&String> = said.as_object().unwrap().keys().collect();
    assert_eq!(keys, vec!["answers", "viewer"]);
    let answers = &said["answers"];
    assert!(answers["count"].as_u64().unwrap() >= 1, "{answers}");
    assert_eq!(answers["refused"], 0, "{answers}");
    assert!(answers["median_ms"].as_u64().is_some(), "{answers}");
    assert_eq!(answers["via"], "direct", "{answers}");
    assert_eq!(answers["slowing_ms"], serde_json::Value::Null, "{answers}");

    let text = snob(tmp.path(), Some(&instagram), &["status", "--answers"]);
    assert!(text.status.success(), "{}", stderr(&text));
    assert!(stdout(&text).contains("at the median"), "{}", stdout(&text));
    assert!(stdout(&text).contains("as usual"), "{}", stdout(&text));

    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "status sent a request"
    );
}

#[tokio::test]
async fn status_in_a_cooldown_exits_five_and_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    snob_engine::session::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();

    let out = snob(tmp.path(), Some(&instagram), &["status", "--json"]);
    assert_eq!(out.status.code(), Some(5), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["cooldown"]["active"], true);
    assert_eq!(said["cooldown"]["last"]["reason"], "429");
    assert_eq!(said["cooldown"]["last"]["strikes"], 1);
    assert!(said["cooldown"]["until"].as_i64().is_some());
    assert_eq!(said["budget"]["accounts_ceiling"], 1_000);

    let out = snob(tmp.path(), Some(&instagram), &["status", "--lists"]);
    assert_eq!(out.status.code(), Some(5), "{}", stderr(&out));
}

#[tokio::test]
async fn status_makes_no_database() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let db = database(tmp.path());
    for suffix in ["", "-wal", "-shm"] {
        let file = std::path::PathBuf::from(format!("{}{suffix}", db.display()));
        if file.exists() {
            std::fs::remove_file(file).unwrap();
        }
    }

    let out = snob(tmp.path(), None, &["status", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(json(&out)["budget"]["day"]["left"], 2_001);
    assert_eq!(json(&out)["budget"]["requests_now"], 21);
    assert!(!db.exists(), "status made a database");
}

#[tokio::test]
async fn one_file_goes_to_standard_output_with_a_dash() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let link = format!("https://www.instagram.com/p/{POST_CODE}/");
    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["post", &link, "-d", "2", "-o", "-"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(out.stdout, b"\x00\x00\x00\x18ftypisom a clip");
    assert!(!stderr(&out).contains("Saved"), "{}", stderr(&out));

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["stories", "me", "-d", "1", "-o", "-"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(out.stdout, b"\xff\xd8\xff\xe0 a picture");

    assert_eq!(
        std::fs::read_dir(&here).unwrap().count(),
        0,
        "a file named - or anything else was written"
    );
}

#[tokio::test]
async fn standard_output_takes_one_file_and_refuses_several() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let link = format!("https://www.instagram.com/p/{POST_CODE}/");
    for args in [
        vec!["post", link.as_str(), "-d", "all", "-o", "-"],
        vec!["stories", "me", "-d", "all", "-o", "-"],
    ] {
        let out = snob_from(&here, tmp.path(), &instagram, &args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", stderr(&out));
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(stderr(&out).contains("-o -"), "{}", stderr(&out));
    }
    let media = instagram
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/big.jpg" || r.url.path() == "/clip.mp4")
        .count();
    assert_eq!(media, 0, "a refused download fetched a file");
}

#[tokio::test]
async fn fetch_downloads_a_cdn_file_with_no_account() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = MockServer::start().await;
    serve_media(&instagram).await;
    let here = here(&tmp);

    let clip = format!("{}/clip.mp4", instagram.uri());
    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["fetch", &clip, "--user-agent", UA, "-o", "-"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(out.stdout, b"\x00\x00\x00\x18ftypisom a clip");

    let picture = format!("{}/big.jpg?oh=signed", instagram.uri());
    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["fetch", &picture, "--user-agent", UA, "-o", "face.jpg"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        std::fs::read(here.join("face.jpg")).unwrap(),
        b"\xff\xd8\xff\xe0 a picture"
    );

    let requests = instagram.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2, "only the two files were asked for");
    for request in &requests {
        assert!(request.headers.get("cookie").is_none());
        assert_eq!(request.headers.get("user-agent").unwrap(), UA);
    }
    let accounts = snob_engine::local::paths::AppPaths::rooted_at(tmp.path())
        .data_dir()
        .join("accounts");
    assert!(!accounts.exists(), "fetch made an account's directory");
}

#[tokio::test]
async fn fetch_refuses_an_address_off_the_cdn() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = MockServer::start().await;
    let here = here(&tmp);
    for address in [
        "https://evil.test/x.jpg",
        "http://scontent.cdninstagram.com/x.jpg",
        "file:///etc/passwd",
        "https://www.instagram.com/api/v1/users/web_profile_info/?username=someone",
    ] {
        let out = snob_from(
            &here,
            tmp.path(),
            &instagram,
            &["fetch", address, "--user-agent", UA, "-o", "x.jpg"],
        );
        assert_eq!(out.status.code(), Some(1), "{address}: {}", stderr(&out));
    }
    assert!(!here.join("x.jpg").exists());
    assert!(instagram.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn fetch_keeps_the_named_file_when_the_download_fails() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = MockServer::start().await;
    Mock::given(method("GET"))
        .and(url_path("/old.jpg"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&instagram)
        .await;
    serve_media(&instagram).await;
    let here = here(&tmp);
    std::fs::write(here.join("keep.jpg"), b"a good earlier copy").unwrap();

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &[
            "fetch",
            &format!("{}/old.jpg", instagram.uri()),
            "--user-agent",
            UA,
            "-o",
            "keep.jpg",
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert_eq!(
        std::fs::read(here.join("keep.jpg")).unwrap(),
        b"a good earlier copy"
    );
    let names: Vec<String> = std::fs::read_dir(&here)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["keep.jpg"], "a scratch file was left behind");

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &[
            "fetch",
            &format!("{}/big.jpg", instagram.uri()),
            "--user-agent",
            UA,
            "-o",
            "keep.jpg",
        ],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        std::fs::read(here.join("keep.jpg")).unwrap(),
        b"\xff\xd8\xff\xe0 a picture"
    );
}

#[tokio::test]
async fn a_listing_with_a_dash_goes_to_standard_output() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    let out = snob_from(&here, tmp.path(), &instagram, &["stories", "me", "-o", "-"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let listed = json(&out);
    assert_eq!(listed["stories"].as_array().unwrap().len(), 2, "{listed}");
    assert!(!stderr(&out).contains("Written to"), "{}", stderr(&out));

    assert_eq!(
        std::fs::read_dir(&here).unwrap().count(),
        0,
        "a file named - or anything else was written"
    );
}

#[tokio::test]
async fn several_files_to_standard_output_are_refused_before_a_request() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_stories(&instagram).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);
    let before = instagram.received_requests().await.unwrap().len();

    for args in [
        vec!["stories", "me", "-d", "1,2", "-o", "-"],
        vec!["highlights", "me", "-d", "1", "-o", "-"],
    ] {
        let out = snob_from(&here, tmp.path(), &instagram, &args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", stderr(&out));
        assert!(stderr(&out).contains("-o -"), "{}", stderr(&out));
    }
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "a refused -o - asked Instagram something"
    );
}

#[tokio::test]
async fn a_dry_run_refuses_what_it_would_ignore() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let here = here(&tmp);

    for flags in [
        &["-y"][..],
        &["--no-progress"],
        &["--no-interactive"],
        &["--hide", "verified"],
        &["--limit", "3"],
    ] {
        let mut args = vec!["followers", "--dry-run"];
        args.extend_from_slice(flags);
        let out = snob_from(&here, tmp.path(), &instagram, &args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
    }
    for args in [
        vec!["followers", "--dry-run", "--format", "csv"],
        vec!["followers", "--dry-run", "-o", "list.xlsx"],
    ] {
        let out = snob_from(&here, tmp.path(), &instagram, &args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {}", stderr(&out));
    }
    assert_eq!(std::fs::read_dir(&here).unwrap().count(), 0);

    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &["followers", "--dry-run", "--format", "ndjson"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out).lines().count(), 1, "{}", stdout(&out));
}

#[tokio::test]
async fn a_rest_owed_when_a_command_ends_is_kept_for_the_next_one() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let sitting = || snob_engine::fixtures::sitting_at(&database(tmp.path())).unwrap();
    snob_engine::fixtures::seed_sitting_at(
        &database(tmp.path()),
        39,
        snob_core::clock::now_ms(),
        None,
    )
    .expect("the sitting can be written");
    let minutes = |n: u64| std::time::Duration::from_secs(60 * n);

    let before = snob_core::clock::now_ms();
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "--refresh", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let after = snob_core::clock::now_ms();
    let owed = sitting().expect("a page was walked");
    assert_eq!(owed.pages, 40, "the page counts in the stored sitting");
    let until = owed.rest_until.expect("the fortieth page owes a rest");
    assert!(
        until >= before + minutes(5) && until <= after + minutes(15),
        "a rest of five to fifteen minutes: {until} after {before}"
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "--dry-run", "--refresh", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let rest = json(&out)["rest_owed_seconds"].as_u64();
    assert!(
        rest.is_some_and(|rest| (1..=900).contains(&rest)),
        "the dry run counts the rest owed: {rest:?}"
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "--refresh", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(
        sitting().map(|s| (s.pages, s.rest_until)),
        Some((1, None)),
        "the next command found the rest owed, paid it, and began a new sitting"
    );
}

#[tokio::test]
async fn a_dry_run_makes_no_database() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let db = database(tmp.path());
    for suffix in ["", "-wal", "-shm"] {
        let file = std::path::PathBuf::from(format!("{}{suffix}", db.display()));
        if file.exists() {
            std::fs::remove_file(file).unwrap();
        }
    }

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["unfollowers", "--dry-run", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(json(&out)["sends_now"], true);
    assert!(!db.exists(), "a dry run made a database");
}

#[tokio::test]
async fn fetch_says_an_expired_address_is_one() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&instagram)
        .await;
    let here = here(&tmp);
    let out = snob_from(
        &here,
        tmp.path(),
        &instagram,
        &[
            "fetch",
            &format!("{}/old.jpg", instagram.uri()),
            "--user-agent",
            UA,
            "-o",
            "old.jpg",
        ],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(stderr(&out).contains("expires"), "{}", stderr(&out));
    assert!(
        !here.join("old.jpg").exists(),
        "a refused file was left behind"
    );
}

#[tokio::test]
async fn fetch_to_a_reader_that_left_is_not_a_failure() {
    use std::process::Stdio;

    let tmp = tempfile::tempdir().unwrap();
    let instagram = MockServer::start().await;
    Mock::given(method("GET"))
        .and(url_path("/large.mp4"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7u8; 4 << 20]))
        .mount(&instagram)
        .await;
    let large = format!("{}/large.mp4", instagram.uri());
    let mut child = command(tmp.path(), Some(&instagram))
        .args(["fetch", &large, "--user-agent", UA, "-o", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("the binary finishes");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!said.contains("panicked"), "{said}");
    assert_eq!(out.status.code(), Some(0), "{said}");
}

#[tokio::test]
async fn a_dry_run_estimates_and_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let before = instagram.received_requests().await.unwrap().len();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["unfollowers", "--dry-run", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["dry_run"], true);
    assert_eq!(said["to_find"], 0, "your own account needs no finding");
    assert_eq!(said["pauses"], false, "{said}");
    assert_eq!(
        said["day_waits"], 0,
        "no wait for the day's accounts: {said}"
    );
    let lists: Vec<&str> = said["lists"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["list"].as_str().unwrap())
        .collect();
    assert_eq!(lists, ["followers", "following"], "the order it walks them");
    let status = json(&snob(
        tmp.path(),
        Some(&instagram),
        &["status", "--budget", "--json"],
    ));
    assert_eq!(
        said["requests_left"], status["budget"]["day"]["left"],
        "what is left is what status says"
    );
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "a dry run sent a request"
    );

    let out = snob(tmp.path(), Some(&instagram), &["scan", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let before = instagram.received_requests().await.unwrap().len();
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["scan", "--dry-run", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["lists"][0]["fate"], "reused_unless_moved", "{said}");
    assert_eq!(said["lists"][0]["size"], 3, "{said}");
    assert_eq!(said["requests"]["least"], 1, "{said}");
    assert!(said["requests"]["most"].as_u64().unwrap() > 1, "{said}");

    let text = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "--dry-run", "--refresh", "--format", "table"],
    );
    assert!(text.status.success(), "{}", stderr(&text));
    assert!(
        stdout(&text).contains("nothing was sent"),
        "{}",
        stdout(&text)
    );
    assert!(stdout(&text).contains("a walk"), "{}", stdout(&text));
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "a dry run sent a request"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn every_crossing_is_priced_in_the_order_it_is_walked() {
    let lists_of = |said: &serde_json::Value| -> Vec<String> {
        said["lists"]
            .as_array()
            .unwrap_or_else(|| panic!("an estimate: {said}"))
            .iter()
            .map(|list| list["list"].as_str().unwrap().to_string())
            .collect()
    };
    for crossing in ["unfollowers", "fans", "friends"] {
        let tmp = tempfile::tempdir().unwrap();
        let instagram = fake_instagram(3, 2).await;
        log_in(tmp.path(), &instagram);

        let priced = snob(
            tmp.path(),
            Some(&instagram),
            &[crossing, "--dry-run", "--format", "json"],
        );
        assert!(priced.status.success(), "{}", stderr(&priced));
        let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
        let agents = client
            .call(
                "snob_list",
                serde_json::json!({ "list": crossing, "dry_run": true }),
            )
            .await;
        assert_eq!(agents["isError"], false, "{agents}");
        drop(client);

        let before = instagram.received_requests().await.unwrap().len();
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[crossing, "--format", "json", "--no-interactive"],
        );
        assert!(out.status.success(), "{}", stderr(&out));
        let mut walked: Vec<String> = Vec::new();
        for request in &instagram.received_requests().await.unwrap()[before..] {
            let Some(list) = request
                .url
                .path()
                .strip_prefix(&format!("/api/v1/friendships/{PK}/"))
                .and_then(|rest| rest.strip_suffix('/'))
            else {
                continue;
            };
            let checks = request
                .url
                .query_pairs()
                .any(|(key, value)| key == "count" && value == "1");
            if !checks && !walked.iter().any(|seen| seen == list) {
                walked.push(list.to_string());
            }
        }
        assert_eq!(walked.len(), 2, "{crossing}: {walked:?}");
        assert_eq!(lists_of(&json(&priced)), walked, "{crossing}: typed");
        assert_eq!(
            lists_of(&agents["structuredContent"]),
            walked,
            "{crossing}: an agent's"
        );
    }
}

#[tokio::test]
async fn a_dry_run_of_a_stranger_asks_nothing_and_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let before = instagram.received_requests().await.unwrap().len();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "someone", "--dry-run", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["to_find"], 1, "{said}");
    assert_eq!(said["lists"][0]["fate"], "unknown", "{said}");
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "a dry run sent a request"
    );
}

#[tokio::test]
async fn a_dry_run_in_a_cooldown_exits_five() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    snob_engine::session::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();

    let out = snob(tmp.path(), Some(&instagram), &["fans", "--dry-run"]);
    assert_eq!(out.status.code(), Some(5), "{}", stderr(&out));
    assert!(stdout(&out).contains("cooldown"), "{}", stdout(&out));
}

const OVER_SSH: (&str, &str) = ("SSH_CONNECTION", "192.168.1.20 52344 192.168.1.50 22");

#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn a_window_over_ssh_with_no_display_points_at_the_tunnel() {
    let tmp = tempfile::tempdir().unwrap();
    let out = command(tmp.path(), None)
        .env(OVER_SSH.0, OVER_SSH.1)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .args(["login", "--browser"])
        .output()
        .expect("the binary runs");
    assert!(!out.status.success());
    let said = stderr(&out);
    assert!(said.contains("SSH session"), "{said}");
    assert!(said.contains("snob login --remote"), "{said}");
    assert!(said.contains("snob login --paste"), "{said}");
    assert!(
        !snob_engine::local::paths::AppPaths::rooted_at(tmp.path())
            .browser_profile()
            .exists(),
        "no profile was made for a browser that could not open"
    );
}

#[test]
fn a_login_with_no_terminal_over_ssh_names_the_tunnel() {
    let tmp = tempfile::tempdir().unwrap();
    let out = command(tmp.path(), None)
        .env(OVER_SSH.0, OVER_SSH.1)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .arg("login")
        .output()
        .expect("the binary runs");
    assert!(!out.status.success());
    let said = stderr(&out);
    assert!(said.contains("snob login --remote"), "{said}");
    assert!(said.contains("snob login --paste"), "{said}");
}

#[test]
fn the_tunnel_is_one_method_among_three() {
    let tmp = tempfile::tempdir().unwrap();
    for both in [
        &["login", "--remote", "--paste"][..],
        &["login", "--remote", "--browser"][..],
    ] {
        let out = snob(tmp.path(), None, both);
        assert_eq!(out.status.code(), Some(2), "{both:?}: {}", stderr(&out));
    }
}

#[cfg(feature = "mcp")]
struct McpClient {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
    next: u64,
    answer: Option<serde_json::Value>,
    meta: Option<serde_json::Value>,
}

#[cfg(feature = "mcp")]
impl McpClient {
    async fn start(root: &Path, instagram: &MockServer, args: &[&str]) -> Self {
        Self::start_with(root, instagram, args, serde_json::json!({})).await
    }

    async fn start_with(
        root: &Path,
        instagram: &MockServer,
        args: &[&str],
        capabilities: serde_json::Value,
    ) -> Self {
        let client = Self::spawn(root, instagram, args);
        client.initialize(capabilities).await
    }

    async fn start_on_a_display(root: &Path, instagram: &MockServer) -> Self {
        let program = Path::new(env!("CARGO_BIN_EXE_snob"));
        let client = Self::spawn_with(program, root, instagram, &[], &[("DISPLAY", ":0")]);
        client.initialize(serde_json::json!({})).await
    }

    async fn start_from(program: &Path, root: &Path, instagram: &MockServer) -> Self {
        let client = Self::spawn_from(program, root, instagram, &[]);
        client.initialize(serde_json::json!({})).await
    }

    async fn initialize(mut self, capabilities: serde_json::Value) -> Self {
        let hello = self
            .ask(
                "initialize",
                serde_json::json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": capabilities,
                    "clientInfo": { "name": "test", "version": "0" }
                }),
            )
            .await;
        assert_eq!(hello["result"]["serverInfo"]["name"], "snob", "{hello}");
        self.send(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        self
    }

    fn stateless(root: &Path, instagram: &MockServer, capabilities: serde_json::Value) -> Self {
        let mut client = Self::spawn(root, instagram, &[]);
        client.meta = Some(serde_json::json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": capabilities,
            "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "0" }
        }));
        client
    }

    fn spawn(root: &Path, instagram: &MockServer, args: &[&str]) -> Self {
        Self::spawn_from(Path::new(env!("CARGO_BIN_EXE_snob")), root, instagram, args)
    }

    fn spawn_from(program: &Path, root: &Path, instagram: &MockServer, args: &[&str]) -> Self {
        Self::spawn_with(program, root, instagram, args, &[])
    }

    fn spawn_with(
        program: &Path,
        root: &Path,
        instagram: &MockServer,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Self {
        use tokio::io::AsyncBufReadExt;
        let mut command = tokio::process::Command::from(command_of(program, root, Some(instagram)));
        command
            .envs(env.iter().copied())
            .arg("mcp")
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        let mut child = command.spawn().expect("the binary runs");
        let stdin = child.stdin.take().unwrap();
        let lines = tokio::io::BufReader::new(child.stdout.take().unwrap()).lines();
        Self {
            child,
            stdin,
            lines,
            next: 0,
            answer: None,
            meta: None,
        }
    }

    async fn send(&mut self, message: serde_json::Value) {
        use tokio::io::AsyncWriteExt;
        let mut line = message.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await.unwrap();
        self.stdin.flush().await.unwrap();
    }

    async fn ask(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let id = self.send_raw(method, params).await;
        self.read_until(id, method).await
    }

    async fn send_raw(&mut self, method: &str, params: serde_json::Value) -> u64 {
        self.next += 1;
        let id = self.next;
        let mut params = params;
        if let Some(meta) = &self.meta {
            params["_meta"] = meta.clone();
        }
        self.send(
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        )
        .await;
        id
    }

    async fn question(&mut self) -> serde_json::Value {
        let asked = async {
            while let Some(line) = self.lines.next_line().await.unwrap() {
                let message: serde_json::Value = serde_json::from_str(&line).unwrap();
                if message["method"] == "elicitation/create" {
                    return message;
                }
            }
            panic!("the server went away before asking");
        };
        tokio::time::timeout(std::time::Duration::from_secs(60), asked)
            .await
            .expect("a question within a minute")
    }

    async fn read_until(&mut self, id: u64, method: &str) -> serde_json::Value {
        let answer = async {
            while let Some(line) = self.lines.next_line().await.unwrap() {
                let message: serde_json::Value = serde_json::from_str(&line).unwrap();
                if message["method"] == "elicitation/create" {
                    let answer = self.answer.clone().expect("the server asked, unexpectedly");
                    let reply = match answer.get("error") {
                        Some(error) => serde_json::json!({
                            "jsonrpc": "2.0", "id": message["id"].clone(), "error": error
                        }),
                        None => serde_json::json!({
                            "jsonrpc": "2.0", "id": message["id"].clone(), "result": answer
                        }),
                    };
                    self.send(reply).await;
                    continue;
                }
                if message["id"] == id {
                    return message;
                }
            }
            panic!("the server went away before answering {method}");
        };
        tokio::time::timeout(std::time::Duration::from_secs(60), answer)
            .await
            .expect("an answer within a minute")
    }

    async fn call(&mut self, tool: &str, arguments: serde_json::Value) -> serde_json::Value {
        let answer = self
            .ask(
                "tools/call",
                serde_json::json!({ "name": tool, "arguments": arguments }),
            )
            .await;
        answer["result"].clone()
    }
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_runs_the_commands_and_nothing_it_was_not_told_yes_to() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let listed = client.ask("tools/list", serde_json::json!({})).await;
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"snob_status") && names.contains(&"snob_list"),
        "{names:?}"
    );
    assert!(!names.contains(&"snob_follow"), "{names:?}");

    let status = client.call("snob_status", serde_json::json!({})).await;
    assert_eq!(status["isError"], false, "{status}");

    let followers = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(followers["isError"], false, "{followers}");
    assert_eq!(followers["structuredContent"]["count"], 3, "{followers}");

    let before = posted(&instagram).await.len();
    let theirs = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "account": "someone" }),
        )
        .await;
    assert_eq!(
        theirs["structuredContent"]["status"], "confirmation_required",
        "{theirs}"
    );
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    for name in ["snob_follow", "snob_nothing"] {
        let write = client
            .ask(
                "tools/call",
                serde_json::json!({ "name": name, "arguments": { "account": "someone" } }),
            )
            .await;
        assert_eq!(write["error"]["code"], -32602, "{write}");
        assert!(write.get("result").is_none(), "{write}");
    }
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    let again = client.call("snob_status", serde_json::json!({})).await;
    assert_eq!(again["isError"], false, "{again}");
    assert!(client.child.id().is_some(), "the server is still up");
}

async fn serve_an_unfollow(instagram: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path("/someone/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<html>{"define":[["DTSGInitData",[],{"token":"DTSG"},1],
               ["LSD",[],{"token":"LSD"},2],
               ["PolarisViewer",[],{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"},3]]}
               <script src="https://static.cdninstagram.com/rsrc.php/v4/a.js"></script></html>"#,
        ))
        .with_priority(1)
        .mount(instagram)
        .await;
    Mock::given(method("POST"))
        .and(url_path("/api/graphql"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(r#"{"result":"unfollowed","status":"ok"}"#),
        )
        .mount(instagram)
        .await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "someone"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"data":{"user":{"id":"9001","username":"someone","followed_by_viewer":true}}}"#,
        ))
        .with_priority(1)
        .mount(instagram)
        .await;
}

#[cfg(feature = "mcp")]
async fn writes_sent(instagram: &MockServer) -> usize {
    posted(instagram)
        .await
        .iter()
        .filter(|r| r.method == wiremock::http::Method::POST)
        .count()
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_asks_in_the_chat_when_the_client_cannot_ask() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });
    let with = |token: &str, account: &str| serde_json::json!({ "list": "followers", "account": account, "confirmation": token });
    let before = posted(&instagram).await.len();

    let asking = client.call("snob_list", theirs.clone()).await;
    assert_eq!(asking["isError"], false, "{asking}");
    let told = &asking["structuredContent"];
    assert_eq!(told["status"], "confirmation_required", "{asking}");
    assert_eq!(told["done"], false, "{asking}");
    assert!(told["previous"].is_null(), "{asking}");
    let question = told["question"].as_str().unwrap();
    assert!(question.contains("@someone's followers"), "{question}");
    let token = told["confirmation"].as_str().expect("a token").to_string();
    let said = asking["content"][0]["text"].as_str().unwrap();
    assert!(said.contains(question) && said.contains(&token), "{said}");
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    for (offered, account) in [(token.as_str(), "somebody_else"), ("garbage", "someone")] {
        let other = client.call("snob_list", with(offered, account)).await;
        assert_eq!(
            other["structuredContent"]["status"], "confirmation_required",
            "{other}"
        );
        assert_eq!(
            other["structuredContent"]["previous"], "not_for_this_call",
            "{other}"
        );
        assert_ne!(other["structuredContent"]["confirmation"], token.as_str());
    }
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    let done = client.call("snob_list", with(&token, "@someone")).await;
    assert_eq!(done["isError"], false, "{done}");
    assert_eq!(done["structuredContent"]["count"], 3, "{done}");
    let sent = posted(&instagram).await.len();
    assert!(sent > before, "the walk ran");

    let again = client.call("snob_list", with(&token, "someone")).await;
    assert_eq!(again["isError"], true, "{again}");
    assert_eq!(
        again["structuredContent"]["error"]["code"], "confirmation_used",
        "{again}"
    );
    assert_eq!(
        posted(&instagram).await.len(),
        sent,
        "nothing more was sent"
    );

    let status = client
        .call("snob_status", serde_json::json!({ "confirmation": token }))
        .await;
    assert_eq!(
        status["structuredContent"]["error"]["code"], "invalid_arguments",
        "{status}"
    );
    let own = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "confirmation": "x" }),
        )
        .await;
    assert_eq!(
        own["structuredContent"]["error"]["code"], "invalid_arguments",
        "{own}"
    );
    let not_text = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "account": "someone", "confirmation": 7 }),
        )
        .await;
    assert_eq!(
        not_text["structuredContent"]["error"]["code"], "invalid_arguments",
        "{not_text}"
    );

    let mut stateless = McpClient::stateless(tmp.path(), &instagram, serde_json::json!({}));
    let asking = stateless.call("snob_list", theirs).await;
    assert_eq!(
        asking["structuredContent"]["status"], "confirmation_required",
        "{asking}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn every_revision_with_a_handshake_opens_and_any_other_is_offered_the_newest() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    for (asked, answered) in [
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2024-11-05"),
        ("2026-07-28", "2025-11-25"),
        ("2099-01-01", "2025-11-25"),
    ] {
        let mut client = McpClient::spawn(tmp.path(), &instagram, &[]);
        let hello = client
            .ask(
                "initialize",
                serde_json::json!({
                    "protocolVersion": asked,
                    "capabilities": {},
                    "clientInfo": { "name": "test", "version": "0" }
                }),
            )
            .await;
        assert_eq!(
            hello["result"]["protocolVersion"], answered,
            "{asked}: {hello}"
        );
        assert_eq!(hello["result"]["serverInfo"]["name"], "snob", "{hello}");
        client
            .send(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        let tools = client.ask("tools/list", serde_json::json!({})).await;
        assert!(
            tools["result"]["tools"]
                .as_array()
                .is_some_and(|tools| tools.iter().any(|tool| tool["name"] == "snob_status")),
            "{asked}: {tools}"
        );
        let prompts = client.ask("prompts/list", serde_json::json!({})).await;
        assert_eq!(prompts["error"]["code"], -32601, "{asked}: {prompts}");
        let status = client.call("snob_status", serde_json::json!({})).await;
        assert_eq!(status["isError"], false, "{asked}: {status}");
        let text: serde_json::Value =
            serde_json::from_str(status["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(text["error"]["code"], "no_session", "{asked}: {status}");
        if let Some(structured) = status.get("structuredContent") {
            assert_eq!(structured, &text, "{asked}: one answer, said twice");
        }
    }
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_yes_given_in_the_chat_sends_one_unfollow() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    serve_an_unfollow(&instagram).await;
    log_in_writing(tmp.path(), &instagram);
    common::remember_doc_ids(tmp.path());
    let mut client = McpClient::start(tmp.path(), &instagram, &["--allow-writes"]).await;

    let asking = client
        .call("snob_unfollow", serde_json::json!({ "account": "someone" }))
        .await;
    let told = &asking["structuredContent"];
    assert_eq!(told["status"], "confirmation_required", "{asking}");
    let question = told["question"].as_str().unwrap();
    assert!(
        question.starts_with("Unfollow @someone on Instagram? "),
        "{question}"
    );
    assert!(question.contains("They are not notified."), "{question}");
    assert!(
        question
            .ends_with("Agents' writes left on this account today, this one included: 10 of 10."),
        "{question}"
    );
    let token = told["confirmation"].as_str().unwrap().to_string();
    assert_eq!(writes_sent(&instagram).await, 0, "nothing was sent");

    let yes = serde_json::json!({ "account": "someone", "confirmation": token });
    let done = client.call("snob_unfollow", yes.clone()).await;
    assert_eq!(done["isError"], false, "{done}");
    assert_eq!(done["structuredContent"]["outcome"], "unfollowed", "{done}");
    assert_eq!(writes_sent(&instagram).await, 1, "one yes, one write");

    let again = client.call("snob_unfollow", yes).await;
    assert_eq!(
        again["structuredContent"]["error"]["code"], "confirmation_used",
        "{again}"
    );
    assert_eq!(writes_sent(&instagram).await, 1, "and never a second");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn confirm_in_chat_none_refuses_a_client_that_cannot_ask() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in_writing(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });
    let follow = serde_json::json!({ "account": "someone" });
    let before = posted(&instagram).await.len();

    let mut none = McpClient::start(
        tmp.path(),
        &instagram,
        &["--allow-writes", "--confirm-in-chat", "none"],
    )
    .await;
    for (tool, arguments) in [("snob_list", &theirs), ("snob_follow", &follow)] {
        let refused = none.call(tool, arguments.clone()).await;
        assert_eq!(refused["isError"], true, "{tool}: {refused}");
        assert_eq!(
            refused["structuredContent"]["error"]["code"], "cannot_confirm",
            "{tool}: {refused}"
        );
    }

    let mut lists = McpClient::start(
        tmp.path(),
        &instagram,
        &["--allow-writes", "--confirm-in-chat", "lists"],
    )
    .await;
    let walk = lists.call("snob_list", theirs).await;
    assert_eq!(
        walk["structuredContent"]["status"], "confirmation_required",
        "{walk}"
    );
    let write = lists.call("snob_follow", follow.clone()).await;
    let refusal = &write["structuredContent"]["error"];
    assert_eq!(refusal["code"], "cannot_confirm", "{write}");
    assert!(
        refusal["message"]
            .as_str()
            .unwrap()
            .contains("--confirm-in-chat all"),
        "{write}"
    );
    let token = walk["structuredContent"]["confirmation"].as_str().unwrap();
    let forged = lists
        .call(
            "snob_follow",
            serde_json::json!({ "account": "someone", "confirmation": token }),
        )
        .await;
    assert_eq!(
        forged["structuredContent"]["error"]["code"], "cannot_confirm",
        "{forged}"
    );
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_follow_blocked_for_agents_is_refused_to_them() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in_writing(tmp.path(), &instagram);
    let before = posted(&instagram).await.len();
    let kept = snob(
        tmp.path(),
        None,
        &[
            "mcp",
            "settings",
            "--allow-writes",
            "on",
            "--permission",
            "follow=block",
            "--json",
        ],
    );
    assert!(kept.status.success(), "{}", stderr(&kept));
    let refused = snob(
        tmp.path(),
        None,
        &["mcp", "settings", "--permission", "follow=sometimes"],
    );
    assert!(!refused.status.success(), "no such state");

    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &["--allow-writes", "--confirm-in-chat", "all"],
    )
    .await;
    let follow = client
        .call("snob_follow", serde_json::json!({ "account": "someone" }))
        .await;
    assert_eq!(follow["isError"], true, "{follow}");
    assert_eq!(
        follow["structuredContent"]["error"]["reason"], "blocked_for_agents",
        "{follow}"
    );
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    let tighter = client
        .call(
            "snob_config_change",
            serde_json::json!({ "mcp": { "permissions": { "unfollow": "block" } } }),
        )
        .await;
    assert_eq!(tighter["isError"], false, "{tighter}");
    assert_ne!(
        tighter["structuredContent"]["status"], "confirmation_required",
        "{tighter}"
    );
    let looser = client
        .call(
            "snob_config_change",
            serde_json::json!({ "mcp": { "permissions": { "follow": "allow" } } }),
        )
        .await;
    assert_eq!(
        looser["structuredContent"]["status"], "confirmation_required",
        "{looser}"
    );
    let settings = snob(tmp.path(), None, &["mcp", "settings", "--json"]);
    let settings: serde_json::Value = serde_json::from_slice(&settings.stdout).unwrap();
    let state = |action: &str| {
        settings["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|each| each["action"] == action)
            .map(|each| each["state"].clone())
    };
    assert_eq!(
        state("follow"),
        Some(serde_json::json!("block")),
        "{settings}"
    );
    assert_eq!(
        state("unfollow"),
        Some(serde_json::json!("block")),
        "{settings}"
    );
    assert_eq!(
        state("withdraw"),
        Some(serde_json::json!("ask")),
        "{settings}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_older_client_that_cannot_answer_the_form_is_asked_in_the_chat() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start_with(
        tmp.path(),
        &instagram,
        &[],
        serde_json::json!({ "elicitation": {} }),
    )
    .await;
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });
    let before = posted(&instagram).await.len();

    client.answer = Some(serde_json::json!({
        "error": { "code": -32601, "message": "Method not found" }
    }));
    let asking = client.call("snob_list", theirs.clone()).await;
    assert_eq!(
        asking["structuredContent"]["status"], "confirmation_required",
        "{asking}"
    );

    client.answer = Some(serde_json::json!({ "action": "decline" }));
    let declined = client.call("snob_list", theirs).await;
    assert_eq!(
        declined["structuredContent"]["error"]["code"], "not_confirmed",
        "{declined}"
    );
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_status_without_a_session_is_an_answer_with_a_hint() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let hello = client.ask("tools/list", serde_json::json!({})).await;
    assert!(hello["result"]["tools"].is_array(), "{hello}");

    let status = client.call("snob_status", serde_json::json!({})).await;
    assert_eq!(status["isError"], false, "{status}");
    let told = &status["structuredContent"];
    assert_eq!(told["exit"], "no_session", "{status}");
    assert_eq!(told["error"]["code"], "no_session", "{status}");
    let hint = told["error"]["hint"].as_str().expect("a hint");
    assert!(
        hint.contains("snob_login") && hint.contains("their own terminal"),
        "{hint}"
    );

    let followers = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(followers["isError"], true, "{followers}");
    assert_eq!(
        followers["structuredContent"]["error"]["hint"], told["error"]["hint"],
        "{followers}"
    );
    assert!(posted(&instagram).await.is_empty(), "nothing was sent");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_status_says_whether_an_update_waits_as_the_command_line_does() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let typed = |tmp: &Path| {
        let out = snob(tmp, None, &["status", "--json"]);
        json(&out)["update"].clone()
    };

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let nobody = client.call("snob_status", serde_json::json!({})).await;
    let update = &nobody["structuredContent"]["update"];
    assert!(update.is_object(), "{nobody}");
    let out = snob(tmp.path(), None, &["status", "--json"]);
    assert_eq!(failure(&out)["error"]["code"], "no_session");
    drop(client);

    log_in(tmp.path(), &instagram);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let signed_in = client.call("snob_status", serde_json::json!({})).await;
    assert_eq!(signed_in["isError"], false, "{signed_in}");
    let update = &signed_in["structuredContent"]["update"];
    assert!(update.is_object(), "{signed_in}");
    assert_eq!(*update, typed(tmp.path()), "{signed_in}");
}

#[cfg(feature = "mcp")]
fn usernames(told: &serde_json::Value) -> Vec<String> {
    told["items"]
        .as_array()
        .unwrap_or_else(|| panic!("a page: {told}"))
        .iter()
        .map(|item| item["username"].as_str().unwrap().to_string())
        .collect()
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_hands_a_long_list_back_a_page_at_a_time() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(450, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let first = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(first["isError"], false, "{first}");
    let told = &first["structuredContent"];
    assert_eq!(told["count"], 450, "the whole list's: {told}");
    assert_eq!(told["offset"], 0, "{told}");
    let mut read = usernames(told);
    assert!(read.len() < 450, "one page of it");
    let mut next = told["next_offset"].as_u64().expect("a next page");
    let says = |result: &serde_json::Value, next: u64| {
        result["content"].as_array().unwrap().iter().any(|block| {
            block["text"]
                .as_str()
                .is_some_and(|text| text.contains(&format!("\"offset\": {next}")))
        })
    };
    assert!(says(&first, next), "{first}");

    let sent = posted(&instagram).await.len();
    loop {
        let later = client
            .call(
                "snob_list",
                serde_json::json!({ "list": "followers", "offset": next }),
            )
            .await;
        assert_eq!(later["isError"], false, "{later}");
        let told = &later["structuredContent"];
        assert_eq!(told["count"], 450, "{told}");
        assert_eq!(told["offset"], next, "{told}");
        read.extend(usernames(told));
        match told["next_offset"].as_u64() {
            Some(after) => {
                assert!(says(&later, after), "{later}");
                next = after;
            }
            None => break,
        }
    }
    let every: Vec<String> = (0..450).map(|n| format!("user{n}")).collect();
    assert_eq!(read, every, "every account once, in the order served");
    assert_eq!(
        posted(&instagram).await.len(),
        sent,
        "no page after the first sent anything"
    );

    let mut other = McpClient::start(tmp.path(), &instagram, &[]).await;
    let stored = other
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "offset": 200 }),
        )
        .await;
    assert_eq!(stored["isError"], false, "{stored}");
    let page = usernames(&stored["structuredContent"]);
    assert!(!page.is_empty());
    assert_eq!(page[..], every[200..200 + page.len()]);

    let theirs = other
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "account": "someone", "offset": 200 }),
        )
        .await;
    assert_eq!(theirs["isError"], true, "{theirs}");
    assert!(
        theirs["structuredContent"].get("status").is_none(),
        "nothing asked: {theirs}"
    );
    let error = &theirs["structuredContent"]["error"];
    assert_eq!(error["code"], "nothing_stored", "{theirs}");
    let hint = error["hint"].as_str().unwrap_or_default();
    assert!(hint.contains("mode \"auto\""), "{theirs}");
    assert!(!hint.contains("snob followers"), "{theirs}");
    assert!(!hint.contains("--offline"), "{theirs}");
    let refresh = other
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "mode": "refresh", "offset": 200 }),
        )
        .await;
    assert_eq!(refresh["isError"], false, "{refresh}");
    assert_eq!(
        usernames(&refresh["structuredContent"])[0],
        "user200",
        "{refresh}"
    );
    assert_eq!(
        refresh["structuredContent"]["served"][0]["from"], "stored",
        "{refresh}"
    );
    assert!(
        refresh["structuredContent"]["served"][0]["taken_at"]
            .as_i64()
            .is_some(),
        "{refresh}"
    );
    assert_eq!(posted(&instagram).await.len(), sent, "and nothing was sent");

    let stored = other
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "mode": "stored", "limit": 2 }),
        )
        .await;
    assert_eq!(stored["isError"], false, "{stored}");
    let told = &stored["structuredContent"];
    assert_eq!(told["count"], 2, "at most the limit: {stored}");
    assert_eq!(told["served"][0]["from"], "stored", "{stored}");
    let sentence = stored["content"][1]["text"].as_str().unwrap_or_default();
    assert!(sentence.contains("Read from what is stored"), "{stored}");

    let refreshed = serde_json::json!({ "list": "followers", "mode": "refresh", "max_pages": 40 });
    let first = client.call("snob_list", refreshed.clone()).await;
    assert_eq!(first["isError"], false, "{first}");
    let mut later = refreshed;
    later["offset"] = serde_json::json!(200);
    let held = client.call("snob_list", later).await;
    assert_eq!(held["isError"], false, "{held}");
    assert_eq!(usernames(&held["structuredContent"])[0], "user200");
    assert_eq!(
        held["structuredContent"]["served"], first["structuredContent"]["served"],
        "{held}"
    );

    let capped = serde_json::json!({ "list": "followers", "max_pages": 40 });
    let first = client.call("snob_list", capped.clone()).await;
    assert_eq!(first["isError"], false, "{first}");
    let mut later = capped.clone();
    later["offset"] = serde_json::json!(200);
    let held = client.call("snob_list", later.clone()).await;
    assert_eq!(held["isError"], false, "{held}");
    assert_eq!(usernames(&held["structuredContent"])[0], "user200");
    let gone = other.call("snob_list", later).await;
    assert_eq!(
        gone["structuredContent"]["error"]["code"], "page_unavailable",
        "{gone}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_walk_cut_short_by_max_pages_says_it_is_not_the_whole_list() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(25, 2).await;
    let page = |from: u64, to: u64, next: Option<u64>| {
        let users: Vec<String> = (from..to)
            .map(|n| format!(r#"{{"pk":{},"username":"user{n}"}}"#, 1_000 + n))
            .collect();
        let next = next.map_or(String::new(), |n| format!(r#","next_max_id":"{n}""#));
        ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"users":[{}],"big_list":true{next},"status":"ok"}}"#,
            users.join(",")
        ))
    };
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .and(query_param("max_id", "12"))
        .respond_with(page(12, 25, None))
        .with_priority(1)
        .mount(&instagram)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(page(0, 12, Some(12)))
        .with_priority(2)
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let short = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "max_pages": 1 }),
        )
        .await;
    assert_eq!(short["isError"], false, "{short}");
    let told = &short["structuredContent"];
    assert_eq!(told["complete"], false, "{short}");
    assert_eq!(told["count"], 12, "{short}");
    assert_eq!(told["served"][0]["stopped"], "page_limit", "{short}");
    assert_eq!(told["served"][0]["read"], 12, "{short}");
    assert_eq!(told["served"][0]["of"], 25, "{short}");
    let said: Vec<&str> = short["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect();
    assert!(
        said.iter()
            .any(|text| text.contains("Not the whole list") && text.contains("12 of about 25")),
        "{short}"
    );

    let whole = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "mode": "refresh" }),
        )
        .await;
    assert_eq!(whole["isError"], false, "{whole}");
    assert_eq!(whole["structuredContent"]["count"], 25, "{whole}");
    assert!(
        whole["structuredContent"].get("complete").is_none(),
        "{whole}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_push_back_met_by_a_walk_points_the_agent_at_snob_status() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(25, 2).await;
    log_in(tmp.path(), &instagram);
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(
            ResponseTemplate::new(429)
                .set_body_string(r#"{"message":"Please wait a few minutes"}"#),
        )
        .with_priority(1)
        .mount(&instagram)
        .await;
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let met = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "mode": "refresh" }),
        )
        .await;
    assert_eq!(met["isError"], true, "{met}");
    let error = &met["structuredContent"]["error"];
    assert_eq!(error["code"], "rate_limited", "{met}");
    let hint = error["hint"].as_str().unwrap_or_default();
    assert!(hint.contains("snob_status"), "{met}");

    let status = client.call("snob_status", serde_json::json!({})).await;
    assert_eq!(
        status["structuredContent"]["exit"], "rate_limited",
        "{status}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_refuses_calls_once_its_binary_is_upgraded() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let original = Path::new(env!("CARGO_BIN_EXE_snob"));
    let program = bin.path().join(original.file_name().unwrap());
    std::fs::copy(original, &program).unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut client = McpClient::start_from(&program, tmp.path(), &instagram).await;

    let before = client.call("snob_status", serde_json::json!({})).await;
    assert_eq!(before["isError"], false, "{before}");
    assert_eq!(
        before["structuredContent"]["exit"], "no_session",
        "{before}"
    );

    std::fs::rename(&program, bin.path().join("snob.old")).unwrap();
    for (tool, arguments) in [
        ("snob_status", serde_json::json!({})),
        ("snob_list", serde_json::json!({ "list": "followers" })),
    ] {
        let after = client.call(tool, arguments).await;
        assert_eq!(after["isError"], true, "{tool}: {after}");
        assert_eq!(
            after["structuredContent"]["error"]["code"], "upgraded",
            "{tool}: {after}"
        );
        let message = after["structuredContent"]["error"]["message"]
            .as_str()
            .unwrap();
        assert!(message.contains("restart the MCP server"), "{message}");
    }
    assert!(posted(&instagram).await.is_empty(), "nothing was sent");

    let McpClient {
        mut child, stdin, ..
    } = client;
    drop(stdin);
    let ended = tokio::time::timeout(std::time::Duration::from_secs(60), child.wait())
        .await
        .expect("the server stops when its input closes")
        .unwrap();
    assert!(ended.success(), "{ended:?}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_asks_an_older_client_while_the_call_waits() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start_with(
        tmp.path(),
        &instagram,
        &[],
        serde_json::json!({ "elicitation": {} }),
    )
    .await;
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });

    client.answer = Some(serde_json::json!({ "action": "decline" }));
    let declined = client.call("snob_list", theirs.clone()).await;
    assert_eq!(
        declined["structuredContent"]["error"]["code"], "not_confirmed",
        "{declined}"
    );

    client.answer = Some(serde_json::json!({ "action": "accept", "content": { "confirm": true } }));
    let accepted = client.call("snob_list", theirs).await;
    assert_eq!(accepted["isError"], false, "{accepted}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_second_write_while_one_is_asked_is_refused_as_busy() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in_writing(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start_with(
        tmp.path(),
        &instagram,
        &["--allow-writes"],
        serde_json::json!({ "elicitation": {} }),
    )
    .await;
    let walked = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(walked["isError"], false, "{walked}");

    let follow = client
        .send_raw(
            "tools/call",
            serde_json::json!({ "name": "snob_follow", "arguments": { "account": "someone" } }),
        )
        .await;
    let question = client.question().await;

    for (tool, arguments) in [
        ("snob_unfollow", serde_json::json!({ "account": "other" })),
        ("snob_follow", serde_json::json!({ "account": "other" })),
        ("snob_list", serde_json::json!({ "list": "following" })),
        ("snob_profile", serde_json::json!({})),
    ] {
        let busy = client.call(tool, arguments).await;
        assert_eq!(busy["isError"], true, "{tool}: {busy}");
        assert_eq!(
            busy["structuredContent"]["error"]["code"], "busy",
            "{tool}: {busy}"
        );
    }
    let status = client.call("snob_status", serde_json::json!({})).await;
    assert_eq!(status["isError"], false, "{status}");
    let stored = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "mode": "stored" }),
        )
        .await;
    assert_eq!(stored["isError"], false, "{stored}");
    assert_eq!(stored["structuredContent"]["count"], 3, "{stored}");

    client
        .send(serde_json::json!({
            "jsonrpc": "2.0", "id": question["id"].clone(), "result": { "action": "decline" }
        }))
        .await;
    let declined = client.read_until(follow, "tools/call").await;
    assert_eq!(
        declined["result"]["structuredContent"]["error"]["code"], "not_confirmed",
        "{declined}"
    );
    assert_eq!(writes_sent(&instagram).await, 0, "nothing was written");

    let again = client
        .call("snob_list", serde_json::json!({ "list": "following" }))
        .await;
    assert_eq!(again["isError"], false, "{again}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn nothing_is_asked_for_a_call_a_running_job_would_refuse() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start_with(
        tmp.path(),
        &instagram,
        &["--allow-writes"],
        serde_json::json!({ "elicitation": {} }),
    )
    .await;
    let started = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "wait_seconds": 1 }),
        )
        .await;
    assert_eq!(
        started["structuredContent"]["status"], "running",
        "{started}"
    );
    let id = started["structuredContent"]["job_id"]
        .as_str()
        .unwrap()
        .to_string();

    let theirs = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "account": "someone" }),
        )
        .await;
    assert_eq!(theirs["isError"], true, "{theirs}");
    let error = &theirs["structuredContent"]["error"];
    assert_eq!(error["code"], "too_many_jobs", "{theirs}");
    assert!(
        error["hint"].as_str().unwrap().contains("snob_job_cancel"),
        "{theirs}"
    );

    let follow = client
        .call("snob_follow", serde_json::json!({ "account": "someone" }))
        .await;
    assert_eq!(follow["isError"], true, "{follow}");
    assert_eq!(
        follow["structuredContent"]["error"]["code"], "busy",
        "{follow}"
    );
    assert_eq!(writes_sent(&instagram).await, 0, "nothing was written");

    let stopped = client
        .call("snob_job_cancel", serde_json::json!({ "job_id": id }))
        .await;
    assert_eq!(stopped["isError"], false, "{stopped}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_same_walk_called_again_is_handed_its_running_job() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let theirs =
        serde_json::json!({ "list": "followers", "account": "someone", "wait_seconds": 1 });

    let started = confirmed_in_chat(&mut client, "snob_list", theirs.clone()).await;
    let told = &started["structuredContent"];
    assert_eq!(told["status"], "running", "{started}");
    let id = told["job_id"].as_str().unwrap().to_string();

    let again = confirmed_in_chat(&mut client, "snob_list", theirs).await;
    let told = &again["structuredContent"];
    assert_eq!(told["status"], "running", "{again}");
    assert_eq!(told["job_id"], id.as_str(), "{again}");
    assert_eq!(told["reused"], true, "{again}");

    let stopped = client
        .call("snob_job_cancel", serde_json::json!({ "job_id": id }))
        .await;
    assert_eq!(stopped["isError"], false, "{stopped}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_child_given_spend_alone_refuses_while_another_holds_the_account() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let followers = ["followers", "--format", "json", "--no-interactive"];
    let first = snob(tmp.path(), Some(&instagram), &followers);
    assert!(first.status.success(), "{}", stderr(&first));

    let lock = snob_engine::local::paths::AppPaths::rooted_at(tmp.path())
        .account(PK)
        .spend_lock();
    let held = snob_engine::local::fs_security::try_lock_file(&lock)
        .unwrap()
        .expect("nothing holds the account between runs");
    let before = posted(&instagram).await.len();

    let alone: Vec<&str> = std::iter::once("--spend-alone").chain(followers).collect();
    let refused = snob(tmp.path(), Some(&instagram), &alone);
    assert_eq!(refused.status.code(), Some(1), "{}", stderr(&refused));
    let told: serde_json::Value =
        serde_json::from_str(stderr(&refused).lines().last().unwrap_or_default())
            .expect("the last line of standard error is JSON");
    assert_eq!(told["error"]["code"], "error", "{told}");
    assert_eq!(told["error"]["reason"], "busy", "{told}");
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let busy = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(busy["isError"], true, "{busy}");
    assert_eq!(busy["structuredContent"]["error"]["code"], "busy", "{busy}");
    assert_eq!(busy["structuredContent"]["exit"], "error", "{busy}");
    let stored = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "mode": "stored" }),
        )
        .await;
    assert_eq!(stored["isError"], false, "{stored}");
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    let typed = snob(tmp.path(), Some(&instagram), &followers);
    assert!(typed.status.success(), "{}", stderr(&typed));

    drop(held);
    let freed = snob(tmp.path(), Some(&instagram), &alone);
    assert!(freed.status.success(), "{}", stderr(&freed));
    let walked = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(walked["isError"], false, "{walked}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_stored_crossing_of_lists_far_apart_tells_an_agent_what_to_call() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    for list in ["followers", "following"] {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[list, "--format", "json", "--no-interactive"],
        );
        assert!(out.status.success(), "{}", stderr(&out));
    }
    snob_engine::fixtures::shift_snapshot_times_at(
        &database(tmp.path()),
        None,
        Some(snob_core::model::ListKind::Following),
        3600,
    )
    .unwrap();
    let sent = posted(&instagram).await.len();

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let told = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "fans", "mode": "stored" }),
        )
        .await;
    assert_eq!(told["isError"], true, "{told}");
    let error = &told["structuredContent"]["error"];
    assert_eq!(error["code"], "stored_moments", "{told}");
    let hint = error["hint"].as_str().unwrap_or_default();
    assert!(hint.contains("mode \"auto\""), "{told}");
    assert!(!hint.contains("--offline"), "{told}");
    assert_eq!(posted(&instagram).await.len(), sent, "nothing was sent");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_asks_a_stateless_client_in_the_call() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::stateless(
        tmp.path(),
        &instagram,
        serde_json::json!({ "elicitation": {} }),
    );
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });
    let before = posted(&instagram).await.len();

    let asking = client.call("snob_list", theirs.clone()).await;
    assert_eq!(asking["resultType"], "input_required", "{asking}");
    let state = asking["requestState"]
        .as_str()
        .expect("a signed state")
        .to_string();
    assert!(asking["inputRequests"]["confirm"].is_object(), "{asking}");
    let yes =
        serde_json::json!({ "confirm": { "action": "accept", "content": { "confirm": true } } });

    let elsewhere = client
        .ask(
            "tools/call",
            serde_json::json!({
                "name": "snob_list",
                "arguments": { "list": "followers", "account": "somebody_else" },
                "inputResponses": yes.clone(),
                "requestState": state.clone(),
            }),
        )
        .await;
    assert_eq!(elsewhere["result"]["isError"], true, "{elsewhere}");

    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    let answered = serde_json::json!({
        "name": "snob_list",
        "arguments": { "list": "followers", "account": "@someone" },
        "inputResponses": yes,
        "requestState": state,
    });
    let done = client.ask("tools/call", answered.clone()).await;
    assert_eq!(done["result"]["isError"], false, "{done}");
    let sent = posted(&instagram).await.len();
    assert!(sent > before, "the walk ran");

    let again = client.ask("tools/call", answered).await;
    assert_eq!(again["result"]["isError"], true, "{again}");
    assert_eq!(
        again["result"]["structuredContent"]["error"]["code"], "confirmation_used",
        "{again}"
    );
    assert_eq!(
        posted(&instagram).await.len(),
        sent,
        "nothing more was sent"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_stateless_retry_without_an_answer_is_asked_again() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::stateless(
        tmp.path(),
        &instagram,
        serde_json::json!({ "elicitation": { "form": {} } }),
    );
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });
    let yes =
        serde_json::json!({ "confirm": { "action": "accept", "content": { "confirm": true } } });
    let before = posted(&instagram).await.len();

    let first = client.call("snob_list", theirs.clone()).await;
    let old = first["requestState"]
        .as_str()
        .expect("a ticket")
        .to_string();

    let retried = client
        .ask(
            "tools/call",
            serde_json::json!({
                "name": "snob_list",
                "arguments": theirs.clone(),
                "requestState": old.clone(),
            }),
        )
        .await;
    assert_eq!(
        retried["result"]["resultType"], "input_required",
        "{retried}"
    );
    let fresh = retried["result"]["requestState"]
        .as_str()
        .expect("a fresh ticket")
        .to_string();
    assert_ne!(fresh, old);

    let with_old = client
        .ask(
            "tools/call",
            serde_json::json!({
                "name": "snob_list",
                "arguments": theirs.clone(),
                "inputResponses": yes.clone(),
                "requestState": old,
            }),
        )
        .await;
    assert_eq!(
        with_old["result"]["structuredContent"]["error"]["code"], "confirmation_used",
        "{with_old}"
    );
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    let done = client
        .ask(
            "tools/call",
            serde_json::json!({
                "name": "snob_list",
                "arguments": theirs,
                "inputResponses": yes,
                "requestState": fresh,
            }),
        )
        .await;
    assert_eq!(done["result"]["isError"], false, "{done}");
}

#[cfg(feature = "mcp")]
async fn confirmed_in_chat(
    client: &mut McpClient,
    tool: &str,
    arguments: serde_json::Value,
) -> serde_json::Value {
    let asking = client.call(tool, arguments.clone()).await;
    let told = &asking["structuredContent"];
    assert_eq!(told["status"], "confirmation_required", "{asking}");
    let mut yes = arguments;
    yes["confirmation"] = told["confirmation"].clone();
    client.call(tool, yes).await
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agents_likers_read_is_asked_and_recorded() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_its_likers(&instagram).await;
    log_in(tmp.path(), &instagram);
    let about_the_post = |requests: Vec<wiremock::Request>| {
        requests
            .iter()
            .filter(|r| r.url.path().starts_with("/api/v1/media/"))
            .count()
    };

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let link = format!("https://www.instagram.com/p/{POST_CODE}/?igsh=x");
    let asking = client
        .call("snob_post_likers", serde_json::json!({ "link": link }))
        .await;
    let told = &asking["structuredContent"];
    assert_eq!(told["status"], "confirmation_required", "{asking}");
    assert!(
        told["question"].as_str().unwrap().contains(POST_CODE),
        "{asking}"
    );
    let sent = instagram.received_requests().await.unwrap_or_default();
    assert_eq!(about_the_post(sent), 0, "nothing was sent before the yes");

    let other = client
        .call(
            "snob_post_likers",
            serde_json::json!({ "link": "AAAAAAAAAAC", "confirmation": told["confirmation"] }),
        )
        .await;
    assert_eq!(
        other["structuredContent"]["status"], "confirmation_required",
        "asked again: {other}"
    );

    let done = confirmed_in_chat(
        &mut client,
        "snob_post_likers",
        serde_json::json!({ "link": link }),
    )
    .await;
    assert_eq!(done["isError"], false, "{done}");
    let likers = &done["structuredContent"];
    assert_eq!(likers["likes"], 12, "{done}");
    assert_eq!(likers["shown"], 3, "{done}");
    assert_eq!(likers["accounts"][0]["you_follow"], true, "{done}");
    assert_eq!(acts_recorded(tmp.path()), 1, "the read is recorded");

    let post = client
        .call("snob_post", serde_json::json!({ "link": POST_CODE }))
        .await;
    assert_eq!(post["isError"], false, "{post}");
    let text = post["structuredContent"].to_string();
    assert!(text.contains(POST_CODE), "{text}");
    assert!(
        !text.contains("/big.jpg") && !text.contains("/clip.mp4"),
        "{text}"
    );
}

#[cfg(feature = "mcp")]
fn media_addresses_in(value: &serde_json::Value, at: &str, found: &mut Vec<String>) {
    match value {
        serde_json::Value::String(text) => {
            let host = text
                .strip_prefix("https://")
                .or_else(|| text.strip_prefix("http://"))
                .map(|rest| rest.split(['/', ':', '?', '#']).next().unwrap_or_default());
            if host.is_some_and(|host| host != "instagram.com" && !host.ends_with(".instagram.com"))
            {
                found.push(format!("{at}: {text}"));
            }
        }
        serde_json::Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                media_addresses_in(item, &format!("{at}/{index}"), found);
            }
        }
        serde_json::Value::Object(fields) => {
            for (key, item) in fields {
                if key == "pfp_url" {
                    found.push(format!("{at}/{key}"));
                }
                media_addresses_in(item, &format!("{at}/{key}"), found);
            }
        }
        _ => {}
    }
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn no_content_answer_hands_an_agent_a_media_address() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let base = instagram.uri();
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/likers/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"users":[
                {{"pk":"5001","username":"close","profile_pic_url":"{base}/big.jpg",
                 "friendship_status":{{"following":true,"followed_by":true}}}}],
               "user_count":12,"status":"ok"}}"#
        )))
        .with_priority(1)
        .mount(&instagram)
        .await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"data":{{"user":{{"id":"{PK}","username":"me",
                "profile_pic_url":"{base}/big.jpg","profile_pic_url_hd":"{base}/big.jpg",
                "edge_followed_by":{{"count":3}},"edge_follow":{{"count":2}}}}}}}}"#
        )))
        .with_priority(1)
        .mount(&instagram)
        .await;
    with_downloadable_highlights(&instagram).await;
    with_a_post(&instagram).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("for the agent");
    std::fs::create_dir(&into).unwrap();
    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &["--downloads-dir", into.to_str().unwrap()],
    )
    .await;

    let likers = confirmed_in_chat(
        &mut client,
        "snob_post_likers",
        serde_json::json!({ "link": POST_CODE }),
    )
    .await;
    let mut answers = vec![("snob_post_likers", likers)];
    for (tool, arguments) in [
        ("snob_profile", serde_json::json!({})),
        (
            "snob_post",
            serde_json::json!({ "link": POST_CODE, "pictures": true }),
        ),
        ("snob_pfp", serde_json::json!({ "account": "me" })),
        ("snob_stories", serde_json::json!({ "pictures": true })),
        ("snob_highlights", serde_json::json!({ "pictures": true })),
        (
            "snob_highlights",
            serde_json::json!({ "account": "me", "highlight": 1, "pictures": true }),
        ),
        (
            "snob_post_download",
            serde_json::json!({ "link": POST_CODE }),
        ),
        ("snob_stories_download", serde_json::json!({})),
        (
            "snob_highlights_download",
            serde_json::json!({ "account": "me", "highlight": 1 }),
        ),
    ] {
        answers.push((tool, client.call(tool, arguments).await));
    }

    for (tool, told) in answers {
        assert_eq!(told["isError"], false, "{tool}: {told}");
        let mut found = Vec::new();
        media_addresses_in(&told["structuredContent"], tool, &mut found);
        assert!(found.is_empty(), "{found:?}: {told}");
        let whole = told.to_string();
        assert!(!whole.contains("pfp_url"), "{tool}: {told}");
        assert!(!whole.contains(&base), "{tool}: {told}");
    }
    assert_nothing_marks_seen(&instagram, "every content tool").await;
}

async fn fetched(instagram: &MockServer, path: &str) -> usize {
    instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.url.path() == path)
        .count()
}

#[tokio::test]
async fn a_download_told_as_json_says_what_it_saved_and_what_it_left() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("kept");
    let run = |extra: &[&str]| {
        let mut args = vec!["post", POST_CODE, "-d", "all", "--json", "-o"];
        args.push(into.to_str().unwrap());
        args.extend(extra);
        snob(tmp.path(), Some(&instagram), &args)
    };

    let bounded = run(&["--save-at-most", "1"]);
    assert!(
        bounded.status.success(),
        "{}{}",
        stdout(&bounded),
        stderr(&bounded)
    );
    let told = json(&bounded);
    assert_eq!(told["post"]["code"], POST_CODE, "{told}");
    assert_eq!(told["post"]["pk"], POST_PK, "{told}");
    assert_eq!(
        told["directory"],
        std::path::absolute(&into).unwrap().to_str().unwrap(),
        "{told}"
    );
    let photo = format!("me-{POST_CODE}-1.jpg");
    assert_eq!(told["saved"].as_array().map(Vec::len), Some(1), "{told}");
    assert_eq!(told["saved"][0]["file"], photo.as_str(), "{told}");
    assert_eq!(told["saved"][0]["item"], 1, "{told}");
    assert_eq!(told["saved"][0]["kind"], "photo", "{told}");
    assert_eq!(told["saved"][0]["already"], false, "{told}");
    assert_eq!(told["saved"][0]["bytes"], 14, "{told}");
    assert_eq!(
        told["left"],
        serde_json::json!([{ "item": 2, "why": "bytes" }]),
        "{told}"
    );
    assert_eq!(told["failed"], serde_json::json!([]), "{told}");
    assert!(into.join(&photo).is_file());
    assert_eq!(fetched(&instagram, "/clip.mp4").await, 0);

    let rest = run(&[]);
    assert!(rest.status.success(), "{}{}", stdout(&rest), stderr(&rest));
    let told = json(&rest);
    assert_eq!(told["saved"][0]["already"], true, "{told}");
    assert_eq!(told["saved"][1]["already"], false, "{told}");
    assert_eq!(
        told["saved"][1]["file"],
        format!("me-{POST_CODE}-2.mp4").as_str(),
        "{told}"
    );
    assert_eq!(told["saved"][1]["kind"], "video", "{told}");
    assert_eq!(told["left"], serde_json::json!([]), "{told}");
    assert_eq!(fetched(&instagram, "/big.jpg").await, 1);
    assert_eq!(fetched(&instagram, "/clip.mp4").await, 1);

    let both = snob(
        tmp.path(),
        Some(&instagram),
        &["post", POST_CODE, "-d", "1", "--json", "-o", "-"],
    );
    assert_eq!(both.status.code(), Some(1), "{}", stderr(&both));
    assert!(stdout(&both).is_empty(), "{}", stdout(&both));
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_saves_a_posts_files_where_the_server_was_told() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    log_in(tmp.path(), &instagram);
    let link = format!("https://www.instagram.com/p/{POST_CODE}/?igsh=x");

    let mut without = McpClient::start(tmp.path(), &instagram, &[]).await;
    let listed = without.ask("tools/list", serde_json::json!({})).await;
    assert!(
        !listed.to_string().contains("snob_post_download"),
        "{listed}"
    );
    let refused = without
        .ask(
            "tools/call",
            serde_json::json!({ "name": "snob_post_download", "arguments": { "link": link } }),
        )
        .await;
    assert_eq!(refused["error"]["code"], -32602, "{refused}");
    drop(without);

    let into = tmp.path().join("for the agent");
    std::fs::create_dir(&into).unwrap();
    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &["--downloads-dir", into.to_str().unwrap()],
    )
    .await;
    let listed = client.ask("tools/list", serde_json::json!({})).await;
    let tool = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "snob_post_download")
        .expect("offered")
        .clone();
    assert_eq!(tool["annotations"]["readOnlyHint"], false, "{tool}");

    for wrong in [
        serde_json::json!({ "link": link, "output": tmp.path().to_str().unwrap() }),
        serde_json::json!({ "link": link, "directory": ".." }),
        serde_json::json!({ "link": link, "items": ["../x"] }),
    ] {
        let told = client.call("snob_post_download", wrong).await;
        assert_eq!(told["isError"], true, "{told}");
        assert_eq!(
            told["structuredContent"]["error"]["code"], "invalid_arguments",
            "{told}"
        );
    }
    assert_eq!(std::fs::read_dir(&into).unwrap().count(), 0);

    let done = client
        .call("snob_post_download", serde_json::json!({ "link": link }))
        .await;
    assert_eq!(done["isError"], false, "{done}");
    let told = &done["structuredContent"];
    assert_eq!(told["post"]["code"], POST_CODE, "{done}");
    assert_eq!(told["post"]["pk"], POST_PK, "{done}");
    assert!(told.get("directory").is_none(), "{done}");
    assert!(!done.to_string().contains(into.to_str().unwrap()), "{done}");
    let names: Vec<&str> = told["saved"]
        .as_array()
        .unwrap()
        .iter()
        .map(|saved| saved["file"].as_str().unwrap())
        .collect();
    let (photo, clip) = (
        format!("me-{POST_CODE}-1.jpg"),
        format!("me-{POST_CODE}-2.mp4"),
    );
    assert_eq!(names, [photo.as_str(), clip.as_str()], "{done}");
    assert_eq!(
        std::fs::read(into.join(&photo)).unwrap(),
        b"\xff\xd8\xff\xe0 a picture"
    );
    assert_eq!(
        std::fs::read(into.join(&clip)).unwrap(),
        b"\x00\x00\x00\x18ftypisom a clip"
    );
    let text = done.to_string();
    assert!(
        !text.contains("/big.jpg") && !text.contains("/clip.mp4"),
        "{text}"
    );
    assert_eq!(std::fs::read_dir(&into).unwrap().count(), 2);

    let again = client
        .call(
            "snob_post_download",
            serde_json::json!({ "link": POST_CODE, "items": [2] }),
        )
        .await;
    assert_eq!(again["isError"], false, "{again}");
    let saved = &again["structuredContent"]["saved"];
    assert_eq!(saved.as_array().map(Vec::len), Some(1), "{again}");
    assert_eq!(saved[0]["already"], true, "{again}");
    assert_eq!(saved[0]["file"], clip.as_str(), "{again}");
    assert_eq!(fetched(&instagram, "/big.jpg").await, 1);
    assert_eq!(fetched(&instagram, "/clip.mp4").await, 1);

    let missing = tmp.path().join("nowhere");
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["mcp", "--downloads-dir", missing.to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(!missing.exists());
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_saves_stories_by_their_ids_where_the_server_was_told() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("for the agent");
    std::fs::create_dir(&into).unwrap();
    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &["--downloads-dir", into.to_str().unwrap()],
    )
    .await;

    for wrong in [
        serde_json::json!({ "output": tmp.path().to_str().unwrap() }),
        serde_json::json!({ "items": [0] }),
        serde_json::json!({ "account": "--output=." }),
    ] {
        let told = client.call("snob_stories_download", wrong).await;
        assert_eq!(told["isError"], true, "{told}");
        assert_eq!(
            told["structuredContent"]["error"]["code"], "invalid_arguments",
            "{told}"
        );
    }

    let done = client
        .call("snob_stories_download", serde_json::json!({}))
        .await;
    assert_eq!(done["isError"], false, "{done}");
    let told = &done["structuredContent"];
    assert_eq!(told["username"], "me", "{done}");
    let names: Vec<&str> = told["saved"]
        .as_array()
        .unwrap()
        .iter()
        .map(|saved| saved["file"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["me-story-1.jpg", "me-story-2.mp4"], "{done}");
    assert_eq!(told["saved"][1]["pk"], "2", "{done}");
    assert_eq!(told["saved"][1]["kind"], "video", "{done}");
    assert_eq!(
        std::fs::read(into.join("me-story-1.jpg")).unwrap(),
        b"\xff\xd8\xff\xe0 a picture"
    );
    let text = done.to_string();
    assert!(
        !text.contains("/big.jpg") && !text.contains("/clip.mp4"),
        "{text}"
    );
    assert_eq!(std::fs::read_dir(&into).unwrap().count(), 2);

    let again = client
        .call("snob_stories_download", serde_json::json!({ "items": [2] }))
        .await;
    assert_eq!(again["isError"], false, "{again}");
    let saved = &again["structuredContent"]["saved"];
    assert_eq!(saved.as_array().map(Vec::len), Some(1), "{again}");
    assert_eq!(saved[0]["already"], true, "{again}");
    assert_eq!(fetched(&instagram, "/big.jpg").await, 1);
    assert_eq!(fetched(&instagram, "/clip.mp4").await, 1);
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_saves_a_highlights_items_by_their_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("for the agent");
    std::fs::create_dir(&into).unwrap();
    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &["--downloads-dir", into.to_str().unwrap()],
    )
    .await;

    for wrong in [
        serde_json::json!({ "account": "me" }),
        serde_json::json!({ "highlight": 1 }),
    ] {
        let told = client.call("snob_highlights_download", wrong).await;
        assert_eq!(told["isError"], true, "{told}");
    }
    let done = client
        .call(
            "snob_highlights_download",
            serde_json::json!({ "account": "me", "highlight": 1, "items": [2] }),
        )
        .await;
    assert_eq!(done["isError"], false, "{done}");
    let told = &done["structuredContent"];
    assert_eq!(told["highlight"]["number"], 1, "{done}");
    assert_eq!(told["saved"][0]["file"], "me-highlight-2.mp4", "{done}");
    assert_eq!(
        std::fs::read(into.join("me-highlight-2.mp4")).unwrap(),
        b"\x00\x00\x00\x18ftypisom a clip"
    );
    assert_eq!(std::fs::read_dir(&into).unwrap().count(), 1);
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agents_save_with_a_file_that_failed_keeps_its_document() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/clip.mp4"))
        .respond_with(ResponseTemplate::new(403))
        .with_priority(1)
        .mount(&instagram)
        .await;
    with_downloadable_highlights(&instagram).await;
    with_a_post(&instagram).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let into = tmp.path().join("for the agent");
    std::fs::create_dir(&into).unwrap();
    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &["--downloads-dir", into.to_str().unwrap()],
    )
    .await;

    for (tool, arguments, photo) in [
        (
            "snob_post_download",
            serde_json::json!({ "link": POST_CODE }),
            format!("me-{POST_CODE}-1.jpg"),
        ),
        (
            "snob_stories_download",
            serde_json::json!({}),
            "me-story-1.jpg".to_string(),
        ),
        (
            "snob_highlights_download",
            serde_json::json!({ "account": "me", "highlight": 1 }),
            "me-highlight-1.jpg".to_string(),
        ),
    ] {
        let told = client.call(tool, arguments).await;
        assert_eq!(told["isError"], true, "{tool}: {told}");
        let error = &told["structuredContent"]["error"];
        assert_eq!(error["code"], "not_all_saved", "{tool}: {told}");
        assert_eq!(
            error["message"], "1 of 2 files could not be downloaded",
            "{tool}: {told}"
        );
        assert_eq!(told["structuredContent"]["exit"], "error", "{tool}: {told}");
        let partial = &error["partial"];
        assert_eq!(
            partial["saved"].as_array().map(Vec::len),
            Some(1),
            "{tool}: {told}"
        );
        assert_eq!(
            partial["saved"][0]["file"],
            photo.as_str(),
            "{tool}: {told}"
        );
        assert_eq!(
            partial["failed"].as_array().map(Vec::len),
            Some(1),
            "{tool}: {told}"
        );
        assert_eq!(partial["failed"][0]["item"], 2, "{tool}: {told}");
        assert!(partial["failed"][0]["why"].is_string(), "{tool}: {told}");
        assert_eq!(partial["left"], serde_json::json!([]), "{tool}: {told}");
        assert!(into.join(&photo).is_file(), "{tool}");
        assert!(
            !told.to_string().contains(&instagram.uri()),
            "{tool}: {told}"
        );
    }
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_looks_at_a_profile_picture_and_saves_it_where_it_was_told() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let base = instagram.uri();
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"data":{{"user":{{"id":"{PK}","username":"me",
                "profile_pic_url_hd":"{base}/big.jpg",
                "edge_followed_by":{{"count":3}},"edge_follow":{{"count":2}}}}}}}}"#
        )))
        .with_priority(1)
        .mount(&instagram)
        .await;
    serve_media(&instagram).await;
    log_in(tmp.path(), &instagram);

    let mut plain = McpClient::start(tmp.path(), &instagram, &[]).await;
    assert_eq!(
        plain
            .call(
                "snob_pfp",
                serde_json::json!({ "account": "me", "save": true })
            )
            .await["isError"],
        true
    );
    let seen = plain
        .call("snob_pfp", serde_json::json!({ "account": "me" }))
        .await;
    assert_eq!(seen["isError"], false, "{seen}");
    assert_eq!(seen["structuredContent"]["username"], "me", "{seen}");
    assert_eq!(seen["structuredContent"]["saved"], serde_json::Value::Null);
    let image = seen["content"]
        .as_array()
        .unwrap()
        .iter()
        .find(|block| block["type"] == "image")
        .unwrap_or_else(|| panic!("the picture as an image: {seen}"));
    assert_eq!(image["mimeType"], "image/jpeg", "{seen}");
    assert!(
        !seen["structuredContent"].to_string().contains("/big.jpg"),
        "{seen}"
    );
    drop(plain);

    let into = tmp.path().join("for the agent");
    std::fs::create_dir(&into).unwrap();
    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &["--downloads-dir", into.to_str().unwrap()],
    )
    .await;
    let saved = client
        .call(
            "snob_pfp",
            serde_json::json!({ "account": "me", "save": true }),
        )
        .await;
    assert_eq!(saved["isError"], false, "{saved}");
    let file = saved["structuredContent"]["saved"]["file"]
        .as_str()
        .unwrap();
    assert!(file.starts_with("me-") && file.ends_with(".jpg"), "{saved}");
    assert_eq!(saved["structuredContent"]["saved"]["already"], false);
    assert_eq!(
        std::fs::read(into.join(file)).unwrap(),
        b"\xff\xd8\xff\xe0 a picture"
    );
    let again = client
        .call(
            "snob_pfp",
            serde_json::json!({ "account": "me", "save": true }),
        )
        .await;
    assert_eq!(
        again["structuredContent"]["saved"]["already"], true,
        "{again}"
    );
    assert_eq!(std::fs::read_dir(&into).unwrap().count(), 1);
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_asks_whether_the_session_still_works() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let stored = client
        .call("snob_whoami", serde_json::json!({ "offline": true }))
        .await;
    assert_eq!(stored["isError"], false, "{stored}");
    let told = &stored["structuredContent"];
    assert_eq!(told["username"], "me", "{stored}");
    assert_eq!(told["alive"], serde_json::Value::Null, "{stored}");
    assert_eq!(told["not_checked"], "offline", "{stored}");
    assert!(told.get("storage_path").is_none(), "{stored}");

    let live = client.call("snob_whoami", serde_json::json!({})).await;
    assert_eq!(live["isError"], false, "{live}");
    assert_eq!(live["structuredContent"]["alive"], true, "{live}");
    assert!(
        live["structuredContent"].get("storage_path").is_none(),
        "{live}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_scans_an_account_as_a_job() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let scanned = client.call("snob_scan", serde_json::json!({})).await;
    assert_eq!(scanned["isError"], false, "{scanned}");
    let told = &scanned["structuredContent"];
    assert_eq!(told["counts"]["followers"], 3, "{scanned}");
    assert_eq!(told["counts"]["following"], 2, "{scanned}");
    let id = told["job_id"].as_str().expect("the job it ran as");
    assert!(
        snob_engine::local::paths::JobId::parse(id).is_some(),
        "{id}"
    );
    let listed = jobs.ask(&["list", "--all", "--json"]);
    assert_eq!(listed["jobs"][0]["tool"], "snob_scan", "{listed}");
    assert_eq!(listed["jobs"][0]["command"], "scan", "{listed}");

    let before = instagram.received_requests().await.unwrap().len();
    let stored = client
        .call("snob_scan", serde_json::json!({ "mode": "stored" }))
        .await;
    assert_eq!(stored["isError"], false, "{stored}");
    assert_eq!(stored["structuredContent"]["counts"]["followers"], 3);
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "a stored scan sent something"
    );

    let asked = client
        .call("snob_scan", serde_json::json!({ "account": "someoneelse" }))
        .await;
    assert_eq!(
        asked["structuredContent"]["status"], "confirmation_required",
        "{asked}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_acts_as_the_account_it_names_where_the_server_lets_it() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;

    let hidden = snob(
        tmp.path(),
        Some(&instagram),
        &["mcp", "settings", "--hide-account", "other"],
    );
    assert!(hidden.status.success(), "{}", stderr(&hidden));
    let mut plain = McpClient::start(tmp.path(), &instagram, &[]).await;
    let listed = plain
        .ask("tools/list", serde_json::json!({}))
        .await
        .to_string();
    assert!(
        !listed.contains("snob_accounts") && !listed.contains("as_account"),
        "{listed}"
    );
    let refused = plain
        .call("snob_status", serde_json::json!({ "as_account": "me" }))
        .await;
    assert_eq!(
        refused["structuredContent"]["error"]["code"], "invalid_arguments",
        "{refused}"
    );
    assert!(
        refused.to_string().contains("--any-account"),
        "it says what would let it: {refused}"
    );
    drop(plain);
    let exposed = snob(
        tmp.path(),
        Some(&instagram),
        &["mcp", "settings", "--expose-account", "other"],
    );
    assert!(exposed.status.success(), "{}", stderr(&exposed));

    let mut client = McpClient::start(tmp.path(), &instagram, &["--any-account"]).await;
    let accounts = client.call("snob_accounts", serde_json::json!({})).await;
    assert_eq!(accounts["isError"], false, "{accounts}");
    let told = &accounts["structuredContent"];
    assert_eq!(told["active"], OTHER.get(), "{accounts}");
    let named: Vec<(&str, bool)> = told["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|account| {
            (
                account["username"].as_str().unwrap(),
                !account["session"].is_null(),
            )
        })
        .collect();
    assert_eq!(named, [("me", true), ("other", true)], "{accounts}");

    for (named, pk) in [
        (serde_json::json!({ "as_account": "me" }), PK),
        (serde_json::json!({ "as_account": "43" }), OTHER),
        (serde_json::json!({}), OTHER),
    ] {
        let status = client.call("snob_status", named.clone()).await;
        assert_eq!(
            status["structuredContent"]["viewer"]["pk"],
            pk.get(),
            "{named}: {status}"
        );
    }
    let nobody = client
        .call("snob_status", serde_json::json!({ "as_account": "nobody" }))
        .await;
    assert_eq!(nobody["isError"], true, "{nobody}");

    let walked = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "as_account": "me" }),
        )
        .await;
    assert_eq!(walked["isError"], false, "{walked}");
    assert_eq!(walked["structuredContent"]["count"], 3, "{walked}");
    let id = walked["structuredContent"]["job_id"]
        .as_str()
        .expect("the job it ran as")
        .to_string();
    let own = client
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "as_account": "me" }),
        )
        .await;
    assert_eq!(own["isError"], false, "{own}");
    assert_eq!(own["structuredContent"]["count"], 3, "{own}");
    let anothers = client
        .call("snob_job", serde_json::json!({ "job_id": id }))
        .await;
    assert_eq!(
        anothers["structuredContent"]["error"]["code"], "no_such_job",
        "{anothers}"
    );

    let walk = |account: &str| serde_json::json!({ "list": "followers", "account": "someone", "as_account": account });
    let asking = client.call("snob_list", walk("me")).await;
    let asked = &asking["structuredContent"];
    assert_eq!(asked["status"], "confirmation_required", "{asking}");
    assert!(
        asked["question"]
            .as_str()
            .unwrap()
            .ends_with("as the account me."),
        "{asking}"
    );
    let mut swapped = walk("other");
    swapped["confirmation"] = asked["confirmation"].clone();
    let again = client.call("snob_list", swapped).await;
    assert_eq!(
        again["structuredContent"]["status"], "confirmation_required",
        "{again}"
    );
    assert_eq!(
        again["structuredContent"]["previous"], "not_for_this_call",
        "{again}"
    );

    let both = snob(
        tmp.path(),
        Some(&instagram),
        &["--account", "me", "mcp", "--any-account"],
    );
    assert_eq!(both.status.code(), Some(2), "{}", stderr(&both));
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_yes_given_as_one_account_is_no_yes_once_another_is_active() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let walk = serde_json::json!({ "list": "followers", "account": "someone" });

    let asking = client.call("snob_list", walk.clone()).await;
    let asked = &asking["structuredContent"];
    assert_eq!(asked["status"], "confirmation_required", "{asking}");

    let out = snob(tmp.path(), None, &["account", "use", "me"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let before = posted(&instagram).await.len();
    let mut yes = walk.clone();
    yes["confirmation"] = asked["confirmation"].clone();
    let again = client.call("snob_list", yes).await;
    assert_eq!(
        again["structuredContent"]["status"], "confirmation_required",
        "{again}"
    );
    assert_eq!(
        again["structuredContent"]["previous"], "not_for_this_call",
        "{again}"
    );
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");
    for pk in [PK, OTHER] {
        let jobs = paths.account(pk).jobs_dir();
        let started = std::fs::read_dir(&jobs)
            .map(|entries| entries.flatten().any(|entry| entry.path().is_dir()))
            .unwrap_or(false);
        assert!(!started, "no job of {pk}'s was started");
    }
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_signs_in_again_only_as_the_account_it_acts_as_after_a_yes() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let (me, other) = (paths.account(PK), paths.account(OTHER));
    let before = (
        std::fs::read(me.session_file()).unwrap(),
        std::fs::read(other.session_file()).unwrap(),
    );
    let mut client = McpClient::start_on_a_display(tmp.path(), &instagram).await;

    for wrong in [
        serde_json::json!({ "password": "hunter2" }),
        serde_json::json!({ "sessionid": "1%3Aabc" }),
        serde_json::json!({ "account": "other", "paste": true }),
    ] {
        let refused = client.call("snob_login", wrong).await;
        assert_eq!(
            refused["structuredContent"]["error"]["code"], "invalid_arguments",
            "{refused}"
        );
    }

    let not_its_own = client
        .call("snob_login", serde_json::json!({ "account": "me" }))
        .await;
    assert_eq!(not_its_own["isError"], true, "{not_its_own}");
    assert_eq!(
        not_its_own["structuredContent"]["error"]["code"], "not_this_account",
        "{not_its_own}"
    );

    let asking = client
        .call("snob_login", serde_json::json!({ "account": "other" }))
        .await;
    let asked = &asking["structuredContent"];
    assert_eq!(asked["status"], "confirmation_required", "{asking}");
    assert!(
        asked["question"].as_str().unwrap().contains("other"),
        "{asking}"
    );

    assert_eq!(
        before,
        (
            std::fs::read(me.session_file()).unwrap(),
            std::fs::read(other.session_file()).unwrap(),
        ),
        "no session changed"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_signs_an_account_out_only_after_a_yes_that_names_it() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let (me, other) = (paths.account(PK), paths.account(OTHER));
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    for wrong in [
        serde_json::json!({}),
        serde_json::json!({ "account": "me", "all": true }),
        serde_json::json!({ "account": "--all" }),
    ] {
        let refused = client.call("snob_logout", wrong).await;
        assert_eq!(
            refused["structuredContent"]["error"]["code"], "invalid_arguments",
            "{refused}"
        );
    }

    let not_its_own = client
        .call("snob_logout", serde_json::json!({ "account": "me" }))
        .await;
    assert_eq!(not_its_own["isError"], true, "{not_its_own}");
    assert_eq!(
        not_its_own["structuredContent"]["error"]["code"], "not_this_account",
        "{not_its_own}"
    );
    assert!(me.session_file().exists() && other.session_file().exists());

    let asking = client
        .call("snob_logout", serde_json::json!({ "account": "other" }))
        .await;
    let asked = &asking["structuredContent"];
    assert_eq!(asked["status"], "confirmation_required", "{asking}");
    assert!(
        asked["question"]
            .as_str()
            .unwrap()
            .starts_with("Sign the account other out of snob"),
        "{asking}"
    );
    assert!(me.session_file().exists() && other.session_file().exists());

    let another = client
        .call(
            "snob_logout",
            serde_json::json!({ "account": "me", "confirmation": asked["confirmation"] }),
        )
        .await;
    assert_eq!(
        another["structuredContent"]["error"]["code"], "not_this_account",
        "{another}"
    );
    assert!(me.session_file().exists() && other.session_file().exists());

    drop(client);
    let mut client = McpClient::start(tmp.path(), &instagram, &["--any-account"]).await;
    let asking = client
        .call("snob_logout", serde_json::json!({ "account": "me" }))
        .await;
    let asked = &asking["structuredContent"];
    assert_eq!(asked["status"], "confirmation_required", "{asking}");
    let swapped = client
        .call(
            "snob_logout",
            serde_json::json!({ "account": "other", "confirmation": asked["confirmation"] }),
        )
        .await;
    assert_eq!(
        swapped["structuredContent"]["previous"], "not_for_this_call",
        "{swapped}"
    );
    assert!(me.session_file().exists() && other.session_file().exists());
    let done = client
        .call(
            "snob_logout",
            serde_json::json!({ "account": "me", "confirmation": asked["confirmation"] }),
        )
        .await;
    assert_eq!(done["isError"], false, "{done}");
    assert!(
        done["structuredContent"]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("Session deleted"),
        "{done}"
    );
    assert!(!me.session_file().exists() && !me.browser_profile().exists());
    assert!(me.db_file().exists(), "what it stored stays");
    assert!(other.session_file().exists() && other.browser_profile().exists());

    let twice = client
        .call(
            "snob_logout",
            serde_json::json!({ "account": "me", "confirmation": asked["confirmation"] }),
        )
        .await;
    assert_eq!(
        twice["structuredContent"]["error"]["code"], "confirmation_used",
        "{twice}"
    );

    drop(client);
    let mut pinned = McpClient::start(tmp.path(), &instagram, &["--account", "other"]).await;
    let refused = pinned
        .call("snob_logout", serde_json::json!({ "account": "me" }))
        .await;
    assert_eq!(
        refused["structuredContent"]["error"]["code"], "invalid_arguments",
        "{refused}"
    );
    let own = pinned
        .call("snob_logout", serde_json::json!({ "account": "other" }))
        .await;
    assert_eq!(
        own["structuredContent"]["status"], "confirmation_required",
        "{own}"
    );
    assert!(other.session_file().exists());
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_is_told_what_a_sign_out_could_not_do() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let me = paths.account(PK);
    let list = me.signed_in();
    if list.is_file() {
        std::fs::remove_file(&list).unwrap();
    }
    std::fs::create_dir_all(list.join("in-the-way")).unwrap();

    let mut client = McpClient::start(tmp.path(), &instagram, &["--any-account"]).await;
    let done = confirmed_in_chat(
        &mut client,
        "snob_logout",
        serde_json::json!({ "account": "me" }),
    )
    .await;
    assert_eq!(done["isError"], false, "{done}");
    let warnings = done["structuredContent"]["warnings"]
        .as_array()
        .unwrap_or_else(|| panic!("the warnings: {done}"));
    assert!(
        warnings
            .iter()
            .any(|line| line.as_str().unwrap().contains("as signed out")),
        "{done}"
    );
    assert!(
        !done.to_string().contains(tmp.path().to_str().unwrap()),
        "no path on this computer reaches an agent: {done}"
    );
    assert!(warnings.len() <= 6, "{done}");
    assert!(!me.session_file().exists(), "the session went all the same");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_is_told_what_changed_between_two_walks_for_no_request() {
    let tmp = tempfile::tempdir().unwrap();
    let first = fake_instagram(3, 2).await;
    log_in(tmp.path(), &first);
    let out = snob(tmp.path(), Some(&first), &["followers", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    a_day_passes(tmp.path());
    let second = fake_instagram(2, 2).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"users":[{"pk":1000,"username":"renamed0"},{"pk":1001,"username":"user1"}]}"#,
        ))
        .with_priority(1)
        .mount(&second)
        .await;
    let out = snob(
        tmp.path(),
        Some(&second),
        &["followers", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let sent = second.received_requests().await.unwrap_or_default().len();

    let mut client = McpClient::start(tmp.path(), &second, &[]).await;
    let captures = client
        .call("snob_snapshots", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(captures["isError"], false, "{captures}");
    let listed = &captures["structuredContent"]["items"];
    assert_eq!(listed.as_array().map(Vec::len), Some(2), "{captures}");
    assert_eq!(listed[0]["accounts"], 2, "newest first: {captures}");
    let (newer, older) = (listed[0]["id"].clone(), listed[1]["id"].clone());

    for asked in [
        serde_json::json!({ "list": "followers" }),
        serde_json::json!({ "from": older, "to": newer }),
    ] {
        let changes = client.call("snob_changes", asked.clone()).await;
        assert_eq!(changes["isError"], false, "{asked}: {changes}");
        let list = &changes["structuredContent"]["lists"][0];
        assert_eq!(list["list"], "followers", "{changes}");
        assert_eq!(list["lost"][0]["username"], "user2", "{changes}");
        assert_eq!(list["renamed"][0]["from"], "user0", "{changes}");
        assert_eq!(list["renamed"][0]["to"], "renamed0", "{changes}");
    }

    let none = client
        .call("snob_changes", serde_json::json!({ "from": 9999 }))
        .await;
    assert_eq!(none["isError"], true, "{none}");
    let error = &none["structuredContent"]["error"];
    assert_eq!(error["code"], "no_such_snapshot", "{none}");
    assert!(
        error["hint"].as_str().unwrap().contains("snob_snapshots"),
        "{none}"
    );

    assert_eq!(
        second.received_requests().await.unwrap_or_default().len(),
        sent,
        "none of it sent anything"
    );
}

#[cfg(feature = "mcp")]
fn images(result: &serde_json::Value) -> Vec<(String, Vec<u8>)> {
    use base64::Engine as _;
    result["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter(|block| block["type"] == "image")
                .map(|block| {
                    let data = block["data"].as_str().expect("an image's data");
                    (
                        block["mimeType"].as_str().unwrap_or_default().to_string(),
                        base64::engine::general_purpose::STANDARD
                            .decode(data)
                            .expect("base64"),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_is_shown_small_pictures_as_images() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    with_downloadable_stories(&instagram).await;
    log_in(tmp.path(), &instagram);
    let picture = b"\xff\xd8\xff\xe0 a picture".to_vec();
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let post = client
        .call(
            "snob_post",
            serde_json::json!({ "link": POST_CODE, "pictures": true }),
        )
        .await;
    assert_eq!(post["isError"], false, "{post}");
    assert_eq!(
        images(&post),
        [("image/jpeg".to_string(), picture.clone())],
        "the photo's, and nothing for the clip"
    );
    let told = &post["structuredContent"];
    assert_eq!(
        told["pictures"],
        serde_json::json!([
            { "of": 1, "mime": "image/jpeg", "bytes": 14 },
            { "of": 2, "missing": "none is offered" },
        ]),
        "{post}"
    );
    assert_eq!(told["post"]["code"], POST_CODE, "{post}");
    let text = told.to_string();
    assert!(
        !text.contains("/9j/") && !text.contains("/big.jpg") && !text.contains("/clip.mp4"),
        "{text}"
    );
    let labels: Vec<&str> = post["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|block| block["text"].as_str())
        .filter(|text| text.starts_with("The small picture"))
        .collect();
    assert_eq!(labels, ["The small picture of number 1 in this answer:"]);

    let before = fetched(&instagram, "/big.jpg").await;
    let plain = client
        .call("snob_post", serde_json::json!({ "link": POST_CODE }))
        .await;
    assert!(images(&plain).is_empty(), "{plain}");
    assert!(plain["structuredContent"].get("pictures").is_none());
    assert_eq!(fetched(&instagram, "/big.jpg").await, before);

    let stories = client
        .call("snob_stories", serde_json::json!({ "pictures": true }))
        .await;
    assert_eq!(stories["isError"], false, "{stories}");
    assert_eq!(images(&stories), [("image/jpeg".to_string(), picture)]);
    let told = &stories["structuredContent"];
    assert_eq!(
        told["stories"].as_array().map(Vec::len),
        Some(2),
        "{stories}"
    );
    assert_eq!(told["stories"][1]["kind"], "video", "{stories}");
    assert_eq!(told["stories"][0]["url"], serde_json::Value::Null);
    assert_eq!(told["pictures"][1]["missing"], "none is offered");
    let text = stories.to_string();
    assert!(
        !text.contains("/big.jpg") && !text.contains("/clip.mp4"),
        "{text}"
    );

    assert_nothing_marks_seen(&instagram, "a post and stories through the MCP server").await;
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_agent_reads_highlights_and_what_one_holds() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_downloadable_highlights(&instagram).await;
    log_in(tmp.path(), &instagram);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let tray = client.call("snob_highlights", serde_json::json!({})).await;
    assert_eq!(tray["isError"], false, "{tray}");
    let listed = &tray["structuredContent"]["highlights"];
    assert_eq!(listed.as_array().map(Vec::len), Some(2), "{tray}");
    assert_eq!(listed[0]["id"], "highlight:100", "{tray}");
    assert_eq!(listed[0]["title"], "trip", "{tray}");

    let alone = client
        .call("snob_highlights", serde_json::json!({ "highlight": 1 }))
        .await;
    assert_eq!(
        alone["structuredContent"]["error"]["code"], "invalid_arguments",
        "{alone}"
    );

    let one = client
        .call(
            "snob_highlights",
            serde_json::json!({ "account": "me", "highlight": 1, "pictures": true }),
        )
        .await;
    assert_eq!(one["isError"], false, "{one}");
    let told = &one["structuredContent"];
    assert_eq!(told["highlight"]["id"], "highlight:100", "{one}");
    assert_eq!(told["items"].as_array().map(Vec::len), Some(2), "{one}");
    assert_eq!(told["items"][0]["url"], serde_json::Value::Null, "{one}");
    assert_eq!(
        images(&one),
        [(
            "image/jpeg".to_string(),
            b"\xff\xd8\xff\xe0 a picture".to_vec()
        )]
    );
    assert_eq!(told["pictures"][1]["missing"], "none is offered", "{one}");

    assert_nothing_marks_seen(&instagram, "highlights through the MCP server").await;
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_highlight_asked_of_an_empty_tray_is_answered_with_the_tray() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path(format!(
            "/api/v1/highlights/{PK}/highlights_tray/"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"tray":[],"status":"ok"}"#))
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);

    let typed = snob(
        tmp.path(),
        Some(&instagram),
        &["highlights", "me", "1", "--format", "json"],
    );
    assert_eq!(typed.status.code(), Some(0), "{}", stderr(&typed));
    let printed = json(&typed);
    assert_eq!(printed["highlights"], serde_json::json!([]), "{printed}");

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let told = client
        .call(
            "snob_highlights",
            serde_json::json!({ "account": "me", "highlight": 1 }),
        )
        .await;
    assert_eq!(told["isError"], false, "{told}");
    assert_eq!(told["structuredContent"]["username"], "me", "{told}");
    assert_eq!(
        told["structuredContent"]["highlights"],
        serde_json::json!([]),
        "{told}"
    );
}

#[cfg(feature = "mcp")]
fn acts_recorded(root: &Path) -> i64 {
    snob_engine::fixtures::mcp_acts_count_at(&database(root)).unwrap()
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_eleventh_agent_write_in_a_day_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    serve_an_unfollow(&instagram).await;
    log_in_writing(tmp.path(), &instagram);
    common::remember_doc_ids(tmp.path());
    let db_path = database(tmp.path());
    for _ in 0..10 {
        let recorded = snob_engine::fixtures::record_mcp_act_at(
            &db_path,
            "follow",
            Some("somebody"),
            snob_engine::fixtures::McpActVia::Chat,
            Some("test 0"),
            None,
            snob_core::clock::now_ms(),
        )
        .unwrap();
        assert!(recorded.is_some());
    }
    let unfollow = serde_json::json!({ "account": "someone" });

    let mut client = McpClient::start(tmp.path(), &instagram, &["--allow-writes"]).await;
    let refused = client.call("snob_unfollow", unfollow.clone()).await;
    assert_eq!(refused["isError"], true, "{refused}");
    let error = &refused["structuredContent"]["error"];
    assert_eq!(error["code"], "mcp_write_cap", "{refused}");
    let now = snob_core::clock::now_ms().to_epoch().get();
    let retry_at = error["retry_at"].as_i64().expect("a moment");
    assert!(retry_at > now && retry_at <= now + 86_401, "{refused}");
    assert!(
        error["hint"].as_str().unwrap().contains("retry_at"),
        "{refused}"
    );
    assert_eq!(writes_sent(&instagram).await, 0, "nothing was sent");
    assert_eq!(acts_recorded(tmp.path()), 10, "nor recorded");

    let typed = snob(
        tmp.path(),
        Some(&instagram),
        &["unfollow", "someone", "-y", "--json"],
    );
    assert_eq!(typed.status.code(), Some(0), "{}", stderr(&typed));
    assert_eq!(writes_sent(&instagram).await, 1);
    assert_eq!(acts_recorded(tmp.path()), 10);

    let mut eleven = McpClient::start(
        tmp.path(),
        &instagram,
        &["--allow-writes", "--max-writes-per-day", "11"],
    )
    .await;
    let done = confirmed_in_chat(&mut eleven, "snob_unfollow", unfollow.clone()).await;
    assert_eq!(done["isError"], false, "{done}");
    assert_eq!(writes_sent(&instagram).await, 2);
    assert_eq!(acts_recorded(tmp.path()), 11);
    let twelfth = eleven.call("snob_unfollow", unfollow).await;
    assert_eq!(
        twelfth["structuredContent"]["error"]["code"], "mcp_write_cap",
        "{twelfth}"
    );
    assert_eq!(writes_sent(&instagram).await, 2);

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["mcp", "--allow-writes", "--max-writes-per-day", "100"],
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_cooldown_refuses_a_call_before_anybody_is_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    serve_an_unfollow(&instagram).await;
    log_in_writing(tmp.path(), &instagram);
    common::remember_doc_ids(tmp.path());
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let walked = snob(
        tmp.path(),
        Some(&instagram),
        &[
            "followers",
            "someone",
            "-y",
            "--format",
            "json",
            "--no-interactive",
        ],
    );
    assert!(walked.status.success(), "{}", stderr(&walked));
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    snob_engine::session::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();
    let before = posted(&instagram).await.len();

    let mut client = McpClient::start(tmp.path(), &instagram, &["--allow-writes"]).await;
    for (tool, arguments) in [
        ("snob_unfollow", serde_json::json!({ "account": "someone" })),
        (
            "snob_list",
            serde_json::json!({ "list": "following", "account": "someone" }),
        ),
        (
            "snob_list",
            serde_json::json!({ "list": "followers", "account": "someone", "mode": "refresh" }),
        ),
        ("snob_post_likers", serde_json::json!({ "link": POST_CODE })),
    ] {
        let refused = client.call(tool, arguments).await;
        assert_eq!(refused["isError"], true, "{refused}");
        let told = &refused["structuredContent"];
        assert_eq!(told["exit"], "rate_limited", "{refused}");
        assert!(told.get("confirmation").is_none(), "asked: {refused}");
        assert!(
            told["error"]["cooldown_until"].as_i64().is_some(),
            "{refused}"
        );
    }

    let served = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "account": "someone" }),
        )
        .await;
    assert_eq!(served["isError"], false, "{served}");
    let told = &served["structuredContent"];
    assert_eq!(told["count"], 3, "{served}");
    assert_eq!(told["served"][0]["from"], "stored_in_cooldown", "{served}");
    assert!(told["served"][0]["taken_at"].as_i64().is_some(), "{served}");
    assert!(told["cooldown_until"].as_i64().is_some(), "{served}");
    let sentence = served["content"][1]["text"].as_str().unwrap_or_default();
    assert!(sentence.contains("Not read now"), "{served}");

    let stored = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "account": "someone", "mode": "stored" }),
        )
        .await;
    assert_eq!(stored["isError"], false, "{stored}");
    let told = &stored["structuredContent"];
    assert!(told["served"][0]["taken_at"].as_i64().is_some(), "{stored}");
    assert!(told["cooldown_until"].as_i64().is_some(), "{stored}");
    assert!(stored["content"][1]["text"].is_string(), "{stored}");

    let estimate = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "dry_run": true }),
        )
        .await;
    assert_eq!(estimate["isError"], false, "{estimate}");
    assert_eq!(
        estimate["structuredContent"]["sends_now"], false,
        "{estimate}"
    );
    assert_eq!(acts_recorded(tmp.path()), 0, "nothing was read or sent");
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn status_shows_what_an_agent_was_told_yes_to() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    serve_an_unfollow(&instagram).await;
    log_in_writing(tmp.path(), &instagram);
    common::remember_doc_ids(tmp.path());
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };

    let mut chat = McpClient::start(tmp.path(), &instagram, &["--allow-writes"]).await;
    let done = confirmed_in_chat(
        &mut chat,
        "snob_unfollow",
        serde_json::json!({ "account": "@someone" }),
    )
    .await;
    assert_eq!(done["isError"], false, "{done}");
    let own = confirmed_in_chat(
        &mut chat,
        "snob_unfollow",
        serde_json::json!({ "account": "nobody" }),
    )
    .await;
    assert_eq!(own["isError"], true, "{own}");
    assert_eq!(writes_sent(&instagram).await, 1);

    let mut form = McpClient::start_with(
        tmp.path(),
        &instagram,
        &[],
        serde_json::json!({ "elicitation": {} }),
    )
    .await;
    form.answer = Some(serde_json::json!({ "action": "accept", "content": { "confirm": true } }));
    let walked = form
        .call(
            "snob_list",
            serde_json::json!({ "list": "fans", "account": "other" }),
        )
        .await;
    assert_eq!(walked["isError"], false, "{walked}");
    let own_list = form
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(own_list["isError"], false, "{own_list}");

    let out = snob(tmp.path(), Some(&instagram), &["status", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let agents = &json(&out)["agents"];
    assert_eq!(agents["writes"], 2, "{agents}");
    let acts = agents["acts"].as_array().unwrap();
    assert_eq!(acts.len(), 3, "{agents}");
    assert_eq!(acts[0]["action"], "unfollow");
    assert_eq!(acts[0]["write"], true);
    assert_eq!(acts[0]["target"]["username"], "someone");
    assert_eq!(acts[0]["target"]["pk"], 9001, "resolved once looked up");
    assert_eq!(acts[0]["via"], "chat");
    assert_eq!(acts[0]["client"], "test 0");
    assert_eq!(acts[1]["target"]["username"], "nobody");
    assert!(acts[1]["target"]["pk"].is_number(), "{agents}");
    assert_eq!(acts[2]["action"], "fans");
    assert_eq!(acts[2]["write"], false);
    assert_eq!(acts[2]["target"]["username"], "other");
    assert_eq!(acts[2]["via"], "elicitation");

    let out = snob(tmp.path(), Some(&instagram), &["status", "--agents"]);
    let said = stdout(&out);
    assert!(said.starts_with("Agents\n"), "{said}");
    assert!(said.contains("2 in the last 24 hours"), "{said}");
    assert!(
        said.contains("unfollow @someone, yes given in the chat, through test 0"),
        "{said}"
    );
    assert!(
        said.contains("read @other's fans, yes given in a form, through test 0"),
        "{said}"
    );

    let status = chat.call("snob_status", serde_json::json!({})).await;
    assert_eq!(
        status["structuredContent"]["agents"]["writes"], 2,
        "{status}"
    );
}

async fn fake_instagram_slow(followers: u64, delay: std::time::Duration, times: u64) -> MockServer {
    let server = fake_instagram(followers, 2).await;
    let users: Vec<String> = (0..followers)
        .map(|n| format!(r#"{{"pk":{},"username":"user{n}"}}"#, 1_000 + n))
        .collect();
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!(r#"{{"users":[{}]}}"#, users.join(",")))
                .set_delay(delay),
        )
        .up_to_n_times(times)
        .with_priority(1)
        .mount(&server)
        .await;
    server
}

const FOLLOWERS_JOB: [&str; 6] = [
    "--",
    "followers",
    "--format",
    "json",
    "--no-interactive",
    "--no-progress",
];

async fn followers_asked(instagram: &MockServer) -> usize {
    instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.url.path().ends_with("/followers/"))
        .count()
}

async fn until_asked(instagram: &MockServer, at_least: usize) {
    let since = std::time::Instant::now();
    while followers_asked(instagram).await < at_least {
        assert!(
            since.elapsed() < std::time::Duration::from_secs(60),
            "the job's walk never asked for its page"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

struct Jobs<'a> {
    root: &'a Path,
    instagram: &'a MockServer,
}

impl Jobs<'_> {
    fn start(&self, wait: &str, command: &[&str]) -> (Output, Option<serde_json::Value>) {
        let mut args = vec!["__job", "start", "--wait", wait, "--tool", "snob_list"];
        args.extend_from_slice(command);
        let out = snob(self.root, Some(self.instagram), &args);
        let told = serde_json::from_str(&stdout(&out)).ok();
        (out, told)
    }

    fn started(&self, wait: &str, command: &[&str]) -> serde_json::Value {
        let (out, told) = self.start(wait, command);
        assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
        let told = told.unwrap_or_else(|| panic!("one JSON document: {}", stdout(&out)));
        assert_eq!(
            stdout(&out).trim().lines().count(),
            1,
            "exactly one compact document: {}",
            stdout(&out)
        );
        told
    }

    fn ask(&self, args: &[&str]) -> serde_json::Value {
        let mut all = vec!["jobs"];
        all.extend_from_slice(args);
        let out = snob(self.root, Some(self.instagram), &all);
        assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
        json(&out)
    }

    fn finished(&self, id: &str) -> serde_json::Value {
        let told = self.ask(&["show", id, "--wait", "60s", "--json"]);
        assert!(
            !matches!(told["status"].as_str(), Some("running" | "queued")),
            "still going after a minute: {told}"
        );
        told
    }

    fn dirs(&self) -> Vec<std::path::PathBuf> {
        let app = snob_engine::local::paths::AppPaths::rooted_at(self.root);
        app.account_dirs()
            .into_iter()
            .flat_map(|pk| {
                std::fs::read_dir(app.account(pk).jobs_dir())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|entry| entry.path().is_dir())
                    .map(|entry| entry.path())
            })
            .collect()
    }
}

impl Drop for Jobs<'_> {
    fn drop(&mut self) {
        for dir in self.dirs() {
            let _ = std::fs::write(dir.join("stop"), b"");
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while self.dirs().iter().any(|dir| {
            snob_engine::local::fs_security::lock_is_held(&dir.join("lock"))
                .ok()
                .flatten()
                .unwrap_or(false)
        }) {
            if std::time::Instant::now() > deadline {
                eprintln!("a job did not stop within a minute");
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

#[tokio::test]
async fn a_job_that_finishes_within_the_wait_answers_inline() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };

    let told = jobs.started("60s", &FOLLOWERS_JOB);
    assert_eq!(told["status"], "succeeded", "{told}");
    assert_eq!(told["reused"], false);
    assert_eq!(told["command"], "followers");
    assert_eq!(told["tool"], "snob_list");
    assert!(told["detached"].is_string(), "{told}");
    assert!(told["estimate"]["dry_run"] == true, "{told}");
    assert_eq!(told["finished"]["exit"], "ok", "{told}");
    let output = told["finished"]["output"].to_string();
    for user in ["user0", "user1", "user2"] {
        assert!(output.contains(user), "{output}");
    }
    let id = told["job_id"].as_str().unwrap();
    assert!(
        snob_engine::local::paths::JobId::parse(id).is_some(),
        "{id}"
    );
    assert!(told["progress"]["event"] == "finished", "{told}");
    assert_eq!(followers_asked(&instagram).await, 1);
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(jobs.dirs()[0].join("job.json")).unwrap()).unwrap();
    assert!(
        !record["argv"].to_string().contains("no-progress"),
        "{record}"
    );
}

#[tokio::test]
async fn a_list_walked_in_the_background_is_a_job_and_asks_first() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "someone", "--background"],
    );
    assert_eq!(out.status.code(), Some(6), "{}", stderr(&out));
    assert!(jobs.dirs().is_empty(), "nothing was made");

    let out = snob(tmp.path(), Some(&instagram), &["followers", "--background"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let told = json(&out);
    let id = told["job_id"].as_str().expect("its id").to_string();
    assert_eq!(told["command"], "followers", "{told}");
    assert_eq!(
        told["tool"],
        serde_json::Value::Null,
        "a person's, not a tool's"
    );
    let finished = jobs.finished(&id);
    assert_eq!(finished["finished"]["exit"], "ok", "{finished}");
    assert!(
        finished["finished"]["output"].to_string().contains("user0"),
        "{finished}"
    );
}

#[tokio::test]
async fn a_job_polled_to_its_end_gives_the_walks_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(3), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };

    let told = jobs.started("0s", &FOLLOWERS_JOB);
    assert!(
        matches!(told["status"].as_str(), Some("running" | "queued")),
        "{told}"
    );
    assert!(told["finished"].is_null(), "{told}");
    let id = told["job_id"].as_str().unwrap().to_string();

    let listed = jobs.ask(&["list", "--json"]);
    assert_eq!(listed["jobs"][0]["job_id"], id.as_str(), "{listed}");
    let out = snob(tmp.path(), Some(&instagram), &["jobs"]);
    assert!(stdout(&out).contains(&id), "{}", stdout(&out));
    assert!(stdout(&out).contains("your followers"), "{}", stdout(&out));
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["status", "--jobs", "--json"],
    );
    assert_eq!(json(&out)["jobs"]["running"][0]["job_id"], id.as_str());

    let done = jobs.finished(&id);
    assert_eq!(done["status"], "succeeded", "{done}");
    assert_eq!(done["finished"]["exit"], "ok");
    assert!(done["finished"]["output"].to_string().contains("user2"));
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["jobs", "show", &id, "--json"],
    );
    assert_eq!(json(&out)["status"], "succeeded");
    assert_eq!(jobs.ask(&["list", "--json"])["jobs"], serde_json::json!([]));
    assert_eq!(
        jobs.ask(&["list", "--all", "--json"])["jobs"][0]["job_id"],
        id.as_str()
    );
}

#[tokio::test]
async fn canceling_a_job_stops_it_like_ctrl_c_and_the_walk_resumes() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };

    let id = jobs.started("0s", &FOLLOWERS_JOB)["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    until_asked(&instagram, 1).await;
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["jobs", "cancel", &id, "--wait", "60s", "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let canceled = json(&out);
    assert_eq!(canceled["status"], "canceled", "{canceled}");
    assert_eq!(canceled["exit_number"], 130, "{canceled}");
    assert_eq!(canceled["finished"]["exit"], "interrupted");
    let again = jobs.ask(&["cancel", &id, "--json"]);
    assert_eq!(again["status"], "canceled");

    let told = jobs.started("60s", &FOLLOWERS_JOB);
    assert_eq!(told["status"], "succeeded", "{told}");
    assert_ne!(told["job_id"], id.as_str());
}

#[tokio::test]
async fn a_job_outlives_the_process_that_started_it() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(5), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };

    let since = std::time::Instant::now();
    let told = jobs.started("0s", &FOLLOWERS_JOB);
    assert!(
        since.elapsed() < std::time::Duration::from_secs(5),
        "the start waited for the walk"
    );
    let id = told["job_id"].as_str().unwrap().to_string();
    assert_eq!(jobs.finished(&id)["status"], "succeeded");
}

#[tokio::test]
async fn a_scan_started_through_the_engine_is_a_job_the_command_line_lists_and_cancels() {
    use snob_engine::jobs::scan::{self, Going, ScanJob};
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    snob_engine::platform::system::exe::start_as(std::path::PathBuf::from(env!(
        "CARGO_BIN_EXE_snob"
    )));
    snob_engine::platform::system::exe::start_with(vec![
        "--sandbox-root".into(),
        tmp.path().as_os_str().to_owned(),
        "--ig-base-url".into(),
        instagram.uri().into(),
    ]);
    let account = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    let started = {
        let account = account.clone();
        let root = tmp.path().to_path_buf();
        tokio::task::spawn_blocking(move || {
            let secrets = snob_engine::sandbox::Sandbox::under(&root, None, false)
                .unwrap()
                .secrets()
                .session_of(&account);
            scan::start(
                &account,
                &secrets,
                &ScanJob { target: None },
                "snob-desktop 0.0.0",
            )
        })
        .await
        .unwrap()
        .unwrap_or_else(|e| panic!("{e:?}"))
    };
    assert!(!started.reused);
    let id = started.id.as_str().to_string();

    let listed = jobs.ask(&["list", "--json"]);
    assert_eq!(listed["jobs"][0]["job_id"], id.as_str(), "{listed}");
    assert_eq!(listed["jobs"][0]["command"], "scan", "{listed}");
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(jobs.dirs()[0].join("job.json")).unwrap()).unwrap();
    let globals = record["globals"].to_string();
    assert!(
        globals.contains("--sandbox-root"),
        "the job runs in the sandbox: {record}"
    );
    assert_eq!(
        scan::going(&account).unwrap(),
        Some(Going::Scan {
            id: started.id.clone(),
            target: None,
            target_pk: Some(PK),
        })
    );
    let look = scan::look(&account, &started.id).unwrap().unwrap();
    assert!(!look.status.is_over(), "{look:?}");
    assert!(look.ended.is_none());

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["jobs", "cancel", &id, "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let done = jobs.finished(&id);
    assert_eq!(done["status"], "canceled", "{done}");
    let look = scan::look(&account, &started.id).unwrap().unwrap();
    assert!(look.status.is_over());
    assert!(!scan::stop(&account, &started.id).unwrap(), "it was over");
    assert_eq!(scan::going(&account).unwrap(), None);
}

#[tokio::test]
async fn scan_offline_serves_the_newest_pair_of_one_moment() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let out = snob(tmp.path(), Some(&instagram), &["scan", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    a_day_passes(tmp.path());
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "--refresh", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));

    let before = instagram.received_requests().await.unwrap().len();
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["scan", "--offline", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    let day_ago = snob_core::clock::now().get() - 86_400;
    for list in ["followers", "following"] {
        assert_eq!(said["lists"][list]["source"], "cached", "{said}");
        assert!(
            said["lists"][list]["taken_at"].as_i64().unwrap() < day_ago,
            "the scan's own {list}, dated: {said}"
        );
    }
    assert_eq!(said["counts"]["followers"], 3, "{said}");
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "--offline sent a request"
    );
}

#[tokio::test]
async fn scan_offline_in_a_cooldown_says_when_it_lifts_for_what_it_cannot_serve() {
    let last_error = |out: &Output| -> serde_json::Value {
        let said = stderr(out);
        let last = said
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .to_string();
        serde_json::from_str(&last).unwrap_or_else(|_| panic!("no error object: {said}"))
    };
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let throttled = MockServer::start().await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(429).set_body_string(r#"{"message":"","spam":true}"#))
        .mount(&throttled)
        .await;
    let first = snob(tmp.path(), Some(&throttled), &["profile", "someone"]);
    assert!(!first.status.success(), "{}", stderr(&first));
    let spent = posted(&throttled).await.len();

    let out = snob(
        tmp.path(),
        Some(&throttled),
        &["scan", "--offline", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(5), "{}", stderr(&out));
    let told = last_error(&out);
    assert_eq!(told["error"]["code"], "rate_limited", "{told}");
    assert!(told["error"]["cooldown_until"].as_i64().is_some(), "{told}");

    let tmp = tempfile::tempdir().unwrap();
    log_in(tmp.path(), &instagram);
    for list in ["followers", "following"] {
        let out = snob(tmp.path(), Some(&instagram), &[list, "--format", "json"]);
        assert!(out.status.success(), "{}", stderr(&out));
    }
    snob_engine::fixtures::shift_snapshot_times_at(
        &database(tmp.path()),
        None,
        Some(snob_core::model::ListKind::Following),
        3600,
    )
    .unwrap();
    let first = snob(tmp.path(), Some(&throttled), &["profile", "someone"]);
    assert!(!first.status.success(), "{}", stderr(&first));
    let out = snob(
        tmp.path(),
        Some(&throttled),
        &["scan", "--offline", "--format", "json"],
    );
    assert_eq!(out.status.code(), Some(5), "{}", stderr(&out));
    let told = last_error(&out);
    assert_eq!(told["error"]["reason"], "different_moments", "{told}");
    assert!(told["error"]["cooldown_until"].as_i64().is_some(), "{told}");
    let hint = told["error"]["hint"].as_str().unwrap_or_default();
    assert!(hint.contains("cooldown lifts"), "{told}");
    assert!(!hint.contains("--offline"), "{told}");
    assert_eq!(
        posted(&throttled).await.len(),
        spent + 1,
        "nothing but the second push-back was sent"
    );
}

#[tokio::test]
async fn scans_prints_the_stored_scans_and_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let out = snob(tmp.path(), None, &["scans", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(json(&out), serde_json::json!([]));

    let out = snob(tmp.path(), Some(&instagram), &["scan", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    a_day_passes(tmp.path());
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "--refresh", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));

    let before = instagram.received_requests().await.unwrap().len();
    let out = snob(tmp.path(), Some(&instagram), &["scans", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    let own = &said[0];
    assert_eq!(own["own"], true, "{said}");
    assert_eq!(own["one_moment"], true, "{said}");
    assert_eq!(own["counts"]["followers"], 3, "{said}");
    assert_eq!(own["changes"], serde_json::Value::Null, "one scan: {said}");
    let day_ago = snob_core::clock::now().get() - 86_400;
    assert!(
        own["followers"]["taken_at"].as_i64().unwrap() < day_ago,
        "the scan's own followers, not the list read alone: {said}"
    );
    assert_eq!(said.as_array().map(Vec::len), Some(1), "{said}");
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "scans sent a request"
    );

    let out = snob(tmp.path(), None, &["scans", "--format", "csv"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout).starts_with("username,pk,taken_at"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[tokio::test]
async fn a_scan_of_lists_read_apart_and_unchanged_since_is_stored_as_the_scan_it_showed() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    for list in ["followers", "following"] {
        let out = snob(tmp.path(), Some(&instagram), &[list, "--format", "json"]);
        assert!(out.status.success(), "{}", stderr(&out));
    }
    snob_engine::fixtures::shift_snapshot_times_at(
        &database(tmp.path()),
        None,
        Some(snob_core::model::ListKind::Following),
        3600,
    )
    .unwrap();
    let captures =
        || -> i64 { snob_engine::fixtures::snapshot_count_at(&database(tmp.path())).unwrap() };
    let before = captures();
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["scan", "--offline", "--format", "json"],
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "two lists, no scan: {}",
        stderr(&out)
    );

    let started = snob_core::clock::now().get();
    let out = snob(tmp.path(), Some(&instagram), &["scan", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(captures(), before, "nothing was walked again");

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["scan", "--offline", "--format", "json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let out = snob(tmp.path(), None, &["scans", "--format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said[0]["one_moment"], true, "{said}");
    assert_eq!(said[0]["counts"]["followers"], 3, "{said}");
    let crossed_at = said[0]["crossed_at"].as_i64().unwrap();
    assert!(crossed_at >= started, "dated by the scan: {said}");
    let following_at = said[0]["following"]["taken_at"].as_i64().unwrap();
    assert!(
        following_at < started - 3000,
        "its captures as they were: {said}"
    );
}

#[tokio::test]
async fn closing_starts_stdin_before_it_answered_stops_the_job() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };

    let mut args = vec![
        "--stop-when-stdin-closes",
        "__job",
        "start",
        "--wait",
        "600s",
    ];
    args.extend_from_slice(&FOLLOWERS_JOB);
    let mut child = command(tmp.path(), Some(&instagram))
        .args(&args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the binary runs");
    until_asked(&instagram, 1).await;
    drop(child.stdin.take());
    let out = tokio::task::spawn_blocking(move || child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(out.status.code(), Some(130), "{}", stderr(&out));
    assert_eq!(stdout(&out), "", "no id was handed over");

    let listed = jobs.ask(&["list", "--all", "--json"]);
    let id = listed["jobs"][0]["job_id"].as_str().unwrap().to_string();
    let over = jobs.ask(&["show", &id, "--json"]);
    assert_eq!(over["status"], "canceled", "{over}");
    assert_eq!(over["exit_number"], 130, "{over}");
}

#[tokio::test]
async fn purge_lists_then_stops_running_jobs_before_removing_everything() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let id = jobs.started("0s", &FOLLOWERS_JOB)["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    until_asked(&instagram, 1).await;

    let out = snob(tmp.path(), Some(&instagram), &["purge", "--dry-run"]);
    assert!(stdout(&out).contains(&id), "{}", stdout(&out));
    assert_eq!(jobs.ask(&["show", &id, "--json"])["status"], "running");

    let out = snob(tmp.path(), Some(&instagram), &["purge", "--yes"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("Stopped 1 job first."),
        "{}",
        stdout(&out)
    );
    assert!(
        !tmp.path().join("data").exists(),
        "the data directory, the job's with it, is gone"
    );
}

#[tokio::test]
async fn a_start_that_waited_while_the_session_went_makes_no_job() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let account = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    snob_engine::local::fs_security::create_private_dir(&account.jobs_dir()).unwrap();
    let lock = snob_engine::local::fs_security::try_lock_file(&account.jobs_dir().join(".lock"))
        .unwrap()
        .expect("nothing holds it yet");

    let mut start = command(tmp.path(), Some(&instagram));
    start
        .args(["__job", "start", "--wait=0s"])
        .args(FOLLOWERS_JOB)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let child = start.spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    let session = account.session_file();
    assert!(session.exists(), "the sandbox keeps the session in a file");
    std::fs::remove_file(&session).unwrap();
    drop(lock);

    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));
    let made: Vec<_> = std::fs::read_dir(account.jobs_dir())
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .collect();
    assert!(made.is_empty(), "no job was made: {made:?}");
}

#[tokio::test]
async fn a_jobs_directory_that_cannot_be_made_keeps_no_session() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mine = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);

    log_in(tmp.path(), &instagram);
    std::fs::write(mine.jobs_dir(), b"x").unwrap();
    assert!(mine.session_file().exists());
    let out = snob(tmp.path(), Some(&instagram), &["logout"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(!mine.session_file().exists(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("could not hold the jobs"),
        "{}",
        stderr(&out)
    );

    std::fs::remove_file(mine.jobs_dir()).unwrap();
    log_in(tmp.path(), &instagram);
    std::fs::write(mine.jobs_dir(), b"x").unwrap();
    let pk = PK.get().to_string();
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["purge", "--account", &pk, "--yes"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(!mine.session_file().exists(), "{}", stderr(&out));
    assert!(!mine.db_file().exists(), "{}", stderr(&out));
}

#[tokio::test]
async fn logout_stops_running_jobs() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let id = jobs.started("0s", &FOLLOWERS_JOB)["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    until_asked(&instagram, 1).await;

    let out = snob(tmp.path(), Some(&instagram), &["logout"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).starts_with("Stopped 1 job first.\nSession deleted."),
        "{}",
        stdout(&out)
    );
    let state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(jobs.dirs()[0].join("state.json")).unwrap()).unwrap();
    assert_eq!(state["status"], "canceled", "{state}");
    assert!(jobs.dirs()[0].ends_with(&id));
}

#[tokio::test]
async fn a_second_job_for_the_account_is_refused_or_reused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let first = jobs.started("0s", &FOLLOWERS_JOB);
    let again = jobs.started("0s", &FOLLOWERS_JOB);
    assert_eq!(again["job_id"], first["job_id"]);
    assert_eq!(again["reused"], true);

    let (out, _) = jobs.start(
        "0s",
        &["--", "following", "--format", "json", "--no-interactive"],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert_eq!(stdout(&out), "");
    let told: serde_json::Value =
        serde_json::from_str(stderr(&out).trim().lines().last().unwrap()).unwrap();
    assert_eq!(told["error"]["reason"], "too_many_jobs", "{told}");
    assert_eq!(jobs.dirs().len(), 1);
}

#[tokio::test]
async fn a_job_asked_to_stop_is_not_reused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let walk = &FOLLOWERS_JOB;
    let (out, told) = jobs.start("0s", &[&["--check"][..], &walk[..]].concat());
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(told.unwrap()["would"], "start");
    assert!(jobs.dirs().is_empty(), "the check made nothing");

    let id = jobs.started("60s", walk)["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    let dir = jobs.dirs()[0].clone();
    let mut state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("state.json")).unwrap()).unwrap();
    state["status"] = "running".into();
    state["finished_at"] = serde_json::Value::Null;
    std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
    std::fs::write(dir.join("stop"), b"").unwrap();
    let held = snob_engine::local::fs_security::try_lock_file(&dir.join("lock"))
        .unwrap()
        .expect("nobody holds the job's lock");
    let standing = jobs.ask(&["show", &id, "--json"]);
    assert_eq!(standing["status"], "running", "{standing}");
    assert_eq!(standing["stop_asked"], true, "{standing}");

    for check in [true, false] {
        let mut line: Vec<&str> = if check { vec!["--check"] } else { Vec::new() };
        line.extend_from_slice(walk);
        let (out, told) = jobs.start("0s", &line);
        assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
        assert!(told.is_none(), "{}", stdout(&out));
        let told: serde_json::Value =
            serde_json::from_str(stderr(&out).trim().lines().last().unwrap()).unwrap();
        assert_eq!(told["error"]["reason"], "job_stopping", "{told}");
        assert!(
            told["error"]["message"].as_str().unwrap().contains(&id),
            "{told}"
        );
    }
    assert_eq!(jobs.dirs().len(), 1, "nothing was started");
    drop(held);
}

#[tokio::test]
async fn two_concurrent_starts_make_one_job() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let spawn = || {
        let mut args = vec!["__job", "start", "--wait", "0s"];
        args.extend_from_slice(&FOLLOWERS_JOB);
        command(tmp.path(), Some(&instagram))
            .args(&args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("the binary runs")
    };
    let (one, two) = (spawn(), spawn());
    let one = json(&one.wait_with_output().unwrap());
    let two = json(&two.wait_with_output().unwrap());
    assert_eq!(one["job_id"], two["job_id"], "{one} {two}");
    assert_ne!(one["reused"], two["reused"], "one made it, one found it");
    assert_eq!(jobs.dirs().len(), 1);
}

#[tokio::test]
async fn a_job_of_another_account_is_no_such_job() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(120)))
        .with_priority(1)
        .mount(&instagram)
        .await;
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut args = vec!["--account", "other", "__job", "start", "--wait", "0s"];
    args.extend_from_slice(&FOLLOWERS_JOB);
    let out = snob(tmp.path(), Some(&instagram), &args);
    assert!(out.status.success(), "{}", stderr(&out));
    let id = json(&out)["job_id"].as_str().unwrap().to_string();

    for verb in ["show", "cancel"] {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &["--account", "me", "jobs", verb, &id, "--json"],
        );
        assert_eq!(out.status.code(), Some(1), "{verb}: {}", stdout(&out));
        let told: serde_json::Value =
            serde_json::from_str(stderr(&out).trim().lines().last().unwrap()).unwrap();
        assert_eq!(told["error"]["reason"], "no_such_job", "{told}");
    }
    let theirs = snob(
        tmp.path(),
        Some(&instagram),
        &["--account", "other", "jobs", "show", &id, "--json"],
    );
    let theirs = json(&theirs);
    assert!(
        matches!(theirs["status"].as_str(), Some("running" | "queued")),
        "the cancel as another account stopped nothing: {theirs}"
    );
    assert!(!jobs.dirs()[0].join("stop").exists());
}

#[tokio::test]
async fn a_hand_edited_job_json_runs_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let told = jobs.started("60s", &FOLLOWERS_JOB);
    assert_eq!(told["status"], "succeeded");
    let dir = jobs.dirs()[0].clone();
    let before = instagram
        .received_requests()
        .await
        .unwrap_or_default()
        .len();

    for argv in [
        serde_json::json!(["unfollow", "someone", "-y", "--json"]),
        serde_json::json!(["followers", "-o", "elsewhere.json"]),
        serde_json::json!(["followers", "--sandbox-root", "elsewhere"]),
    ] {
        let mut record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("job.json")).unwrap()).unwrap();
        record["argv"] = argv.clone();
        std::fs::write(dir.join("job.json"), record.to_string()).unwrap();
        for name in ["state.json", "out.json"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let id = dir.file_name().unwrap().to_str().unwrap();
        let out = snob(tmp.path(), Some(&instagram), &["__job", "run", id]);
        assert!(out.status.success(), "{argv}: {}", stderr(&out));
        let state: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("state.json")).unwrap()).unwrap();
        assert_eq!(state["status"], "failed", "{argv}: {state}");
        assert_eq!(state["failure"], "refused_argv", "{argv}: {state}");
    }
    assert_eq!(
        instagram
            .received_requests()
            .await
            .unwrap_or_default()
            .len(),
        before,
        "nothing was sent"
    );
    assert!(!tmp.path().join("elsewhere").exists());
}

#[tokio::test]
async fn a_lost_job_with_a_live_claim_says_when_it_frees() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let told = jobs.started("60s", &FOLLOWERS_JOB);
    let id = told["job_id"].as_str().unwrap().to_string();
    let dir = jobs.dirs()[0].clone();
    let mut state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("state.json")).unwrap()).unwrap();
    state["status"] = "running".into();
    state["finished_at"] = serde_json::Value::Null;
    state["updated_at"] = snob_core::clock::now_ms().get().into();
    state["child_pid"] = std::process::id().into();
    std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
    assert_eq!(jobs.ask(&["show", &id, "--json"])["status"], "lost");

    let (out, _) = jobs.start("0s", &["--", "unfollowers", "--format", "json"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let told: serde_json::Value =
        serde_json::from_str(stderr(&out).trim().lines().last().unwrap()).unwrap();
    assert_eq!(told["error"]["reason"], "walked_elsewhere", "{told}");
    let said = told["error"]["message"].as_str().unwrap();
    assert!(said.contains(&id) && said.contains("until"), "{said}");
    let frees = jobs.ask(&["show", &id, "--json"])["claim_frees_at"]
        .as_i64()
        .unwrap();
    let retry_at = told["error"]["retry_at"].as_i64().expect("retry_at");
    assert!((frees..=frees + 1).contains(&retry_at), "{told}");
    assert_eq!(jobs.dirs().len(), 1, "nothing was started");

    let told = jobs.started(
        "60s",
        &["--", "following", "--format", "json", "--no-interactive"],
    );
    assert_eq!(told["status"], "succeeded", "{told}");
}

#[tokio::test]
async fn a_lost_job_that_never_walked_holds_no_list() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let told = jobs.started("60s", &FOLLOWERS_JOB);
    let id = told["job_id"].as_str().unwrap().to_string();
    let dir = jobs.dirs()[0].clone();
    let mut state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("state.json")).unwrap()).unwrap();
    state["status"] = "running".into();
    state["finished_at"] = serde_json::Value::Null;
    state["child_pid"] = serde_json::Value::Null;
    state["updated_at"] = snob_core::clock::now_ms().get().into();
    std::fs::write(dir.join("state.json"), state.to_string()).unwrap();
    let shown = jobs.ask(&["show", &id, "--json"]);
    assert_eq!(shown["status"], "lost", "{shown}");
    assert!(shown["claim_frees_at"].is_null(), "{shown}");

    let told = jobs.started(
        "60s",
        &["--", "unfollowers", "--format", "json", "--no-interactive"],
    );
    assert_eq!(told["status"], "succeeded", "{told}");
}

#[cfg(feature = "mcp")]
fn said(result: &serde_json::Value) -> String {
    result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_answers_a_quick_walk_inline_with_its_job_id() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let followers = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(followers["isError"], false, "{followers}");
    let told = &followers["structuredContent"];
    assert_eq!(told["count"], 3, "{told}");
    assert_eq!(usernames(told), ["user0", "user1", "user2"]);
    let id = told["job_id"]
        .as_str()
        .expect("the job it ran as")
        .to_string();
    assert!(
        snob_engine::local::paths::JobId::parse(&id).is_some(),
        "{id}"
    );

    let listed = jobs.ask(&["list", "--all", "--json"]);
    let job = &listed["jobs"][0];
    assert_eq!(job["job_id"], id.as_str(), "{listed}");
    assert_eq!(job["status"], "succeeded", "{job}");
    assert_eq!(job["tool"], "snob_list", "{job}");
    assert_eq!(
        job["arguments"],
        serde_json::json!({ "list": "followers" }),
        "{job}"
    );
    assert_eq!(job["started_by"], "test 0", "{job}");
    assert!(
        job.get("estimate").is_none(),
        "a row of the list leaves the whole estimate to show: {job}"
    );
    assert!(
        jobs.ask(&["show", &id, "--json"]).get("estimate").is_some(),
        "and show still gives it"
    );
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(jobs.dirs()[0].join("job.json")).unwrap()).unwrap();
    assert_eq!(record["max_wait_seconds"], 3600, "{record}");
    assert_eq!(followers_asked(&instagram).await, 1);
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_hands_back_a_job_for_a_slow_walk_and_snob_job_gives_its_result() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(8), 1).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let started = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "wait_seconds": 0 }),
        )
        .await;
    assert_eq!(started["isError"], false, "{started}");
    let told = &started["structuredContent"];
    assert!(
        matches!(told["status"].as_str(), Some("running" | "queued")),
        "{told}"
    );
    assert_eq!(told["done"], false, "{told}");
    assert_eq!(told["poll_with"], "snob_job", "{told}");
    assert_eq!(told["command"], "followers", "{told}");
    let id = told["job_id"].as_str().unwrap().to_string();
    let text = said(&started);
    assert!(
        text.contains(&format!("snob_job with \"job_id\": \"{id}\"")),
        "{text}"
    );

    let running = client.call("snob_jobs", serde_json::json!({})).await;
    assert_eq!(running["isError"], false, "{running}");
    assert_eq!(
        running["structuredContent"]["jobs"][0]["job_id"],
        id.as_str(),
        "{running}"
    );

    let again = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "wait_seconds": 0 }),
        )
        .await;
    assert_eq!(again["structuredContent"]["job_id"], id.as_str(), "{again}");
    assert_eq!(again["structuredContent"]["reused"], true, "{again}");

    let done = client
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "wait_seconds": 50 }),
        )
        .await;
    assert_eq!(done["isError"], false, "{done}");
    let told = &done["structuredContent"];
    assert_eq!(told["count"], 3, "{told}");
    assert_eq!(usernames(told), ["user0", "user1", "user2"]);
    assert_eq!(told["job_id"], id.as_str(), "{told}");
    assert_eq!(followers_asked(&instagram).await, 1, "walked once");

    let listed = client.call("snob_jobs", serde_json::json!({})).await;
    assert_eq!(
        listed["structuredContent"]["jobs"],
        serde_json::json!([]),
        "{listed}"
    );
    let every = client
        .call("snob_jobs", serde_json::json!({ "all": true }))
        .await;
    assert_eq!(
        every["structuredContent"]["jobs"][0]["status"], "succeeded",
        "{every}"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn snob_job_cancel_stops_the_walk_and_it_resumes_on_the_next_call() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let started = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "wait_seconds": 0 }),
        )
        .await;
    let id = started["structuredContent"]["job_id"]
        .as_str()
        .unwrap_or_else(|| panic!("a job: {started}"))
        .to_string();
    until_asked(&instagram, 1).await;

    let canceled = client
        .call("snob_job_cancel", serde_json::json!({ "job_id": id }))
        .await;
    assert_eq!(canceled["isError"], false, "{canceled}");
    assert_eq!(
        canceled["structuredContent"]["stop_asked"], true,
        "{canceled}"
    );
    let stopped = client
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "wait_seconds": 50 }),
        )
        .await;
    assert_eq!(stopped["isError"], true, "{stopped}");
    assert_eq!(
        stopped["structuredContent"]["exit"], "interrupted",
        "{stopped}"
    );
    assert_eq!(stopped["structuredContent"]["job_id"], id.as_str());
    let again = client
        .call("snob_job_cancel", serde_json::json!({ "job_id": id }))
        .await;
    assert_eq!(again["structuredContent"]["status"], "canceled", "{again}");
    assert_eq!(again["structuredContent"]["done"], true, "{again}");

    let walked = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(walked["isError"], false, "{walked}");
    assert_eq!(walked["structuredContent"]["count"], 3, "{walked}");
    assert_ne!(walked["structuredContent"]["job_id"], id.as_str());
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_job_started_by_one_server_is_read_by_another() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(5), 1).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut first = McpClient::start(tmp.path(), &instagram, &[]).await;
    let started = first
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "wait_seconds": 0 }),
        )
        .await;
    let id = started["structuredContent"]["job_id"]
        .as_str()
        .unwrap_or_else(|| panic!("a job: {started}"))
        .to_string();
    drop(first);

    let mut second = McpClient::start(tmp.path(), &instagram, &[]).await;
    let done = second
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "wait_seconds": 50 }),
        )
        .await;
    assert_eq!(done["isError"], false, "{done}");
    assert_eq!(done["structuredContent"]["count"], 3, "{done}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_canceled_call_cancels_the_job_it_had_not_handed_over() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let call = client
        .send_raw(
            "tools/call",
            serde_json::json!({
                "name": "snob_list",
                "arguments": { "list": "followers", "wait_seconds": 50 }
            }),
        )
        .await;
    until_asked(&instagram, 1).await;
    client
        .send(serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled", // spelling-allow: the protocol's name
            "params": { "requestId": call, "reason": "the person moved on" }
        }))
        .await;

    let since = std::time::Instant::now();
    let over = loop {
        let listed = jobs.ask(&["list", "--all", "--json"]);
        let job = listed["jobs"][0].clone();
        if !matches!(job["status"].as_str(), Some("running" | "queued")) {
            break job;
        }
        assert!(
            since.elapsed() < std::time::Duration::from_secs(60),
            "the job was not stopped: {job}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    };
    assert_eq!(over["status"], "canceled", "{over}");
    let status = client.call("snob_status", serde_json::json!({})).await;
    assert_eq!(status["isError"], false, "{status}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn snob_job_refuses_an_id_that_is_not_one() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let before = posted(&instagram).await.len();

    for id in ["--all", "../x", "j1"] {
        for tool in ["snob_job", "snob_job_cancel"] {
            let refused = client.call(tool, serde_json::json!({ "job_id": id })).await;
            assert_eq!(refused["isError"], true, "{tool} {id}: {refused}");
            assert_eq!(
                refused["structuredContent"]["error"]["code"], "invalid_arguments",
                "{tool} {id}: {refused}"
            );
        }
    }
    let nobody = format!("j{}", "0".repeat(26));
    for tool in ["snob_job", "snob_job_cancel"] {
        let unknown = client
            .call(tool, serde_json::json!({ "job_id": nobody }))
            .await;
        assert_eq!(unknown["isError"], true, "{tool}: {unknown}");
        assert_eq!(
            unknown["structuredContent"]["error"]["code"], "no_such_job",
            "{tool}: {unknown}"
        );
    }
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn snob_job_pages_a_finished_result_from_its_file() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(450, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut first = McpClient::start(tmp.path(), &instagram, &[]).await;
    let walked = first
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(walked["isError"], false, "{walked}");
    let id = walked["structuredContent"]["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    drop(first);

    let sent = posted(&instagram).await.len();
    let mut other = McpClient::start(tmp.path(), &instagram, &[]).await;
    let mut read = Vec::new();
    let mut offset = 0;
    loop {
        let page = other
            .call(
                "snob_job",
                serde_json::json!({ "job_id": id, "offset": offset }),
            )
            .await;
        assert_eq!(page["isError"], false, "{page}");
        let told = &page["structuredContent"];
        assert_eq!(told["count"], 450, "{told}");
        assert_eq!(told["offset"], offset, "{told}");
        read.extend(usernames(told));
        match told["next_offset"].as_u64() {
            Some(next) => {
                let text = said(&page);
                assert!(
                    text.contains("call snob_job again")
                        && text.contains(&format!("\"offset\": {next}")),
                    "{text}"
                );
                offset = next;
            }
            None => break,
        }
    }
    let every: Vec<String> = (0..450).map(|n| format!("user{n}")).collect();
    assert_eq!(read, every, "every account once, in the order served");
    assert_eq!(posted(&instagram).await.len(), sent, "nothing was sent");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn snob_job_answers_later_pages_from_the_list_the_server_holds() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(450, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut first = McpClient::start(tmp.path(), &instagram, &[]).await;
    let walked = first
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(walked["isError"], false, "{walked}");
    let id = walked["structuredContent"]["job_id"]
        .as_str()
        .unwrap()
        .to_string();
    drop(first);

    let mut server = McpClient::start(tmp.path(), &instagram, &[]).await;
    let page = server
        .call("snob_job", serde_json::json!({ "job_id": id }))
        .await;
    assert_eq!(page["isError"], false, "{page}");
    let next = page["structuredContent"]["next_offset"]
        .as_u64()
        .expect("a next page");
    let from_the_file = server
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "offset": next }),
        )
        .await;

    let dir = snob_engine::local::paths::AppPaths::rooted_at(tmp.path())
        .account(PK)
        .jobs_dir()
        .join(&id);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::fs::remove_dir_all(&dir).is_err() && dir.exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "the job is still held"
        );
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    let sent = posted(&instagram).await.len();
    let held = server
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "offset": next }),
        )
        .await;
    assert_eq!(held["isError"], false, "{held}");
    assert_eq!(
        held["structuredContent"], from_the_file["structuredContent"],
        "the page the file gave"
    );
    assert_eq!(said(&held), said(&from_the_file));
    assert_eq!(held["structuredContent"]["job_id"], id.as_str());

    let past = server
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "offset": 450 }),
        )
        .await;
    assert_eq!(past["isError"], true, "{past}");
    assert_eq!(
        past["structuredContent"]["error"]["code"], "offset_past_end",
        "{past}"
    );

    let mut other = McpClient::start(tmp.path(), &instagram, &[]).await;
    let gone = other
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "offset": next }),
        )
        .await;
    assert_eq!(gone["isError"], true, "{gone}");
    assert_eq!(
        gone["structuredContent"]["error"]["code"], "no_such_job",
        "{gone}"
    );
    assert_eq!(posted(&instagram).await.len(), sent, "nothing was sent");
}

#[cfg(feature = "mcp")]
fn takes_tasks() -> serde_json::Value {
    serde_json::json!({ "extensions": { "io.modelcontextprotocol/tasks": {} } })
}

#[cfg(feature = "mcp")]
impl McpClient {
    async fn taking_tasks(root: &Path, instagram: &MockServer, args: &[&str]) -> Self {
        let mut client = Self::spawn(root, instagram, args);
        let hello = client
            .ask(
                "initialize",
                serde_json::json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": takes_tasks(),
                    "clientInfo": { "name": "test", "version": "0" }
                }),
            )
            .await;
        assert!(
            hello["result"]["capabilities"]["extensions"]["io.modelcontextprotocol/tasks"]
                .is_object(),
            "the server declares tasks: {hello}"
        );
        client
            .send(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await;
        client
    }

    async fn task_over(&mut self, id: &str) -> serde_json::Value {
        let since = std::time::Instant::now();
        loop {
            let got = self
                .ask("tasks/get", serde_json::json!({ "taskId": id }))
                .await;
            let task = got["result"].clone();
            assert!(task.is_object(), "a task: {got}");
            assert_eq!(task["taskId"], id, "{task}");
            if task["status"] != "working" {
                return task;
            }
            assert!(
                task["pollIntervalMs"]
                    .as_u64()
                    .is_some_and(|ms| ms >= 5_000),
                "a working task says when to ask again: {task}"
            );
            assert!(
                since.elapsed() < std::time::Duration::from_secs(90),
                "still working after a minute and a half: {task}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
    }
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_tasks_client_gets_a_task_for_a_slow_walk_and_its_result_from_tasks_get() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(20), 1).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::taking_tasks(tmp.path(), &instagram, &[]).await;

    let asked = std::time::Instant::now();
    let started = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "wait_seconds": 50 }),
        )
        .await;
    assert!(
        asked.elapsed() < std::time::Duration::from_secs(19),
        "answered before the walk could end, not after the wait it asked: {:?}",
        asked.elapsed()
    );
    assert_eq!(started["resultType"], "task", "{started}");
    assert_eq!(started["status"], "working", "{started}");
    let id = started["taskId"].as_str().unwrap().to_string();
    assert!(
        snob_engine::local::paths::JobId::parse(&id).is_some(),
        "the task is the job: {id}"
    );
    let day = 24 * 3600 * 1000;
    let kept = started["ttlMs"].as_u64().unwrap();
    assert!((day..day + 60_000).contains(&kept), "{started}");
    assert!(started["pollIntervalMs"].as_u64().is_some(), "{started}");
    assert!(
        started["statusMessage"]
            .as_str()
            .is_some_and(|said| said.contains("followers list")),
        "{started}"
    );
    assert!(
        started["createdAt"]
            .as_str()
            .unwrap()
            .parse::<jiff::Timestamp>()
            .is_ok()
    );

    let ended = client.task_over(&id).await;
    assert_eq!(ended["status"], "completed", "{ended}");
    assert!(
        ended["ttlMs"].as_u64().is_some_and(|ended| ended >= kept),
        "{ended}"
    );
    let result = &ended["result"];
    assert_eq!(result["isError"], false, "{ended}");
    let told = &result["structuredContent"];
    assert_eq!(told["count"], 3, "{told}");
    assert_eq!(usernames(told), ["user0", "user1", "user2"]);
    assert_eq!(told["job_id"], id.as_str(), "{told}");
    assert_eq!(followers_asked(&instagram).await, 1, "walked once");

    let read = client
        .call("snob_job", serde_json::json!({ "job_id": id }))
        .await;
    assert_eq!(read["structuredContent"]["count"], 3, "{read}");
    assert_eq!(followers_asked(&instagram).await, 1);
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn tasks_cancel_stops_the_walk() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::stateless(tmp.path(), &instagram, takes_tasks());

    let started = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    assert_eq!(started["resultType"], "task", "{started}");
    let id = started["taskId"].as_str().unwrap().to_string();
    until_asked(&instagram, 1).await;

    let canceled = client
        .ask("tasks/cancel", serde_json::json!({ "taskId": id }))
        .await;
    assert!(canceled["error"].is_null(), "{canceled}");
    assert!(canceled["result"].is_object(), "an empty ack: {canceled}");
    let ended = client.task_over(&id).await;
    let canceled = "cancelled"; // spelling-allow: the extension's word for it
    assert_eq!(ended["status"], canceled, "{ended}");
    assert!(ended.get("result").is_none(), "{ended}");

    let again = client
        .call("snob_list", serde_json::json!({ "list": "followers" }))
        .await;
    let told = if again["resultType"] == "task" {
        let next = again["taskId"].as_str().unwrap().to_string();
        assert_ne!(next, id, "a walk of its own");
        let ended = client.task_over(&next).await;
        assert_eq!(ended["status"], "completed", "{ended}");
        ended["result"]["structuredContent"].clone()
    } else {
        again["structuredContent"].clone()
    };
    assert_eq!(told["count"], 3, "{told}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_client_without_tasks_gets_a_job_handle_instead() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(8), 1).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let started = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "wait_seconds": 0 }),
        )
        .await;
    assert!(started.get("taskId").is_none(), "{started}");
    assert_eq!(started["isError"], false, "{started}");
    let told = &started["structuredContent"];
    assert_eq!(told["poll_with"], "snob_job", "{told}");
    let id = told["job_id"].as_str().unwrap().to_string();

    let refused = client
        .ask("tasks/get", serde_json::json!({ "taskId": id }))
        .await;
    assert!(refused["error"].is_object(), "{refused}");

    let done = client
        .call(
            "snob_job",
            serde_json::json!({ "job_id": id, "wait_seconds": 50 }),
        )
        .await;
    assert_eq!(done["structuredContent"]["count"], 3, "{done}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn an_unknown_task_is_invalid_params() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::taking_tasks(tmp.path(), &instagram, &[]).await;

    let none_such = format!("j{}", "0".repeat(26));
    assert!(snob_engine::local::paths::JobId::parse(&none_such).is_some());
    for id in ["nope", "--all", none_such.as_str()] {
        for (method, params) in [
            ("tasks/get", serde_json::json!({ "taskId": id })),
            ("tasks/cancel", serde_json::json!({ "taskId": id })),
            (
                "tasks/update",
                serde_json::json!({ "taskId": id, "inputResponses": {} }),
            ),
        ] {
            let answer = client.ask(method, params).await;
            assert_eq!(answer["error"]["code"], -32602, "{method} {id}: {answer}");
            assert!(
                answer["error"]["message"]
                    .as_str()
                    .is_some_and(|message| message.starts_with("unknown task")),
                "{answer}"
            );
        }
    }
    assert_eq!(followers_asked(&instagram).await, 0);
    assert!(jobs.dirs().is_empty(), "no job was made");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_task_of_another_account_is_unknown() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(120)))
        .with_priority(1)
        .mount(&instagram)
        .await;
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut args = vec!["--account", "other", "__job", "start", "--wait", "0s"];
    args.extend_from_slice(&FOLLOWERS_JOB);
    let out = snob(tmp.path(), Some(&instagram), &args);
    assert!(out.status.success(), "{}", stderr(&out));
    let id = json(&out)["job_id"].as_str().unwrap().to_string();

    let mut mine = McpClient::taking_tasks(tmp.path(), &instagram, &["--account", "me"]).await;
    for method in ["tasks/get", "tasks/cancel"] {
        let answer = mine.ask(method, serde_json::json!({ "taskId": id })).await;
        assert_eq!(answer["error"]["code"], -32602, "{method}: {answer}");
    }
    assert!(
        !jobs.dirs()[0].join("stop").exists(),
        "the cancel as another account stopped nothing"
    );

    let mut theirs = McpClient::taking_tasks(tmp.path(), &instagram, &["--account", "other"]).await;
    let got = theirs
        .ask("tasks/get", serde_json::json!({ "taskId": id }))
        .await;
    assert_eq!(got["result"]["status"], "working", "{got}");
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_walk_named_for_an_account_is_a_task_found_among_the_servers_accounts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = two_accounts(tmp.path()).await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(ResponseTemplate::new(200).set_delay(std::time::Duration::from_secs(120)))
        .with_priority(1)
        .mount(&instagram)
        .await;
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::taking_tasks(tmp.path(), &instagram, &["--any-account"]).await;

    let started = client
        .call(
            "snob_list",
            serde_json::json!({ "list": "followers", "as_account": "me" }),
        )
        .await;
    let id = started["result"]["taskId"]
        .as_str()
        .or_else(|| started["taskId"].as_str())
        .unwrap_or_else(|| panic!("a task: {started}"))
        .to_string();
    let got = client
        .ask("tasks/get", serde_json::json!({ "taskId": id }))
        .await;
    assert_eq!(got["result"]["status"], "working", "{got}");
    let updated = client
        .ask(
            "tasks/update",
            serde_json::json!({ "taskId": id, "inputResponses": {} }),
        )
        .await;
    assert!(updated["error"].is_null(), "{updated}");

    let none_such = format!("j{}", "0".repeat(26));
    for method in ["tasks/get", "tasks/cancel"] {
        let answer = client
            .ask(method, serde_json::json!({ "taskId": none_such }))
            .await;
        assert_eq!(answer["error"]["code"], -32602, "{method}: {answer}");
    }

    let canceled = client
        .ask("tasks/cancel", serde_json::json!({ "taskId": id }))
        .await;
    assert!(canceled["error"].is_null(), "{canceled}");
    assert!(
        jobs.dirs()[0].join("stop").exists(),
        "the cancel found the job of the account it was started as"
    );
}

#[cfg(feature = "mcp-http")]
const MCP_KEY: &str = "snob_mcp_N2u3l9q0aYyK0w7mQxk1vR4cT8bZp5sJdE6fGhIoUjA";

#[cfg(feature = "mcp-http")]
#[test]
fn mcp_key_new_env_prints_a_key_for_the_variable_and_keeps_none() {
    let tmp = tempfile::tempdir().unwrap();

    let refused = snob(tmp.path(), None, &["mcp", "key", "new", "--env"]);
    assert_eq!(refused.status.code(), Some(1), "{}", stderr(&refused));
    assert!(stdout(&refused).is_empty(), "{}", stdout(&refused));

    let out = snob(tmp.path(), None, &["mcp", "key", "new", "--env", "--print"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let key = stdout(&out).trim().to_string();
    assert!(key.starts_with("snob_mcp_"), "{key}");
    assert_eq!(key.len(), MCP_KEY.len(), "{key}");
    assert!(stderr(&out).contains("Kept nowhere"), "{}", stderr(&out));

    let shown = snob_with(
        tmp.path(),
        None,
        &[("SNOB_MCP_KEY", key.as_str())],
        &["mcp", "key", "show"],
    );
    assert!(shown.status.success(), "{}", stderr(&shown));
    assert!(stdout(&shown).contains("fingerprint"), "{}", stdout(&shown));

    let both = snob(tmp.path(), None, &["mcp", "key", "new", "--env", "--force"]);
    assert_eq!(both.status.code(), Some(2), "{}", stderr(&both));
}

#[cfg(feature = "mcp-http")]
#[test]
fn mcp_key_show_names_the_environment_and_prints_a_fingerprint() {
    let tmp = tempfile::tempdir().unwrap();
    let with_key = [("SNOB_MCP_KEY", MCP_KEY)];

    let out = snob_with(tmp.path(), None, &with_key, &["mcp", "key", "show"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let said = stdout(&out);
    assert!(said.contains("SNOB_MCP_KEY"), "{said}");
    let fingerprint = said
        .split("fingerprint ")
        .nth(1)
        .map(|rest| rest.trim_end().trim_end_matches('.'))
        .unwrap_or_else(|| panic!("no fingerprint: {said}"));
    assert_eq!(fingerprint.len(), 12, "{said}");
    assert!(fingerprint.chars().all(|c| c.is_ascii_hexdigit()), "{said}");
    assert!(!said.contains(MCP_KEY), "the key was printed: {said}");
    assert!(
        stderr(&out).contains("warning: SNOB_MCP_KEY is set"),
        "{}",
        stderr(&out)
    );

    let again = snob_with(tmp.path(), None, &with_key, &["mcp", "key", "show"]);
    assert_eq!(stdout(&again), said);

    let refused = snob_with(
        tmp.path(),
        None,
        &with_key,
        &["mcp", "key", "show", "--reveal"],
    );
    assert_eq!(refused.status.code(), Some(1), "{}", stderr(&refused));
    assert!(stdout(&refused).is_empty(), "{}", stdout(&refused));
    assert!(stderr(&refused).contains("--print"), "{}", stderr(&refused));
    assert!(!stderr(&refused).contains(MCP_KEY));

    let revealed = snob_with(
        tmp.path(),
        None,
        &with_key,
        &["mcp", "key", "show", "--reveal", "--print"],
    );
    assert!(revealed.status.success(), "{}", stderr(&revealed));
    assert_eq!(stdout(&revealed).trim_end(), MCP_KEY);
    assert!(
        stderr(&revealed).contains(fingerprint),
        "{}",
        stderr(&revealed)
    );

    let typo = format!("{MCP_KEY}x");
    let malformed = snob_with(
        tmp.path(),
        None,
        &[("SNOB_MCP_KEY", &typo)],
        &["mcp", "key", "show"],
    );
    assert_eq!(malformed.status.code(), Some(1), "{}", stderr(&malformed));
    assert!(stderr(&malformed).contains("SNOB_MCP_KEY"));
    assert!(
        !stderr(&malformed).contains(MCP_KEY) && !stdout(&malformed).contains(MCP_KEY),
        "the value was repeated: {}",
        stderr(&malformed)
    );

    let unparsed = snob(tmp.path(), None, &["mcp", "key", "show", "--print"]);
    assert_eq!(unparsed.status.code(), Some(2), "--print needs --reveal");
}

#[cfg(feature = "mcp-http")]
#[test]
fn mcp_key_revoke_warns_when_the_environment_holds_the_key() {
    let tmp = tempfile::tempdir().unwrap();

    let out = snob_with(
        tmp.path(),
        None,
        &[("SNOB_MCP_KEY", MCP_KEY)],
        &["mcp", "key", "revoke"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let said = stdout(&out);
    assert!(said.contains("no MCP key"), "{said}");
    let warned = stderr(&out);
    assert!(
        warned.contains("warning: SNOB_MCP_KEY is set")
            && warned.contains("a server started with it takes that key"),
        "{warned}"
    );
    assert!(!said.contains(MCP_KEY) && !warned.contains(MCP_KEY));

    let out = snob(tmp.path(), None, &["mcp", "key", "revoke"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stderr(&out).contains("warning"), "{}", stderr(&out));
}

#[cfg(feature = "mcp-http")]
struct HttpMcp {
    child: tokio::process::Child,
    stdin: Option<tokio::process::ChildStdin>,
    port: u16,
    http: reqwest::Client,
    next: u64,
    said: std::sync::Arc<std::sync::Mutex<String>>,
    host: Option<String>,
    capabilities: serde_json::Value,
}

#[cfg(feature = "mcp-http")]
struct Answered {
    status: u16,
    session: Option<String>,
    messages: Vec<serde_json::Value>,
}

#[cfg(feature = "mcp-http")]
impl HttpMcp {
    async fn start(root: &Path, instagram: &MockServer, args: &[&str]) -> Self {
        Self::start_with(root, instagram, args, &[]).await
    }

    async fn start_with(
        root: &Path,
        instagram: &MockServer,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Self {
        use tokio::io::AsyncBufReadExt;
        let mut command = tokio::process::Command::from(command(root, Some(instagram)));
        command
            .args(["--stop-when-stdin-closes", "mcp", "--listen", "127.0.0.1:0"])
            .args(args)
            .envs(env.iter().copied())
            .env("SNOB_MCP_KEY", MCP_KEY)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().expect("the binary runs");
        let stdin = child.stdin.take();
        let mut lines = tokio::io::BufReader::new(child.stderr.take().unwrap()).lines();
        let said = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let first = tokio::time::timeout(std::time::Duration::from_secs(60), async {
            loop {
                let line = lines
                    .next_line()
                    .await
                    .unwrap()
                    .expect("the server went away before it listened");
                said.lock().unwrap().push_str(&format!("{line}\n"));
                if line.contains("serving on http://") {
                    return line;
                }
            }
        })
        .await
        .expect("listening within a minute");
        let port = first
            .split("http://127.0.0.1:")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("a port in {first}"));
        let more = std::sync::Arc::clone(&said);
        tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                more.lock().unwrap().push_str(&format!("{line}\n"));
            }
        });
        Self {
            child,
            stdin,
            port,
            http: reqwest::Client::new(),
            next: 0,
            said,
            host: None,
            capabilities: serde_json::json!({}),
        }
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }

    async fn post(&self, session: Option<&str>, message: &serde_json::Value) -> Answered {
        post_to(
            &self.http,
            self.url(),
            self.host.as_deref(),
            session,
            message,
        )
        .await
    }
}

#[cfg(feature = "mcp-http")]
async fn post_to(
    http: &reqwest::Client,
    url: String,
    host: Option<&str>,
    session: Option<&str>,
    message: &serde_json::Value,
) -> Answered {
    let mut request = http
        .post(url)
        .header("Authorization", format!("Bearer {MCP_KEY}"))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .body(message.to_string());
    if let Some(host) = host {
        request = request.header("Host", host);
    }
    match session {
        Some(id) => {
            request = request
                .header("Mcp-Session-Id", id)
                .header("MCP-Protocol-Version", "2025-11-25");
        }
        None if message["method"] != "initialize" => {
            request = request
                .header("MCP-Protocol-Version", "2026-07-28")
                .header("Mcp-Method", message["method"].as_str().unwrap_or_default());
            if let Some(name) = message["params"]["name"].as_str() {
                request = request.header("Mcp-Name", name);
            }
        }
        None => {}
    }
    let response = tokio::time::timeout(std::time::Duration::from_secs(90), request.send())
        .await
        .expect("an answer within a minute and a half")
        .expect("the server answers");
    let status = response.status().as_u16();
    let session = response
        .headers()
        .get("mcp-session-id")
        .and_then(|id| id.to_str().ok())
        .map(str::to_string);
    let json = response
        .headers()
        .get("content-type")
        .and_then(|kind| kind.to_str().ok())
        .is_some_and(|kind| kind.starts_with("application/json"));
    let body = response.text().await.unwrap_or_default();
    let messages = if json {
        serde_json::from_str(&body).into_iter().collect()
    } else {
        body.lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .filter_map(|data| serde_json::from_str(data.trim()).ok())
            .collect()
    };
    Answered {
        status,
        session,
        messages,
    }
}

#[cfg(feature = "mcp-http")]
impl HttpMcp {
    async fn ask(
        &mut self,
        session: Option<&str>,
        method: &str,
        params: serde_json::Value,
    ) -> serde_json::Value {
        self.next += 1;
        let id = self.next;
        let mut params = params;
        if session.is_none() {
            params["_meta"] = serde_json::json!({
                "io.modelcontextprotocol/protocolVersion": "2026-07-28",
                "io.modelcontextprotocol/clientCapabilities": self.capabilities.clone(),
                "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "0" }
            });
        }
        let message =
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let answered = self.post(session, &message).await;
        assert_eq!(answered.status, 200, "{method}");
        answered
            .messages
            .into_iter()
            .find(|message| message["id"] == id)
            .unwrap_or_else(|| panic!("no answer to {method}"))
    }

    async fn open(&mut self) -> String {
        self.open_with(serde_json::json!({})).await
    }

    async fn open_with(&mut self, capabilities: serde_json::Value) -> String {
        self.next += 1;
        let hello = serde_json::json!({
            "jsonrpc": "2.0", "id": self.next, "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": capabilities,
                "clientInfo": { "name": "test", "version": "0" }
            }
        });
        let answered = self.post(None, &hello).await;
        assert_eq!(answered.status, 200);
        assert_eq!(
            answered.messages[0]["result"]["serverInfo"]["name"], "snob",
            "{:?}",
            answered.messages
        );
        let session = answered.session.expect("a session id");
        let done = self
            .post(
                Some(&session),
                &serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            )
            .await;
        assert_eq!(done.status, 202);
        session
    }

    async fn call(
        &mut self,
        session: Option<&str>,
        tool: &str,
        arguments: serde_json::Value,
    ) -> serde_json::Value {
        let answer = self
            .ask(
                session,
                "tools/call",
                serde_json::json!({ "name": tool, "arguments": arguments }),
            )
            .await;
        answer["result"].clone()
    }

    async fn stop(&mut self) -> std::process::ExitStatus {
        self.stdin = None;
        tokio::time::timeout(std::time::Duration::from_secs(90), self.child.wait())
            .await
            .expect("the server stopped within a minute and a half")
            .unwrap()
    }

    fn said(&self) -> String {
        self.said.lock().unwrap().clone()
    }

    async fn has_said(&self, what: &str) -> bool {
        let since = std::time::Instant::now();
        while since.elapsed() < std::time::Duration::from_secs(10) {
            if self.said().contains(what) {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        false
    }
}

#[cfg(feature = "mcp-http")]
async fn exchange(port: u16, request: &[u8], within: std::time::Duration) -> (String, bool) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let _ = stream.write_all(request).await;
    let mut read = Vec::new();
    let mut buffer = [0u8; 4096];
    let closed = tokio::time::timeout(within, async {
        loop {
            match stream.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(n) => read.extend_from_slice(&buffer[..n]),
            }
        }
    })
    .await
    .is_ok();
    (String::from_utf8_lossy(&read).into_owned(), closed)
}

#[cfg(feature = "mcp-http")]
fn head(port: u16, extra: &[&str], length: usize) -> String {
    let mut head = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nContent-Length: {length}\r\n"
    );
    for line in extra {
        head.push_str(line);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    head
}

#[cfg(feature = "mcp-http")]
const HELLO: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"raw","version":"0"}}}"#;

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn the_http_server_refuses_to_start_without_a_key() {
    let tmp = tempfile::tempdir().unwrap();
    let mut command = tokio::process::Command::from(command(tmp.path(), None));
    command.args(["mcp", "--listen", "127.0.0.1:0"]);
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), command.output())
        .await
        .expect("it did not stay to serve")
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("snob mcp key new"),
        "{}",
        stderr(&out)
    );
    assert!(!stderr(&out).contains("serving on"), "{}", stderr(&out));
}

#[cfg(all(unix, feature = "mcp-http"))]
struct Orphan {
    pid: libc::pid_t,
    said: std::path::PathBuf,
}

#[cfg(all(unix, feature = "mcp-http"))]
impl Orphan {
    fn start(root: &Path, nohup: bool) -> (Self, std::process::ChildStdout) {
        use std::io::BufRead;
        let base = command(root, None);
        let said = root.join("said.log");
        let script = format!(
            "{} \"$0\" \"$@\" mcp --listen 127.0.0.1:0 2>\"$SAID\" & echo $!; exec sleep 60",
            if nohup { "nohup" } else { "" }
        );
        let mut shell = Command::new("sh");
        shell
            .arg("-c")
            .arg(script)
            .arg(base.get_program())
            .args(base.get_args());
        for (name, value) in base.get_envs() {
            match value {
                Some(value) => shell.env(name, value),
                None => shell.env_remove(name),
            };
        }
        shell
            .env("SNOB_MCP_KEY", MCP_KEY)
            .env("SAID", &said)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut parent = shell.spawn().expect("sh runs");
        let mut out = std::io::BufReader::new(parent.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        let orphan = Self {
            pid: line
                .trim()
                .parse()
                .unwrap_or_else(|_| panic!("a pid in {line:?}")),
            said,
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !orphan.said().contains("serving on") {
            assert!(
                std::time::Instant::now() < deadline,
                "it did not listen: {}",
                orphan.said()
            );
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        parent.kill().unwrap();
        parent.wait().unwrap();
        (orphan, out.into_inner())
    }

    fn said(&self) -> String {
        std::fs::read_to_string(&self.said).unwrap_or_default()
    }

    fn running(&self) -> bool {
        #[cfg(target_os = "linux")]
        let state = std::fs::read_to_string(format!("/proc/{}/stat", self.pid))
            .ok()
            .and_then(|stat| {
                stat.rsplit_once(')')
                    .map(|(_, rest)| rest.trim_start().to_owned())
            })
            .unwrap_or_default();
        #[cfg(not(target_os = "linux"))]
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", &self.pid.to_string()])
            .output()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
            .unwrap_or_default();
        !state.is_empty() && !state.starts_with('Z')
    }

    fn stops_within(&self, patience: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + patience;
        while self.running() {
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        true
    }
}

#[cfg(all(unix, feature = "mcp-http"))]
impl Drop for Orphan {
    fn drop(&mut self) {
        if self.running() {
            // SAFETY: a pid this test started and saw running just now.
            unsafe { libc::kill(self.pid, libc::SIGKILL) };
        }
    }
}

#[cfg(all(unix, feature = "mcp-http"))]
#[test]
fn a_server_stops_when_the_program_that_started_it_dies() {
    let tmp = tempfile::tempdir().unwrap();
    let (orphan, _out) = Orphan::start(tmp.path(), false);
    assert!(
        orphan.stops_within(std::time::Duration::from_secs(30)),
        "it went on serving for nobody: {}",
        orphan.said()
    );
}

#[cfg(all(unix, feature = "mcp-http"))]
#[test]
fn a_server_under_nohup_outlives_its_parent_and_a_hangup() {
    let tmp = tempfile::tempdir().unwrap();
    let (orphan, _out) = Orphan::start(tmp.path(), true);
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert!(
        orphan.running(),
        "it stopped with its parent: {}",
        orphan.said()
    );

    // SAFETY: a pid this test started and saw running just now.
    unsafe { libc::kill(orphan.pid, libc::SIGHUP) };
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert!(orphan.running(), "a hangup stopped it: {}", orphan.said());

    // SAFETY: as above.
    unsafe { libc::kill(orphan.pid, libc::SIGTERM) };
    assert!(
        orphan.stops_within(std::time::Duration::from_secs(30)),
        "SIGTERM did not stop it: {}",
        orphan.said()
    );
}

#[cfg(feature = "mcp-http")]
#[test]
fn the_http_server_refuses_a_non_loopback_address() {
    let tmp = tempfile::tempdir().unwrap();
    let key = [("SNOB_MCP_KEY", MCP_KEY)];
    for refused in [
        &["mcp", "--listen", "0.0.0.0:8750"][..],
        &["mcp", "--listen", "[::]:8750"][..],
        &["mcp", "--listen", "192.168.1.10:8750"][..],
        &["mcp", "--listen", "example.com:8750"][..],
        &[
            "mcp",
            "--listen",
            "127.0.0.1:0",
            "--public-url",
            "http://snob.example.com",
        ][..],
        &["mcp", "--public-url", "https://snob.example.com"][..],
    ] {
        let out = snob_with(tmp.path(), None, &key, refused);
        assert_eq!(out.status.code(), Some(2), "{refused:?}: {}", stderr(&out));
        assert!(!stderr(&out).contains("serving on"), "{}", stderr(&out));
    }
    let out = snob_with(tmp.path(), None, &key, &["mcp", "--listen", "0.0.0.0:8750"]);
    assert!(stderr(&out).contains("tunnel"), "{}", stderr(&out));
}

#[cfg(all(windows, feature = "mcp-http"))]
#[test]
fn a_socket_is_refused_on_windows() {
    let tmp = tempfile::tempdir().unwrap();
    let out = snob_with(
        tmp.path(),
        None,
        &[("SNOB_MCP_KEY", MCP_KEY)],
        &["mcp", "--listen", "socket"],
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(stderr(&out).contains("127.0.0.1:8750"), "{}", stderr(&out));
}

#[cfg(all(unix, feature = "mcp-http"))]
#[tokio::test]
async fn the_http_server_listens_on_a_socket_only_its_user_can_reach() {
    use std::os::unix::fs::PermissionsExt as _;
    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};

    async fn ask(socket: &Path, key: Option<&str>, body: &str) -> (String, String) {
        let mut stream = tokio::net::UnixStream::connect(socket).await.unwrap();
        let key = key
            .map(|key| format!("Authorization: Bearer {key}\r\n"))
            .unwrap_or_default();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:8750\r\n{key}Content-Type: \
             application/json\r\nAccept: application/json, text/event-stream\r\n\
             MCP-Protocol-Version: 2026-07-28\r\nMcp-Method: tools/list\r\n\
             Connection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut said = String::new();
        tokio::time::timeout(
            std::time::Duration::from_secs(60),
            stream.read_to_string(&mut said),
        )
        .await
        .expect("an answer within a minute")
        .unwrap();
        let status = said.lines().next().unwrap_or_default().to_owned();
        (status, said)
    }

    let tmp = tempfile::Builder::new().tempdir_in("/tmp").unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut command = tokio::process::Command::from(command(tmp.path(), Some(&instagram)));
    command
        .args(["--stop-when-stdin-closes", "mcp", "--listen", "socket"])
        .env("SNOB_MCP_KEY", MCP_KEY)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().expect("the binary runs");
    let stdin = child.stdin.take();
    let mut lines = tokio::io::BufReader::new(child.stderr.take().unwrap()).lines();
    let mut said = String::new();
    let socket = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            let line = lines.next_line().await.unwrap().unwrap_or_else(|| {
                panic!("the server went away before it listened, saying:\n{said}")
            });
            said.push_str(&line);
            said.push('\n');
            if let Some(rest) = line.split("serving on the socket ").nth(1) {
                return std::path::PathBuf::from(rest.split(", at ").next().unwrap());
            }
        }
    })
    .await
    .expect("listening within a minute");
    tokio::spawn(async move { while let Ok(Some(_)) = lines.next_line().await {} });

    assert!(socket.starts_with(tmp.path()), "{}", socket.display());
    let mode = std::fs::symlink_metadata(&socket)
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);

    let list = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/list",
        "params": {"_meta": {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": {"name": "test", "version": "0"}
        }}
    })
    .to_string();
    let (status, said) = ask(&socket, None, &list).await;
    assert!(status.starts_with("HTTP/1.1 401"), "{said}");
    let (status, said) = ask(&socket, Some(MCP_KEY), &list).await;
    assert!(status.starts_with("HTTP/1.1 200"), "{said}");
    assert!(said.contains("snob_status"), "{said}");
    assert!(
        instagram
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty(),
        "listing the tools sends nothing to Instagram"
    );

    drop(stdin);
    let ended = tokio::time::timeout(std::time::Duration::from_secs(60), child.wait())
        .await
        .expect("it stops when asked")
        .unwrap();
    assert_eq!(ended.code(), Some(130));
    assert!(
        std::fs::symlink_metadata(&socket).is_err(),
        "the socket stayed"
    );
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_request_without_the_key_is_refused_before_its_body_is_read() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let server = HttpMcp::start(tmp.path(), &instagram, &[]).await;

    let since = std::time::Instant::now();
    let (said, closed) = exchange(
        server.port,
        head(server.port, &[], 10_000_000).as_bytes(),
        std::time::Duration::from_secs(20),
    )
    .await;
    assert!(said.starts_with("HTTP/1.1 401"), "{said}");
    assert!(
        said.contains("www-authenticate: Bearer realm=\"snob\""),
        "{said}"
    );
    assert!(closed, "the connection was closed: {said}");
    assert!(since.elapsed() < std::time::Duration::from_secs(10));

    let (said, _) = exchange(
        server.port,
        b"GET /.well-known/oauth-protected-resource HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        std::time::Duration::from_secs(20),
    )
    .await;
    assert!(said.starts_with("HTTP/1.1 404"), "{said}");
    assert!(posted(&instagram).await.is_empty());
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_wrong_key_is_refused_and_the_connection_closed() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let wrong = format!("{}E", &MCP_KEY[..MCP_KEY.len() - 1]);
    for authorization in [
        format!("Authorization: Bearer {wrong}"),
        format!("Authorization: Basic {MCP_KEY}"),
        format!("Authorization: {MCP_KEY}"),
        "Authorization: Bearer ".to_string(),
    ] {
        let mut request = head(server.port, &[&authorization], HELLO.len());
        request.push_str(HELLO);
        let (said, closed) = exchange(
            server.port,
            request.as_bytes(),
            std::time::Duration::from_secs(20),
        )
        .await;
        assert!(said.starts_with("HTTP/1.1 401"), "{authorization}: {said}");
        assert!(said.contains("connection: close"), "{said}");
        assert!(closed, "{authorization}: the connection was closed");
    }
    let key = format!("Authorization: bEaReR {MCP_KEY}");
    let mut request = head(server.port, &[&key, "Connection: close"], HELLO.len());
    request.push_str(HELLO);
    let (said, _) = exchange(
        server.port,
        request.as_bytes(),
        std::time::Duration::from_secs(20),
    )
    .await;
    assert!(said.starts_with("HTTP/1.1 200"), "{said}");
    assert_eq!(server.stop().await.code(), Some(130));
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn connections_without_the_key_do_not_lock_out_a_client_with_it() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let mut idle = Vec::new();
    for _ in 0..40 {
        idle.push(
            tokio::net::TcpStream::connect(("127.0.0.1", server.port))
                .await
                .unwrap(),
        );
    }
    let since = std::time::Instant::now();
    let session = server.open().await;
    let tools = server
        .ask(Some(&session), "tools/list", serde_json::json!({}))
        .await;
    assert!(tools["result"]["tools"].is_array(), "{tools}");
    assert!(
        since.elapsed() < std::time::Duration::from_secs(10),
        "not by waiting for the idle ones to be cut: {:?}",
        since.elapsed()
    );

    let (said, closed) = exchange(server.port, b"", std::time::Duration::from_secs(8)).await;
    assert!(closed, "closed for sending nothing: {said}");
    drop(idle);
    assert_eq!(server.stop().await.code(), Some(130));
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_foreign_host_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let server = HttpMcp::start(
        tmp.path(),
        &instagram,
        &["--public-url", "https://snob.example.com/mcp"],
    )
    .await;
    let key = format!("Authorization: Bearer {MCP_KEY}");
    for (host, status) in [
        ("evil.example", "403"),
        ("snob.example.com", "200"),
        ("localhost", "200"),
    ] {
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: {host}\r\n{key}\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nConnection: close\r\n\
             Content-Length: {}\r\n\r\n{HELLO}",
            HELLO.len()
        );
        let (said, _) = exchange(
            server.port,
            request.as_bytes(),
            std::time::Duration::from_secs(20),
        )
        .await;
        assert!(
            said.starts_with(&format!("HTTP/1.1 {status}")),
            "{host}: {said}"
        );
    }
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_foreign_origin_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let server = HttpMcp::start(
        tmp.path(),
        &instagram,
        &["--public-url", "https://snob.example.com"],
    )
    .await;
    let key = format!("Authorization: Bearer {MCP_KEY}");
    for (origin, status) in [
        (Some("https://evil.example"), "403"),
        (Some("http://localhost:8080"), "403"),
        (Some("https://snob.example.com"), "200"),
        (None, "200"),
    ] {
        let origin_line = origin.map(|origin| format!("Origin: {origin}"));
        let mut extra = vec![key.as_str(), "Connection: close"];
        if let Some(line) = &origin_line {
            extra.push(line);
        }
        let mut request = head(server.port, &extra, HELLO.len());
        request.push_str(HELLO);
        let (said, _) = exchange(
            server.port,
            request.as_bytes(),
            std::time::Duration::from_secs(20),
        )
        .await;
        assert!(
            said.starts_with(&format!("HTTP/1.1 {status}")),
            "{origin:?}: {said}"
        );
    }
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_body_past_the_limit_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let key = format!("Authorization: Bearer {MCP_KEY}");

    let (said, closed) = exchange(
        server.port,
        head(server.port, &[&key], 300_000).as_bytes(),
        std::time::Duration::from_secs(20),
    )
    .await;
    assert!(said.starts_with("HTTP/1.1 413"), "{said}");
    assert!(closed);

    let mut request = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{key}\r\nContent-Type: application/json\r\n\
         Accept: application/json, text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n",
        server.port
    );
    let chunk = "x".repeat(64 * 1024);
    for _ in 0..5 {
        request.push_str(&format!("{:x}\r\n{chunk}\r\n", chunk.len()));
    }
    request.push_str("0\r\n\r\n");
    let (said, _) = exchange(
        server.port,
        request.as_bytes(),
        std::time::Duration::from_secs(20),
    )
    .await;
    assert!(said.starts_with("HTTP/1.1 413"), "{said}");
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_body_that_never_arrives_is_cut() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let key = format!("Authorization: Bearer {MCP_KEY}");
    let mut request = head(server.port, &[&key], HELLO.len());
    request.push_str(&HELLO[..10]);
    let since = std::time::Instant::now();
    let (said, closed) = exchange(
        server.port,
        request.as_bytes(),
        std::time::Duration::from_secs(60),
    )
    .await;
    assert!(said.starts_with("HTTP/1.1 408"), "{said}");
    assert!(closed);
    assert!(since.elapsed() >= std::time::Duration::from_secs(25));
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn initialize_over_http_opens_a_session() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let session = server.open().await;
    let tools = server
        .ask(Some(&session), "tools/list", serde_json::json!({}))
        .await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(names.contains(&"snob_list"), "{names:?}");
    assert!(
        !names.contains(&"snob_follow"),
        "no writes without --allow-writes"
    );

    let unknown = server
        .post(
            Some("not-a-session"),
            &serde_json::json!({"jsonrpc": "2.0", "id": 99, "method": "tools/list", "params": {}}),
        )
        .await;
    assert_eq!(unknown.status, 404);
    assert!(server.said().contains("fingerprint"), "{}", server.said());
    assert!(!server.said().contains(MCP_KEY), "the key is never said");
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_remote_config_reaches_the_server_it_names() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let with_key = [("SNOB_MCP_KEY", MCP_KEY)];
    let config = |client: &str, more: &[&str]| {
        let mut args = vec!["mcp", "config", client];
        args.extend_from_slice(more);
        snob_with(tmp.path(), None, &with_key, &args)
    };
    let url = server.url();

    let out = config("claude-code", &["--remote", &url]);
    assert!(out.status.success(), "{}", stderr(&out));
    for said in [stdout(&out), stderr(&out)] {
        assert!(!said.contains(MCP_KEY), "the key was printed: {said}");
    }
    assert!(stderr(&out).contains("SNOB_MCP_TOKEN"), "{}", stderr(&out));
    let snippet: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    let remote = &snippet["mcpServers"]["snob"];
    assert_eq!(remote["url"], url.as_str());
    assert!(remote.get("command").is_none(), "{snippet}");
    let header = remote["headers"]["Authorization"].as_str().unwrap();
    let hello = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "0" }
        }
    });
    let send = |authorization: String| {
        reqwest::Client::new()
            .post(remote["url"].as_str().unwrap())
            .header("Authorization", authorization)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .body(hello.to_string())
            .send()
    };
    let opened = send(header.replace("${SNOB_MCP_TOKEN}", MCP_KEY))
        .await
        .unwrap();
    assert_eq!(opened.status(), 200);
    assert!(opened.headers().contains_key("mcp-session-id"));
    let unfilled = send(header.to_string()).await.unwrap();
    assert_eq!(unfilled.status(), 401);

    let out = config("codex", &["--remote", &url]);
    assert!(out.status.success(), "{}", stderr(&out));
    let toml = stdout(&out);
    assert!(toml.contains(&format!("url = \"{url}\"")), "{toml}");
    assert!(
        toml.contains("bearer_token_env_var = \"SNOB_MCP_TOKEN\""),
        "{toml}"
    );
    assert!(!toml.contains("command"), "{toml}");

    let bare = format!("http://127.0.0.1:{}", server.port);
    let out = config("cursor", &["--remote", &bare]);
    assert!(out.status.success(), "{}", stderr(&out));
    let snippet: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert_eq!(snippet["mcpServers"]["snob"]["url"], url.as_str());

    let refused = config("agy", &["--remote", &url]);
    assert_eq!(refused.status.code(), Some(2), "{}", stderr(&refused));
    assert!(stdout(&refused).is_empty());
    assert!(stderr(&refused).contains("file"), "{}", stderr(&refused));
    let out = config("agy", &[]);
    assert!(out.status.success(), "{}", stderr(&out));
    let snippet: serde_json::Value = serde_json::from_str(&stdout(&out)).unwrap();
    assert!(
        snippet["mcpServers"]["snob"]["command"].is_string(),
        "{snippet}"
    );

    for flags in [
        &["--allow-writes"][..],
        &["--confirm-in-chat", "all"],
        &["--allow-writes", "--max-writes-per-day", "3"],
    ] {
        let mut args = vec!["--remote", url.as_str()];
        args.extend_from_slice(flags);
        let refused = config("codex", &args);
        assert_eq!(refused.status.code(), Some(2), "{flags:?}");
        assert!(stdout(&refused).is_empty());
    }
    let refused = config("codex", &["--remote", "http://snob.example.com/mcp"]);
    assert_eq!(refused.status.code(), Some(2), "{}", stderr(&refused));
    assert!(stderr(&refused).contains("https"), "{}", stderr(&refused));
    let holding = format!("https://snob.example.com/{MCP_KEY}/mcp");
    let refused = config("codex", &["--remote", &holding]);
    assert_eq!(refused.status.code(), Some(2), "{}", stderr(&refused));
    assert!(stdout(&refused).is_empty());
    assert!(
        !stderr(&refused).contains(MCP_KEY),
        "the key was said back: {}",
        stderr(&refused)
    );

    assert_eq!(server.stop().await.code(), Some(130));
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_stateless_call_over_http_needs_no_session() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let status = server
        .call(None, "snob_status", serde_json::json!({}))
        .await;
    assert_eq!(status["isError"], false, "{status}");
    assert_eq!(
        status["structuredContent"]["error"]["code"], "no_session",
        "{status}"
    );
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_ninth_session_closes_the_one_left_idle_longest() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let mut sessions = Vec::new();
    for _ in 0..8 {
        sessions.push(server.open().await);
    }
    let status = server
        .call(Some(&sessions[0]), "snob_status", serde_json::json!({}))
        .await;
    assert_eq!(status["isError"], false, "{status}");

    let ninth = server
        .post(None, &serde_json::from_str(HELLO).unwrap())
        .await;
    assert_eq!(ninth.status, 200);
    assert!(ninth.session.is_some());
    let ping = serde_json::json!({"jsonrpc": "2.0", "id": 900, "method": "ping"});
    let closed = server.post(Some(&sessions[1]), &ping).await;
    assert_eq!(closed.status, 404, "the idlest session is gone");
    let kept = server.post(Some(&sessions[0]), &ping).await;
    assert_eq!(kept.status, 200, "the one asked lately is kept");

    let status = server
        .call(None, "snob_status", serde_json::json!({}))
        .await;
    assert_eq!(status["isError"], false, "{status}");
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_remote_server_takes_no_chat_yes_for_a_write_by_default() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    serve_an_unfollow(&instagram).await;
    log_in_writing(tmp.path(), &instagram);
    let mut server = HttpMcp::start(tmp.path(), &instagram, &["--allow-writes"]).await;
    assert!(
        server
            .has_said("whoever holds the key can call follow, unfollow and like")
            .await,
        "{}",
        server.said()
    );
    assert!(
        server
            .has_said("in a form it answers itself, whatever --confirm-in-chat says")
            .await,
        "{}",
        server.said()
    );
    let session = server.open().await;
    let before = posted(&instagram).await.len();
    for tool in ["snob_follow", "snob_unfollow"] {
        let refused = server
            .call(
                Some(&session),
                tool,
                serde_json::json!({ "account": "someone" }),
            )
            .await;
        assert_eq!(refused["isError"], true, "{refused}");
        assert_eq!(
            refused["structuredContent"]["error"]["code"], "cannot_confirm",
            "{refused}"
        );
    }
    let walk = server
        .call(
            Some(&session),
            "snob_list",
            serde_json::json!({ "list": "followers", "account": "someone" }),
        )
        .await;
    assert_eq!(
        walk["structuredContent"]["status"], "confirmation_required",
        "{walk}"
    );
    assert_eq!(writes_sent(&instagram).await, 0);
    assert_eq!(posted(&instagram).await.len(), before, "nothing was sent");

    let mut all = HttpMcp::start(
        tmp.path(),
        &instagram,
        &["--allow-writes", "--confirm-in-chat", "all"],
    )
    .await;
    assert!(
        all.has_said("confirm them, in the chat or in a form").await,
        "{}",
        all.said()
    );
    let session = all.open().await;
    let asked = all
        .call(
            Some(&session),
            "snob_unfollow",
            serde_json::json!({ "account": "someone" }),
        )
        .await;
    assert_eq!(
        asked["structuredContent"]["status"], "confirmation_required",
        "{asked}"
    );
    assert_eq!(writes_sent(&instagram).await, 0);
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_chat_ticket_from_one_session_is_refused_in_another() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let here = server.open().await;
    let there = server.open().await;
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });
    let asking = server.call(Some(&here), "snob_list", theirs.clone()).await;
    let token = asking["structuredContent"]["confirmation"]
        .as_str()
        .unwrap_or_else(|| panic!("a token: {asking}"))
        .to_string();
    let mut with_token = theirs.clone();
    with_token["confirmation"] = serde_json::json!(token);

    let elsewhere = server
        .call(Some(&there), "snob_list", with_token.clone())
        .await;
    assert_eq!(
        elsewhere["structuredContent"]["status"], "confirmation_required",
        "{elsewhere}"
    );
    assert_eq!(
        elsewhere["structuredContent"]["previous"], "not_for_this_call",
        "{elsewhere}"
    );
    assert_eq!(followers_asked(&instagram).await, 0, "nothing was walked");

    let done = server.call(Some(&here), "snob_list", with_token).await;
    assert_eq!(done["isError"], false, "{done}");
    assert_eq!(done["structuredContent"]["count"], 3, "{done}");
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn a_chat_confirmation_of_a_list_works_over_two_http_requests() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });
    let asking = server.call(None, "snob_list", theirs.clone()).await;
    assert_eq!(asking["isError"], false, "{asking}");
    let token = asking["structuredContent"]["confirmation"]
        .as_str()
        .unwrap_or_else(|| panic!("a token: {asking}"))
        .to_string();
    assert_eq!(followers_asked(&instagram).await, 0);

    let mut with_token = theirs;
    with_token["confirmation"] = serde_json::json!(token);
    let done = server.call(None, "snob_list", with_token.clone()).await;
    assert_eq!(done["isError"], false, "{done}");
    assert_eq!(done["structuredContent"]["count"], 3, "{done}");
    let walked = followers_asked(&instagram).await;
    assert!(walked > 0);

    let again = server.call(None, "snob_list", with_token).await;
    assert_eq!(
        again["structuredContent"]["error"]["code"], "confirmation_used",
        "{again}"
    );
    assert_eq!(followers_asked(&instagram).await, walked);
}

#[cfg(feature = "mcp-http")]
const TUNNEL: &str = "snob.example.test";

#[cfg(feature = "mcp-http")]
async fn through_the_tunnel(root: &Path, instagram: &MockServer, env: &[(&str, &str)]) -> HttpMcp {
    let public = format!("https://{TUNNEL}");
    let mut server =
        HttpMcp::start_with(root, instagram, &["--public-url", public.as_str()], env).await;
    server.host = Some(TUNNEL.to_string());
    server
}

#[cfg(feature = "mcp-http")]
fn forms_and_links() -> serde_json::Value {
    serde_json::json!({ "elicitation": { "form": {}, "url": {} } })
}

#[cfg(feature = "mcp-http")]
fn chose(place: &str) -> serde_json::Value {
    serde_json::json!({ "where": { "action": "accept", "content": { "where": place } } })
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn through_the_tunnel_a_sign_in_opens_the_window_unless_the_person_chooses_a_link() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server = through_the_tunnel(
        tmp.path(),
        &instagram,
        &[
            ("SNOB_TEST_LOGIN", SESSIONID),
            ("SNOB_TEST_LOGIN_AFTER_MS", "1500"),
        ],
    )
    .await;
    server.capabilities = forms_and_links();
    let no_link = |answer: &serde_json::Value| {
        let said = answer.to_string();
        assert!(
            !said.contains("http") && !said.contains("/login/"),
            "{said}"
        );
    };

    let asking = server.call(None, "snob_login", serde_json::json!({})).await;
    assert_eq!(asking["resultType"], "input_required", "{asking}");
    let question = &asking["inputRequests"]["where"];
    assert_eq!(question["method"], "elicitation/create", "{asking}");
    let field = &question["params"]["requestedSchema"]["properties"]["where"];
    assert_eq!(field["default"], "window", "{asking}");
    no_link(&asking);

    let done = server
        .ask(
            None,
            "tools/call",
            serde_json::json!({
                "name": "snob_login", "arguments": {}, "inputResponses": chose("window")
            }),
        )
        .await["result"]
        .clone();
    assert_eq!(done["isError"], false, "{done}");
    assert_eq!(done["structuredContent"]["account"]["pk"], 42, "{done}");
    no_link(&done);

    let unknown = server
        .call(
            None,
            "snob_login",
            serde_json::json!({ "account": "nobody" }),
        )
        .await;
    assert_eq!(unknown["isError"], true, "{unknown}");
    assert!(unknown["inputRequests"].is_null(), "{unknown}");

    server.capabilities = serde_json::json!({ "elicitation": { "url": {} } });
    let done = server.call(None, "snob_login", serde_json::json!({})).await;
    assert_eq!(done["isError"], false, "{done}");
    assert_eq!(done["structuredContent"]["account"]["pk"], 42, "{done}");

    server.capabilities = forms_and_links();
    let again = serde_json::json!({ "account": "me", "wait_seconds": 0 });
    let asking = server.call(None, "snob_login", again.clone()).await;
    assert!(asking["inputRequests"]["where"].is_object(), "{asking}");
    let yes_asked = server
        .ask(
            None,
            "tools/call",
            serde_json::json!({
                "name": "snob_login", "arguments": again.clone(), "inputResponses": chose("link")
            }),
        )
        .await["result"]
        .clone();
    assert!(
        yes_asked["inputRequests"]["confirm"].is_object(),
        "{yes_asked}"
    );
    assert!(yes_asked["inputRequests"]["where"].is_null(), "{yes_asked}");
    let state = yes_asked["requestState"].as_str().unwrap().to_string();
    let yes =
        serde_json::json!({ "confirm": { "action": "accept", "content": { "confirm": true } } });
    let waiting = server
        .ask(
            None,
            "tools/call",
            serde_json::json!({
                "name": "snob_login", "arguments": again,
                "inputResponses": yes, "requestState": state
            }),
        )
        .await["result"]
        .clone();
    assert_eq!(
        waiting["structuredContent"]["status"], "waiting",
        "{waiting}"
    );
    assert_eq!(waiting["structuredContent"]["where"], "link", "{waiting}");
    no_link(&waiting);

    let ended = server.call(None, "snob_login", serde_json::json!({})).await;
    assert_eq!(ended["isError"], false, "{ended}");
    assert_eq!(ended["structuredContent"]["account"]["pk"], 42, "{ended}");
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn where_no_window_opens_the_link_is_the_only_way_through_the_tunnel() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server = through_the_tunnel(
        tmp.path(),
        &instagram,
        &[
            ("SNOB_TEST_LOGIN", SESSIONID),
            ("SNOB_TEST_LOGIN_AFTER_MS", "1500"),
            ("SNOB_TEST_NO_WINDOW", "1"),
        ],
    )
    .await;

    server.capabilities = serde_json::json!({ "elicitation": { "form": {} } });
    let refused = server.call(None, "snob_login", serde_json::json!({})).await;
    assert_eq!(
        refused["structuredContent"]["error"]["code"], "no_place_to_sign_in",
        "{refused}"
    );

    server.host = None;
    let refused = server.call(None, "snob_login", serde_json::json!({})).await;
    assert_eq!(refused["isError"], true, "{refused}");
    assert!(refused.to_string().contains("no display"), "{refused}");

    server.host = Some(TUNNEL.to_string());
    server.capabilities = forms_and_links();
    let waiting = server
        .call(None, "snob_login", serde_json::json!({ "wait_seconds": 0 }))
        .await;
    assert_eq!(waiting["structuredContent"]["where"], "link", "{waiting}");
    assert!(waiting["inputRequests"].is_null(), "{waiting}");
    let ended = server.call(None, "snob_login", serde_json::json!({})).await;
    assert_eq!(ended["structuredContent"]["account"]["pk"], 42, "{ended}");
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn in_a_session_the_person_is_asked_where_to_sign_in_while_the_call_waits() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let mut server =
        through_the_tunnel(tmp.path(), &instagram, &[("SNOB_TEST_LOGIN", SESSIONID)]).await;
    let session = server.open_with(forms_and_links()).await;
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 700, "method": "tools/call",
        "params": { "name": "snob_login", "arguments": {} }
    });
    let mut response = server
        .http
        .post(server.url())
        .header("Host", TUNNEL)
        .header("Authorization", format!("Bearer {MCP_KEY}"))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header("Mcp-Session-Id", &session)
        .header("MCP-Protocol-Version", "2025-11-25")
        .body(request.to_string())
        .send()
        .await
        .expect("the server answers");
    assert_eq!(response.status().as_u16(), 200);
    let mut body = String::new();
    let messages = |body: &str| -> Vec<serde_json::Value> {
        body.lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .filter_map(|data| serde_json::from_str(data.trim()).ok())
            .collect()
    };
    let read = async {
        let mut answered = false;
        loop {
            let chunk = response.chunk().await.unwrap().expect("the stream goes on");
            body.push_str(&String::from_utf8_lossy(&chunk));
            for message in messages(&body) {
                if message["method"] == "elicitation/create" && !answered {
                    let field = &message["params"]["requestedSchema"]["properties"]["where"];
                    assert_eq!(field["default"], "window", "{message}");
                    let answer = serde_json::json!({
                        "jsonrpc": "2.0", "id": message["id"],
                        "result": { "action": "accept", "content": { "where": "window" } }
                    });
                    assert_eq!(server.post(Some(&session), &answer).await.status, 202);
                    answered = true;
                }
                if message["id"] == 700 {
                    return message;
                }
            }
        }
    };
    let answer = tokio::time::timeout(std::time::Duration::from_secs(60), read)
        .await
        .expect("answered within a minute");
    assert_eq!(answer["result"]["isError"], false, "{answer}");
    assert_eq!(
        answer["result"]["structuredContent"]["account"]["pk"], 42,
        "{answer}"
    );
    assert!(!body.contains("/login/"), "{body}");
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn ctrl_c_gives_running_calls_their_grace() {
    stopped_during_a_call(true).await;
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn ctrl_c_gives_a_stateless_call_its_answer() {
    stopped_during_a_call(false).await;
}

#[cfg(feature = "mcp-http")]
#[tokio::test]
async fn ctrl_c_answers_a_call_waiting_on_a_form() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let session = server
        .open_with(serde_json::json!({ "elicitation": { "form": {} } }))
        .await;
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 600, "method": "tools/call",
        "params": { "name": "snob_list", "arguments": { "list": "followers", "account": "someone" } }
    });
    let response = server
        .http
        .post(server.url())
        .header("Authorization", format!("Bearer {MCP_KEY}"))
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .header("Mcp-Session-Id", &session)
        .header("MCP-Protocol-Version", "2025-11-25")
        .body(request.to_string())
        .send()
        .await
        .expect("the server answers");
    assert_eq!(response.status().as_u16(), 200);
    let (asked_tx, asked) = tokio::sync::oneshot::channel();
    let read = tokio::spawn(async move {
        let mut response = response;
        let mut body = String::new();
        let mut asked_tx = Some(asked_tx);
        while let Ok(Some(chunk)) = response.chunk().await {
            body.push_str(&String::from_utf8_lossy(&chunk));
            if body.contains("elicitation/create")
                && let Some(tx) = asked_tx.take()
            {
                let _ = tx.send(());
            }
        }
        body
    });
    tokio::time::timeout(std::time::Duration::from_secs(60), asked)
        .await
        .expect("asked within a minute")
        .expect("asked");

    let exited = server.stop().await;
    assert_eq!(exited.code(), Some(130), "{}", server.said());
    let body = tokio::time::timeout(std::time::Duration::from_secs(30), read)
        .await
        .expect("the stream ended")
        .unwrap();
    let answer = body
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .filter_map(|data| serde_json::from_str::<serde_json::Value>(data.trim()).ok())
        .find(|message| message["id"] == 600)
        .unwrap_or_else(|| panic!("the call was answered: {body}"));
    assert_eq!(answer["result"]["isError"], true, "{answer}");
    assert_eq!(followers_asked(&instagram).await, 0, "nothing was read");
}

#[cfg(feature = "mcp-http")]
async fn stopped_during_a_call(in_a_session: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram_slow(3, std::time::Duration::from_secs(120), 1).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut server = HttpMcp::start(tmp.path(), &instagram, &[]).await;
    let session = if in_a_session {
        Some(server.open().await)
    } else {
        None
    };
    let mut params = serde_json::json!({
        "name": "snob_list", "arguments": { "list": "followers", "wait_seconds": 50 }
    });
    if !in_a_session {
        params["_meta"] = serde_json::json!({
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientCapabilities": {},
            "io.modelcontextprotocol/clientInfo": { "name": "test", "version": "0" }
        });
    }
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 500, "method": "tools/call", "params": params
    });
    let call = {
        let http = server.http.clone();
        let url = server.url();
        tokio::spawn(async move { post_to(&http, url, None, session.as_deref(), &request).await })
    };
    until_asked(&instagram, 1).await;

    let since = std::time::Instant::now();
    let exited = server.stop().await;
    assert_eq!(exited.code(), Some(130), "{}", server.said());
    assert!(
        since.elapsed() < std::time::Duration::from_secs(60),
        "{:?}",
        since.elapsed()
    );
    let listed = jobs.ask(&["list", "--all", "--json"]);
    let job = &listed["jobs"][0];
    assert!(
        matches!(job["status"].as_str(), Some("canceled" | "stopped")),
        "the walk was stopped in order: {job}"
    );
    let answered = call.await.unwrap();
    assert_eq!(answered.status, 200, "{:?}", answered.messages);
    let answer = answered
        .messages
        .iter()
        .find(|message| message["id"] == 500)
        .unwrap_or_else(|| panic!("the call was answered: {:?}", answered.messages));
    assert!(
        answer.get("result").is_some() || answer.get("error").is_some(),
        "{answer}"
    );
    assert!(
        !server.said().contains("empty response"),
        "{}",
        server.said()
    );
}

#[cfg(unix)]
fn release_target() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-musl")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-musl")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else {
        None
    }
}

#[cfg(unix)]
const THIS_VERSION: &str = concat!("snob ", env!("CARGO_PKG_VERSION"));

#[cfg(unix)]
struct FakeRelease {
    github: MockServer,
    bin: std::path::PathBuf,
}

#[cfg(unix)]
fn app_release_target() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-gnu")
    } else {
        None
    }
}

#[cfg(unix)]
impl FakeRelease {
    async fn new(tmp: &Path) -> Option<Self> {
        Self::of(tmp, false).await
    }

    async fn with_the_app(tmp: &Path) -> Option<Self> {
        Self::of(tmp, true).await
    }

    fn app(&self) -> std::path::PathBuf {
        self.bin.with_file_name("snob-desktop")
    }

    fn ffmpeg(&self) -> std::path::PathBuf {
        self.bin.with_file_name("ffmpeg")
    }

    async fn of(tmp: &Path, with_the_app: bool) -> Option<Self> {
        use sha2::Digest;
        use std::os::unix::fs::PermissionsExt;
        let top = if with_the_app {
            format!("snob-desktop-v9.9.9-{}", app_release_target()?)
        } else {
            format!("snob-v9.9.9-{}", release_target()?)
        };
        let bin_dir = tmp.join("bin");
        std::fs::create_dir(&bin_dir).unwrap();
        let bin = bin_dir.join("snob");
        std::fs::copy(env!("CARGO_BIN_EXE_snob"), &bin).unwrap();
        if with_the_app {
            std::fs::write(bin_dir.join("snob-desktop"), "#!/bin/sh\necho \"app 0\"\n").unwrap();
            std::fs::write(bin_dir.join("ffmpeg"), "#!/bin/sh\necho \"ffmpeg 0\"\n").unwrap();
        }

        let staging = tmp.join("release");
        std::fs::create_dir_all(staging.join(&top)).unwrap();
        let fake = staging.join(&top).join("snob");
        std::fs::write(&fake, "#!/bin/sh\necho \"snob 9.9.9 $*\"\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        if with_the_app {
            let app = staging.join(&top).join("snob-desktop");
            std::fs::write(&app, "#!/bin/sh\necho \"app 9.9.9\"\n").unwrap();
            let ffmpeg = staging.join(&top).join("ffmpeg");
            std::fs::write(&ffmpeg, "#!/bin/sh\necho \"ffmpeg 9.9.9\"\n").unwrap();
        }
        let name = format!("{top}.tar.gz");
        let archive = staging.join(&name);
        let made = Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&staging)
            .arg(&top)
            .status()
            .unwrap();
        assert!(made.success());
        let bytes = std::fs::read(&archive).unwrap();
        let sum: String = sha2::Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

        let github = MockServer::start().await;
        let release = "/dennisgr7/snob/releases/download/v9.9.9";
        Mock::given(method("GET"))
            .and(url_path("/repos/dennisgr7/snob/releases/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"tag_name":"v9.9.9"}"#))
            .mount(&github)
            .await;
        Mock::given(method("GET"))
            .and(url_path(format!("{release}/SHA256SUMS")))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sum}  {name}\n")))
            .mount(&github)
            .await;
        Mock::given(method("GET"))
            .and(url_path(format!("{release}/{name}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes))
            .mount(&github)
            .await;
        Some(Self { github, bin })
    }

    fn command(&self, root: &Path) -> Command {
        let mut command = command_of(&self.bin, root, None);
        command
            .env("SNOB_TEST_UPDATE_ORIGIN", self.github.uri())
            .env_remove("CI")
            .env_remove("SNOB_NO_UPDATE_CHECK")
            .stdin(std::process::Stdio::null());
        command
    }

    fn version(&self) -> String {
        let out = Command::new(&self.bin).arg("--version").output().unwrap();
        stdout(&out).trim().to_string()
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn snob_update_replaces_a_script_install_with_the_latest_release() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(release) = FakeRelease::new(tmp.path()).await else {
        return;
    };
    let root = tmp.path().join("root");
    assert_eq!(release.version(), THIS_VERSION);

    let out = release
        .command(&root)
        .args(["update", "--check"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("snob 9.9.9 is out"),
        "{}",
        stderr(&out)
    );
    assert_eq!(release.version(), THIS_VERSION, "--check changed nothing");

    let out = release.command(&root).arg("update").output().unwrap();
    assert_eq!(out.status.code(), Some(6), "{}", stderr(&out));

    let out = release
        .command(&root)
        .args(["update", "-y", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("Downloading snob 9.9.9"),
        "{}",
        stderr(&out)
    );
    let state = json(&out);
    assert_eq!(state["applied"]["to"], "9.9.9", "{state}");
    assert_eq!(state["method"], "script", "{state}");
    assert_eq!(state["current"], "9.9.9", "{state}");
    assert!(state["available"].is_null(), "{state}");
    assert_eq!(release.version(), "snob 9.9.9 --version");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn snob_update_replaces_the_app_beside_it_from_the_same_archive() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(release) = FakeRelease::with_the_app(tmp.path()).await else {
        return;
    };
    let root = tmp.path().join("root");

    let out = release
        .command(&root)
        .args(["update", "--status", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(json(&out)["edition"], "desktop", "{}", stdout(&out));

    let out = release
        .command(&root)
        .args(["update", "-y", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    let state = json(&out);
    assert_eq!(state["applied"]["to"], "9.9.9", "{state}");
    assert_eq!(state["edition"], "desktop", "{state}");
    assert_eq!(release.version(), "snob 9.9.9 --version");
    let app = Command::new(release.app()).output().unwrap();
    assert_eq!(stdout(&app).trim(), "app 9.9.9");
    let ffmpeg = Command::new(release.ffmpeg()).output().unwrap();
    assert_eq!(stdout(&ffmpeg).trim(), "ffmpeg 9.9.9");
    let left: Vec<_> = std::fs::read_dir(release.bin.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name != "snob" && name != "snob-desktop" && name != "ffmpeg")
        .collect();
    assert!(left.is_empty(), "left beside the binaries: {left:?}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_release_is_fetched_in_the_background_and_applied_on_a_cold_start() {
    let tmp = tempfile::tempdir().unwrap();
    let Some(release) = FakeRelease::new(tmp.path()).await else {
        return;
    };
    let root = tmp.path().join("root");

    let out = release.command(&root).arg("status").output().unwrap();
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));

    let state = root.join("data").join("update.json");
    let log = root.join("data").join("update").join("update.log");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let text = std::fs::read_to_string(&state).unwrap_or_default();
        let staged: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        if staged["staged"]["version"] == "9.9.9" {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "nothing was staged: {text}\n{}",
            std::fs::read_to_string(&log).unwrap_or_default()
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert_eq!(release.version(), THIS_VERSION, "staged, not applied yet");

    let out = release
        .command(&root)
        .args(["status", "--json"])
        .output()
        .unwrap();
    let said = stdout(&out);
    assert!(
        said.starts_with("snob 9.9.9 ") && said.contains("status --json"),
        "the command did not run again from the new release: {said}{}",
        stderr(&out)
    );
    assert_eq!(release.version(), "snob 9.9.9 --version");
    let text = std::fs::read_to_string(&state).unwrap();
    let after: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(after["applied"]["to"], "9.9.9", "{text}");
    assert!(after["staged"].is_null(), "{text}");
}

#[tokio::test]
async fn an_automation_run_by_hand_is_never_due_and_runs_when_asked() {
    use snob_core::automation::{Account, Automation, Read, Step};

    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);

    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let mut automation = Automation::new("abcd5678", "Fans, by hand");
    let trigger = automation.insert(Step::Manual {}, (0, 0));
    let action = automation.insert(
        Step::Read {
            account: Some(Account::own(Some(PK))),
            what: Read::Fans,
            changes: None,
        },
        (300, 0),
    );
    automation.connect(trigger, action).unwrap();
    snob_engine::fixtures::save_automation_file(&paths, &automation).unwrap();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--automation", "abcd5678", "--when-due"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    let runs =
        snob_engine::automation::automations::runs(&paths, "abcd5678", 10, snob_core::clock::now())
            .unwrap();
    assert!(runs.is_empty(), "a timer never runs it");

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--automation", "abcd5678"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("Your fans: 1 account"),
        "{}",
        stdout(&out)
    );
    let runs =
        snob_engine::automation::automations::runs(&paths, "abcd5678", 10, snob_core::clock::now())
            .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome.as_deref(), Some("ok"));
}

#[tokio::test]
async fn an_automation_made_in_the_app_runs_reports_and_is_remembered() {
    use snob_core::automation::{Account, Automation, Read, Step, Webhook, WebhookFormat};

    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let hook = receiver(200).await;
    log_in(tmp.path(), &instagram);

    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let mut automation = Automation::new("abcd1234", "My fans");
    let trigger = automation.insert(
        Step::Schedule {
            when: snob_core::watch::schedule::Spec {
                every: Some(std::time::Duration::from_secs(6 * 3600)),
                ..Default::default()
            },
        },
        (0, 0),
    );
    let action = automation.insert(
        Step::Read {
            account: Some(Account::own(Some(PK))),
            what: Read::Fans,
            changes: None,
        },
        (300, 0),
    );
    let output = automation.insert(
        Step::Webhook(Webhook {
            url: format!("{}/webhook/snob", hook.uri()),
            format: WebhookFormat::Text,
            ..Webhook::default()
        }),
        (600, 0),
    );
    automation.connect(trigger, action).unwrap();
    automation.connect(action, output).unwrap();
    snob_engine::fixtures::save_automation_file(&paths, &automation).unwrap();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--automation", "abcd1234"],
    );
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("Your fans: 1 account"),
        "{}",
        stdout(&out)
    );
    let sent = posted(&hook).await;
    assert_eq!(sent.len(), 1, "one finding, one report");
    let event = sent[0]
        .headers
        .get("x-snob-event")
        .and_then(|value| value.to_str().ok());
    assert_eq!(event, Some("automation.found"));
    assert!(String::from_utf8_lossy(&sent[0].body).contains("@user2"));

    let runs =
        snob_engine::automation::automations::runs(&paths, "abcd1234", 10, snob_core::clock::now())
            .unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome.as_deref(), Some("ok"));
    assert!(!runs[0].running, "a run that ended is not going");
    assert!(runs[0].summary.contains("Your fans"), "{}", runs[0].summary);
    let found = runs[0]
        .found
        .as_deref()
        .and_then(snob_engine::automation::automations::found::read)
        .expect("what it found is kept as data");
    assert!(
        matches!(
            found.as_slice(),
            [snob_engine::automation::automations::found::Said::Found { what, count: 1, .. }] if what == "fans"
        ),
        "{found:?}"
    );

    let out = snob(tmp.path(), None, &["watch", "automations", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let said = json(&out);
    let listed = said["automations"]
        .as_array()
        .and_then(|listed| listed.iter().find(|one| one["id"] == "abcd1234"))
        .unwrap_or_else(|| panic!("{said}"));
    let run = &listed["runs"][0];
    assert_eq!(run["running"], false, "{said}");
    assert_eq!(run["found"][0]["kind"], "found", "{said}");
    assert_eq!(run["found"][0]["what"], "fans", "{said}");
    assert_eq!(run["found"][0]["count"], 1, "{said}");

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--automation", "nothere"],
    );
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
}

#[tokio::test]
async fn the_automations_are_listed_for_nothing_and_a_missing_one_is_not_started() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    configure(
        tmp.path(),
        "schema = 2\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\n",
    );
    let before = instagram.received_requests().await.unwrap().len();

    let out = snob(tmp.path(), None, &["watch", "automations", "--json"]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let said = json(&out);
    let listed = said["automations"].as_array().expect("a list");
    assert_eq!(listed.len(), 1, "{said}");
    assert_eq!(listed[0]["id"], "watch", "{said}");
    assert_eq!(listed[0]["problems"], serde_json::json!([]), "{said}");
    assert_eq!(
        listed[0]["schedules"],
        serde_json::json!([{ "every": "6h" }]),
        "{said}"
    );
    assert!(
        matches!(listed[0]["next"]["when"].as_str(), Some("now" | "at")),
        "{said}"
    );
    assert_eq!(listed[0]["runs"], serde_json::json!([]), "{said}");

    let missing = snob(tmp.path(), None, &["watch", "start", "nothere"]);
    assert_eq!(missing.status.code(), Some(1), "{}", stderr(&missing));
    let impossible = snob(tmp.path(), None, &["watch", "start", "Not-One"]);
    assert_eq!(impossible.status.code(), Some(2), "{}", stderr(&impossible));

    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "nothing reaches Instagram"
    );
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn the_mcp_server_takes_the_settings_kept_here() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let listed = |listed: &serde_json::Value| -> Vec<String> {
        listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_string())
            .collect()
    };

    let mut bare = McpClient::start(tmp.path(), &instagram, &[]).await;
    let tools = listed(&bare.ask("tools/list", serde_json::json!({})).await);
    assert!(!tools.iter().any(|tool| tool == "snob_follow"), "{tools:?}");
    drop(bare);

    let kept = snob(
        tmp.path(),
        Some(&instagram),
        &["mcp", "settings", "--allow-writes", "on", "--json"],
    );
    assert!(kept.status.success(), "{}", stderr(&kept));
    assert_eq!(json(&kept)["allow_writes"], true);
    let read = snob(tmp.path(), None, &["mcp", "settings", "--json"]);
    assert_eq!(json(&read)["allow_writes"], true, "kept, not just said");

    let mut bare = McpClient::start(tmp.path(), &instagram, &[]).await;
    let tools = listed(&bare.ask("tools/list", serde_json::json!({})).await);
    assert!(tools.iter().any(|tool| tool == "snob_follow"), "{tools:?}");
    assert!(
        !tools.iter().any(|tool| tool == "snob_accounts"),
        "{tools:?}"
    );
    drop(bare);

    let mut more = McpClient::start(tmp.path(), &instagram, &["--any-account"]).await;
    let tools = listed(&more.ask("tools/list", serde_json::json!({})).await);
    assert!(tools.iter().any(|tool| tool == "snob_follow"), "{tools:?}");
    assert!(
        tools.iter().any(|tool| tool == "snob_accounts"),
        "{tools:?}"
    );
}

fn recorded(root: &Path) -> Vec<serde_json::Value> {
    let out = snob(
        root,
        None,
        &["telemetry", "show", "--last", "10000", "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    json(&out)["events"].as_array().unwrap().clone()
}

fn commands_recorded(root: &Path) -> Vec<String> {
    recorded(root)
        .iter()
        .filter(|record| record["event"]["kind"] == "cli")
        .map(|record| record["event"]["command"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_command_is_recorded_and_shown() {
    let tmp = tempfile::tempdir().unwrap();
    let out = snob(tmp.path(), None, &["whoami", "--offline", "--json"]);
    assert_eq!(out.status.code(), Some(3), "{}", stderr(&out));

    let events = recorded(tmp.path());
    let first: Vec<&serde_json::Value> = events.iter().filter(|r| r["run"] == 1).collect();
    let kinds: Vec<&str> = first
        .iter()
        .map(|r| r["event"]["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds.first(), Some(&"started"), "{kinds:?}");
    assert_eq!(kinds.last(), Some(&"ended"), "{kinds:?}");
    let cli = first
        .iter()
        .find(|r| r["event"]["kind"] == "cli")
        .expect("the command is recorded");
    assert_eq!(cli["event"]["command"], "whoami");
    assert_eq!(
        cli["event"]["flags"],
        serde_json::json!(["json", "offline"])
    );
    assert_eq!(cli["event"]["outcome"], "no_session");
    assert_eq!(
        cli["event"]["tty"],
        serde_json::json!({"stdin": false, "stdout": false, "stderr": false})
    );
    let started = &first[0]["event"];
    assert_eq!(
        started["process"],
        serde_json::json!({"front": "cli", "role": "command"})
    );

    let out = snob(tmp.path(), None, &["telemetry", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let told = json(&out);
    assert_eq!(told["enabled"], true);
    assert_eq!(told["done"], "shown");
    assert!(told["kept"]["events"].as_u64().unwrap() >= 4, "{told}");
    let out = snob(tmp.path(), None, &["telemetry"]);
    assert!(
        stdout(&out).contains("Recording:     on"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn telemetry_off_records_nothing_more() {
    let tmp = tempfile::tempdir().unwrap();
    let out = snob(tmp.path(), None, &["telemetry", "off", "--json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(json(&out)["off_by"], "setting");
    let before = commands_recorded(tmp.path());

    snob(tmp.path(), None, &["whoami", "--offline"]);
    assert_eq!(commands_recorded(tmp.path()), before, "nothing more");

    let out = snob(tmp.path(), None, &["telemetry", "on"]);
    assert!(out.status.success(), "{}", stderr(&out));
    snob(tmp.path(), None, &["whoami", "--offline"]);
    let after = commands_recorded(tmp.path());
    assert!(
        after.ends_with(&["telemetry_on".into(), "whoami".into()]),
        "{after:?}"
    );

    let out = snob(tmp.path(), None, &["telemetry", "forget"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let out = snob(tmp.path(), None, &["telemetry", "status", "--json"]);
    let told = json(&out);
    assert_eq!(
        told["kept"]["events"], 0,
        "forgotten, the command that forgot too"
    );
    assert_eq!(told["enabled"], true, "the choice stays");
}

#[test]
fn do_not_track_records_nothing() {
    for (env, source) in [
        (("DO_NOT_TRACK", "1"), "do_not_track"),
        (("SNOB_TELEMETRY", "0"), "snob_telemetry"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        snob_with(tmp.path(), None, &[env], &["whoami", "--offline"]);
        let out = snob_with(tmp.path(), None, &[env], &["telemetry", "--json"]);
        assert!(out.status.success(), "{}", stderr(&out));
        let told = json(&out);
        assert_eq!(told["enabled"], false, "{env:?}");
        assert_eq!(told["off_by"], "environment", "{env:?}");
        assert_eq!(told["off_source"], source, "{env:?}");
        assert!(
            !tmp.path().join("data").join("telemetry").exists(),
            "{env:?} made the file"
        );
        let out = snob_with(tmp.path(), None, &[env], &["telemetry", "on"]);
        assert!(stderr(&out).contains(env.0), "{}", stderr(&out));
    }
}

#[test]
fn ci_records_nothing_and_says_so() {
    for env in [&[("CI", "true")][..], &[("GITHUB_ACTIONS", "true")]] {
        let tmp = tempfile::tempdir().unwrap();
        snob_with(tmp.path(), None, env, &["whoami", "--offline"]);
        let out = snob_with(tmp.path(), None, env, &["telemetry", "--json"]);
        assert!(out.status.success(), "{}", stderr(&out));
        let told = json(&out);
        assert_eq!(told["enabled"], false, "{env:?}");
        assert_eq!(told["off_by"], "environment", "{env:?}");
        assert_eq!(told["off_source"], "ci", "{env:?}");
        assert!(
            !tmp.path().join("data").join("telemetry").exists(),
            "{env:?} made the file"
        );
        let out = snob_with(tmp.path(), None, env, &["telemetry"]);
        assert!(stdout(&out).contains("off by CI"), "{}", stdout(&out));
    }
    for env in [
        &[("CI", "")][..],
        &[("CI", "0")],
        &[("CI", "false")],
        &[("CI", "true"), ("SNOB_TELEMETRY", "1")],
    ] {
        let tmp = tempfile::tempdir().unwrap();
        snob_with(tmp.path(), None, env, &["whoami", "--offline"]);
        let out = snob_with(tmp.path(), None, env, &["telemetry", "--json"]);
        assert_eq!(json(&out)["enabled"], true, "{env:?}");
        assert!(
            tmp.path().join("data").join("telemetry").is_dir(),
            "{env:?} records"
        );
    }
}

#[test]
fn a_purge_leaves_no_telemetry() {
    let tmp = tempfile::tempdir().unwrap();
    snob(tmp.path(), None, &["whoami", "--offline"]);
    assert!(tmp.path().join("data").join("telemetry").is_dir());
    let out = snob(tmp.path(), None, &["purge", "--yes"]);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    assert!(
        !tmp.path().join("data").exists(),
        "leaving made the data directory again"
    );
}

#[cfg(unix)]
fn on_a_terminal(root: &Path, env: &[(&str, &str)], args: &[&str]) -> (Output, String) {
    use std::io::Read;
    use std::os::fd::{FromRawFd, OwnedFd};

    let (mut leader, mut follower) = (0, 0);
    // SAFETY: the two out-pointers are to live integers, and a null name,
    // termios and window size are what openpty takes for "none".
    let opened = unsafe {
        libc::openpty(
            &mut leader,
            &mut follower,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: openpty opened both descriptors for this process alone, and
    // nothing else owns them.
    let (leader, follower) =
        unsafe { (OwnedFd::from_raw_fd(leader), OwnedFd::from_raw_fd(follower)) };
    let reader = std::thread::spawn(move || {
        let mut terminal = std::fs::File::from(leader);
        let mut said = Vec::new();
        let mut chunk = [0u8; 4096];
        while let Ok(n) = terminal.read(&mut chunk) {
            if n == 0 {
                break;
            }
            said.extend_from_slice(&chunk[..n]);
        }
        String::from_utf8_lossy(&said).into_owned()
    });
    let mut command = command(root, None);
    command
        .args(args)
        .envs(env.iter().copied())
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::from(follower));
    let out = command.output().expect("the binary runs");
    drop(command);
    (out, reader.join().unwrap())
}

#[cfg(unix)]
#[test]
fn the_notice_is_said_once() {
    const NOTICE: &str = "snob keeps a record of how it runs, on this computer only";
    let tmp = tempfile::tempdir().unwrap();
    let out = snob(tmp.path(), None, &["whoami", "--offline"]);
    assert!(
        !stderr(&out).contains(NOTICE),
        "not a terminal: nothing said"
    );

    let (_, said) = on_a_terminal(tmp.path(), &[], &["whoami", "--offline", "--json"]);
    assert!(
        !said.contains(NOTICE),
        "nothing added to a JSON answer: {said}"
    );
    let (_, said) = on_a_terminal(tmp.path(), &[], &["whoami", "--offline"]);
    assert!(said.contains(NOTICE), "{said}");
    let (_, said) = on_a_terminal(tmp.path(), &[], &["whoami", "--offline"]);
    assert!(!said.contains(NOTICE), "said once: {said}");
    let kept = std::fs::read_to_string(tmp.path().join("config").join("telemetry.json")).unwrap();
    assert!(kept.contains("\"cli\""), "{kept}");

    let tmp = tempfile::tempdir().unwrap();
    let (_, said) = on_a_terminal(
        tmp.path(),
        &[("DO_NOT_TRACK", "1")],
        &["whoami", "--offline"],
    );
    assert!(
        !said.contains(NOTICE),
        "nothing recorded, nothing to tell: {said}"
    );
}

#[test]
fn an_export_is_one_json_file_of_the_contract() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let here = tmp.path().join("here");
    std::fs::create_dir_all(&here).unwrap();
    snob(&root, None, &["whoami", "--offline"]);

    let out = command(&root, None)
        .current_dir(&here)
        .args(["telemetry", "export"])
        .output()
        .expect("the binary runs");
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).is_empty(),
        "the file is the data: {}",
        stdout(&out)
    );
    let written: Vec<std::path::PathBuf> = std::fs::read_dir(&here)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(written.len(), 1, "{written:?}");
    let name = written[0]
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        name.starts_with("snob-telemetry-") && name.ends_with("-failures.json"),
        "{name}"
    );
    assert!(stderr(&out).contains(&name), "says where: {}", stderr(&out));
    let text = std::fs::read_to_string(&written[0]).unwrap();
    let export: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(export["schema"], 1);
    assert_eq!(export["depth"], "failures");
    assert!(
        export["summary"]["events"].as_u64().unwrap() >= 4,
        "{export}"
    );
    assert!(export["timeline"].is_null());
    assert!(
        !text.contains(&tmp.path().display().to_string()),
        "no path of this computer in it"
    );

    let into = here.join("full.json");
    let into_text = into.display().to_string();
    let args = [
        "telemetry",
        "export",
        "--depth",
        "full",
        "-o",
        into_text.as_str(),
        "--json",
    ];
    let out = snob(&root, None, &args);
    assert!(out.status.success(), "{}", stderr(&out));
    let told = json(&out);
    assert_eq!(told["file"], into_text.as_str());
    assert_eq!(told["depth"], "full");
    let full: serde_json::Value = serde_json::from_slice(&std::fs::read(&into).unwrap()).unwrap();
    assert!(!full["timeline"].as_array().unwrap().is_empty());
    let before = std::fs::read(&into).unwrap();
    let out = snob(&root, None, &args);
    assert_eq!(
        out.status.code(),
        Some(1),
        "never over a file: {}",
        stderr(&out)
    );
    assert_eq!(std::fs::read(&into).unwrap(), before);
}

#[test]
fn a_preview_is_the_file_an_export_would_write() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("root");
    let here = tmp.path().join("here");
    std::fs::create_dir_all(&here).unwrap();
    snob(&root, None, &["whoami", "--offline"]);
    let quiet = [("SNOB_TELEMETRY", "0")];

    for depth in ["stats", "failures", "full"] {
        for preview in [&["--preview"][..], &["-o", "-"][..]] {
            let mut args = vec!["telemetry", "export", "--depth", depth];
            args.extend_from_slice(preview);
            let out = command(&root, None)
                .current_dir(&here)
                .envs(quiet)
                .args(&args)
                .output()
                .expect("the binary runs");
            assert!(out.status.success(), "{args:?}: {}", stderr(&out));
            let into = tmp.path().join(format!("{depth}.json"));
            let _ = std::fs::remove_file(&into);
            let written = snob_with(
                &root,
                None,
                &quiet,
                &[
                    "telemetry",
                    "export",
                    "--depth",
                    depth,
                    "-o",
                    into.to_str().unwrap(),
                ],
            );
            assert!(written.status.success(), "{}", stderr(&written));
            assert!(
                out.stdout == std::fs::read(&into).unwrap(),
                "{args:?}: the preview is not the file: {}",
                stdout(&out)
            );
        }
    }
    assert_eq!(
        std::fs::read_dir(&here).unwrap().count(),
        0,
        "a preview writes nothing"
    );

    let out = snob(
        &root,
        None,
        &["telemetry", "export", "--preview", "-o", "x.json"],
    );
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));

    let out = snob(&root, None, &["telemetry", "export", "--preview"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let events = recorded(&root);
    assert!(
        events
            .iter()
            .any(|record| record["event"]["kind"] == "use_case"
                && record["event"]["case"] == "telemetry_export_preview"),
        "the preview is recorded"
    );
    assert!(
        events.iter().any(|record| record["event"]["kind"] == "cli"
            && record["event"]["flags"] == serde_json::json!(["preview"])),
        "and its flag"
    );
    assert!(
        !events
            .iter()
            .any(|record| record["event"]["kind"] == "exported"),
        "a preview is no export"
    );
}

#[cfg(unix)]
#[test]
fn a_failure_suggests_an_export_on_a_terminal_only() {
    const SUGGESTED: &str = "\"snob telemetry export\" writes it to a file you can hand over";
    let tmp = tempfile::tempdir().unwrap();
    let nowhere = tmp.path().join("no-such-folder").join("export.json");
    let nowhere = nowhere.to_str().unwrap();
    let failing = ["telemetry", "export", "-o", nowhere];
    snob(tmp.path(), None, &["whoami", "--offline"]);

    let out = snob(tmp.path(), None, &failing);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        !stderr(&out).contains(SUGGESTED),
        "not a terminal: {}",
        stderr(&out)
    );

    let json = ["telemetry", "export", "-o", nowhere, "--json"];
    let (out, said) = on_a_terminal(tmp.path(), &[], &json);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        !said.contains(SUGGESTED),
        "nothing added to JSON wording: {said}"
    );

    let (out, said) = on_a_terminal(tmp.path(), &[], &failing);
    assert_eq!(out.status.code(), Some(1));
    assert!(said.contains(SUGGESTED), "{said}");
    assert!(out.stdout.is_empty(), "nothing on standard output");
    let (_, said) = on_a_terminal(tmp.path(), &[], &failing);
    assert!(!said.contains(SUGGESTED), "once a day: {said}");
    let out = snob(tmp.path(), None, &["telemetry", "--json"]);
    assert_eq!(
        crate::json(&out)["offer"],
        "failure",
        "suggested is not answered: the app offers it too"
    );

    let tmp = tempfile::tempdir().unwrap();
    snob(tmp.path(), None, &["whoami", "--offline"]);
    let (_, said) = on_a_terminal(tmp.path(), &[("DO_NOT_TRACK", "1")], &failing);
    assert!(
        !said.contains(SUGGESTED),
        "nothing recorded, nothing to hand over: {said}"
    );
}

#[cfg(unix)]
#[test]
fn a_failure_nobody_watched_is_said_once_at_the_next_command() {
    const SAID: &str = "A snob process nobody was watching failed.";
    let tmp = tempfile::tempdir().unwrap();
    let out = snob(tmp.path(), None, &["watch", "once", "--automation", "nope"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let out = snob(tmp.path(), None, &["telemetry", "--json"]);
    assert_eq!(json(&out)["offer"], "unattended");

    let (_, said) = on_a_terminal(tmp.path(), &[], &["whoami", "--offline", "--json"]);
    assert!(
        !said.contains(SAID),
        "nothing added to JSON wording: {said}"
    );
    let (_, said) = on_a_terminal(tmp.path(), &[], &["whoami", "--offline"]);
    assert!(said.contains(SAID), "{said}");
    let (_, said) = on_a_terminal(tmp.path(), &[], &["whoami", "--offline"]);
    assert!(!said.contains(SAID), "said once: {said}");
    let out = snob(tmp.path(), None, &["telemetry", "--json"]);
    assert_eq!(json(&out)["offer"], "unattended");
    let into = tmp.path().join("handed.json");
    let out = snob(
        tmp.path(),
        None,
        &["telemetry", "export", "-o", into.to_str().unwrap()],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let out = snob(tmp.path(), None, &["telemetry", "--json"]);
    assert_eq!(json(&out)["offer"], serde_json::Value::Null);
}

#[cfg(feature = "mcp")]
async fn closed(client: McpClient) {
    let McpClient {
        mut child, stdin, ..
    } = client;
    drop(stdin);
    let ended = tokio::time::timeout(std::time::Duration::from_secs(60), child.wait())
        .await
        .expect("the server stops when its input closes")
        .unwrap();
    assert!(ended.success(), "{ended:?}");
}

fn telemetry_bytes(root: &Path) -> Vec<u8> {
    fn walk(dir: &Path, into: &mut Vec<u8>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, into);
            } else if path
                .ancestors()
                .any(|above| above.file_name().is_some_and(|name| name == "telemetry"))
            {
                into.extend(std::fs::read(&path).unwrap_or_default());
            }
        }
    }
    let mut bytes = Vec::new();
    walk(root, &mut bytes);
    bytes
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_tool_call_and_its_yes_are_recorded_never_what_they_passed() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start_with(
        tmp.path(),
        &instagram,
        &[],
        serde_json::json!({ "elicitation": {} }),
    )
    .await;
    let theirs = serde_json::json!({ "list": "followers", "account": "someone" });
    client.answer = Some(serde_json::json!({ "action": "decline" }));
    let declined = client.call("snob_list", theirs.clone()).await;
    assert_eq!(
        declined["structuredContent"]["error"]["code"],
        "not_confirmed"
    );
    client.answer = Some(serde_json::json!({ "action": "accept", "content": { "confirm": true } }));
    let accepted = client.call("snob_list", theirs).await;
    assert_eq!(accepted["isError"], false, "{accepted}");
    let made_up = client
        .call(
            "snob_status",
            serde_json::json!({ "a_secret_word": "hunter2" }),
        )
        .await;
    assert!(made_up.is_object(), "{made_up}");
    closed(client).await;

    let events = recorded(tmp.path());
    let of = |kind: &str| -> Vec<serde_json::Value> {
        events
            .iter()
            .filter(|record| record["event"]["kind"] == kind)
            .map(|record| record["event"].clone())
            .collect()
    };
    let lists: Vec<_> = of("tool")
        .into_iter()
        .filter(|tool| tool["tool"] == "snob_list")
        .collect();
    assert_eq!(lists.len(), 2, "{lists:?}");
    assert_eq!(lists[0]["args"], serde_json::json!(["account", "list"]));
    assert_eq!(lists[0]["outcome"], "refused");
    assert_eq!(lists[1]["outcome"], "ok");
    assert_eq!(lists[0]["transport"], "stdio");
    let status = of("tool")
        .into_iter()
        .find(|tool| tool["tool"] == "snob_status")
        .expect("the status call is recorded");
    assert_eq!(status["unknown_args"], 1, "{status}");
    let yes: Vec<(String, String)> = of("yes")
        .iter()
        .map(|yes| {
            (
                yes["asked"].as_str().unwrap().to_string(),
                yes["answer"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        yes,
        [
            ("elicitation".to_string(), "declined".to_string()),
            ("elicitation".to_string(), "given".to_string())
        ]
    );
    let started = of("started");
    assert!(
        started
            .iter()
            .any(|started| started["process"]["front"] == "mcp"
                && started["process"]["role"] == "mcp"),
        "{started:?}"
    );

    let kept = telemetry_bytes(tmp.path());
    assert!(!kept.is_empty());
    for passed in ["someone", "hunter2", "a_secret_word", "user0", "user1"] {
        assert!(
            !kept
                .windows(passed.len())
                .any(|window| window == passed.as_bytes()),
            "{passed} is in a file the recorder keeps"
        );
    }
}

#[cfg(feature = "mcp")]
#[tokio::test]
async fn a_failure_under_the_mcp_server_is_offered_by_the_next_command() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .and(query_param("username", "broken"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"data":{"user":42}}"#))
        .with_priority(1)
        .mount(&instagram)
        .await;
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let failed = client
        .call("snob_profile", serde_json::json!({ "account": "broken" }))
        .await;
    assert_eq!(failed["isError"], true, "{failed}");
    let listed = client.ask("tools/list", serde_json::json!({})).await;
    assert!(
        !listed.to_string().contains("telemetry"),
        "no tool hands over what was recorded"
    );
    closed(client).await;

    let out = snob(tmp.path(), None, &["telemetry", "--json"]);
    assert_eq!(json(&out)["offer"], "unattended", "{}", stdout(&out));
    let tools: Vec<serde_json::Value> = recorded(tmp.path())
        .into_iter()
        .filter(|record| record["event"]["kind"] == "tool")
        .map(|record| record["event"].clone())
        .collect();
    assert_eq!(tools.len(), 1, "{tools:?}");
    assert_eq!(tools[0]["outcome"], "failed");
}

fn events_of(root: &Path, kind: &str) -> Vec<(String, serde_json::Value)> {
    let mut roles = std::collections::HashMap::new();
    let mut found = Vec::new();
    for record in recorded(root) {
        let run = record["run"].as_u64().unwrap();
        if record["event"]["kind"] == "started" {
            let role = record["event"]["process"]["role"].as_str().unwrap();
            roles.insert(run, role.to_string());
        }
        if record["event"]["kind"] == kind {
            let role = roles.get(&run).cloned().unwrap_or_default();
            found.push((role, record["event"].clone()));
        }
    }
    found
}

#[tokio::test]
async fn a_watch_run_is_recorded() {
    let tmp = tempfile::tempdir().unwrap();
    let n8n = receiver(200).await;
    let first = fake_instagram(3, 2).await;
    log_in(tmp.path(), &first);
    configure_webhook(tmp.path(), &n8n);
    let out = snob(tmp.path(), Some(&first), &["watch", "once"]);
    assert!(out.status.success(), "{}", stderr(&out));
    a_day_passes(tmp.path());
    let second = fake_instagram(2, 2).await;
    let out = snob(tmp.path(), Some(&second), &["watch", "once"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(posted(&n8n).await.len(), 1);

    let monitor: Vec<(String, String)> = events_of(tmp.path(), "monitor")
        .into_iter()
        .map(|(_, event)| {
            let what = event["what"].as_str().unwrap().to_string();
            let came = match (&event["outcome"], &event["attempt"]) {
                (serde_json::Value::String(outcome), _) => outcome.clone(),
                (_, serde_json::Value::Number(attempt)) => attempt.to_string(),
                _ => String::new(),
            };
            (what, came)
        })
        .collect();
    let said = |what: &str, came: &str| (what.to_string(), came.to_string());
    assert_eq!(
        monitor,
        [
            said("run_started", ""),
            said("tick", "ok"),
            said("run_ended", "ok"),
            said("run_started", ""),
            said("delivered", "1"),
            said("tick", "ok"),
            said("run_ended", "ok"),
        ]
    );
}

#[tokio::test]
async fn a_job_is_recorded_from_start_to_end() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let told = jobs.started("60s", &FOLLOWERS_JOB);
    assert_eq!(told["status"], "succeeded", "{told}");
    drop(jobs);

    let job: Vec<(String, String, serde_json::Value)> = events_of(tmp.path(), "job")
        .into_iter()
        .map(|(role, event)| {
            let what = event["what"].as_str().unwrap().to_string();
            (role, what, event["outcome"].clone())
        })
        .collect();
    assert_eq!(
        job,
        [
            (
                "job_run".to_string(),
                "started".to_string(),
                serde_json::Value::Null
            ),
            (
                "job_run".to_string(),
                "finished".to_string(),
                serde_json::json!("ok")
            ),
        ]
    );
    let roles: Vec<String> = events_of(tmp.path(), "started")
        .into_iter()
        .map(|(role, _)| role)
        .collect();
    for role in ["job_start", "job_run", "walk"] {
        assert!(roles.iter().any(|r| r == role), "{role} in {roles:?}");
    }
}

#[tokio::test]
async fn asked_to_ask_nothing_a_view_asked_for_is_refused_by_name() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let none: &[(&str, &str)] = &[];
    for (env, args) in [
        (none, &["--no-input", "unfollowers", "-i"][..]),
        (&[("SNOB_NO_INPUT", "1")], &["unfollowers", "-i"]),
        (&[("CI", "true")], &["profile", "someone", "-i"]),
    ] {
        let out = snob_with(tmp.path(), Some(&instagram), env, args);
        assert_eq!(
            out.status.code(),
            Some(1),
            "{env:?} {args:?}: {}",
            stderr(&out)
        );
        assert!(
            stderr(&out).contains("--no-input (or SNOB_NO_INPUT, or CI) asks for none"),
            "{env:?} {args:?}: {}",
            stderr(&out)
        );
    }

    let out = command(tmp.path(), Some(&instagram))
        .env_remove("CI")
        .env("SNOB_NO_INPUT", "0")
        .args(["unfollowers", "-i"])
        .output()
        .expect("the binary runs");
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("needs a terminal to draw on"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_command_line_refused_is_the_error_object_when_json_was_asked() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        &["followers", "--format", "json", "--bogus"][..],
        &["status", "--json", "--bogus"],
    ] {
        let out = snob(tmp.path(), None, args);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", stderr(&out));
        assert_eq!(stdout(&out), "", "{args:?}");
        let told: serde_json::Value = serde_json::from_str(stderr(&out).trim())
            .unwrap_or_else(|e| panic!("{args:?}: not JSON ({e}): {}", stderr(&out)));
        assert_eq!(told["error"]["reason"], "usage", "{told}");
        assert_eq!(told["error"]["exit"], 2, "{told}");
        assert!(
            told["error"]["message"]
                .as_str()
                .unwrap()
                .contains("--bogus"),
            "{told}"
        );
    }
    let out = snob(tmp.path(), None, &["followers", "--bogus"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).starts_with("error:"), "{}", stderr(&out));
}

#[tokio::test]
async fn json_asks_every_command_for_its_answer_as_json() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    knows_the_other_account(&instagram).await;

    let signed_in = paste(tmp.path(), &instagram, SESSIONID, &["--json"]);
    assert!(signed_in.status.success(), "{}", stderr(&signed_in));
    let said = json(&signed_in);
    assert_eq!(said["account"]["pk"], PK.get(), "{said}");
    let other = paste(tmp.path(), &instagram, OTHER_SESSIONID, &["--json"]);
    assert_eq!(json(&other)["account"]["pk"], OTHER.get());

    let file = tmp.path().join("followers.csv");
    let file_named = file.to_str().unwrap();
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["--account", "42", "followers", "--json", "-o", file_named],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let written = std::fs::read_to_string(&file).unwrap();
    serde_json::from_str::<serde_json::Value>(&written).unwrap_or_else(|e| {
        panic!("--json did not write JSON over the .csv name ({e}): {written}")
    });
    for both in [
        &["followers", "--json", "--format", "table"][..],
        &["profile", "someone", "--json", "-i"][..],
        &["profile", "someone", "--json", "--format", "md"][..],
    ] {
        let refused = snob(tmp.path(), None, both);
        assert_eq!(
            refused.status.code(),
            Some(2),
            "{both:?}: {}",
            stderr(&refused)
        );
        assert_eq!(failure(&refused)["error"]["reason"], "usage", "{both:?}");
    }

    let used = snob(tmp.path(), None, &["account", "use", "42", "--json"]);
    assert!(used.status.success(), "{}", stderr(&used));
    let said = json(&used);
    assert_eq!(said["active"]["pk"], PK.get(), "{said}");
    assert_eq!(said["previous"]["pk"], OTHER.get(), "{said}");

    let left = snob(tmp.path(), None, &["--account", "43", "logout", "--json"]);
    assert!(left.status.success(), "{}", stderr(&left));
    let said = json(&left);
    assert_eq!(said["accounts"], serde_json::json!([OTHER.get()]), "{said}");
    assert_eq!(said["had_session"], true, "{said}");

    let surveyed = snob(tmp.path(), None, &["purge", "--dry-run", "--json"]);
    assert!(surveyed.status.success(), "{}", stderr(&surveyed));
    let said = json(&surveyed);
    assert_eq!(said["removed"], false, "{said}");
    assert!(!said["removes"].as_array().unwrap().is_empty(), "{said}");

    let unconfirmed = snob(tmp.path(), None, &["purge", "--json"]);
    assert_eq!(
        unconfirmed.status.code(),
        Some(6),
        "{}",
        stderr(&unconfirmed)
    );
    assert_eq!(failure(&unconfirmed)["error"]["reason"], "consent_required");

    configure(tmp.path(), "schema = 2\nevery = \"6h\"\n");
    let printed = snob(tmp.path(), None, &["watch", "unit", "schtasks", "--json"]);
    assert!(printed.status.success(), "{}", stderr(&printed));
    let said = json(&printed);
    assert_eq!(
        (said["scheduler"].clone(), said["asked"].clone()),
        ("schtasks".into(), "print".into()),
        "{said}"
    );
    assert!(
        said["unit"]
            .as_str()
            .unwrap()
            .contains("Register-ScheduledTask -TaskName 'snob watch'"),
        "{said}"
    );
    assert!(
        said["warnings"][0]
            .as_str()
            .unwrap()
            .contains("names no [webhook]"),
        "{said}"
    );
    assert!(stderr(&printed).is_empty(), "{}", stderr(&printed));

    let purged = snob(tmp.path(), None, &["purge", "--yes", "--json"]);
    assert!(purged.status.success(), "{}", stderr(&purged));
    assert_eq!(json(&purged)["removed"], true);
}

#[cfg(feature = "mcp-http")]
#[test]
fn mcp_key_says_where_it_is_read_from_as_json_and_never_the_key() {
    let tmp = tempfile::tempdir().unwrap();
    let with_key = [("SNOB_MCP_KEY", MCP_KEY)];

    let out = snob_with(
        tmp.path(),
        None,
        &with_key,
        &["mcp", "key", "show", "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["held"], "environment", "{said}");
    assert_eq!(said["fingerprint"].as_str().unwrap().len(), 12, "{said}");
    assert!(!stdout(&out).contains(MCP_KEY), "the key was printed");

    for refused in [
        &["mcp", "key", "show", "--json", "--reveal"][..],
        &["mcp", "key", "new", "--json", "--env"][..],
        &["mcp", "key", "new", "--json", "--print"][..],
    ] {
        let out = snob_with(tmp.path(), None, &with_key, refused);
        assert_eq!(out.status.code(), Some(2), "{refused:?}: {}", stderr(&out));
        assert_eq!(failure(&out)["error"]["reason"], "usage", "{refused:?}");
    }
}

#[tokio::test]
async fn a_dry_run_says_what_a_write_or_a_sign_out_would_do_and_does_none() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in_writing(tmp.path(), &instagram);
    let requests_before = posted(&instagram).await.len();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["follow", "someone", "--dry-run"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).starts_with("Would follow @someone."),
        "{}",
        stdout(&out)
    );
    assert!(
        stderr(&out).contains("Nothing was sent"),
        "{}",
        stderr(&out)
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["unfollow", "someone", "--dry-run", "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let card = json(&out);
    assert_eq!(
        (card["action"].clone(), card["account"]["username"].clone()),
        ("unfollow".into(), "someone".into()),
        "{card}"
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["like", "DAbcdefghij", "--dry-run", "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let card = json(&out);
    assert_eq!(
        (card["action"].clone(), card["reel"]["code"].clone()),
        ("like".into(), "DAbcdefghij".into()),
        "{card}"
    );

    let both = snob(tmp.path(), None, &["follow", "someone", "--dry-run", "-y"]);
    assert_eq!(both.status.code(), Some(2), "{}", stderr(&both));

    let out = snob(tmp.path(), None, &["logout", "--dry-run"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        stdout(&out).starts_with("Would sign out @me"),
        "{}",
        stdout(&out)
    );
    let out = snob(
        tmp.path(),
        None,
        &["logout", "--all", "--dry-run", "--json"],
    );
    assert!(out.status.success(), "{}", stderr(&out));
    let said = json(&out);
    assert_eq!(said["accounts"], serde_json::json!([PK.get()]), "{said}");
    assert_eq!(said["profiles_deleted"], false, "{said}");

    let whoami = snob(tmp.path(), None, &["whoami", "--offline"]);
    assert!(
        whoami.status.success(),
        "a dry run signed out: {}",
        stderr(&whoami)
    );
    assert_eq!(
        posted(&instagram).await.len(),
        requests_before,
        "a dry run sends nothing"
    );
}
