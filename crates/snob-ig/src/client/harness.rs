use std::sync::Arc;

use snob_core::EpochMs;
use snob_core::budget::{RateBudget, RateBudgetError};
use snob_core::session::{Session, SessionOrigin};
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::IgClient;
use super::page::{AskFuture, Page, PageError, PageRequest, PageResponse};
use crate::graphql;
use crate::model::web::route_answer;
use crate::observe::{Asked, Fetched, Observer};
use crate::pace::Pacer;
use crate::web::{self, AppCalls, Ask, Call, Told};

pub(crate) const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";
pub(crate) const SID: &str = "42%3AAbCdEfGh%3A20";

fn built(base: &str, pacer: Pacer, can_write: bool) -> IgClient {
    let mut session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    if can_write {
        session.csrftoken = Some("TOKEN".into());
    }
    IgClient::new(session, pacer)
        .unwrap()
        .with_base_url(Url::parse(base).unwrap())
}

pub(crate) fn client_with(server: &MockServer, pacer: Pacer) -> IgClient {
    built(&server.uri(), pacer, false)
}

pub(super) async fn client(server: &MockServer) -> IgClient {
    client_with(server, Pacer::unlimited())
}

#[derive(Default)]
pub(super) struct Recording {
    started: std::sync::Mutex<Vec<(String, std::time::Duration)>>,
}

impl Recording {
    pub(super) fn calls(&self) -> Vec<(String, std::time::Duration)> {
        self.started.lock().unwrap().clone()
    }
}

impl snob_core::budget::RateBudget for Recording {
    fn reserve(&self) -> Result<std::time::Duration, RateBudgetError> {
        Ok(std::time::Duration::ZERO)
    }
    fn reserve_write(&self) -> Result<std::time::Duration, RateBudgetError> {
        self.reserve()
    }
    fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
        Ok(None)
    }
    fn start_cooldown(
        &self,
        reason: &str,
        minimum: std::time::Duration,
    ) -> Result<EpochMs, RateBudgetError> {
        self.started
            .lock()
            .unwrap()
            .push((reason.to_string(), minimum));
        Ok(EpochMs::new(0))
    }
}

pub(super) fn watching(base: &str) -> (IgClient, Arc<Recording>) {
    watching_as(base, false)
}

pub(super) fn watching_as(base: &str, can_write: bool) -> (IgClient, Arc<Recording>) {
    let budget = Arc::new(Recording::default());
    let pacer = Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>);
    (built(base, pacer, can_write), budget)
}

pub(super) async fn answering(status: u16, body: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(status).set_body_string(body))
        .mount(&server)
        .await;
    server
}

pub(super) async fn writer(server: &MockServer) -> IgClient {
    built(&server.uri(), Pacer::unlimited(), true)
}

