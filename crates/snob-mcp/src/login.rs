use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rmcp::RoleServer;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ElicitRequest, ElicitRequestParams, ElicitationAction,
    ElicitationSchema, EnumSchema, InputRequest, InputRequiredResult,
};
use rmcp::service::RequestContext;
use rmcp::service::ServiceError;
use serde_json::{Value, json};
use snob_core::doc::mcp::AgentKind;
use snob_engine::accounts::relay::{Door, Relay};
use snob_engine::api::accounts::sign_in::{Place, Says, Told};
use snob_engine::api::{Call, CancelToken, Engine};
use tokio::sync::{mpsc, watch};

use crate::{Running, Server, answer, can_show_a_form, front, refusal, result, stateless, tools};

pub const TOOL: &str = "snob_login";

pub const DEFAULT_WAIT: u64 = 20;

pub const MOST_WAIT: u64 = 120;

const KEPT: Duration = snob_engine::accounts::login::LOGIN_TIMEOUT;

const OPEN_WITHIN: Duration = Duration::from_secs(100);

pub const PATH: &str = "/login/";

const OPEN: &str = "open";

const WHERE: &str = "where";

const CHOSEN: &str = "snob-where=";

const NOWHERE: &str = "no window can open on the computer snob runs on (it has no display), and \
                       this client cannot be handed a link for the person to sign in at (it \
                       declares no URL-mode elicitation, or the server was started with no \
                       --public-url). They sign in on the computer snob runs on instead: \
                       \"snob login\" in a terminal there, \"snob login --remote\" over SSH, or \
                       in the snob app. Never ask them for a password, a code or a session id.";

const NEITHER: &str = "the person chose neither snob's window nor a link, so no sign-in was \
                       started and nothing was stored";

const TURNED_DOWN: &str = "the person did not open the link, so the sign-in was stopped and \
                           nothing was stored";

#[derive(Default)]
pub struct Desk {
    state: Mutex<State>,
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    UnderWay(Arc<UnderWay>),
    Ended {
        at: Instant,
        failed: bool,
        body: Value,
    },
}

pub struct UnderWay {
    place: Place,
    said: Arc<Said>,
    ended: watch::Sender<bool>,
    cancel: CancelToken,
    shown: AtomicBool,
    given_up: AtomicBool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relayed {
    pub door: Door,
    pub path: String,
}

pub struct Said {
    client: Option<String>,
    agent: Option<AgentKind>,
    relayed: watch::Sender<Option<Relayed>>,
}

impl Told for Said {
    fn relayed(&self, relay: &Relay) {
        match relay.door() {
            Ok(door) => {
                self.relayed.send_replace(Some(Relayed {
                    door,
                    path: relay.link_path().to_string(),
                }));
            }
            Err(e) => tracing::debug!(error = %e, "the relay of a sign-in has no address"),
        }
    }

    fn client(&self) -> Option<String> {
        self.client.clone()
    }

    fn agent(&self) -> Option<AgentKind> {
        self.agent
    }
}

impl Desk {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn under_way(&self) -> Option<Arc<UnderWay>> {
        match &*self.state() {
            State::UnderWay(under) => Some(Arc::clone(under)),
            State::Idle | State::Ended { .. } => None,
        }
    }

    fn begin(&self, place: Place, said: Arc<Said>, cancel: CancelToken) -> (Arc<UnderWay>, bool) {
        let mut state = self.state();
        if let State::UnderWay(under) = &*state {
            return (Arc::clone(under), false);
        }
        let under = Arc::new(UnderWay {
            place,
            said,
            ended: watch::Sender::new(false),
            cancel,
            shown: AtomicBool::new(false),
            given_up: AtomicBool::new(false),
        });
        *state = State::UnderWay(Arc::clone(&under));
        (under, true)
    }

    fn end(&self, under: &Arc<UnderWay>, told: answer::Answer) {
        let mut state = self.state();
        if matches!(&*state, State::UnderWay(current) if Arc::ptr_eq(current, under)) {
            *state = if under.given_up.load(Ordering::SeqCst) {
                State::Idle
            } else {
                State::Ended {
                    at: Instant::now(),
                    failed: told.failed,
                    body: told.body,
                }
            };
        }
        drop(state);
        under.ended.send_replace(true);
    }

