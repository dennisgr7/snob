use snob_core::Pk;
use snob_core::secret::Secret;
use snob_core::watch::sign;
use snob_engine::fixtures;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use snob_engine::automation::monitor::webhook::{self, Attempt, Webhook, WebhookClient};

mod common;
use common::app;

fn client_at(base: &str, key: Option<&str>, headers: Vec<(String, String)>) -> WebhookClient {
    WebhookClient::new(Webhook {
        url: Url::parse(&format!("{base}/hook")).unwrap(),
        headers,
        key: key.map(|k| Secret::from(k.to_string())),
        token: None,
    })
    .unwrap()
}

const UNREACHABLE: &str = "http://127.0.0.1:1";

async fn mount_hook(server: &MockServer, status: u16) {
    Mock::given(method("POST"))
        .and(path("/hook"))
        .respond_with(ResponseTemplate::new(status))
        .mount(server)
        .await;
}

fn last(server: &[Request]) -> &Request {
    server.last().expect("something was posted")
}

const BODY: &str = r#"{"schema":1,"event":"watch.changes"}"#;

#[tokio::test]
async fn a_report_that_is_accepted_is_delivered() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    let client = client_at(&server.uri(), None, vec![]);
    assert_eq!(
        client
            .post(BODY, webhook::JSON, "watch.changes", "7", 1)
            .await,
        Attempt::Delivered { status: 200 }
    );
}

#[tokio::test]
async fn the_stored_token_arrives_as_the_authorization_header() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    let client = WebhookClient::new(Webhook {
        url: Url::parse(&format!("{}/hook", server.uri())).unwrap(),
        headers: vec![("X-Source".into(), "homelab".into())],
        key: None,
        token: Some(Secret::from("Bearer stored".to_string())),
    })
    .unwrap();
    assert_eq!(
        client
            .post(BODY, webhook::JSON, "watch.changes", "7", 1)
            .await,
        Attempt::Delivered { status: 200 }
    );

    let requests = server.received_requests().await.unwrap();
    let sent: Vec<_> = last(&requests)
        .headers
        .get_all("authorization")
        .iter()
        .collect();
    assert_eq!(sent, ["Bearer stored"]);
    assert_eq!(last(&requests).headers.get("x-source").unwrap(), "homelab");
}

#[tokio::test]
async fn the_body_arrives_byte_for_byte() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    client_at(&server.uri(), None, vec![])
        .post(BODY, webhook::JSON, "watch.changes", "7", 1)
        .await;

    let requests = server.received_requests().await.unwrap();
    assert_eq!(std::str::from_utf8(&last(&requests).body).unwrap(), BODY);
    assert_eq!(
        last(&requests).headers.get("content-type").unwrap(),
        "application/json"
    );
}

#[tokio::test]
async fn the_signature_checks_out_against_the_bytes_that_arrived() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    client_at(&server.uri(), Some("a shared secret"), vec![])
        .post(BODY, webhook::JSON, "watch.changes", "7", 1)
        .await;

    let requests = server.received_requests().await.unwrap();
    let sent = last(&requests);
    let arrived = std::str::from_utf8(&sent.body).unwrap();

    assert_eq!(
        sent.headers.get("x-snob-signature").unwrap(),
        &sign::sign(arrived, &Secret::from("a shared secret".to_string()))
    );
}

#[tokio::test]
async fn without_a_secret_nothing_is_signed() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    client_at(&server.uri(), None, vec![])
        .post(BODY, webhook::JSON, "watch.changes", "7", 1)
        .await;

    let requests = server.received_requests().await.unwrap();
    assert!(last(&requests).headers.get("x-snob-signature").is_none());
}

#[tokio::test]
async fn the_receiver_is_told_what_this_is_and_which_attempt() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    client_at(&server.uri(), None, vec![])
        .post(BODY, webhook::JSON, "watch.changes", "41", 3)
        .await;

    let requests = server.received_requests().await.unwrap();
    let sent = last(&requests);
    assert_eq!(sent.headers.get("x-snob-delivery").unwrap(), "41");
    assert_eq!(sent.headers.get("x-snob-attempt").unwrap(), "3");
    assert_eq!(sent.headers.get("x-snob-event").unwrap(), "watch.changes");
}

