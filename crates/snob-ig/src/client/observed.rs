//! What the pacer's observer is told by the client and the CDN client
//! (`crate::observe`): each request once, after it went, and nothing that
//! was never sent.

use std::sync::Arc;
use std::time::Duration;

use snob_core::Pk;
use snob_core::budget::Via;
use snob_core::telemetry::{ErrorClass, Op};
use url::Url;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::cdn::CdnClient;
use super::harness::{Heard, Keeping, Scripted, UA, observed_client, page_said};
use crate::allowlist::Operation;
use crate::error::IgError;
use crate::observe::Observer;
use crate::pace::CancelToken;
use crate::web::{Ask, Told};

fn hover_card() -> Ask {
    Ask::Query {
        operation: Operation::HoverCard,
        variables: r#"{"userID":"9001"}"#.into(),
    }
}

fn asked(heard: &[Heard]) -> Vec<&Heard> {
    heard
        .iter()
        .filter(|heard| matches!(heard, Heard::Asked { .. }))
        .collect()
}

/// One answer is told once: its call by name, how it left, its status, how
/// long the tab timed it, its size and its body, and no error.
#[tokio::test]
async fn an_answer_is_told_with_its_call_status_time_and_size() {
    const BODY: &str = r#"{"data":{"user":{"follower_count":3}}}"#;
    let page = Scripted::telling(|_| {
        Ok(Told::Answer(crate::client::page::PageResponse {
            waited_ms: Some(120),
            ..page_said(200, BODY)
        }))
    });
    let (client, _, keeping) = observed_client(page);
    client.ask_page(hover_card(), "/someone/").await.unwrap();

    assert_eq!(
        keeping.heard(),
        vec![Heard::Asked {
            op: Op::HoverCard,
            via: Via::Browser,
            status: 200,
            waited: Some(Duration::from_millis(120)),
            bytes: BODY.len() as u64,
            page: None,
            body: Some(BODY.into()),
            error: None,
        }]
    );
}

/// A 200 that refuses is told with the class of its refusal, which the
/// caller still acts on itself.
#[tokio::test]
async fn a_refusal_inside_a_success_is_told_with_its_class() {
    const BODY: &str = r#"{"data":null,"errors":[{"message":"x"}]}"#;
    let page = Scripted::telling(|_| Ok(Told::Answer(page_said(200, BODY))));
    let (client, _, keeping) = observed_client(page);
    client.ask_page(hover_card(), "/someone/").await.unwrap();
    let heard = keeping.heard();
    let class = crate::error::classify(200, BODY).class();
    assert!(
        matches!(
            asked(&heard)[..],
            [Heard::Asked {
                status: 200,
                error: Some(told),
                ..
            }] if *told == class
        ),
        "{heard:?}"
    );
}

/// What sends nothing tells nothing: an intent the allowlist refuses, a
/// cooldown, a cancel, and what the tab answers from its document.
#[tokio::test]
async fn a_refused_call_and_a_cooldown_tell_nothing() {
    let page = Scripted::telling(|call| match call.ask {
        Ask::Viewer => Err(crate::client::page::PageError::NotReady("viewer".into())),
        _ => Ok(Told::Answer(page_said(200, "{}"))),
    });
    let (client, budget, keeping) = observed_client(page.clone());

    let refused = Ask::Document {
        path: "/explore/".into(),
    };
    assert!(matches!(
        client.ask_page(refused, "/").await,
        Err(IgError::NotAllowed(_))
    ));
    assert!(matches!(
        client.ask_page(Ask::Viewer, "/").await,
        Err(IgError::PageNotReady(_))
    ));
    budget.cool_down();
    assert!(matches!(
        client.ask_page(hover_card(), "/").await,
        Err(IgError::InCooldown { .. })
    ));
    client.pacer().cancel_token().cancel();
    assert!(matches!(
        client.ask_page(hover_card(), "/").await,
        Err(IgError::Canceled)
    ));

    assert_eq!(keeping.heard(), Vec::new());
}

/// A request that left and found no answer is told with its class and no
/// status.
#[tokio::test]
async fn a_request_that_found_no_answer_is_told_with_its_class() {
    let page = Scripted::telling(|_| {
        Err(crate::client::page::PageError::Unreachable(
            "the network".into(),
        ))
    });
    let (client, _, keeping) = observed_client(page);
    assert!(client.ask_page(hover_card(), "/").await.is_err());
    let heard = keeping.heard();
    assert!(
        matches!(
            heard[..],
            [Heard::Asked {
                op: Op::HoverCard,
                status: 0,
                body: None,
                error: Some(ErrorClass::Unreachable),
                ..
            }]
        ),
        "{heard:?}"
    );
}