    fn take_ended(&self) -> Option<answer::Answer> {
        let mut state = self.state();
        match std::mem::take(&mut *state) {
            State::Ended { at, failed, body } if at.elapsed() < KEPT => Some(answer::Answer {
                failed,
                body,
                whole: None,
                pictures: Vec::new(),
            }),
            State::Ended { .. } | State::Idle => None,
            under @ State::UnderWay(_) => {
                *state = under;
                None
            }
        }
    }

    fn give_up(&self, under: &UnderWay) {
        under.given_up.store(true, Ordering::SeqCst);
        under.cancel.cancel();
    }

    pub fn stop(&self) {
        if let Some(under) = self.under_way() {
            self.give_up(&under);
        }
    }

    #[cfg(any(test, feature = "http"))]
    pub fn relayed(&self) -> Option<Relayed> {
        self.under_way()
            .and_then(|under| under.said.relayed.borrow().clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seat {
    At(Place),
    Choose,
    Nowhere,
}

fn seat_of(from_elsewhere: bool, window: bool, links: bool, forms: bool) -> Seat {
    if !from_elsewhere {
        return Seat::At(Place::Window);
    }
    match (window, links) {
        (true, true) if forms => Seat::Choose,
        (true, _) => Seat::At(Place::Window),
        (false, true) => Seat::At(Place::Link),
        (false, false) => Seat::Nowhere,
    }
}

pub(crate) struct Seated {
    pub place: Place,
    pub said: Arc<Said>,
    pub asks: bool,
    pub carried: bool,
}

fn choice() -> Result<ElicitRequestParams, String> {
    let places = EnumSchema::builder(vec!["window".into(), "link".into()])
        .enum_titles(vec![
            "In snob's window, on the computer snob runs on".into(),
            "Through a link shown here".into(),
        ])?
        .with_default("window")?
        .title("Where you sign in")
        .build();
    let requested_schema = ElicitationSchema::builder()
        .required_enum_schema(WHERE, places)
        .build()
        .map_err(str::to_string)?;
    Ok(ElicitRequestParams::FormElicitationParams {
        meta: None,
        message: "Sign in to Instagram for snob. In snob's own window, on the computer snob runs \
                  on, nothing you type leaves that computer but for Instagram. Choose the link \
                  only if you are away from it: what you type there, your password and codes \
                  included, passes through the tunnel this server is reached by, whose provider \
                  may be able to read it."
            .to_string(),
        requested_schema,
    })
}

fn chosen_in(content: Option<&Value>) -> Place {
    match content
        .and_then(|content| content.get(WHERE))
        .and_then(Value::as_str)
    {
        Some("link") => Place::Link,
        _ => Place::Window,
    }
}

pub(crate) fn chosen_earlier(
    request: &CallToolRequestParams,
) -> Option<(Place, CallToolRequestParams)> {
    let (place, rest) = request
        .request_state
        .as_deref()?
        .strip_prefix(CHOSEN)?
        .split_once(';')?;
    let place = match place {
        "window" => Place::Window,
        "link" => Place::Link,
        _ => return None,
    };
    let mut request = request.clone();
    request.request_state = (!rest.is_empty()).then(|| rest.to_string());
    Some((place, request))
}

pub(crate) fn carrying(mut asking: InputRequiredResult, place: Place) -> InputRequiredResult {
    let place = match place {
        Place::Window => "window",
        Place::Link => "link",
    };
    let rest = asking.request_state.take().unwrap_or_default();
    asking.request_state = Some(format!("{CHOSEN}{place};{rest}"));
    asking
}

fn from_elsewhere(context: &RequestContext<RoleServer>) -> bool {
    #[cfg(feature = "http")]
    {
        context
            .extensions
            .get::<::http::request::Parts>()
            .and_then(|parts| parts.headers.get(::http::header::HOST))
            .and_then(|host| host.to_str().ok())
            .is_some_and(|host| !is_loopback(host))
    }
    #[cfg(not(feature = "http"))]
    {
        let _ = context;
        false
    }
}

#[cfg_attr(not(feature = "http"), allow(dead_code))]
fn is_loopback(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1"
}

pub(crate) fn waiting(place: Place) -> answer::Answer {
    let (place, text) = match place {
        Place::Window => (
            "window",
            "A window of snob's own browser is open on the computer snob runs on, at \
             Instagram's login page, for the person to sign in. Tell them so; never ask for \
             their password, a code or a session id. Call snob_login again to wait for them: \
             snob gives up after 10 minutes.",
        ),
        Place::Link => (
            "link",
            "The person's client showed them a link to the page where they sign in to \
             Instagram, in snob's own browser. Never ask for their password, a code or a \
             session id. Call snob_login again to wait for them: snob gives up after 10 \
             minutes.",
        ),
    };
    answer::Answer {
        failed: false,
        body: json!({ "status": "waiting", "where": place, "text": text }),
        whole: None,
        pictures: Vec::new(),
    }
}

pub fn waiting_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "status": { "const": "waiting" },
            "where": { "type": "string", "enum": ["window", "link"] },
            "text": { "type": "string" }
        },
        "required": ["status", "where", "text"]
    })
}

