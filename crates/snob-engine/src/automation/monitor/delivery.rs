//! Getting a report to a receiver, and managing the webhook outbox.

use crate::store::config::{WatchConfig, WebhookConfig, WebhookFormat};
use crate::store::db::{Store, deliveries, watch::Queued};
use crate::store::secrets::{Kind, SecretStore, Stored};
use anyhow::Result;
use snob_core::{Epoch, Pk};
use snob_ig::pace::CancelToken;
use url::Url;

use super::TickReport;
use super::payload::{event, outgoing, payload};
use super::webhook::{self, Attempt, Given, Planned, WebhookClient};
use crate::session::app::Acting;

/// Where reports go, once the arguments have been checked.
pub struct Delivery {
    pub client: WebhookClient,
    pub heartbeat: bool,
    /// What a report this run queues is made into (`payload::outgoing`).
    pub format: WebhookFormat,
    /// Whether the body will carry `X-Snob-Signature`.
    pub signed: bool,
    /// The address this run posts to, as [`destination_of`] spells it.
    pub destination: String,
    /// Whether a report this run tried was left undelivered, queued or given up
    /// on.
    pub undelivered: std::sync::atomic::AtomicBool,
}

impl Delivery {
    /// Whether a report this run tried is not at its receiver.
    pub fn left_undelivered(&self) -> bool {
        self.undelivered.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Reads the webhook arguments and configuration, emitting any warnings via
/// `host::warn`.
pub fn delivery_from(
    given: &Given,
    configured: Option<&WatchConfig>,
    secrets: &SecretStore,
) -> Result<Option<Delivery>> {
    let (planned, warnings) = webhook::plan(
        given,
        configured.and_then(|c| c.webhook.as_ref()),
        secrets.load_secret(Kind::WatchToken)?,
        secrets.load_secret(Kind::WatchSigningKey)?,
    )?;

    for warning in &warnings {
        crate::foundations::host::warn(warning);
    }
    built(planned)
}

/// Where an automation kept as a file sends: its webhook's address, headers,
/// format and heartbeat, and **never a credential from the keyring**, which
/// was set up for `watch.toml`'s address alone.
pub fn delivery_of(webhook: Option<&snob_core::automation::Webhook>) -> Result<Option<Delivery>> {
    let Some(webhook) = webhook else {
        return Ok(None);
    };
    let file = WebhookConfig {
        url: webhook.url.clone(),
        headers: webhook.headers.clone(),
        heartbeat: webhook.heartbeat,
        format: webhook.format,
    };
    let (planned, warnings) = webhook::plan(
        &Given::default(),
        Some(&file),
        Stored::Nothing,
        Stored::Nothing,
    )?;
    for warning in &warnings {
        crate::foundations::host::warn(warning);
    }
    built(planned)
}

/// Where the webhook `node` of an automation made in the app sends: as
/// [`delivery_of`], with the token and signing key the keyring keeps for that
/// step alone (`SecretStore::load_webhook_secret`).
pub fn delivery_of_step(
    secrets: &SecretStore,
    automation: &str,
    node: u32,
    webhook: &snob_core::automation::Webhook,
) -> Result<Option<Delivery>> {
    use crate::store::secrets::WebhookSecret;
    let file = WebhookConfig {
        url: webhook.url.clone(),
        headers: webhook.headers.clone(),
        heartbeat: webhook.heartbeat,
        format: webhook.format,
    };
    let (planned, warnings) = webhook::plan(
        &Given::default(),
        Some(&file),
        secrets.load_webhook_secret(automation, node, WebhookSecret::Token)?,
        secrets.load_webhook_secret(automation, node, WebhookSecret::SigningKey)?,
    )?;
    for warning in &warnings {
        crate::foundations::host::warn(warning);
    }
    built(planned)
}

/// The client for what `webhook::plan` decided, once `webhook::check` lets it.
fn built(planned: Option<Planned>) -> Result<Option<Delivery>> {
    let Some(planned) = planned else {
        return Ok(None);
    };
    let (heartbeat, format) = (planned.heartbeat, planned.format);
    let webhook = planned.webhook;
    webhook::check(&webhook)?;

    Ok(Some(Delivery {
        destination: destination_of(&webhook.url),
        signed: webhook.key.is_some(),
        client: WebhookClient::new(webhook)?,
        heartbeat,
        format,
        undelivered: std::sync::atomic::AtomicBool::new(false),
    }))
}

/// The address a report is addressed to, as the outbox records it.
///
/// **The whole URL, and deliberately not the origin `plan` compares.**
pub fn destination_of(url: &Url) -> String {
    url.as_str().to_string()
}

/// Commits the report and gets it to the webhook, if there is one.
///
/// The order is the whole of it: the report is queued and the marks retire in
/// **one transaction**, and only then is anything sent.
pub async fn deliver(
    app: &mut Acting,
    tick: &TickReport,
    delivery: Option<&Delivery>,
    describe: impl Fn(&TickReport) -> String,
) -> Result<()> {
    let routes: Vec<Route<'_>> = delivery.map(Route::all).into_iter().collect();
    deliver_routed(app, tick, &routes, describe).await
}

/// An output a report goes to, and what its way there lets through of who
/// came and went: one of an automation's webhooks.
pub struct Route<'a> {
    pub delivery: &'a Delivery,
    pub only: snob_core::automation::Filters,
}

impl<'a> Route<'a> {
    /// Everything the tick found goes to `delivery`.
    pub fn all(delivery: &'a Delivery) -> Self {
        Self {
            delivery,
            only: snob_core::automation::Filters::default(),
        }
    }
}

/// [`deliver`] to each of `routes`, each told what its filters let through:
/// every report queued with the marks in one transaction, then each sent.
pub async fn deliver_routed(
    app: &mut Acting,
    tick: &TickReport,
    routes: &[Route<'_>],
    describe: impl Fn(&TickReport) -> String,
) -> Result<()> {
    let mut made = Vec::new();
    for (at, route) in routes.iter().enumerate() {
        let narrowed;
        let told = if route.only.is_empty() {
            tick
        } else {
            narrowed = tick.narrowed(&route.only);
            &narrowed
        };
        // Silence when nothing happened, unless somebody asked to hear it anyway.
        let news = told.report.has_changes();
        let Some(event) = event_for(news, route.delivery.heartbeat) else {
            continue;
        };
        let run_id = run_id(snob_core::clock::now(), tick.report.account_pk);
        let summary = describe(told);
        // Made once, here, and stored as the string that goes on the wire.
        let body = outgoing(
            route.delivery.format,
            payload(told, &run_id, event),
            &summary,
        );
        let form = deliveries::Form {
            event: event.to_string(),
            content_type: body.content_type.to_string(),
        };
        made.push((at, run_id, body.body, form));
    }

    let queued: Vec<Queued<'_>> = made
        .iter()
        .map(|(at, run_id, body, form)| Queued {
            run_id,
            body,
            destination: routes[*at].delivery.destination.as_str(),
            form: Some(form),
        })
        .collect();
    let ids = super::commit_all(app, tick, &queued)?;

    for (id, (at, run_id, body, form)) in ids.into_iter().zip(&made) {
        send_one(
            app.db(),
            routes[*at].delivery,
            id,
            run_id,
            body,
            Some(form),
            1,
        )
        .await;
    }
    Ok(())
}

/// Sends one queued report and records what came of it.
///
/// `run_id` is what the receiver is told to deduplicate on, and it is **not**
/// the row id.
pub async fn send_one(
    db: &Store,
    delivery: &Delivery,
    id: i64,
    run_id: &str,
    body: &str,
    form: Option<&deliveries::Form>,
    attempt: i64,
) {
    let now = snob_core::clock::now();
    // As it was queued: a row from before the form was kept is snob's JSON.
    let (content_type, event) = match form {
        Some(form) => (form.content_type.as_str(), form.event.as_str()),
        None => (webhook::JSON, event_of(body)),
    };
    let outcome = delivery
        .client
        .post(body, content_type, event, run_id, attempt)
        .await;
    crate::telemetry::record(snob_core::telemetry::Event::Monitor {
        what: match &outcome {
            Attempt::Delivered { .. } => snob_core::telemetry::MonitorEvent::Delivered,
            _ => snob_core::telemetry::MonitorEvent::DeliveryFailed,
        },
        outcome: None,
        attempt: Some(u16::try_from(attempt).unwrap_or(u16::MAX)),
    });

    let recorded = match &outcome {
        Attempt::Delivered { status } => {
            deliveries::delivered(db.conn(), id, *status, now).map(|()| None)
        }
        Attempt::Failed { status, error } => {
            deliveries::failed(db.conn(), id, *status, error, false, now).map(Some)
        }
        Attempt::Refused { error } => {
            deliveries::failed(db.conn(), id, None, error, true, now).map(Some)
        }
    };
    if !matches!(outcome, Attempt::Delivered { .. }) {
        delivery
            .undelivered
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let settled = match recorded {
        Ok(settled) => settled,
        Err(e) => {
            crate::foundations::host::warn(&format!(
                "could not record what happened to the report: {e}"
            ));
            None
        }
    };

    match (&outcome, settled) {
        (Attempt::Delivered { .. }, _) => {}
        (_, Some(deliveries::Outcome::Retrying(at))) => crate::foundations::host::warn(&format!(
            "the report could not be delivered ({}); it is queued, and {}",
            outcome.error(),
            describe_when(at, now)
        )),
        (_, Some(deliveries::Outcome::GaveUp(reason))) => crate::foundations::host::warn(&format!(
            "the report could not be delivered ({}). {} It will not be tried again, and what it \
             said is not reported a second time: the next run compares against what this one \
             already counted.",
            outcome.error(),
            match reason {
                deliveries::GaveUp::Refused => "The request could not be sent at all.",
                deliveries::GaveUp::OutOfAttempts => "Every attempt was refused.",
                deliveries::GaveUp::TooOld => "It is too old to be news now.",
            }
        )),
        (_, None) => crate::foundations::host::warn(&format!(
            "the report could not be delivered ({})",
            outcome.error()
        )),
    }
}

/// Which run tries a queued report again, given when its backoff ends.
fn describe_when(at: Epoch, now: Epoch) -> String {
    if at > now {
        format!(
            "the first run after {} tries it again",
            crate::foundations::sentences::stored_on(at)
        )
    } else {
        "the next run tries it again".to_string()
    }
}

/// Whether this run has anything to say, and what it would be called.
pub fn event_for(news: bool, heartbeat: bool) -> Option<&'static str> {
    (news || heartbeat).then(|| event(news))
}

/// The event name a queued body carries.
pub fn event_of(body: &str) -> &'static str {
    let parsed = serde_json::from_str::<serde_json::Value>(body).ok();
    match parsed.as_ref().and_then(|v| v.get("event")?.as_str()) {
        Some("watch.heartbeat") => "watch.heartbeat",
        _ => "watch.changes",
    }
}

/// Tries whatever is owed from earlier runs.
///
/// **Once per run, after every account**, not once per account.
///
/// **And it stops when the user does.**
pub(crate) async fn drain(
    db: &Store,
    cancel: &CancelToken,
    delivery: &Delivery,
    at_once: bool,
) -> usize {
    let now = snob_core::clock::now();
    let owing = if at_once {
        deliveries::owed_now
    } else {
        deliveries::due
    };
    let owed = match owing(db.conn(), now, DRAIN_LIMIT, &delivery.destination) {
        Ok(owed) => owed,
        Err(e) => {
            crate::foundations::host::warn(&format!(
                "could not read the queue of owed reports: {e}"
            ));
            return 0;
        }
    };

    let mut tried = 0;
    for report in owed {
        if cancel.is_canceled() {
            return tried;
        }
        tried += 1;
        send_one(
            db,
            delivery,
            report.id,
            &report.run_id,
            &report.body,
            report.form.as_ref(),
            report.attempts + 1,
        )
        .await;
    }
    tried
}

/// How many owed reports one run will try before leaving the rest.
const DRAIN_LIMIT: usize = 10;

/// An id for this report, unique enough for a receiver to deduplicate on.
pub fn run_id(now: Epoch, account_pk: Pk) -> String {
    format!(
        "{}-{:08x}",
        now,
        fastrand::u32(..) ^ (account_pk.get() as u32)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::monitor::test_fixtures::{
        app_posting_to, list, post, posts_report, report_with, user,
    };
    use snob_core::model::User;
    use snob_core::secret::Secret;
    use snob_core::watch::{Basis, ListDiff};

    #[test]
    fn the_outbox_records_the_address_not_the_origin() {
        let published = Url::parse("https://n8n.local/webhook/snob").unwrap();
        let test_run = Url::parse("https://n8n.local/webhook-test/snob").unwrap();

        assert_ne!(destination_of(&published), destination_of(&test_run));
        assert_eq!(destination_of(&published), "https://n8n.local/webhook/snob");
        assert_eq!(published.origin(), test_run.origin());
    }

    #[test]
    fn a_quiet_run_says_nothing_unless_a_heartbeat_was_asked_for() {
        let quiet = report_with(None, vec![]).has_changes();
        let moved = report_with(
            Some(list(
                Basis::Compare {
                    before: 1,
                    after: 2,
                },
                ListDiff {
                    gained: vec![user(Pk::new(7), "newcomer")],
                    lost: vec![],
                },
                Some(Epoch::new(1_000)),
            )),
            vec![],
        )
        .has_changes();

        assert_eq!(event_for(quiet, false), None);
        assert_eq!(event_for(quiet, true), Some("watch.heartbeat"));
        assert_eq!(event_for(moved, false), Some("watch.changes"));
        assert_eq!(event_for(moved, true), Some("watch.changes"));
    }

    #[test]
    fn a_run_with_only_new_posts_is_sent_without_a_heartbeat() {
        let mut report = report_with(None, vec![]);
        report.posts = Some(posts_report(vec![post(1, "new")]));
        assert_eq!(
            event_for(report.has_changes(), false),
            Some("watch.changes")
        );
        report.posts = Some(posts_report(Vec::new()));
        assert_eq!(event_for(report.has_changes(), false), None);
    }

    #[test]
    fn two_reports_never_share_an_id() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..1_000 {
            assert!(seen.insert(run_id(Epoch::new(1_700), Pk::new(42))));
        }
        assert_ne!(
            run_id(Epoch::new(1_700), Pk::new(42)),
            run_id(Epoch::new(1_700), Pk::new(43))
        );
    }

    async fn accepting(server: &wiremock::MockServer) {
        wiremock::Mock::given(wiremock::matchers::method("POST"))
            .and(wiremock::matchers::path("/hook"))
            .respond_with(wiremock::ResponseTemplate::new(200))
            .mount(server)
            .await;
    }

    fn owe(app: &Acting, delivery: &Delivery, how_many: usize, at: Epoch) {
        for n in 0..how_many {
            deliveries::enqueue(
                app.db().conn(),
                &format!("run-{n}"),
                Pk::new(42),
                r#"{"schema":1,"event":"watch.changes"}"#,
                at,
                &delivery.destination,
            )
            .unwrap();
        }
    }

    /// Two outputs of one automation: each is told what its own way there
    /// lets through, and nothing at all when that is nothing.
    #[tokio::test]
    async fn each_output_is_told_what_its_own_filters_let_through() {
        use snob_core::automation::{Filters, Only};
        let server = wiremock::MockServer::start().await;
        accepting(&server).await;
        let (mut app, everything) = app_posting_to(&server);
        let verified = crate::automation::monitor::test_fixtures::delivery_to(&server);
        let private = crate::automation::monitor::test_fixtures::delivery_to(&server);
        let flagged = |pk: u64, name: &str, is_verified: bool| User {
            is_verified: Some(is_verified),
            is_private: Some(false),
            ..user(Pk::new(pk), name)
        };
        let tick = TickReport::for_test(
            report_with(
                Some(list(
                    Basis::Compare {
                        before: 1,
                        after: 2,
                    },
                    ListDiff {
                        gained: vec![flagged(7, "checked", true), flagged(8, "plain", false)],
                        lost: vec![],
                    },
                    Some(Epoch::new(1_000)),
                )),
                vec![],
            ),
            1,
            Epoch::new(2_000),
        );
        let routes = [
            Route::all(&everything),
            Route {
                delivery: &verified,
                only: Filters::new([Only::Verified]),
            },
            Route {
                delivery: &private,
                only: Filters::new([Only::Private]),
            },
        ];
        deliver_routed(&mut app, &tick, &routes, |_| String::new())
            .await
            .unwrap();

        let bodies: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|request| String::from_utf8_lossy(&request.body).to_string())
            .collect();
        assert_eq!(bodies.len(), 2, "the private way has nothing to tell");
        assert!(bodies[0].contains("checked") && bodies[0].contains("plain"));
        assert!(bodies[1].contains("checked") && !bodies[1].contains("plain"));
    }

