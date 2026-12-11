//! `snob_login`: a sign-in an agent starts and the person does.
//!
//! **The agent is handed nothing to sign in with, and types nothing.** The
//! call opens snob's own login window on the computer snob runs on, or,
//! for a client that reached this server from elsewhere, has that client
//! show the person a link to snob's relay page (URL-mode elicitation): the
//! link goes from the server to the client's own dialog, never into a
//! tool's answer, so a model never reads it.
//!
//! **A sign-in outlives the call that started it.** A person takes minutes
//! over a password and a code, and a client gives a call far less (claude.ai
//! stops one at 240 s), so the sign-in runs on the server, one at a time,
//! and a call waits for it [`DEFAULT_WAIT`] seconds, or as long as it says
//! up to [`MOST_WAIT`], and answers how it ended or that it is still
//! waiting. Calling again joins the one under way and opens nothing. A
//! call canceled leaves the sign-in running; the server stopping, or the
//! person turning the link down, stops it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rmcp::RoleServer;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ElicitRequest, ElicitRequestParams, ElicitationAction,
    InputRequest, InputRequiredResult,
};
use rmcp::service::RequestContext;
use serde_json::{Value, json};
use snob_core::doc::mcp::AgentKind;
use snob_engine::accounts::relay::{Door, Relay};
use snob_engine::api::accounts::sign_in::{Place, Says, Told};
use snob_engine::api::{Call, CancelToken, Engine};
use tokio::sync::{mpsc, watch};

use crate::{Running, Server, answer, front, refusal, result, stateless, tools};

/// The tool, as a client calls it.
pub const TOOL: &str = "snob_login";

/// How long a call waits for the sign-in when it does not say, in seconds:
/// long enough for a browser still signed in, short enough to tell the
/// person where to sign in while they still look at the chat.
pub const DEFAULT_WAIT: u64 = 20;

/// The longest a call may wait, in seconds: half of what the strictest
/// client known gives a call (claude.ai, 240 s).
pub const MOST_WAIT: u64 = 120;

/// How long the end of a sign-in nobody was waiting for is kept for the
/// next call to be handed: as long as a sign-in itself may take.
const KEPT: Duration = snob_engine::accounts::login::LOGIN_TIMEOUT;

/// How long the person has to open the link their client shows them.
const OPEN_WITHIN: Duration = Duration::from_secs(100);

/// The path of this server, over HTTP, under which the relay page of the
/// sign-in under way is reached.
pub const PATH: &str = "/login/";

/// The key the link's answer comes back under, in `inputResponses`.
const OPEN: &str = "open";

const NOWHERE: &str = "the person is not at the computer snob runs on, where a login window \
                       would open, and this client cannot be handed a link for them to sign in \
                       at (it declares no URL-mode elicitation, or the server was started with \
                       no --public-url). They sign in on the computer snob runs on instead: \
                       \"snob login\" in a terminal there, \"snob login --remote\" over SSH, or \
                       in the snob app. Never ask them for a password, a code or a session id.";

const TURNED_DOWN: &str = "the person did not open the link, so the sign-in was stopped and \
                           nothing was stored";

/// The sign-in this server runs, when it runs one, and how the last one
/// ended until a call is handed it.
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

/// A sign-in running on the server.
pub struct UnderWay {
    place: Place,
    said: Arc<Said>,
    ended: watch::Sender<bool>,
    cancel: CancelToken,
    /// The client showed the person the link.
    shown: AtomicBool,
    /// Stopped by the server for the person: how it ends is nobody's news.
    given_up: AtomicBool,
}

/// Where the relay of a sign-in listens, and the path of its link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relayed {
    pub door: Door,
    pub path: String,
}

/// What the engine tells this front while a sign-in runs.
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

    /// The sign-in begun (`true`), unless one is under way already: that
    /// one.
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

    /// How the last sign-in ended, handed out once.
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

    /// Stops the sign-in under way, as the server leaves.
    pub fn stop(&self) {
        if let Some(under) = self.under_way() {
            self.give_up(&under);
        }
    }

    /// Where the relay of the sign-in under way listens, once its login
    /// page is on: what the HTTP listener forwards [`PATH`] to.
    #[cfg(any(test, feature = "http"))]
    pub fn relayed(&self) -> Option<Relayed> {
        self.under_way()
            .and_then(|under| under.said.relayed.borrow().clone())
    }
}