fn link(url: String) -> ElicitRequestParams {
    static ASKED: AtomicU64 = AtomicU64::new(0);
    ElicitRequestParams::UrlElicitationParams {
        meta: None,
        message: "Sign in to Instagram for snob. The page shows snob's own browser on the \
                  computer snob runs on: what you type goes to Instagram from there, and the \
                  assistant never sees it. It passes through the tunnel this server is reached \
                  by, whose provider may be able to read it. The link opens once."
            .to_string(),
        url,
        elicitation_id: format!(
            "snob-login-{}-{}",
            std::process::id(),
            ASKED.fetch_add(1, Ordering::SeqCst)
        ),
    }
}

enum Next {
    Ended,
    Link(Relayed),
    Waited,
}

pub(crate) struct Start {
    pub case: Box<dyn tools::case::Case>,
    pub engine: Engine,
    pub call: Call,
    pub front: front::McpFront,
    pub rx: mpsc::UnboundedReceiver<front::ProgressUpdate>,
    pub running: Running,
    pub place: Place,
    pub said: Arc<Said>,
    pub wait: Duration,
}

impl Server {
    pub(crate) fn sign_in_seat(
        &self,
        earlier: Option<Place>,
        context: &RequestContext<RoleServer>,
    ) -> Result<Seated, Box<CallToolResponse>> {
        let elicitation = context
            .client_capabilities()
            .and_then(|capabilities| capabilities.elicitation);
        let seat = seat_of(
            from_elsewhere(context),
            snob_engine::api::accounts::sign_in::window_opens(),
            self.public.is_some()
                && elicitation
                    .as_ref()
                    .is_some_and(|elicitation| elicitation.url.is_some()),
            elicitation.as_ref().is_some_and(can_show_a_form),
        );
        let (place, asks, carried) = match seat {
            Seat::At(place) => (place, false, false),
            Seat::Nowhere => {
                return Err(Box::new(refusal("no_place_to_sign_in", NOWHERE).into()));
            }
            Seat::Choose => match earlier {
                Some(place) => (place, false, true),
                None => (Place::Window, true, false),
            },
        };
        let client = context
            .client_info()
            .and_then(|info| tools::client_label(&info.name, &info.version));
        let said = Arc::new(Said {
            client,
            agent: crate::agent_of(context),
            relayed: watch::Sender::new(None),
        });
        Ok(Seated {
            place,
            said,
            asks,
            carried,
        })
    }

    pub(crate) async fn ask_where(
        &self,
        request: &CallToolRequestParams,
        context: &RequestContext<RoleServer>,
    ) -> Result<(Place, bool), Box<CallToolResponse>> {
        let neither = || Box::new(CallToolResponse::from(refusal("not_confirmed", NEITHER)));
        let Ok(asking) = choice() else {
            return Ok((Place::Window, false));
        };
        if stateless(context.protocol_version()) {
            return match request
                .input_responses
                .as_ref()
                .and_then(|responses| responses.get(WHERE))
            {
                Some(answer) if answer.get("action").and_then(Value::as_str) == Some("accept") => {
                    Ok((chosen_in(answer.get("content")), true))
                }
                Some(_) => Err(neither()),
                None => {
                    let mut asked = BTreeMap::new();
                    asked.insert(
                        WHERE.to_string(),
                        InputRequest::Elicitation(ElicitRequest::new(asking)),
                    );
                    Err(Box::new(InputRequiredResult::new(Some(asked), None).into()))
                }
            };
        }
        let shown = context
            .peer
            .create_elicitation_with_timeout(asking, Some(OPEN_WITHIN));
        let answer = tokio::select! {
            answer = shown => answer,
            () = self.stopped(context) => return Err(neither()),
        };
        match answer {
            Ok(answer) if answer.action == ElicitationAction::Accept => {
                Ok((chosen_in(answer.content.as_ref()), false))
            }
            Ok(_) => Err(neither()),
            Err(ServiceError::McpError(e))
                if e.code == rmcp::model::ErrorCode::METHOD_NOT_FOUND =>
            {
                Ok((Place::Window, false))
            }
            Err(e) => Err(Box::new(
                refusal(
                    "not_confirmed",
                    &format!(
                        "where to sign in could not be asked, so no sign-in was started: {}",
                        tools::start_of(e, 200)
                    ),
                )
                .into(),
            )),
        }
    }