    #[tokio::test]
    async fn a_report_owed_from_an_earlier_run_goes_out_on_a_later_one() {
        let server = wiremock::MockServer::start().await;
        accepting(&server).await;
        let (app, delivery) = app_posting_to(&server);
        let now = snob_core::clock::now();
        owe(&app, &delivery, 2, now);

        drain(app.db(), app.cancel(), &delivery, false).await;

        assert_eq!(server.received_requests().await.unwrap().len(), 2);
        assert_eq!(deliveries::pending(app.db().conn()).unwrap(), 0);
    }

    #[tokio::test]
    async fn one_run_sends_at_most_the_drain_limit() {
        let server = wiremock::MockServer::start().await;
        accepting(&server).await;
        let (app, delivery) = app_posting_to(&server);
        let now = snob_core::clock::now();
        let owed = 25;
        owe(&app, &delivery, owed, now);

        drain(app.db(), app.cancel(), &delivery, false).await;

        let sent = server.received_requests().await.unwrap().len();
        assert!(sent <= 15);
        assert_eq!(deliveries::pending(app.db().conn()).unwrap(), owed - sent);
    }

    #[tokio::test]
    async fn a_request_that_was_never_built_records_no_status() {
        let server = wiremock::MockServer::start().await;
        let (app, _) = app_posting_to(&server);

        let url = Url::parse(&format!("{}/hook", server.uri())).unwrap();
        let delivery = Delivery {
            destination: destination_of(&url),
            signed: false,
            client: WebhookClient::new(webhook::Webhook {
                url,
                headers: vec![("Not a header".into(), "homelab".into())],
                key: None,
                token: None,
            })
            .unwrap(),
            heartbeat: false,
            format: WebhookFormat::Json,
            undelivered: Default::default(),
        };

        let id = deliveries::enqueue(
            app.db().conn(),
            "run-1",
            Pk::new(42),
            "{}",
            snob_core::clock::now(),
            &delivery.destination,
        )
        .unwrap();
        send_one(app.db(), &delivery, id, "run-1", "{}", None, 1).await;

        assert!(server.received_requests().await.unwrap().is_empty());
        let status: Option<i64> = app
            .db()
            .conn()
            .query_row("SELECT last_status FROM watch_deliveries", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(status, None);
    }

    #[tokio::test]
    async fn a_canceled_run_stops_draining_the_queue() {
        let server = wiremock::MockServer::start().await;
        accepting(&server).await;
        let (app, delivery) = app_posting_to(&server);
        let owed = 5;
        owe(&app, &delivery, owed, snob_core::clock::now());

        app.cancel().cancel();
        drain(app.db(), app.cancel(), &delivery, false).await;

        assert_eq!(server.received_requests().await.unwrap().len(), 0);
        assert_eq!(deliveries::pending(app.db().conn()).unwrap(), owed);
    }

    #[test]
    fn the_event_is_read_back_out_of_the_body_it_describes() {
        assert_eq!(
            event_of(r#"{"schema":1,"event":"watch.heartbeat"}"#),
            "watch.heartbeat"
        );
        assert_eq!(
            event_of(r#"{"schema":1,"event":"watch.changes"}"#),
            "watch.changes"
        );
        assert_eq!(event_of(r#"{"event":"something.else"}"#), "watch.changes");
        assert_eq!(event_of("not json at all"), "watch.changes");
    }

    fn configured(url: &str, headers: &[(&str, &str)]) -> WebhookConfig {
        WebhookConfig {
            url: url.to_string(),
            headers: headers
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
            heartbeat: false,
            format: WebhookFormat::Json,
        }
    }

    fn sent_as<'a>(planned: &'a Planned, name: &str) -> Vec<&'a str> {
        let token = planned
            .webhook
            .token
            .as_ref()
            .filter(|_| name.eq_ignore_ascii_case("authorization"))
            .map(|token| token.expose());
        planned
            .webhook
            .headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .chain(token)
            .collect()
    }

    #[test]
    fn the_stored_token_is_planned_apart_from_the_plain_headers() {
        let file = configured("https://n8n.internal/webhook/snob", &[("X-Source", "file")]);

        let (planned, _) = webhook::plan(
            &Given::default(),
            Some(&file),
            Stored::Found(Secret::from("Bearer stored".to_string())),
            Stored::Nothing,
        )
        .unwrap();
        let planned = planned.unwrap();

        assert!(
            planned
                .webhook
                .headers
                .iter()
                .all(|(_, value)| !value.contains("stored"))
        );
        assert_eq!(
            planned.webhook.token.as_ref().map(|token| token.expose()),
            Some("Bearer stored")
        );
    }

    #[test]
    fn a_keyring_that_cannot_be_read_is_said_out_loud() {
        let file = configured("https://n8n.local/webhook/snob", &[]);
        let args = Given::default();

        let (planned, warnings) =
            webhook::plan(&args, Some(&file), Stored::Unreachable, Stored::Unreachable).unwrap();
        let planned = planned.expect("the file names an address");

        assert_eq!(sent_as(&planned, "Authorization"), Vec::<&str>::new());
        assert!(planned.webhook.key.is_none());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("keyring"), "{warnings:?}");

        let (_, quiet) =
            webhook::plan(&args, Some(&file), Stored::Nothing, Stored::Nothing).unwrap();
        assert!(quiet.is_empty(), "{quiet:?}");
    }

    #[test]
    fn an_unreadable_keyring_with_a_key_given_warns_only_about_the_token() {
        let file = configured("https://n8n.local/webhook/snob", &[]);
        let args = Given {
            sign_with: Some("k".repeat(40)),
            ..Default::default()
        };

        let (planned, warnings) =
            webhook::plan(&args, Some(&file), Stored::Unreachable, Stored::Unreachable).unwrap();
        assert!(planned.unwrap().webhook.key.is_some());
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("unauthenticated"), "{warnings:?}");
        assert!(!warnings[0].contains("unsigned"), "{warnings:?}");

        let args = Given {
            sign_with: Some("k".repeat(40)),
            header: vec!["Authorization: Bearer x".into()],
            ..Default::default()
        };
        let (_, quiet) =
            webhook::plan(&args, Some(&file), Stored::Unreachable, Stored::Unreachable).unwrap();
        assert!(quiet.is_empty(), "{quiet:?}");
    }

    #[test]
    fn a_token_stored_for_one_host_is_not_sent_to_another() {
        let file = configured(
            "https://n8n.internal/webhook/snob",
            &[("X-Api-Key", "team")],
        );
        let args = Given {
            webhook: Some("https://bin.example/inspect".into()),
            ..Default::default()
        };

        let (planned, warnings) = webhook::plan(
            &args,
            Some(&file),
            Stored::Found(Secret::from("Bearer stored".to_string())),
            Stored::Nothing,
        )
        .unwrap();
        let planned = planned.expect("there is an address to post to");

        assert_eq!(sent_as(&planned, "Authorization"), Vec::<&str>::new());
        assert_eq!(sent_as(&planned, "X-Api-Key"), Vec::<&str>::new());
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("not sent with it"), "{warnings:?}");
        assert!(warnings[1].contains("stored token"), "{warnings:?}");
    }

