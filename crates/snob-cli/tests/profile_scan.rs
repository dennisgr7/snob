#![cfg(feature = "testing")]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use snob_core::Pk;
use snob_core::model::ListKind;
use snob_engine::actions::lists::cross::Incomplete;
use snob_engine::api::Who;
use snob_engine::api::lists::Walk;
use wiremock::matchers::{method, path as url_path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SESSIONID: &str = "42%3Asandbox%3A17";

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

const PK: Pk = Pk::new(42);

fn users(from: u64, count: u64) -> String {
    let users: Vec<String> = (from..from + count)
        .map(|pk| format!(r#"{{"pk":{pk},"username":"user{pk}"}}"#))
        .collect();
    users.join(",")
}

async fn fake_instagram() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/friendships/{PK}/following/")))
        .and(query_param("count", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"users":[]}"#))
        .with_priority(1)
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
                "edge_followed_by":{{"count":3}},"edge_follow":{{"count":4}}}}}}}}"#
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/followers/$"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!(r#"{{"users":[{}]}}"#, users(1_000, 3))),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/following/$"))
        .and(query_param("max_id", "second"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(format!(r#"{{"users":[{}]}}"#, users(1_002, 2))),
        )
        .with_priority(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/friendships/\d+/following/$"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"users":[{}],"next_max_id":"second","big_list":true}}"#,
            users(2_000, 2)
        )))
        .with_priority(3)
        .mount(&server)
        .await;
    server
}

fn log_in(root: &Path, instagram: &MockServer) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_snob"))
        .arg("--sandbox-root")
        .arg(root)
        .arg("--ig-base-url")
        .arg(instagram.uri())
        .args(["login", "--paste", "--user-agent", UA])
        .env("NO_COLOR", "1")
        .env_remove("SNOB_ACCOUNT")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    child
        .stdin
        .as_mut()
        .expect("stdin was piped")
        .write_all(format!("{SESSIONID}\n").as_bytes())
        .expect("the binary reads what it is given");
    let out: Output = child.wait_with_output().expect("the binary finishes");
    assert!(
        out.status.success(),
        "the sandbox could not log in: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test]
async fn the_profile_view_crosses_only_two_whole_lists_and_keeps_the_pair() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram().await;
    log_in(tmp.path(), &instagram);

    let sandbox = snob_engine::sandbox::Sandbox::under(
        tmp.path(),
        Some(instagram.uri().parse().expect("an address")),
        false,
    )
    .unwrap();
    let paths = sandbox.paths.clone();
    let engine = snob_engine::Engine::open(snob_engine::EngineConfig {
        transport: snob_engine::Transport::PlainHttp,
        layout: snob_engine::Layout::LeaveAsIs,
        ..snob_engine::EngineConfig::new(paths.clone(), sandbox.secrets())
    })
    .await
    .unwrap()
    .engine;
    snob_cli::front::set_engine(engine);
    let crossed = || {
        snob_engine::actions::history::scans(&paths.account(PK), PK)
            .unwrap()
            .iter()
            .any(|scan| scan.crossed_at.is_some())
    };

    let cut_short = Walk {
        max_pages: Some(1),
        ..Walk::of(None)
    };
    let failure = snob_cli::ui::profile::scan(Who::Pk(PK), cut_short)
        .await
        .expect_err("a following list cut short is not crossed");
    let incomplete = failure
        .into_error()
        .downcast::<Incomplete>()
        .expect("the refusal names the list that is not whole");
    assert_eq!(incomplete.kind, ListKind::Following);
    assert!(!crossed(), "a pair that was not crossed is not kept");

    let whole = Walk {
        refresh: true,
        no_resume: true,
        ..Walk::of(None)
    };
    let scanned = snob_cli::ui::profile::scan(Who::Pk(PK), whole)
        .await
        .expect("two whole lists are crossed");
    assert_eq!(scanned.scanned.followers.len(), 3);
    assert_eq!(scanned.scanned.following.len(), 4);
    assert!(crossed(), "the pair is kept as the other fronts keep it");
}