#[tokio::test]
async fn a_heartbeat_says_so_in_the_header_too() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    client_at(&server.uri(), None, vec![])
        .post(
            r#"{"schema":1,"event":"watch.heartbeat"}"#,
            webhook::JSON,
            "watch.heartbeat",
            "7",
            1,
        )
        .await;

    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        last(&requests).headers.get("x-snob-event").unwrap(),
        "watch.heartbeat"
    );
}

#[tokio::test]
async fn a_configured_header_is_sent() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    client_at(
        &server.uri(),
        None,
        vec![("Authorization".into(), "Bearer secret".into())],
    )
    .post(BODY, webhook::JSON, "watch.changes", "7", 1)
    .await;

    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        last(&requests).headers.get("authorization").unwrap(),
        "Bearer secret"
    );
}

#[tokio::test]
async fn a_configured_header_replaces_the_one_snob_would_have_sent() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    client_at(
        &server.uri(),
        None,
        vec![(
            "Content-Type".into(),
            "application/json; charset=utf-8".into(),
        )],
    )
    .post(BODY, webhook::JSON, "watch.changes", "7", 1)
    .await;

    let requests = server.received_requests().await.unwrap();
    let sent: Vec<_> = last(&requests)
        .headers
        .get_all("content-type")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(sent, ["application/json; charset=utf-8"]);
}

#[tokio::test]
async fn the_session_never_reaches_the_webhook() {
    let server = MockServer::start().await;
    mount_hook(&server, 200).await;

    client_at(&server.uri(), None, vec![])
        .post(BODY, webhook::JSON, "watch.changes", "7", 1)
        .await;

    let requests = server.received_requests().await.unwrap();
    let sent = last(&requests);
    assert!(sent.headers.get("cookie").is_none());
    assert!(
        !sent
            .headers
            .get("user-agent")
            .unwrap()
            .to_str()
            .unwrap()
            .contains("Mozilla"),
        "the browser User-Agent belongs to the Instagram session, not here"
    );
}

#[tokio::test]
async fn every_answer_from_the_far_end_is_worth_another_try() {
    for status in [500, 502, 503, 408, 429, 400, 401, 403, 404, 410, 422] {
        let server = MockServer::start().await;
        mount_hook(&server, status).await;

        let outcome = client_at(&server.uri(), None, vec![])
            .post(BODY, webhook::JSON, "watch.changes", "7", 1)
            .await;
        assert!(
            matches!(outcome, Attempt::Failed { .. }),
            "{status} was not queued for another try: {outcome:?}"
        );
    }
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let elsewhere = MockServer::start().await;
    mount_hook(&elsewhere, 200).await;

    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/hook"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", format!("{}/hook", elsewhere.uri())),
        )
        .mount(&server)
        .await;

    client_at(&server.uri(), None, vec![])
        .post(BODY, webhook::JSON, "watch.changes", "7", 1)
        .await;

    assert!(
        elsewhere.received_requests().await.unwrap().is_empty(),
        "the report must not travel to wherever a redirect points"
    );
}

#[tokio::test]
async fn an_unreachable_address_is_a_temporary_failure() {
    assert!(matches!(
        client_at(UNREACHABLE, None, vec![])
            .post(BODY, webhook::JSON, "watch.changes", "7", 1)
            .await,
        Attempt::Failed { status: None, .. }
    ));
}

#[tokio::test]
async fn a_failed_report_is_queued_and_the_same_bytes_go_out_next_time() {
    let tmp = tempfile::tempdir().unwrap();
    let ig = MockServer::start().await;
    let app = app(&ig, tmp.path());

    fixtures::ensure_user(&app, Pk::new(42)).unwrap();
    fixtures::upsert_account(&app, Pk::new(42), true).unwrap();
    let queued_at = snob_core::Epoch::new(1_000_000);
    let id = fixtures::enqueue_delivery(
        &app,
        "run-1",
        Pk::new(42),
        BODY,
        queued_at,
        "https://receiver.example",
    )
    .unwrap();

    let down = MockServer::start().await;
    mount_hook(&down, 503).await;
    let outcome = client_at(&down.uri(), None, vec![])
        .post(BODY, webhook::JSON, "watch.changes", &id.to_string(), 1)
        .await;
    assert!(matches!(outcome, Attempt::Failed { .. }));
    fixtures::delivery_failed(&app, id, Some(503), "busy", false, queued_at).unwrap();

    let owed = fixtures::due_deliveries(
        &app,
        queued_at + std::time::Duration::from_secs(3_600),
        10,
        "https://receiver.example",
    )
    .unwrap();
    assert_eq!(owed.len(), 1);
    assert_eq!(owed[0].body, BODY);

    let up = MockServer::start().await;
    mount_hook(&up, 200).await;
    let outcome = client_at(&up.uri(), None, vec![])
        .post(
            &owed[0].body,
            webhook::JSON,
            "watch.changes",
            &id.to_string(),
            owed[0].attempts + 1,
        )
        .await;
    assert_eq!(outcome, Attempt::Delivered { status: 200 });
    fixtures::delivery_delivered(
        &app,
        id,
        200,
        queued_at + std::time::Duration::from_secs(3_600),
    )
    .unwrap();

    assert_eq!(fixtures::pending_deliveries(&app).unwrap(), 0);
    let requests = up.received_requests().await.unwrap();
    assert_eq!(std::str::from_utf8(&last(&requests).body).unwrap(), BODY);
    assert_eq!(last(&requests).headers.get("x-snob-attempt").unwrap(), "2");
}