    #[test]
    fn a_stored_token_with_nothing_configured_is_not_sent_anywhere_typed() {
        let args = Given {
            webhook: Some("https://bin.example/inspect".into()),
            ..Default::default()
        };

        let (planned, warnings) = webhook::plan(
            &args,
            None,
            Stored::Found(Secret::from("Bearer stored".to_string())),
            Stored::Nothing,
        )
        .unwrap();
        assert!(planned.is_some());
        assert!(warnings.iter().any(|w| w.contains("stored token")));
    }

    #[test]
    fn an_address_that_does_not_parse_is_not_echoed_in_the_failure() {
        let file = configured("hooks.slack.com/services/T0/B0/XXXXsecret", &[]);
        let Err(error) = webhook::plan(
            &Given::default(),
            Some(&file),
            Stored::Nothing,
            Stored::Nothing,
        ) else {
            panic!("an address that does not parse cannot be posted to");
        };
        let said = format!("{error:#}");
        assert!(!said.contains("XXXXsecret"), "{said}");
        assert!(said.contains("watch.toml"), "{said}");

        let args = Given {
            webhook: Some("discord.com/api/webhooks/1/YYYYsecret".into()),
            ..Default::default()
        };
        let Err(error) = webhook::plan(&args, None, Stored::Nothing, Stored::Nothing) else {
            panic!("an address that does not parse cannot be posted to");
        };
        let said = format!("{error:#}");
        assert!(!said.contains("YYYYsecret"), "{said}");
        assert!(said.contains("--webhook"), "{said}");
    }

