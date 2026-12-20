mod ask;
mod cdn;
mod headers;
mod home;
mod looked;
mod media;
pub mod page;
mod posts;
mod read;
mod reels;
mod transport;
mod write;

#[cfg(test)]
pub(crate) mod harness;
#[cfg(test)]
mod observed;

pub use self::cdn::CdnClient;
pub use self::home::{HOME_FRESH, HomePage, HomePart};
pub use self::posts::{PostsPage, ProfileTab};
pub use self::read::Direction;
pub use self::write::ReelDocument;

use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::de::DeserializeOwned;
use snob_core::budget::Via;
use snob_core::session::Session;
use snob_core::telemetry::Op;
use url::Url;

use crate::BASE_URL;
use crate::client_hints::ClientHints;
use crate::error::{IgError, classify, refused};
use crate::observe::Asked;
use crate::pace::{Pace, Pacer};

use self::transport::{Answer, api_policy, build_client, same_origin};

pub struct IgClient {
    api: reqwest::Client,
    cdn: OnceLock<CdnClient>,
    base: Url,
    session: Session,
    pacer: Pacer,
    hints: ClientHints,
    claim: Mutex<String>,
    page: Option<std::sync::Arc<dyn page::Page>>,
    web_session: String,
    held_tray: Mutex<Option<ask::HeldTray>>,
    statuses_unbuilt: AtomicBool,
}

const INITIAL_CLAIM: &str = "0";

fn is_instagram(url: &Url) -> bool {
    static LIVE: std::sync::LazyLock<Url> =
        std::sync::LazyLock::new(|| Url::parse(BASE_URL).expect("BASE_URL parses"));
    same_origin(url, &LIVE)
}

#[cfg(feature = "testing")]
static SANDBOX_BASE: std::sync::OnceLock<Url> = std::sync::OnceLock::new();

#[cfg(feature = "testing")]
pub fn point_every_client_at(base: Url) -> Result<(), Url> {
    SANDBOX_BASE.set(base)
}

pub fn site() -> Url {
    #[cfg(feature = "testing")]
    if let Some(base) = SANDBOX_BASE.get() {
        return base.clone();
    }
    Url::parse(BASE_URL).expect("BASE_URL parses")
}

impl IgClient {
    pub fn new(session: Session, pacer: Pacer) -> Result<Self, IgError> {
        #[cfg(feature = "testing")]
        if let Some(base) = SANDBOX_BASE.get() {
            return Self::pointed_at(session, pacer, base.clone());
        }
        Self::pointed_at(session, pacer, Url::parse(BASE_URL)?)
    }

    fn pointed_at(session: Session, pacer: Pacer, base: Url) -> Result<Self, IgError> {
        let live = is_instagram(&base);
        let page = if live || page::used_off_instagram() {
            page::page_for(&session)
        } else {
            None
        };
        Ok(Self {
            page,
            web_session: headers::new_web_session(),
            hints: ClientHints::from_user_agent(&session.user_agent),
            api: build_client(&session.user_agent, api_policy())?,
            cdn: OnceLock::new(),
            base,
            session,
            pacer: pacer.with_sleeps(live),
            claim: Mutex::new(INITIAL_CLAIM.to_string()),
            held_tray: Mutex::new(None),
            statuses_unbuilt: AtomicBool::new(false),
        })
    }

    pub(in crate::client) fn cdn(&self) -> Result<&CdnClient, IgError> {
        if let Some(cdn) = self.cdn.get() {
            return Ok(cdn);
        }
        let mut built = CdnClient::new(
            &self.session.user_agent,
            self.base.clone(),
            self.pacer.cancel_token().clone(),
        )?;
        if let Some(observer) = self.pacer.observer() {
            built = built.observed_by(observer.clone());
        }
        Ok(self.cdn.get_or_init(|| built))
    }

    pub(in crate::client) fn classify_and_record(&self, status: u16, body: &str) -> IgError {
        self.record(classify(status, body))
    }