/// Whether the call came from another computer: over HTTP, at a name that
/// is not this computer's own.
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

/// Whether `host`, a `Host` header, names this computer itself.
#[cfg_attr(not(feature = "http"), allow(dead_code))]
fn is_loopback(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1"
}

/// The answer of a call that stopped waiting before the sign-in ended.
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

/// The shape of [`waiting`], for the tool's `outputSchema`.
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

/// What a client is asked to show the person: the link, and whose page it is.
fn link(url: String) -> ElicitRequestParams {
    static ASKED: AtomicU64 = AtomicU64::new(0);
    ElicitRequestParams::UrlElicitationParams {
        meta: None,
        message: "Sign in to Instagram for snob. The page shows snob's own browser on the \
                  computer snob runs on: what you type goes to Instagram from there, and the \
                  assistant never sees it. The link opens once."
            .to_string(),
        url,
        elicitation_id: format!(
            "snob-login-{}-{}",
            std::process::id(),
            ASKED.fetch_add(1, Ordering::SeqCst)
        ),
    }
}

/// What a call waiting for a sign-in woke for.
enum Next {
    Ended,
    Link(Relayed),
    Waited,
}

/// What a sign-in is started with, once the call was let through.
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
    /// Where the person of this call signs in, and what the engine tells
    /// the server meanwhile; or the refusal of a call from elsewhere whose
    /// client can be handed no link, saying what the person does instead.
    pub(crate) fn sign_in_seat(
        &self,
        context: &RequestContext<RoleServer>,
    ) -> Result<(Place, Arc<Said>), Box<CallToolResponse>> {
        let place = if from_elsewhere(context) {
            let takes_links = context
                .client_capabilities()
                .and_then(|capabilities| capabilities.elicitation)
                .is_some_and(|elicitation| elicitation.url.is_some());
            if self.public.is_none() || !takes_links {
                return Err(Box::new(refusal("no_place_to_sign_in", NOWHERE).into()));
            }
            Place::Link
        } else {
            Place::Window
        };
        let client = context
            .client_info()
            .and_then(|info| tools::client_label(&info.name, &info.version));
        let said = Arc::new(Said {
            client,
            agent: crate::agent_of(context),
            relayed: watch::Sender::new(None),
        });
        Ok((place, said))
    }

    /// The call answered from the sign-in under way, or from how the last
    /// one ended: `None` when there is neither, and the call starts one.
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

    /// Starts the sign-in on the server and waits for it as the call says.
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
        // Another call began one between this call's check and here.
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
                // The call that started it may be long gone.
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
            // The account every call acts as may be another now.
            pages.clear();
            desk.end(&running_under, answer::with_warnings(told, &warnings));
        });
        self.wait_for_sign_in(under, wait, request, context).await
    }

    /// Waits for `under` as long as the call says, showing the person its
    /// link on the way when it has one.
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
            // Handed to another call that was waiting too.
            None => refusal(
                "already_answered",
                "the sign-in ended, and another call was told how; snob_accounts says who is \
                 signed in",
            )
            .into(),
        };
        loop {
            let shows = under.place == Place::Link && !under.shown.load(Ordering::SeqCst);
            // Owned before the next wait: a borrow of a watched value is
            // held across none.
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

    /// Has the client show the person the link of `under`: `None` once it
    /// did and the call goes on waiting, else what the call is answered
    /// with (the request to show it, on the revisions that ask in the
    /// call's answer, or a refusal when the person turned it down).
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

/// The sign-in request of `case` told where its person signs in.
pub(crate) fn seated(case: &mut dyn tools::case::Case, place: Place, said: &Arc<Said>) {
    if let Some(request) = case.sign_in() {
        request.place = place;
        request.says = Says(Arc::clone(said) as Arc<dyn Told>);
    }
}

#[cfg(all(test, feature = "http"))]
impl Desk {
    /// A sign-in under way whose relay listens at `door`.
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

    /// One sign-in at a time: a second begun while one runs is the first;
    /// how it ended is handed out once; one the server gave up on for the
    /// person leaves nothing to hand out.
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

    /// The relay of the sign-in under way is what the listener forwards
    /// to, and of no other.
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