    pub(crate) async fn sign_in_already(
        &self,
        wait: Duration,
        request: &CallToolRequestParams,
        context: &RequestContext<RoleServer>,
    ) -> Option<CallToolResponse> {
        if let Some(under) = self.logins.under_way() {
            return Some(self.wait_for_sign_in(under, wait, request, context).await);
        }
        self.logins
            .take_ended()
            .map(|told| result(told, TOOL).into())
    }

    pub(crate) async fn start_sign_in(
        &self,
        start: Start,
        request: &CallToolRequestParams,
        context: &RequestContext<RoleServer>,
    ) -> CallToolResponse {
        let Start {
            case,
            engine,
            call,
            front,
            rx,
            running,
            place,
            said,
            wait,
        } = start;
        let (under, began) = self.logins.begin(place, said, front.cancel.clone());
        if !began {
            return self.wait_for_sign_in(under, wait, request, context).await;
        }
        let desk = Arc::clone(&self.logins);
        let pages = Arc::clone(&self.pages);
        let closing = self.closing.clone();
        let peer = context.peer.clone();
        let notices = Arc::clone(&front.notices);
        let watched = front.clone();
        let running_under = Arc::clone(&under);
        tokio::spawn(async move {
            let outcome = front::run_in_front(
                front,
                rx,
                std::future::pending(),
                closing,
                peer,
                None,
                front::on_the_engine(&watched, move || async move {
                    let _running = running;
                    Ok(case.run(engine, call).await)
                }),
            )
            .await;
            let told = match outcome {
                Ok(Ok(told)) => told,
                Ok(Err(failure)) => answer::from_error(failure.error(), &[], None),
                Err(error) => answer::from_error(&error, &[], None),
            };
            let warnings: Vec<String> = notices
                .warnings()
                .iter()
                .map(|line| answer::document::without_addresses(line))
                .collect();
            pages.clear();
            desk.end(&running_under, answer::with_warnings(told, &warnings));
        });
        self.wait_for_sign_in(under, wait, request, context).await
    }

    async fn wait_for_sign_in(
        &self,
        under: Arc<UnderWay>,
        wait: Duration,
        request: &CallToolRequestParams,
        context: &RequestContext<RoleServer>,
    ) -> CallToolResponse {
        let mut ended = under.ended.subscribe();
        let mut relayed = under.said.relayed.subscribe();
        let until = tokio::time::Instant::now() + wait;
        let ended_as = || match self.logins.take_ended() {
            Some(told) => result(told, TOOL).into(),
            None => refusal(
                "already_answered",
                "the sign-in ended, and another call was told how; snob_accounts says who is \
                 signed in",
            )
            .into(),
        };
        loop {
            let shows = under.place == Place::Link && !under.shown.load(Ordering::SeqCst);
            let next = tokio::select! {
                biased;
                _ = async { ended.wait_for(|ended| *ended).await.is_ok() } => Next::Ended,
                link = async {
                    relayed.wait_for(Option::is_some).await.ok().and_then(|link| link.clone())
                }, if shows => link.map_or(Next::Ended, Next::Link),
                () = tokio::time::sleep_until(until) => Next::Waited,
                () = self.stopped(context) => Next::Waited,
            };
            match next {
                Next::Ended => return ended_as(),
                Next::Waited => return result(waiting(under.place), TOOL).into(),
                Next::Link(at) => {
                    if let Some(told) = self.show_link(&under, &at, request, context).await {
                        return told;
                    }
                }
            }
        }
    }