    pub(in crate::client) fn record(&self, error: IgError) -> IgError {
        if let Some((reason, minimum)) = crate::error::cooldown_for(&error) {
            if let Err(e) = self.pacer.start_cooldown(reason, minimum) {
                tracing::warn!(error = %e, "could not record the cooldown");
            }
            if let Some(observer) = self.pacer.observer() {
                observer.cooled(&error, minimum);
            }
        }
        error
    }

    pub(in crate::client) fn tell(&self, asked: Asked<'_>) {
        let Some(observer) = self.pacer.observer() else {
            return;
        };
        let refusal = match (asked.error, asked.body) {
            (None, Some(body)) if refused(asked.status, body) => Some(classify(asked.status, body)),
            _ => None,
        };
        observer.asked(&Asked {
            page: self.pacer.page(),
            error: asked.error.or(refusal.as_ref()),
            ..asked
        });
    }

    pub(in crate::client) fn tell_unanswered(&self, op: Op, via: Via, error: &IgError) {
        if matches!(
            error,
            IgError::Network(_) | IgError::Unreachable(_) | IgError::Browser(_)
        ) {
            self.tell(Asked {
                error: Some(error),
                ..Asked::of(op, via, 0)
            });
        }
    }

    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    #[must_use]
    pub fn with_base_url(self, base: Url) -> Self {
        Self::pointed_at(self.session, self.pacer, base)
            .expect("rebuilding a client that already exists cannot fail")
    }

    #[cfg(test)]
    pub(crate) fn through(mut self, page: std::sync::Arc<dyn page::Page>) -> Self {
        self.page = Some(page::allowlisted(page));
        self
    }