pub(super) const LOGGED_IN_PAGE: &str = r#"<html><script>
    {"define":[["DTSGInitData",[],{"token":"DTSG-TOKEN"},258],
               ["LSD",[],{"token":"LSD-TOKEN"},323],
               ["PolarisViewer",[],{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"},1508]]}
    </script></html>"#;

pub(super) struct Known;

impl graphql::DocIds for Known {
    fn get(&self, name: &str) -> Option<String> {
        Some(match name {
            "usePolarisFollowMutation" => "26508036048874888".into(),
            _ => "27789106940691111".into(),
        })
    }
    fn put(&self, _: &str, _: &str) {}
}

pub(super) async fn instagram_that_takes_a_write(body: &str) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string(LOGGED_IN_PAGE))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_string(body))
        .mount(&server)
        .await;
    server
}

pub(super) const FOLLOWED: &str = r#"{"result":"following","status":"ok"}"#;

type Answering = dyn Fn(&PageRequest) -> Result<PageResponse, PageError> + Send + Sync;
type Telling = dyn Fn(&Call) -> Result<Told, PageError> + Send + Sync;

enum Intents {
    Told(Box<Telling>),
    Building(Box<std::sync::Mutex<AppCalls>>, Option<Vec<String>>),
}

pub(crate) struct Scripted {
    answer: Box<Answering>,
    intents: Intents,
    asked: std::sync::Mutex<Vec<PageRequest>>,
    asks: std::sync::Mutex<Vec<Call>>,
}

impl Scripted {
    pub(crate) fn telling(
        tell: impl Fn(&Call) -> Result<Told, PageError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::made(
            Box::new(|_| Err(PageError::Browser("this page only answers intents".into()))),
            Intents::Told(Box::new(tell)),
        )
    }

    pub(super) fn building(
        answer: impl Fn(&PageRequest) -> Result<PageResponse, PageError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::building_under(None, answer)
    }

    pub(super) fn building_under(
        tray: Option<&[&str]>,
        answer: impl Fn(&PageRequest) -> Result<PageResponse, PageError> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::made(
            Box::new(answer),
            Intents::Building(
                Box::new(std::sync::Mutex::new(web::fixtures::app())),
                tray.map(|ids| ids.iter().map(|id| id.to_string()).collect()),
            ),
        )
    }

    fn made(answer: Box<Answering>, intents: Intents) -> Arc<Self> {
        Arc::new(Self {
            answer,
            intents,
            asked: std::sync::Mutex::new(Vec::new()),
            asks: std::sync::Mutex::new(Vec::new()),
        })
    }

    pub(super) fn app_saw(&self, path: &str, form: &str) {
        if let Intents::Building(app, _) = &self.intents {
            app.lock().unwrap().saw(path, form);
        }
    }

    pub(super) fn asked(&self) -> Vec<PageRequest> {
        self.asked.lock().unwrap().clone()
    }

    pub(crate) fn asks(&self) -> Vec<Call> {
        self.asks.lock().unwrap().clone()
    }

    fn sent(&self, request: PageRequest) -> Result<PageResponse, PageError> {
        let answer = (self.answer)(&request);
        self.asked.lock().unwrap().push(request);
        answer
    }

    fn built(
        &self,
        app: &std::sync::Mutex<AppCalls>,
        tray: &Option<Vec<String>>,
        call: &Call,
    ) -> Result<Told, PageError> {
        let page = page_of_the_session();
        let viewer = page.viewer.clone().expect("the invented page has a viewer");
        match &call.ask {
            Ask::Viewer => Ok(Told::Viewer(viewer)),
            Ask::Tray => Ok(Told::Tray(tray.clone())),
            Ask::Home { .. } => Ok(Told::Home(crate::web::Home::default())),
            Ask::Document { path } => {
                let request = PageRequest {
                    method: super::page::Method::Get,
                    url: format!("{}{path}", call.origin),
                    headers: Vec::new(),
                    referrer: format!("{}{}", call.origin, call.referrer),
                    body: None,
                    navigate: true,
                    cap: call.cap,
                    timeout_ms: call.timeout_ms,
                };
                let mut answer = self.sent(request)?;
                let shown = crate::page_values::PageValues::parse(&answer.body);
                if (200..300).contains(&answer.status)
                    && (shown.signed_out || shown.viewer.is_some())
                {
                    web::viewer_of(&shown, viewer.pk)?;
                }
                answer.body.clear();
                Ok(Told::Document {
                    answer,
                    bundles: Vec::new(),
                })
            }
            ask => {
                let account = viewer.pk;
                let request = {
                    let mut app = app.lock().unwrap();
                    let rest_token = app.rest_token_sent().map(str::to_string);
                    let seen = web::Seen {
                        rest_token: rest_token.as_deref(),
                        ..web::Seen::default()
                    };
                    web::build_call(call, &page, &mut app, account, &seen)?
                };
                let answer = self.sent(request)?;
                Ok(match ask {
                    Ask::Pk { name } => Told::Pk {
                        pk: route_answer(&answer.body, &format!("/{name}/")),
                        answer,
                    },
                    _ => Told::Answer(answer),
                })
            }
        }
    }
}

fn page_of_the_session() -> crate::page_values::PageValues {
    let mut page = web::fixtures::page();
    if let Some(viewer) = page.viewer.as_mut() {
        viewer.pk = snob_core::Pk::new(42);
    }
    page
}

impl Page for Scripted {
    fn ask(&self, call: Call) -> AskFuture<'_> {
        let told = match &self.intents {
            Intents::Told(tell) => tell(&call),
            Intents::Building(app, tray) => self.built(app, tray, &call),
        };
        self.asks.lock().unwrap().push(call);
        Box::pin(async move { told })
    }
}

#[derive(Default)]
pub(crate) struct Counting {
    reads: std::sync::atomic::AtomicU32,
    writes: std::sync::atomic::AtomicU32,
    accounts: std::sync::atomic::AtomicU32,
    cooling: std::sync::atomic::AtomicBool,
    order: std::sync::Mutex<Vec<&'static str>>,
}