    async fn show_link(
        &self,
        under: &Arc<UnderWay>,
        at: &Relayed,
        request: &CallToolRequestParams,
        context: &RequestContext<RoleServer>,
    ) -> Option<CallToolResponse> {
        let Some(public) = &self.public else {
            self.logins.give_up(under);
            return Some(refusal("no_place_to_sign_in", NOWHERE).into());
        };
        let asking = link(format!("{public}{PATH}{}", at.path));
        let turned_down = || {
            self.logins.give_up(under);
            Some(refusal("not_confirmed", TURNED_DOWN).into())
        };
        if stateless(context.protocol_version()) {
            let answer = request
                .input_responses
                .as_ref()
                .and_then(|responses| responses.get(OPEN));
            return match answer {
                Some(answer) if answer.get("action").and_then(Value::as_str) == Some("accept") => {
                    under.shown.store(true, Ordering::SeqCst);
                    None
                }
                Some(_) => turned_down(),
                None => {
                    let mut asked = BTreeMap::new();
                    asked.insert(
                        OPEN.to_string(),
                        InputRequest::Elicitation(ElicitRequest::new(asking)),
                    );
                    Some(InputRequiredResult::new(Some(asked), None).into())
                }
            };
        }
        let mut ended = under.ended.subscribe();
        let shown = context
            .peer
            .create_elicitation_with_timeout(asking, Some(OPEN_WITHIN));
        let answer = tokio::select! {
            answer = shown => answer,
            _ = async { ended.wait_for(|ended| *ended).await.is_ok() } => return None,
            () = self.stopped(context) => return turned_down(),
        };
        match answer {
            Ok(answer) if answer.action == ElicitationAction::Accept => {
                under.shown.store(true, Ordering::SeqCst);
                None
            }
            Ok(_) => turned_down(),
            Err(e) => {
                self.logins.give_up(under);
                Some(
                    refusal(
                        "not_confirmed",
                        &format!(
                            "the link could not be shown to the person, so the sign-in was \
                             stopped: {}",
                            tools::start_of(e, 200)
                        ),
                    )
                    .into(),
                )
            }
        }
    }
}

pub(crate) fn seated(case: &mut dyn tools::case::Case, place: Place, said: &Arc<Said>) {
    if let Some(request) = case.sign_in() {
        request.place = place;
        request.says = Says(Arc::clone(said) as Arc<dyn Told>);
    }
}

#[cfg(all(test, feature = "http"))]
impl Desk {
    pub(crate) fn relaying(&self, door: Door, path: &str) -> Arc<UnderWay> {
        let said = Arc::new(Said {
            client: None,
            agent: None,
            relayed: watch::Sender::new(Some(Relayed {
                door,
                path: path.into(),
            })),
        });
        self.begin(Place::Link, said, CancelToken::default()).0
    }