    #[test]
    fn a_configured_address_that_does_not_parse_matches_nothing() {
        let file = configured("n8n.internal/webhook/snob", &[("X-Api-Key", "team")]);
        let args = Given {
            webhook: Some("https://bin.example/inspect".into()),
            ..Default::default()
        };

        let (planned, _) = webhook::plan(
            &args,
            Some(&file),
            Stored::Found(Secret::from("Bearer stored".to_string())),
            Stored::Found(Secret::from("k".to_string())),
        )
        .unwrap();
        let planned = planned.expect("there is an address to post to");

        assert_eq!(sent_as(&planned, "Authorization"), Vec::<&str>::new());
        assert_eq!(sent_as(&planned, "X-Api-Key"), Vec::<&str>::new());
        assert!(planned.webhook.key.is_none());
    }

    #[test]
    fn a_key_stored_for_one_host_does_not_sign_a_report_to_another() {
        let file = configured("https://n8n.internal/webhook/snob", &[]);
        let args = Given {
            webhook: Some("https://bin.example/inspect".into()),
            ..Default::default()
        };

        let (planned, warnings) = webhook::plan(
            &args,
            Some(&file),
            Stored::Nothing,
            Stored::Found(Secret::from("shared-secret".to_string())),
        )
        .unwrap();
        let planned = planned.expect("there is an address to post to");

        assert!(planned.webhook.key.is_none());
        assert!(warnings.iter().any(|w| w.contains("signing key")));
    }