impl Counting {
    pub(super) fn order(&self) -> Vec<&'static str> {
        self.order.lock().unwrap().clone()
    }

    pub(super) fn reserved(&self) -> (u32, u32) {
        use std::sync::atomic::Ordering::Relaxed;
        (self.reads.load(Relaxed), self.writes.load(Relaxed))
    }

    pub(super) fn accounts_spent(&self) -> u32 {
        self.accounts.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn cool_down(&self) {
        self.cooling
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl RateBudget for Counting {
    fn reserve(&self) -> Result<std::time::Duration, RateBudgetError> {
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.order.lock().unwrap().push("read");
        Ok(std::time::Duration::ZERO)
    }
    fn reserve_write(&self) -> Result<std::time::Duration, RateBudgetError> {
        self.writes
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.order.lock().unwrap().push("write");
        Ok(std::time::Duration::ZERO)
    }
    fn write_wait(&self) -> Result<std::time::Duration, RateBudgetError> {
        self.order.lock().unwrap().push("write wait");
        Ok(std::time::Duration::ZERO)
    }
    fn spend_accounts(&self, accounts: u32) -> Result<(), RateBudgetError> {
        self.accounts
            .fetch_add(accounts, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
    fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
        let cooling = self.cooling.load(std::sync::atomic::Ordering::Relaxed);
        Ok(cooling.then_some(EpochMs::new(i64::MAX)))
    }
    fn start_cooldown(&self, _: &str, _: std::time::Duration) -> Result<EpochMs, RateBudgetError> {
        self.cool_down();
        Ok(EpochMs::new(i64::MAX))
    }
}

pub(crate) fn spending_client(page: Arc<dyn Page>) -> (IgClient, Arc<Counting>) {
    let budget = Arc::new(Counting::default());
    let pacer = Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>);
    (built(NOWHERE, pacer, false).through(page), budget)
}

pub(super) fn counting_client_of(server: &MockServer) -> (IgClient, Arc<Counting>) {
    let budget = Arc::new(Counting::default());
    let pacer = Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>);
    (built(&server.uri(), pacer, false), budget)
}

pub(super) const NOWHERE: &str = "http://127.0.0.1:9/";

pub(crate) fn page_said(status: u16, body: &str) -> PageResponse {
    PageResponse {
        status,
        body: body.to_string(),
        ..Default::default()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Heard {
    Asked {
        op: snob_core::telemetry::Op,
        via: snob_core::budget::Via,
        status: u16,
        waited: Option<std::time::Duration>,
        bytes: u64,
        page: Option<u16>,
        body: Option<String>,
        error: Option<snob_core::telemetry::ErrorClass>,
    },
    Undecoded(snob_core::telemetry::Op, String),
    Cooled(snob_core::telemetry::ErrorClass, std::time::Duration),
    Waited(std::time::Duration),
    Fetched {
        status: u16,
        bytes: u64,
        ok: bool,
    },
}

#[derive(Default)]
pub(crate) struct Keeping {
    heard: std::sync::Mutex<Vec<Heard>>,
}

impl Keeping {
    pub(crate) fn heard(&self) -> Vec<Heard> {
        self.heard.lock().unwrap().clone()
    }

    fn keep(&self, heard: Heard) {
        self.heard.lock().unwrap().push(heard);
    }
}

impl Observer for Keeping {
    fn asked(&self, asked: &Asked<'_>) {
        self.keep(Heard::Asked {
            op: asked.op,
            via: asked.via,
            status: asked.status,
            waited: asked.waited,
            bytes: asked.bytes,
            page: asked.page,
            body: asked.body.map(str::to_string),
            error: asked.error.map(crate::error::IgError::class),
        });
    }

    fn undecoded(&self, op: snob_core::telemetry::Op, body: &str) {
        self.keep(Heard::Undecoded(op, body.to_string()));
    }

    fn cooled(&self, cause: &crate::error::IgError, for_how_long: std::time::Duration) {
        self.keep(Heard::Cooled(cause.class(), for_how_long));
    }

    fn waited(&self, owed: std::time::Duration) {
        self.keep(Heard::Waited(owed));
    }

    fn fetched(&self, fetched: &Fetched) {
        self.keep(Heard::Fetched {
            status: fetched.status,
            bytes: fetched.bytes,
            ok: fetched.ok,
        });
    }
}

pub(crate) fn observed_client(page: Arc<dyn Page>) -> (IgClient, Arc<Counting>, Arc<Keeping>) {
    let budget = Arc::new(Counting::default());
    let keeping = Arc::new(Keeping::default());
    let pacer = Pacer::new(Arc::clone(&budget) as Arc<dyn RateBudget>)
        .observed_by(Arc::clone(&keeping) as Arc<dyn Observer>);
    (built(NOWHERE, pacer, false).through(page), budget, keeping)
}