    pub(crate) fn ended(&self, under: &Arc<UnderWay>) {
        self.end(
            under,
            answer::Answer {
                failed: false,
                body: json!({}),
                whole: None,
                pictures: Vec::new(),
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(failed: bool) -> answer::Answer {
        answer::Answer {
            failed,
            body: json!({ "text": "done" }),
            whole: None,
            pictures: Vec::new(),
        }
    }

    fn said() -> Arc<Said> {
        Arc::new(Said {
            client: None,
            agent: None,
            relayed: watch::Sender::new(None),
        })
    }

    #[test]
    fn one_sign_in_runs_and_its_end_is_handed_out_once() {
        let desk = Desk::default();
        assert!(desk.take_ended().is_none());
        let (first, began) = desk.begin(Place::Window, said(), CancelToken::default());
        assert!(began);
        let (second, began) = desk.begin(Place::Link, said(), CancelToken::default());
        assert!(Arc::ptr_eq(&first, &second) && !began);
        assert!(desk.take_ended().is_none(), "still under way");
        assert!(desk.under_way().is_some());

        desk.end(&first, told(false));
        assert!(*first.ended.borrow());
        assert_eq!(desk.take_ended(), Some(told(false)));
        assert!(desk.take_ended().is_none(), "once");

        let (third, _) = desk.begin(Place::Link, said(), CancelToken::default());
        desk.stop();
        assert!(third.cancel.is_canceled());
        desk.end(&third, told(true));
        assert!(desk.take_ended().is_none());
        assert!(desk.under_way().is_none());
    }

    #[test]
    fn the_relay_reached_is_the_one_under_way() {
        let desk = Desk::default();
        assert_eq!(desk.relayed(), None);
        let (under, _) = desk.begin(Place::Link, said(), CancelToken::default());
        assert_eq!(desk.relayed(), None, "its login page is not on yet");
        let at = Relayed {
            door: Door::Tcp(([127, 0, 0, 1], 4000).into()),
            path: "token".into(),
        };
        under.said.relayed.send_replace(Some(at.clone()));
        assert_eq!(desk.relayed(), Some(at));
        desk.end(&under, told(false));
        assert_eq!(desk.relayed(), None);
    }

    #[test]
    fn the_window_is_where_the_person_signs_in_unless_they_choose_the_link() {
        use Place::{Link, Window};
        for links in [false, true] {
            for forms in [false, true] {
                assert_eq!(seat_of(false, true, links, forms), Seat::At(Window));
                assert_eq!(
                    seat_of(false, false, links, forms),
                    Seat::At(Window),
                    "the engine refuses it, saying what the person does instead"
                );
                assert_eq!(
                    seat_of(true, false, links, forms),
                    if links { Seat::At(Link) } else { Seat::Nowhere }
                );
            }
        }
        assert_eq!(seat_of(true, true, true, true), Seat::Choose);
        assert_eq!(
            seat_of(true, true, true, false),
            Seat::At(Window),
            "no form"
        );
        assert_eq!(
            seat_of(true, true, false, true),
            Seat::At(Window),
            "no link"
        );
        assert_eq!(seat_of(true, true, false, false), Seat::At(Window));
    }

    #[test]
    fn the_choice_offers_the_window_first_and_warns_of_the_link() {
        let ElicitRequestParams::FormElicitationParams {
            message,
            requested_schema,
            ..
        } = choice().unwrap()
        else {
            panic!("a form");
        };
        assert!(
            message.contains("provider may be able to read it"),
            "{message}"
        );
        let schema = serde_json::to_value(&requested_schema).unwrap();
        let field = &schema["properties"][WHERE];
        assert_eq!(field["default"], "window", "{schema}");
        assert_eq!(field["oneOf"][0]["const"], "window", "{schema}");
        assert_eq!(field["oneOf"][1]["const"], "link", "{schema}");
        assert_eq!(schema["required"], json!([WHERE]), "{schema}");

        assert_eq!(chosen_in(Some(&json!({ WHERE: "link" }))), Place::Link);
        for answer in [json!({ WHERE: "window" }), json!({}), json!({ WHERE: 1 })] {
            assert_eq!(chosen_in(Some(&answer)), Place::Window, "{answer}");
        }
        assert_eq!(chosen_in(None), Place::Window);

        let ElicitRequestParams::UrlElicitationParams { message, url, .. } =
            link("https://snob.example.com/login/token".into())
        else {
            panic!("a link");
        };
        assert!(
            message.contains("provider may be able to read it"),
            "{message}"
        );
        assert!(!message.contains(&url));
    }

    #[test]
    fn a_choice_is_carried_to_the_calls_next_round() {
        let asked = |state: Option<&str>| InputRequiredResult::new(None, state.map(str::to_string));
        for (place, state) in [(Place::Link, Some("nonce.123.mac")), (Place::Window, None)] {
            let carried = carrying(asked(state), place);
            let mut request = CallToolRequestParams::new("snob_login");
            request.request_state = carried.request_state;
            let (earlier, rest) = chosen_earlier(&request).unwrap();
            assert_eq!(earlier, place);
            assert_eq!(rest.request_state.as_deref(), state);
        }
        let mut request = CallToolRequestParams::new("snob_login");
        assert!(chosen_earlier(&request).is_none());
        for state in ["nonce.123.mac", "snob-where=elsewhere;x", "snob-where=link"] {
            request.request_state = Some(state.into());
            assert!(chosen_earlier(&request).is_none(), "{state}");
        }
    }

    #[test]
    fn only_this_computers_own_names_are_here() {
        for host in [
            "localhost",
            "LOCALHOST:8000",
            "127.0.0.1:1",
            "[::1]:80",
            "[::1]",
        ] {
            assert!(is_loopback(host), "{host}");
        }
        for host in [
            "snob.example.com",
            "127.0.0.1.example.com",
            "192.168.1.5:80",
            "",
        ] {
            assert!(!is_loopback(host), "{host}");
        }
    }
}