/// An answer whose data is not where its call puts it is told as one that
/// did not decode, under its call's name, with the body to read for its
/// structure.
#[tokio::test]
async fn an_answer_that_does_not_decode_is_told() {
    const BODY: &str = r#"{"data":{"somewhere_else":{}}}"#;
    let page = Scripted::telling(|_| Ok(Told::Answer(page_said(200, BODY))));
    let (client, _, keeping) = observed_client(page);
    let error = client.hover_card(Pk::new(9001)).await.unwrap_err();
    assert!(matches!(error, IgError::Decode(_)), "{error:?}");

    let heard = keeping.heard();
    let undecoded: Vec<&Heard> = heard
        .iter()
        .filter(|heard| matches!(heard, Heard::Undecoded(..)))
        .collect();
    assert_eq!(
        undecoded,
        vec![&Heard::Undecoded(Op::HoverCard, BODY.into())],
        "told once, under its call: {heard:?}"
    );
}

/// A push-back is told as the cooldown it started, and the request as the
/// refusal it was.
#[tokio::test]
async fn a_push_back_is_told_as_cooled() {
    let page = Scripted::telling(|_| {
        Ok(Told::Answer(page_said(
            429,
            r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
        )))
    });
    let (client, _, keeping) = observed_client(page);
    let error = client.hover_card(Pk::new(9001)).await.unwrap_err();
    assert!(matches!(error, IgError::RateLimited), "{error:?}");

    let heard = keeping.heard();
    assert!(
        heard.contains(&Heard::Cooled(
            ErrorClass::RateLimited,
            snob_core::budget::RATE_LIMIT_COOLDOWN
        )),
        "{heard:?}"
    );
    assert!(
        matches!(
            asked(&heard)[..],
            [Heard::Asked {
                status: 429,
                error: Some(ErrorClass::RateLimited),
                ..
            }]
        ),
        "{heard:?}"
    );
}

/// A file off the CDN is told once its download ends, with its status and
/// size, and a failed one as failed; an address refused before it is sent
/// tells nothing.
#[tokio::test]
async fn a_download_is_told_once() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path("/a.jpg"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![7u8; 1000]))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let keeping = Arc::new(Keeping::default());
    let cdn = CdnClient::new(
        UA,
        Url::parse(&server.uri()).unwrap(),
        CancelToken::default(),
    )
    .unwrap()
    .observed_by(Arc::clone(&keeping) as Arc<dyn Observer>);

    let bytes = cdn.download(&format!("{}/a.jpg", server.uri())).await;
    assert_eq!(bytes.unwrap().len(), 1000);
    assert!(
        cdn.download(&format!("{}/b.jpg", server.uri()))
            .await
            .is_err()
    );
    assert!(cdn.download("http://127.0.0.1:9222/json").await.is_err());

    assert_eq!(
        keeping.heard(),
        vec![
            Heard::Fetched {
                status: 200,
                bytes: 1000,
                ok: true,
            },
            Heard::Fetched {
                status: 403,
                bytes: 0,
                ok: false,
            },
        ]
    );
}

/// A wait the budget imposed is told as it is announced.
#[tokio::test]
async fn a_wait_for_the_budget_is_told() {
    struct Owing;
    impl snob_core::budget::RateBudget for Owing {
        fn reserve(&self) -> Result<Duration, snob_core::budget::RateBudgetError> {
            Ok(Duration::from_secs(4))
        }
        fn reserve_write(&self) -> Result<Duration, snob_core::budget::RateBudgetError> {
            self.reserve()
        }
        fn cooldown(
            &self,
        ) -> Result<Option<snob_core::EpochMs>, snob_core::budget::RateBudgetError> {
            Ok(None)
        }
        fn start_cooldown(
            &self,
            _: &str,
            _: Duration,
        ) -> Result<snob_core::EpochMs, snob_core::budget::RateBudgetError> {
            Ok(snob_core::EpochMs::new(0))
        }
    }
    let keeping = Arc::new(Keeping::default());
    let pacer = crate::pace::Pacer::new(Arc::new(Owing))
        .observed_by(Arc::clone(&keeping) as Arc<dyn Observer>)
        .with_sleeps(false);
    pacer.clear_to_send().await.unwrap();
    assert_eq!(keeping.heard(), vec![Heard::Waited(Duration::from_secs(4))]);
}