    #[cfg(feature = "testing")]
    #[doc(hidden)]
    #[must_use]
    pub fn with_page(mut self, page: std::sync::Arc<dyn page::Page>) -> Self {
        self.page = Some(page::allowlisted(page));
        self
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn has_page(&self) -> bool {
        self.page.is_some()
    }

    pub fn can_write(&self) -> bool {
        self.page.is_some() || self.session.csrftoken.is_some()
    }

    pub fn pacer(&self) -> &Pacer {
        &self.pacer
    }

    pub fn is_live(&self) -> bool {
        is_instagram(&self.base)
    }

    pub async fn step_between(&self, pace: &Pace) -> bool {
        if !self.is_live() {
            return false;
        }
        let step = self
            .pacer
            .slowed(pace, pace.step(), snob_core::clock::now_ms())
            .await;
        self.pacer.cancel_token().sleep_or_cancel(step).await
    }

    pub async fn dwell_before_a_list(&self, pace: &Pace) -> bool {
        if !self.is_live() {
            return false;
        }
        let dwell = self
            .pacer
            .slowed(pace, pace.dwell(), snob_core::clock::now_ms())
            .await;
        self.pacer.cancel_token().sleep_or_cancel(dwell).await
    }

    pub(in crate::client) async fn timed(
        &self,
        operation: String,
        status: u16,
        waited: Option<Duration>,
        load: Option<String>,
        via: snob_core::budget::Via,
    ) {
        let Some(waited) = waited.filter(|_| status != 0) else {
            return;
        };
        self.pacer
            .answered(snob_core::budget::AnswerTime {
                at: snob_core::clock::now_ms(),
                operation,
                status,
                waited,
                load,
                via,
            })
            .await;
    }

    pub(in crate::client) async fn charge_accounts(&self, accounts: usize) {
        let accounts = u32::try_from(accounts).unwrap_or(u32::MAX);
        if let Err(e) = self.pacer.spend_accounts(accounts).await {
            tracing::warn!(error = %e, "could not record the accounts a read carried");
        }
    }

    pub async fn rest_before_a_page(
        &self,
        pace: &Pace,
        tell: impl FnOnce(Duration),
    ) -> Result<bool, IgError> {
        let Some((until, left)) = self
            .pacer
            .rest_owed(pace, snob_core::clock::now_ms())
            .await?
        else {
            return Ok(false);
        };
        tell(left);
        if self.is_live() && self.pacer.cancel_token().sleep_or_cancel(left).await {
            return Ok(true);
        }
        self.pacer.rested(until).await?;
        Ok(false)
    }

    pub(in crate::client) fn decode<T: DeserializeOwned>(
        &self,
        answer: &Answer,
    ) -> Result<T, IgError> {
        let body = answer.body.as_str();
        if refused(answer.status, body) {
            return Err(self.refuse(answer));
        }

        serde_json::from_str(body).map_err(|e| {
            self.tell_undecoded(answer);
            IgError::Decode(format!(
                "{e} - response: {}",
                crate::error::body_excerpt(body)
            ))
        })
    }

    fn tell_undecoded(&self, answer: &Answer) {
        if let Some(observer) = self.pacer.observer() {
            observer.undecoded(answer.op, &answer.body);
        }
    }

    pub(in crate::client) fn decode_query<T: DeserializeOwned>(
        &self,
        answer: &Answer,
        root: &str,
    ) -> Result<T, IgError> {
        self.decode(answer)
            .and_then(|decoded| match under_another_field(&answer.body, root) {
                Some(fields) => {
                    self.tell_undecoded(answer);
                    Err(IgError::Decode(format!(
                        "the answer's data is under {fields:?}, not {root:?}"
                    )))
                }
                None => Ok(decoded),
            })
            .inspect_err(|error| {
                if matches!(error, IgError::Decode(_)) {
                    note_undecoded(answer);
                }
            })
    }

    pub(in crate::client) fn refuse(&self, answer: &Answer) -> IgError {
        let error = self.classify_and_record(answer.status, &answer.body);
        self.note_push_back(answer, &error);
        error
    }

    pub(in crate::client) fn note_push_back(&self, answer: &Answer, error: &IgError) {
        let endpoint = answer.endpoint.as_str();
        let status = answer.status;
        let retry_after = answer.retry_after.as_deref().unwrap_or("<absent>");
        let load = answer.load.as_deref().unwrap_or("<absent>");
        let served = answer.served.as_deref().unwrap_or("<absent>");
        let body = crate::error::body_excerpt(&answer.body);
        if crate::error::cooldown_for(error).is_some() {
            let before = answered_before(&self.pacer.latest_answers());
            tracing::warn!(endpoint, status, retry_after, load, served, %before, %body, "Instagram pushed back");
        } else {
            tracing::debug!(endpoint, status, retry_after, load, served, %body, "Instagram refused");
        }
    }
}

fn answered_before(answers: &[snob_core::budget::AnswerTime]) -> String {
    if answers.is_empty() {
        return "<none timed>".to_string();
    }
    answers
        .iter()
        .map(|a| format!("{} {} {}ms", a.operation, a.status, a.waited.as_millis()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn under_another_field(body: &str, root: &str) -> Option<Vec<String>> {
    let answer: serde_json::Value = serde_json::from_str(body).ok()?;
    let data = answer.get("data")?.as_object()?;
    (!data.contains_key(root)).then(|| data.keys().cloned().collect())
}

fn note_undecoded(answer: &Answer) {
    let endpoint = answer.endpoint.as_str();
    let served = answer.served.as_deref().unwrap_or("<absent>");
    let guarded = answer.body.starts_with("for (;;);");
    let json = answer
        .body
        .strip_prefix("for (;;);")
        .unwrap_or(&answer.body);
    let data: Option<Vec<String>> = serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|answer| Some(answer.get("data")?.as_object()?.keys().cloned().collect()));
    tracing::debug!(
        endpoint,
        served,
        guarded,
        ?data,
        "a query's answer did not decode"
    );
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::client::harness::{answering, client, watching};

    #[test]
    fn a_push_back_says_the_answers_before_it() {
        let answer = |status, ms| snob_core::budget::AnswerTime {
            at: snob_core::EpochMs::new(0),
            operation: "followers".to_string(),
            status,
            waited: Duration::from_millis(ms),
            load: None,
            via: snob_core::budget::Via::Browser,
        };
        assert_eq!(answered_before(&[]), "<none timed>");
        assert_eq!(
            answered_before(&[answer(200, 420), answer(429, 2_300)]),
            "followers 200 420ms, followers 429 2300ms"
        );
    }

    #[tokio::test]
    async fn every_push_back_puts_the_account_in_cooldown() {
        use crate::error::cooldown_for;

        let cases = [
            (429, "", IgError::RateLimited),
            (
                400,
                r#"{"message":"","spam":true,"status":"fail"}"#,
                IgError::RateLimited,
            ),
            (
                400,
                r#"{"message":"feedback_required","status":"fail"}"#,
                IgError::FeedbackRequired,
            ),
            (
                400,
                r#"{"message":"challenge_required","status":"fail"}"#,
                IgError::Challenge { url: None },
            ),
        ];

        for (status, body, expected) in cases {
            let server = answering(status, body).await;
            let (client, budget) = watching(&server.uri());
            client.validate().await.unwrap_err();

            let (reason, minimum) = cooldown_for(&expected).expect("this cause earns a cooldown");
            assert_eq!(
                budget.calls(),
                vec![(reason.to_string(), minimum)],
                "status {status} with body {body:?} should record one cooldown"
            );
        }
    }

    #[tokio::test]
    async fn a_dead_session_records_nothing() {
        let server = answering(403, r#"{"message":"login_required","status":"fail"}"#).await;
        let (client, budget) = watching(&server.uri());

        let error = client.validate().await.unwrap_err();
        assert!(matches!(error, IgError::SessionExpired));
        assert!(budget.calls().is_empty());
    }

    #[test]
    fn an_answer_is_under_another_field_only_when_data_lacks_the_root() {
        let root = "user";
        assert_eq!(under_another_field(r#"{"data":{"user":null}}"#, root), None);
        assert_eq!(
            under_another_field(r#"{"data":{"user":{},"viewer":{}}}"#, root),
            None
        );
        assert_eq!(under_another_field(r#"{"data":null}"#, root), None);
        assert_eq!(under_another_field(r#"{"errors":[]}"#, root), None);
        assert_eq!(
            under_another_field(r#"{"data":{"xig_user":{"pk":"1"},"viewer":{}}}"#, root),
            Some(vec!["viewer".to_string(), "xig_user".to_string()])
        );
        assert_eq!(
            under_another_field(r#"{"data":{}}"#, root),
            Some(Vec::new())
        );
    }

    #[tokio::test]
    async fn a_body_that_will_not_parse_is_excerpted_like_every_other_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/following/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!(
                "<html><body>{esc}[2K{esc}[A Sign in to the network</body></html>",
                esc = '\x1b'
            )))
            .mount(&server)
            .await;

        let error = client(&server)
            .await
            .validate()
            .await
            .expect_err("that is not the API's JSON");
        assert!(matches!(error, IgError::Decode(_)), "{error:?}");
        let message = error.to_string();

        assert!(!message.contains('\x1b'), "{message:?}");
        assert!(message.contains("an HTML page"), "{message}");
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_client_pointed_at_instagram_sleeps_for_the_budget() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicU32, Ordering};

        use snob_core::EpochMs;
        use snob_core::budget::{RateBudget, RateBudgetError};
        use snob_core::session::{Session, SessionOrigin};

        use crate::client::harness::{SID, UA};

        #[derive(Default)]
        struct OwedBudget {
            charged: AtomicU32,
        }

        impl RateBudget for OwedBudget {
            fn reserve(&self) -> Result<Duration, RateBudgetError> {
                self.charged.fetch_add(1, Ordering::Relaxed);
                Ok(Duration::from_secs(30))
            }
            fn reserve_write(&self) -> Result<Duration, RateBudgetError> {
                self.reserve()
            }
            fn read_wait(&self) -> Result<Duration, RateBudgetError> {
                Ok(Duration::from_secs(30))
            }
            fn write_wait(&self) -> Result<Duration, RateBudgetError> {
                Ok(Duration::from_secs(30))
            }
            fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
                Ok(None)
            }
            fn start_cooldown(
                &self,
                _reason: &str,
                _minimum: Duration,
            ) -> Result<EpochMs, RateBudgetError> {
                Ok(EpochMs::new(0))
            }
        }

        let announced = Arc::new(AtomicU32::new(0));
        let budget = Arc::new(OwedBudget::default());
        let pacer = {
            let announced = Arc::clone(&announced);
            Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>).announcing(Arc::new(move |_| {
                announced.fetch_add(1, Ordering::Relaxed);
            }))
        };
        let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();

        let live = IgClient::new(session.clone(), pacer).unwrap();
        assert!(live.is_live());

        let cleared =
            tokio::time::timeout(Duration::from_millis(50), live.pacer().clear_to_send()).await;
        assert!(cleared.is_err(), "live clear_to_send should sleep on owed");
        let paid =
            tokio::time::timeout(Duration::from_millis(50), live.pacer().pay_for_sent()).await;
        assert!(paid.is_err(), "live pay_for_sent should sleep on owed");
        let rested =
            tokio::time::timeout(Duration::from_millis(50), live.pacer().rested_for_a_write())
                .await;
        assert!(
            rested.is_err(),
            "live rested_for_a_write should sleep on owed"
        );
        assert_eq!(budget.charged.load(Ordering::Relaxed), 2);
        assert_eq!(live.pacer().spent(), 2);
        assert_eq!(announced.load(Ordering::Relaxed), 3);

        let local = live.with_base_url(Url::parse("http://127.0.0.1:1").unwrap());
        assert!(!local.is_live());

        for check in [
            local.pacer().clear_to_send().await,
            local.pacer().pay_for_sent().await,
            local.pacer().clear_to_send_write().await,
            local.pacer().rested_for_a_write().await,
        ] {
            assert!(check.is_ok(), "{check:?}");
        }
        assert_eq!(budget.charged.load(Ordering::Relaxed), 5);
        assert_eq!(local.pacer().spent(), 5);
        assert_eq!(announced.load(Ordering::Relaxed), 7);

        let local_limited = |limit| {
            let pacer = Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>)
                .waiting_at_most(Some(Duration::from_secs(limit)));
            IgClient::new(session.clone(), pacer)
                .unwrap()
                .with_base_url(Url::parse("http://127.0.0.1:1").unwrap())
        };
        assert!(matches!(
            local_limited(5).pacer().clear_to_send().await,
            Err(IgError::WaitTooLong { .. })
        ));
        assert!(matches!(
            local_limited(5).pacer().rested_for_a_write().await,
            Err(IgError::WaitTooLong { .. })
        ));
        assert_eq!(budget.charged.load(Ordering::Relaxed), 5);
        assert!(local_limited(5).pacer().pay_for_sent().await.is_ok());
        assert_eq!(budget.charged.load(Ordering::Relaxed), 6);
    }

    #[test]
    fn plain_http_to_instagram_is_refused_unless_chosen() {
        use snob_core::session::{Session, SessionOrigin};

        use crate::client::harness::{SID, UA};

        let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
        let live = IgClient::new(session, Pacer::unlimited()).unwrap();
        assert!(live.is_live() && !live.has_page());
        if page::plain_http_chosen() {
            assert!(live.plain_http_allowed().is_ok());
        } else {
            assert!(matches!(live.plain_http_allowed(), Err(IgError::NoBrowser)));
        }
        let local = live.with_base_url(Url::parse("http://127.0.0.1:1").unwrap());
        assert!(local.plain_http_allowed().is_ok());
    }
}