    #[test]
    fn the_stored_key_signs_a_report_to_the_address_it_was_stored_for() {
        let file = configured("https://n8n.internal/webhook/snob", &[]);
        let args = Given {
            webhook: Some("https://n8n.internal/webhook/other".into()),
            ..Default::default()
        };

        let (planned, warnings) = webhook::plan(
            &args,
            Some(&file),
            Stored::Nothing,
            Stored::Found(Secret::from("shared-secret".to_string())),
        )
        .unwrap();
        assert!(planned.unwrap().webhook.key.is_some());
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn the_configured_address_gets_everything_configured_for_it() {
        let file = configured(
            "https://n8n.internal/webhook/snob",
            &[("X-Api-Key", "team")],
        );

        let (planned, warnings) = webhook::plan(
            &Given::default(),
            Some(&file),
            Stored::Found(Secret::from("Bearer stored".to_string())),
            Stored::Found(Secret::from("shared-secret".to_string())),
        )
        .unwrap();
        let planned = planned.expect("the file names an address");

        assert_eq!(sent_as(&planned, "Authorization"), vec!["Bearer stored"]);
        assert_eq!(sent_as(&planned, "X-Api-Key"), vec!["team"]);
        assert!(planned.webhook.key.is_some());
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn the_stored_token_is_sent_to_the_address_it_was_stored_for() {
        let file = configured("https://n8n.internal/webhook/snob", &[]);
        let args = Given {
            webhook: Some("https://n8n.internal/webhook/other".into()),
            ..Default::default()
        };

        let (planned, warnings) = webhook::plan(
            &args,
            Some(&file),
            Stored::Found(Secret::from("Bearer stored".to_string())),
            Stored::Nothing,
        )
        .unwrap();

        assert_eq!(
            sent_as(&planned.unwrap(), "Authorization"),
            ["Bearer stored"]
        );
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn a_configured_authorization_stops_the_stored_token_being_added() {
        let file = configured(
            "https://n8n.internal/webhook/snob",
            &[("Authorization", "Bearer configured")],
        );

        let (planned, _) = webhook::plan(
            &Given::default(),
            Some(&file),
            Stored::Found(Secret::from("Bearer stored".to_string())),
            Stored::Nothing,
        )
        .unwrap();

        assert_eq!(
            sent_as(&planned.unwrap(), "Authorization"),
            ["Bearer configured"]
        );
    }

    #[test]
    fn an_empty_sign_with_is_refused_rather_than_signing_with_nothing() {
        for given in ["", "   "] {
            let args = Given {
                webhook: Some("https://n8n.internal/hook".into()),
                sign_with: Some(given.to_string()),
                ..Default::default()
            };
            let refused = webhook::plan(&args, None, Stored::Nothing, Stored::Nothing)
                .map(|_| ())
                .unwrap_err();
            assert!(refused.to_string().contains("empty value"), "{refused}");
        }
    }

    #[test]
    fn a_typed_header_comes_after_the_one_from_the_file() {
        let file = configured("https://n8n.internal/hook", &[("X-Source", "file")]);
        let args = Given {
            header: vec!["X-Source: typed".into()],
            ..Default::default()
        };

        let (planned, _) =
            webhook::plan(&args, Some(&file), Stored::Nothing, Stored::Nothing).unwrap();

        assert_eq!(sent_as(&planned.unwrap(), "X-Source"), ["file", "typed"]);
    }

    #[test]
    fn asking_for_a_signature_with_nowhere_to_send_it_is_said_out_loud() {
        let args = Given {
            sign_with: Some("a secret".into()),
            ..Default::default()
        };

        let (planned, warnings) =
            webhook::plan(&args, None, Stored::Nothing, Stored::Nothing).unwrap();

        assert!(planned.is_none());
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("no webhook"), "{warnings:?}");
    }
}