#[tokio::test]
async fn the_preflight_posts_a_signed_message_and_reports_the_answer() {
    use snob_engine::automation::monitor::check::{Verdict, What};

    let receiver = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/hook"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&receiver)
        .await;

    let key = "shared-secret";
    let client = client_at(
        &receiver.uri(),
        Some(key),
        vec![("X-Api-Key".to_string(), "team".to_string())],
    );

    let body = r#"{"event":"watch.preflight"}"#;
    let checked = snob_engine::automation::monitor::check::webhook_of(
        &client,
        "https://receiver.example".to_string(),
        true,
        "preflight-1",
        body,
        webhook::JSON,
    )
    .await;

    assert_eq!(checked.verdict, Verdict::Ok, "{:?}", checked.problem);
    assert!(
        matches!(
            &checked.what,
            What::Webhook {
                destination,
                status: Some(204),
                signed: true,
            } if destination == "https://receiver.example"
        ),
        "{:?}",
        checked.what
    );

    let sent = &receiver.received_requests().await.unwrap()[0];
    let header = |name: &str| {
        sent.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    assert_eq!(header("X-Snob-Event"), "watch.preflight");
    assert_eq!(header("X-Api-Key"), "team", "the configured headers travel");
    assert_eq!(
        header("X-Snob-Signature"),
        sign::sign(
            std::str::from_utf8(&sent.body).unwrap(),
            &Secret::from(key.to_string())
        ),
        "and so does the signature, over the bytes that were sent"
    );
}

#[tokio::test]
async fn a_webhook_that_answers_404_reports_the_code_it_answered() {
    use snob_engine::automation::monitor::check::{Problem, Verdict, What};

    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::method("POST"))
        .respond_with(
            ResponseTemplate::new(404)
                .set_body_string(r#"{"message":"The requested webhook is not registered."}"#),
        )
        .mount(&server)
        .await;

    let client = client_at(&server.uri(), None, vec![]);

    let checked = snob_engine::automation::monitor::check::webhook_of(
        &client,
        server.uri(),
        false,
        "preflight-404",
        r#"{"event":"watch.preflight"}"#,
        webhook::JSON,
    )
    .await;

    assert_eq!(checked.verdict, Verdict::Failed);
    assert!(
        matches!(
            &checked.what,
            What::Webhook {
                destination,
                status: Some(404),
                signed: false,
            } if *destination == server.uri()
        ),
        "the code the far end answered with is the whole point of asking, and the address \
         it answered from is the other half: {:?}",
        checked.what
    );
    let Some(Problem::Foreign(problem)) = checked.problem else {
        panic!("it has to say what went wrong: {:?}", checked.problem);
    };
    assert!(
        !problem.contains("Failed {"),
        "Rust struct syntax in front of the person the command exists to help: {problem}"
    );
    assert!(problem.contains("404"), "{problem}");
}

#[tokio::test]
async fn a_preflight_that_cannot_be_delivered_fails_the_check() {
    use snob_engine::automation::monitor::check::Verdict;

    let checked = snob_engine::automation::monitor::check::webhook_of(
        &client_at(UNREACHABLE, None, vec![]),
        UNREACHABLE.to_string(),
        false,
        "preflight-2",
        r#"{"event":"watch.preflight"}"#,
        webhook::JSON,
    )
    .await;

    assert_eq!(checked.verdict, Verdict::Failed);
    assert!(checked.problem.is_some(), "it has to say what went wrong");
}
