use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::platform::system::pipe::{Frame, Message, PipeTransport};

const SESSION_NOT_FOUND: i64 = -32001;

#[derive(Debug, Clone)]
pub enum CallError {
    Refused { method: String, error: Value },
    TargetGone { method: String },
    TooLarge { method: String },
    TimedOut { method: String },
    Closed { method: String, reason: String },
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused { method, error } => write!(f, "the browser refused {method}: {error}"),
            Self::TargetGone { method } => {
                write!(f, "the tab or worker {method} was sent to has gone")
            }
            Self::TooLarge { method } => write!(
                f,
                "the browser's answer to {method} was larger than {} MiB, and was dropped",
                crate::platform::system::pipe::MAX_MESSAGE_BYTES / (1024 * 1024)
            ),
            Self::TimedOut { method } => write!(f, "the browser stopped answering ({method})"),
            Self::Closed { method, reason } => write!(
                f,
                "the browser closed the connection before answering {method}: {reason}"
            ),
        }
    }
}

impl std::error::Error for CallError {}

#[derive(Debug, Clone)]
pub struct Event {
    pub session: Option<String>,
    pub method: String,
    pub params: Value,
}

#[derive(Debug, Clone, Default)]
pub struct OnAttach {
    pub page: Vec<(&'static str, Value)>,
    pub worker: Vec<(&'static str, Value)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Paused {
    Continue,
    Fail(String),
}

impl Paused {
    pub const VIDEO: &'static str = "video";
}

pub type PauseRule = Arc<dyn Fn(&Value) -> Paused + Send + Sync>;

pub type Observer = Arc<dyn Fn(&Event) + Send + Sync>;

#[derive(Clone)]
pub struct Connection {
    shared: Arc<Shared>,
}

struct Shared {
    to_browser: mpsc::UnboundedSender<Message>,
    next_id: AtomicU64,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    pending: HashMap<u64, Pending>,
    closed: Option<String>,
    gone: HashSet<String>,
    subscribers: Vec<Subscriber>,
    observers: Vec<Observing>,
    on_attach: Option<OnAttach>,
    pause_rule: Option<PauseRule>,
    refusals: RefusalLog,
    videos_refused: HashMap<Option<String>, u32>,
    videos_held: usize,
    targets: HashMap<String, Target>,
    target_of: HashMap<String, String>,
}

const REFUSAL_LOG_EVERY: Duration = Duration::from_secs(30);

const REFUSAL_REASONS: usize = 64;

const VIDEOS_REFUSED_AT_ONCE: u32 = 8;

const VIDEO_HELD_FOR: Duration = Duration::from_secs(5);

const VIDEOS_HELD: usize = 64;

struct Told {
    at: std::time::Instant,
    since: u64,
}

#[derive(Default)]
struct RefusalLog {
    told: HashMap<String, Told>,
}

struct Said {
    refused: u64,
}

#[derive(Default)]
struct Warned(HashSet<String>);

impl Warned {
    fn first(&mut self, reason: &str) -> bool {
        if self.0.contains(reason) {
            return false;
        }
        if self.0.len() < REFUSAL_REASONS {
            return self.0.insert(reason.to_string());
        }
        self.0.insert("other reasons".to_string())
    }
}

static WARNED: Mutex<Option<Warned>> = Mutex::new(None);

fn warns_of(reason: &str) -> bool {
    crate::platform::system::sync::lock(&WARNED)
        .get_or_insert_with(Warned::default)
        .first(reason)
}

impl RefusalLog {
    fn note(&mut self, reason: &str, now: std::time::Instant) -> Option<Said> {
        let key = if self.told.contains_key(reason) || self.told.len() < REFUSAL_REASONS {
            reason
        } else {
            "other reasons"
        };
        let Some(told) = self.told.get_mut(key) else {
            self.told
                .insert(key.to_string(), Told { at: now, since: 0 });
            return Some(Said { refused: 1 });
        };
        told.since += 1;
        if now.saturating_duration_since(told.at) < REFUSAL_LOG_EVERY {
            return None;
        }
        let refused = std::mem::take(&mut told.since);
        told.at = now;
        Some(Said { refused })
    }
}

struct Target {
    kind: String,
    sessions: Vec<String>,
    carrier: Option<String>,
}

struct Pending {
    session: Option<String>,
    method: String,
    reply: Option<oneshot::Sender<Result<Value, CallError>>>,
}

struct Subscriber {
    session: Option<String>,
    sender: mpsc::Sender<Event>,
}

struct Observing {
    session: String,
    observer: Observer,
}

#[derive(serde::Deserialize)]
struct Incoming {
    id: Option<u64>,
    method: Option<String>,
    #[serde(rename = "sessionId")]
    session: Option<String>,
    #[serde(default)]
    params: Value,
    result: Option<Value>,
    error: Option<Value>,
}

impl Connection {
    pub(crate) fn start(transport: PipeTransport) -> Self {
        let PipeTransport {
            to_browser,
            from_browser,
        } = transport;
        let shared = Arc::new(Shared {
            to_browser,
            next_id: AtomicU64::new(1),
            state: Mutex::new(State::default()),
        });
        tokio::spawn(dispatch(Arc::downgrade(&shared), from_browser));
        Self { shared }
    }

    pub async fn call(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, CallError> {
        let (reply, answer) = oneshot::channel();
        let id = self.shared.register(session, method, Some(reply))?;
        let _forget = Forget {
            shared: &self.shared,
            id,
        };
        self.shared.write(id, session, method, params)?;
        match tokio::time::timeout(timeout, answer).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(CallError::Closed {
                method: method.to_string(),
                reason: self.shared.closed_reason(),
            }),
            Err(_) => Err(CallError::TimedOut {
                method: method.to_string(),
            }),
        }
    }

    pub fn fire(&self, session: Option<&str>, method: &str, params: Value) {
        self.shared.fire(session, method, params);
    }

    pub fn subscribe(&self, session: Option<&str>, capacity: usize) -> mpsc::Receiver<Event> {
        let (sender, receiver) = mpsc::channel(capacity.max(1));
        let mut state = self.shared.lock();
        let over = state.closed.is_some() || session.is_some_and(|s| state.gone.contains(s));
        if !over {
            state.subscribers.push(Subscriber {
                session: session.map(str::to_string),
                sender,
            });
        }
        receiver
    }

    pub fn observe(&self, session: &str, observer: Observer) {
        let mut state = self.shared.lock();
        if state.closed.is_none() && !state.gone.contains(session) {
            state.observers.push(Observing {
                session: session.to_string(),
                observer,
            });
        }
    }

    #[cfg(test)]
    pub(crate) fn detached() -> Self {
        let (to_browser, _) = mpsc::unbounded_channel();
        let (_, from_browser) = mpsc::channel(1);
        Self::start(PipeTransport {
            to_browser,
            from_browser,
        })
    }

    #[cfg(test)]
    pub(crate) fn unanswered() -> (
        Self,
        (mpsc::UnboundedReceiver<Message>, mpsc::Sender<Frame>),
    ) {
        let (to_browser, written) = mpsc::unbounded_channel();
        let (browser, from_browser) = mpsc::channel(1);
        let connection = Self::start(PipeTransport {
            to_browser,
            from_browser,
        });
        (connection, (written, browser))
    }

    pub fn set_on_attach(&self, plan: OnAttach) {
        self.shared.lock().on_attach = Some(plan);
    }

    pub fn set_pause_rule(&self, rule: PauseRule) {
        self.shared.lock().pause_rule = Some(rule);
    }

    #[cfg(test)]
    fn closed(&self) -> Option<String> {
        self.shared.lock().closed.clone()
    }

    #[cfg(test)]
    fn waiting(&self) -> usize {
        self.shared.lock().pending.len()
    }
}

struct Forget<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.shared.lock().pending.remove(&self.id);
    }
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        crate::platform::system::sync::lock(&self.state)
    }

    fn closed_reason(&self) -> String {
        self.lock()
            .closed
            .clone()
            .unwrap_or_else(|| "the connection ended".to_string())
    }

    fn register(
        &self,
        session: Option<&str>,
        method: &str,
        reply: Option<oneshot::Sender<Result<Value, CallError>>>,
    ) -> Result<u64, CallError> {
        let mut state = self.lock();
        if let Some(reason) = &state.closed {
            return Err(CallError::Closed {
                method: method.to_string(),
                reason: reason.clone(),
            });
        }
        if session.is_some_and(|s| state.gone.contains(s)) {
            return Err(CallError::TargetGone {
                method: method.to_string(),
            });
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        state.pending.insert(
            id,
            Pending {
                session: session.map(str::to_string),
                method: method.to_string(),
                reply,
            },
        );
        Ok(id)
    }

    fn write(
        &self,
        id: u64,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<(), CallError> {
        let mut message = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.to_browser
            .send(message.to_string().into_bytes())
            .map_err(|_| CallError::Closed {
                method: method.to_string(),
                reason: "the pipe to the browser is closed".to_string(),
            })
    }

    fn fire(&self, session: Option<&str>, method: &str, params: Value) {
        let sent = self
            .register(session, method, None)
            .and_then(|id| self.write(id, session, method, params));
        if let Err(e) = sent {
            tracing::debug!(error = %e, "a command nobody waits for was not sent");
        }
    }

    fn handle(self: &Arc<Self>, bytes: &[u8]) {
        let Ok(message) = serde_json::from_slice::<Incoming>(bytes) else {
            tracing::debug!("the browser sent something that is not a protocol message");
            return;
        };
        if let Some(id) = message.id {
            self.answered(id, message.result, message.error);
            return;
        }
        let Some(method) = message.method else {
            return;
        };
        let event = Event {
            session: message.session,
            method,
            params: message.params,
        };
        match event.method.as_str() {
            "Target.attachedToTarget" => self.attached(&event.params),
            "Target.detachedFromTarget" => {
                if let Some(gone) = event.params.get("sessionId").and_then(Value::as_str) {
                    self.detached(gone);
                    self.gone(gone);
                }
            }
            "Inspector.targetCrashed" => {
                if let Some(crashed) = &event.session {
                    self.crashed(crashed);
                }
            }
            "Inspector.targetReloadedAfterCrash" => {
                if let Some(back) = &event.session {
                    self.started_again(back);
                }
            }
            "Fetch.requestPaused" => self.answer_paused(event.session.as_deref(), &event.params),
            _ => {}
        }
        self.observed(&event);
        self.offer(event);
    }

    fn answered(&self, id: u64, result: Option<Value>, error: Option<Value>) {
        let Some(pending) = self.lock().pending.remove(&id) else {
            return;
        };
        let outcome = match error {
            Some(error) if error.get("code").and_then(Value::as_i64) == Some(SESSION_NOT_FOUND) => {
                if let Some(session) = &pending.session {
                    self.gone(session);
                }
                Err(CallError::TargetGone {
                    method: pending.method.clone(),
                })
            }
            Some(error) => Err(CallError::Refused {
                method: pending.method.clone(),
                error,
            }),
            None => Ok(result.unwrap_or(Value::Null)),
        };
        match pending.reply {
            Some(reply) => {
                let _ = reply.send(outcome);
            }
            None => {
                if let Err(e) = outcome {
                    tracing::debug!(error = %e, "a command nobody waits for failed");
                }
            }
        }
    }

    fn kind_of(&self, session: &str) -> Option<String> {
        let state = self.lock();
        let target = state.target_of.get(session)?;
        Some(state.targets.get(target)?.kind.clone())
    }

    fn crashed(&self, session: &str) {
        if self.kind_of(session).is_some_and(|kind| is_a_worker(&kind)) {
            tracing::debug!("a worker stopped");
            return;
        }
        tracing::debug!("a tab crashed");
        crate::telemetry::record(snob_core::telemetry::Event::Browser {
            what: snob_core::telemetry::BrowserEvent::TabLost,
            browser: None,
            major: None,
            ms: None,
        });
        self.gone(session);
    }

    fn started_again(&self, session: &str) {
        if !self.kind_of(session).is_some_and(|kind| is_a_worker(&kind)) {
            return;
        }
        tracing::debug!("a worker started again");
        self.fire(Some(session), "Runtime.runIfWaitingForDebugger", json!({}));
    }

    fn gone(&self, session: &str) {
        let failed: Vec<Pending> = {
            let mut state = self.lock();
            state.gone.insert(session.to_string());
            state.videos_refused.remove(&Some(session.to_string()));
            state
                .subscribers
                .retain(|s| s.session.as_deref() != Some(session));
            state.observers.retain(|o| o.session != session);
            let ids: Vec<u64> = state
                .pending
                .iter()
                .filter(|(_, p)| p.session.as_deref() == Some(session))
                .map(|(id, _)| *id)
                .collect();
            ids.iter()
                .filter_map(|id| state.pending.remove(id))
                .collect()
        };
        for pending in failed {
            if let Some(reply) = pending.reply {
                let _ = reply.send(Err(CallError::TargetGone {
                    method: pending.method,
                }));
            }
        }
    }

    fn oversized(&self, head: &[u8]) {
        let Some(id) = id_in_head(head) else {
            tracing::debug!("an event past the ceiling was dropped");
            return;
        };
        let Some(pending) = self.lock().pending.remove(&id) else {
            return;
        };
        let failure = CallError::TooLarge {
            method: pending.method,
        };
        match pending.reply {
            Some(reply) => {
                let _ = reply.send(Err(failure));
            }
            None => tracing::debug!(error = %failure, "a command nobody waits for failed"),
        }
    }

    fn attached(&self, params: &Value) {
        let Some(session) = params.get("sessionId").and_then(Value::as_str) else {
            return;
        };
        let kind = params
            .pointer("/targetInfo/type")
            .and_then(Value::as_str)
            .unwrap_or("");
        let target = params
            .pointer("/targetInfo/targetId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let waiting = params
            .get("waitingForDebugger")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let plan = {
            let mut state = self.lock();
            let plan = state.on_attach.clone();
            state
                .target_of
                .insert(session.to_string(), target.to_string());
            let entry = state
                .targets
                .entry(target.to_string())
                .or_insert_with(|| Target {
                    kind: kind.to_string(),
                    sessions: Vec::new(),
                    carrier: None,
                });
            entry.sessions.push(session.to_string());
            match plan {
                Some(plan) if entry.carrier.is_none() => {
                    entry.carrier = Some(session.to_string());
                    Some(plan)
                }
                _ => None,
            }
        };
        tracing::debug!(%kind, waiting, dressed = plan.is_some(), "a target attached");
        if let Some(plan) = plan {
            self.dress(session, kind, plan);
        }
        if waiting {
            self.fire(Some(session), "Runtime.runIfWaitingForDebugger", json!({}));
        }
    }

    fn dress(&self, session: &str, kind: &str, plan: OnAttach) {
        let commands = match kind {
            "page" | "iframe" => plan.page,
            kind if is_a_worker(kind) => plan.worker,
            _ => Vec::new(),
        };
        for (method, params) in commands {
            self.fire(Some(session), method, params);
        }
        self.fire(
            Some(session),
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
        );
    }

    fn detached(&self, session: &str) {
        let (plan, survivor) = {
            let mut state = self.lock();
            let plan = state.on_attach.clone();
            let Some(target) = state.target_of.remove(session) else {
                return;
            };
            let Some(entry) = state.targets.get_mut(&target) else {
                return;
            };
            entry.sessions.retain(|s| s != session);
            if entry.sessions.is_empty() {
                state.targets.remove(&target);
                return;
            }
            if entry.carrier.as_deref() != Some(session) {
                return;
            }
            entry.carrier = entry.sessions.first().cloned();
            (plan, entry.carrier.clone().map(|s| (s, entry.kind.clone())))
        };
        if let (Some(plan), Some((survivor, kind))) = (plan, survivor) {
            tracing::debug!(%kind, "the identity moves to the session that stayed");
            self.dress(&survivor, &kind, plan);
        }
    }

    fn answer_paused(self: &Arc<Self>, session: Option<&str>, params: &Value) {
        let Some(request) = params.get("requestId").and_then(Value::as_str) else {
            return;
        };
        if params["resourceType"] == "Document" {
            self.a_document_loads(session, params["frameId"].as_str());
        }
        let rule = self.lock().pause_rule.clone();
        match rule.map(|rule| rule(params)) {
            Some(Paused::Continue) => {
                self.fire(
                    session,
                    "Fetch.continueRequest",
                    json!({ "requestId": request }),
                );
                return;
            }
            Some(Paused::Fail(why)) => {
                let said = self.lock().refusals.note(&why, std::time::Instant::now());
                if let Some(said) = said {
                    let times = said.refused;
                    if why != Paused::VIDEO && warns_of(&why) {
                        tracing::warn!(request = %why, times, "refused a call the page's app would have sent");
                    } else {
                        tracing::debug!(request = %why, times, "refused a call the page's app would have sent");
                    }
                }
                if why == Paused::VIDEO && self.holds_the_video(session) {
                    self.refuse_after(VIDEO_HELD_FOR, session, request);
                    return;
                }
            }
            None => {}
        }
        self.refuse(session, request);
    }

    fn a_document_loads(&self, session: Option<&str>, frame: Option<&str>) {
        let mut state = self.lock();
        let target = session.and_then(|session| state.target_of.get(session));
        if target.is_none_or(|target| frame == Some(target.as_str())) {
            state.videos_refused.remove(&session.map(str::to_string));
        }
    }

    fn refuse(&self, session: Option<&str>, request: &str) {
        self.fire(
            session,
            "Fetch.failRequest",
            json!({ "requestId": request, "errorReason": "BlockedByClient" }),
        );
    }

    fn holds_the_video(&self, session: Option<&str>) -> bool {
        let mut state = self.lock();
        let at_once = state
            .videos_refused
            .entry(session.map(str::to_string))
            .or_default();
        if *at_once < VIDEOS_REFUSED_AT_ONCE {
            *at_once += 1;
            return false;
        }
        if state.videos_held >= VIDEOS_HELD {
            return false;
        }
        state.videos_held += 1;
        true
    }

    fn refuse_after(self: &Arc<Self>, held_for: Duration, session: Option<&str>, request: &str) {
        let shared = Arc::downgrade(self);
        let (session, request) = (session.map(str::to_string), request.to_string());
        tokio::spawn(async move {
            tokio::time::sleep(held_for).await;
            let Some(shared) = shared.upgrade() else {
                return;
            };
            {
                let mut state = shared.lock();
                state.videos_held = state.videos_held.saturating_sub(1);
            }
            shared.refuse(session.as_deref(), &request);
        });
    }

    fn observed(&self, event: &Event) {
        let observers: Vec<Observer> = self
            .lock()
            .observers
            .iter()
            .filter(|o| event.session.as_deref().is_none_or(|s| s == o.session))
            .map(|o| Arc::clone(&o.observer))
            .collect();
        for observer in observers {
            observer(event);
        }
    }

    fn offer(&self, event: Event) {
        let mut state = self.lock();
        if !state.subscribers.iter().any(|s| s.session == event.session) {
            return;
        }
        state.subscribers.retain(|s| {
            if s.session != event.session {
                return true;
            }
            match s.sender.try_send(event.clone()) {
                Ok(()) => true,
                Err(mpsc::error::TrySendError::Full(_)) => {
                    tracing::trace!(method = %event.method, "a subscriber fell behind; dropped");
                    true
                }
                Err(mpsc::error::TrySendError::Closed(_)) => false,
            }
        });
    }

    fn close(&self, reason: &str) {
        let failed: Vec<Pending> = {
            let mut state = self.lock();
            state.closed.get_or_insert_with(|| reason.to_string());
            state.subscribers.clear();
            state.observers.clear();
            state.pending.drain().map(|(_, pending)| pending).collect()
        };
        for pending in failed {
            if let Some(reply) = pending.reply {
                let _ = reply.send(Err(CallError::Closed {
                    method: pending.method,
                    reason: reason.to_string(),
                }));
            }
        }
    }
}

async fn dispatch(shared: Weak<Shared>, mut frames: mpsc::Receiver<Frame>) {
    while let Some(frame) = frames.recv().await {
        let Some(shared) = shared.upgrade() else {
            return;
        };
        match frame {
            Frame::Message(bytes) => shared.handle(&bytes),
            Frame::Oversized { head } => shared.oversized(&head),
        }
    }
    if let Some(shared) = shared.upgrade() {
        shared.close("the browser closed its end of the pipe");
    }
}

fn is_a_worker(kind: &str) -> bool {
    kind.ends_with("worker")
}

fn id_in_head(head: &[u8]) -> Option<u64> {
    let rest = head.strip_prefix(br#"{"id":"#)?;
    let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_refusal_is_logged_once_then_counted_every_interval() {
        use std::time::Instant;
        let mut log = RefusalLog::default();
        let start = Instant::now();
        assert_eq!(log.note("video", start).map(|s| s.refused), Some(1));
        for n in 1..=5000u64 {
            let at = start + Duration::from_millis(n);
            assert!(
                log.note("video", at).is_none(),
                "silent inside the interval"
            );
        }
        let later = start + REFUSAL_LOG_EVERY;
        assert_eq!(log.note("video", later).map(|s| s.refused), Some(5001));
        assert!(log.note("video", later).is_none());
        assert_eq!(log.note("POST /x", later).map(|s| s.refused), Some(1));
    }

    #[test]
    fn a_reason_warns_once() {
        let mut warned = Warned::default();
        assert!(warned.first("POST /x"));
        assert!(!warned.first("POST /x"));
        assert!(warned.first("POST /y"));
        for n in 2..REFUSAL_REASONS {
            assert!(warned.first(&format!("POST /{n}")));
        }
        assert!(warned.first("one more"));
        assert!(!warned.first("and another"));
        assert!(!warned.first("POST /y"));
        assert!(warned.0.len() <= REFUSAL_REASONS + 1);
    }

    #[test]
    fn reasons_made_of_addresses_cannot_grow_the_table() {
        let mut log = RefusalLog::default();
        let now = std::time::Instant::now();
        for n in 0..10_000 {
            log.note(&format!("POST /{n}"), now);
        }
        assert!(log.told.len() <= REFUSAL_REASONS + 1);
    }

    use super::*;

    struct Fake {
        commands: mpsc::UnboundedReceiver<Message>,
        frames: mpsc::Sender<Frame>,
    }

    fn connected() -> (Connection, Fake) {
        let (to_browser, commands) = mpsc::unbounded_channel();
        let (frames, from_browser) = mpsc::channel(64);
        (
            Connection::start(PipeTransport {
                to_browser,
                from_browser,
            }),
            Fake { commands, frames },
        )
    }

    impl Fake {
        async fn sent(&mut self) -> Value {
            let message = tokio::time::timeout(Duration::from_secs(5), self.commands.recv())
                .await
                .expect("a command within five seconds")
                .expect("the connection is open");
            serde_json::from_slice(&message).expect("a command is JSON")
        }

        async fn quiet(&mut self) -> bool {
            tokio::time::timeout(Duration::from_millis(100), self.commands.recv())
                .await
                .is_err()
        }

        async fn say(&self, message: Value) {
            self.frames
                .send(Frame::Message(message.to_string().into_bytes()))
                .await
                .expect("the dispatcher is reading");
        }
    }

    const LONG: Duration = Duration::from_secs(5);

    fn spawn_call(
        connection: &Connection,
        session: Option<&str>,
        method: &str,
    ) -> tokio::task::JoinHandle<Result<Value, CallError>> {
        let connection = connection.clone();
        let session = session.map(str::to_string);
        let method = method.to_string();
        tokio::spawn(async move {
            connection
                .call(session.as_deref(), &method, json!({}), LONG)
                .await
        })
    }

    #[tokio::test]
    async fn answers_find_their_callers_in_any_order() {
        let (connection, mut browser) = connected();
        let first = spawn_call(&connection, None, "First.one");
        let first_id = browser.sent().await["id"].clone();
        let second = spawn_call(&connection, None, "Second.one");
        let second_id = browser.sent().await["id"].clone();

        browser
            .say(json!({ "id": second_id, "result": { "which": 2 } }))
            .await;
        browser
            .say(json!({ "id": first_id, "result": { "which": 1 } }))
            .await;

        assert_eq!(first.await.unwrap().unwrap()["which"], 1);
        assert_eq!(second.await.unwrap().unwrap()["which"], 2);
        assert_eq!(connection.waiting(), 0);
    }

    #[tokio::test]
    async fn a_call_given_up_on_leaves_nothing_behind() {
        let (connection, mut browser) = connected();
        let given_up = connection
            .call(None, "Slow.one", json!({}), Duration::from_millis(20))
            .await;
        assert!(
            matches!(given_up, Err(CallError::TimedOut { .. })),
            "{given_up:?}"
        );
        assert_eq!(connection.waiting(), 0, "the entry went with the future");

        let late = browser.sent().await["id"].clone();
        browser.say(json!({ "id": late, "result": {} })).await;

        let next = spawn_call(&connection, None, "Next.one");
        let id = browser.sent().await["id"].clone();
        browser
            .say(json!({ "id": id, "result": { "ok": true } }))
            .await;
        assert_eq!(next.await.unwrap().unwrap()["ok"], true);
    }

    #[tokio::test]
    async fn when_the_pipe_closes_every_call_fails_at_once() {
        let (connection, mut browser) = connected();
        let waiting = spawn_call(&connection, None, "Never.answered");
        let _ = browser.sent().await;
        drop(browser.frames);

        let failed = tokio::time::timeout(Duration::from_secs(1), waiting)
            .await
            .expect("at once, not at the timeout")
            .unwrap();
        assert!(
            matches!(failed, Err(CallError::Closed { .. })),
            "{failed:?}"
        );
        let later = connection.call(None, "After.it", json!({}), LONG).await;
        assert!(matches!(later, Err(CallError::Closed { .. })), "{later:?}");
        assert!(connection.closed().is_some());
    }

    #[tokio::test]
    async fn dropping_the_connection_closes_the_pipe() {
        let (connection, mut browser) = connected();
        drop(connection);
        let ended = tokio::time::timeout(Duration::from_secs(1), browser.commands.recv())
            .await
            .expect("at once");
        assert!(ended.is_none());
    }

    #[tokio::test]
    async fn a_crashed_tab_fails_only_its_own_calls() {
        let (connection, mut browser) = connected();
        let on_crashed = spawn_call(&connection, Some("A"), "Runtime.evaluate");
        let _ = browser.sent().await;
        let on_other = spawn_call(&connection, Some("B"), "Runtime.evaluate");
        let other_id = browser.sent().await["id"].clone();

        browser
            .say(json!({ "method": "Inspector.targetCrashed", "sessionId": "A", "params": {} }))
            .await;
        let crashed = on_crashed.await.unwrap();
        assert!(
            matches!(crashed, Err(CallError::TargetGone { .. })),
            "{crashed:?}"
        );

        browser
            .say(json!({ "id": other_id, "result": { "fine": true } }))
            .await;
        assert_eq!(on_other.await.unwrap().unwrap()["fine"], true);

        let again = connection
            .call(Some("A"), "Runtime.evaluate", json!({}), LONG)
            .await;
        assert!(
            matches!(again, Err(CallError::TargetGone { .. })),
            "{again:?}"
        );
        assert!(
            browser.quiet().await,
            "nothing was written for a session that is gone"
        );
    }

    #[tokio::test]
    async fn a_stopped_worker_is_not_a_lost_tab_and_is_let_go_again() {
        let (connection, mut browser) = connected();
        connection.set_on_attach(OnAttach {
            page: Vec::new(),
            worker: vec![("Network.setUserAgentOverride", json!({ "userAgent": "UA" }))],
        });
        browser.say(attach("S1", "sw", "service_worker")).await;
        for _ in 0..3 {
            let _ = browser.sent().await;
        }
        browser.say(attach("S2", "sw", "service_worker")).await;
        let _ = browser.sent().await;

        for session in ["S1", "S2"] {
            browser
                .say(json!({ "method": "Inspector.targetCrashed", "sessionId": session, "params": {} }))
                .await;
        }
        assert!(browser.quiet().await);
        connection.fire(Some("S1"), "Still.there", json!({}));
        assert_eq!(browser.sent().await["method"], "Still.there");

        for session in ["S2", "S1"] {
            browser
                .say(json!({
                    "method": "Inspector.targetReloadedAfterCrash",
                    "sessionId": session,
                    "params": {},
                }))
                .await;
            let only = browser.sent().await;
            assert_eq!(only["method"], "Runtime.runIfWaitingForDebugger");
            assert_eq!(only["sessionId"], session);
        }
        assert!(browser.quiet().await);
    }

    #[tokio::test]
    async fn a_crashed_page_that_reloads_is_given_nothing() {
        let (_connection, mut browser) = connected();
        browser
            .say(json!({
                "method": "Target.attachedToTarget",
                "params": {
                    "sessionId": "P",
                    "targetInfo": { "targetId": "tab", "type": "page" },
                    "waitingForDebugger": false,
                },
            }))
            .await;
        for method in [
            "Inspector.targetCrashed",
            "Inspector.targetReloadedAfterCrash",
        ] {
            browser
                .say(json!({ "method": method, "sessionId": "P", "params": {} }))
                .await;
        }
        assert!(browser.quiet().await);
    }

    #[tokio::test]
    async fn a_session_the_browser_forgot_fails_every_call_on_it() {
        let (connection, mut browser) = connected();
        let first = spawn_call(&connection, Some("C"), "One.call");
        let first_id = browser.sent().await["id"].clone();
        let second = spawn_call(&connection, Some("C"), "Two.call");
        let _ = browser.sent().await;

        browser
            .say(json!({
                "id": first_id,
                "error": { "code": -32001, "message": "Session with given id not found." },
            }))
            .await;
        assert!(matches!(
            first.await.unwrap(),
            Err(CallError::TargetGone { .. })
        ));
        assert!(matches!(
            second.await.unwrap(),
            Err(CallError::TargetGone { .. })
        ));

        let on_detached = spawn_call(&connection, Some("D"), "Three.call");
        let _ = browser.sent().await;
        browser
            .say(json!({
                "method": "Target.detachedFromTarget",
                "params": { "sessionId": "D", "targetId": "t-d" },
            }))
            .await;
        assert!(matches!(
            on_detached.await.unwrap(),
            Err(CallError::TargetGone { .. })
        ));
    }

    #[tokio::test]
    async fn a_refusal_is_the_answer_it_is() {
        let (connection, mut browser) = connected();
        let call = spawn_call(&connection, Some("E"), "Not.aMethod");
        let id = browser.sent().await["id"].clone();
        browser
            .say(json!({ "id": id, "error": { "code": -32601, "message": "not found" } }))
            .await;
        let refused = call.await.unwrap();
        assert!(
            matches!(refused, Err(CallError::Refused { .. })),
            "{refused:?}"
        );
        let fine = spawn_call(&connection, Some("E"), "Still.there");
        let id = browser.sent().await["id"].clone();
        browser.say(json!({ "id": id, "result": {} })).await;
        assert!(fine.await.unwrap().is_ok());
    }

    #[tokio::test]
    async fn an_answer_past_the_ceiling_fails_only_its_call() {
        let (connection, mut browser) = connected();
        let huge = spawn_call(&connection, None, "Storage.getCookies");
        let huge_id = browser.sent().await["id"].as_u64().unwrap();
        let small = spawn_call(&connection, None, "Browser.getVersion");
        let small_id = browser.sent().await["id"].clone();

        browser
            .frames
            .send(Frame::Oversized {
                head: format!(r#"{{"id":{huge_id},"result":{{"cookies":[{{"#).into_bytes(),
            })
            .await
            .unwrap();
        browser
            .say(json!({ "id": small_id, "result": { "ok": 1 } }))
            .await;

        assert!(matches!(
            huge.await.unwrap(),
            Err(CallError::TooLarge { .. })
        ));
        assert_eq!(small.await.unwrap().unwrap()["ok"], 1);
        assert!(connection.closed().is_none());
    }

    fn attach(session: &str, target: &str, kind: &str) -> Value {
        json!({
            "method": "Target.attachedToTarget",
            "params": {
                "sessionId": session,
                "targetInfo": { "targetId": target, "type": kind },
                "waitingForDebugger": true,
            },
        })
    }

    #[tokio::test]
    async fn a_target_is_released_while_nobody_is_waiting() {
        let (connection, mut browser) = connected();
        connection.set_on_attach(OnAttach {
            page: vec![(
                "Emulation.setUserAgentOverride",
                json!({ "userAgent": "UA" }),
            )],
            worker: vec![("Network.setUserAgentOverride", json!({ "userAgent": "UA" }))],
        });

        browser.say(attach("W", "worker-1", "worker")).await;
        let mut said = Vec::new();
        for _ in 0..3 {
            let command = browser.sent().await;
            assert_eq!(command["sessionId"], "W", "{command}");
            said.push(command["method"].as_str().unwrap().to_string());
        }
        assert_eq!(
            said,
            [
                "Network.setUserAgentOverride",
                "Target.setAutoAttach",
                "Runtime.runIfWaitingForDebugger",
            ]
        );
    }

    #[tokio::test]
    async fn a_target_attached_twice_is_dressed_once() {
        let (connection, mut browser) = connected();
        connection.set_on_attach(OnAttach {
            page: Vec::new(),
            worker: vec![("Network.setUserAgentOverride", json!({ "userAgent": "UA" }))],
        });
        browser.say(attach("S1", "sw", "service_worker")).await;
        for _ in 0..3 {
            let _ = browser.sent().await;
        }
        browser.say(attach("S2", "sw", "service_worker")).await;
        let only = browser.sent().await;
        assert_eq!(only["method"], "Runtime.runIfWaitingForDebugger");
        assert_eq!(only["sessionId"], "S2");
        assert!(browser.quiet().await);

        browser
            .say(json!({
                "method": "Target.detachedFromTarget",
                "params": { "sessionId": "S1", "targetId": "sw" },
            }))
            .await;
        let moved = browser.sent().await;
        assert_eq!(moved["method"], "Network.setUserAgentOverride");
        assert_eq!(moved["sessionId"], "S2");
        assert_eq!(browser.sent().await["method"], "Target.setAutoAttach");
        assert!(browser.quiet().await);

        browser.say(attach("S3", "sw", "service_worker")).await;
        let _ = browser.sent().await;
        browser
            .say(json!({
                "method": "Target.detachedFromTarget",
                "params": { "sessionId": "S3", "targetId": "sw" },
            }))
            .await;
        assert!(browser.quiet().await);
    }

    #[tokio::test]
    async fn a_target_attached_before_the_plan_is_only_registered() {
        let (_connection, mut browser) = connected();
        browser
            .say(json!({
                "method": "Target.attachedToTarget",
                "params": {
                    "sessionId": "P",
                    "targetInfo": { "targetId": "tab", "type": "page" },
                    "waitingForDebugger": false,
                },
            }))
            .await;
        assert!(browser.quiet().await);
    }

    #[tokio::test]
    async fn a_paused_request_is_refused() {
        let (_connection, mut browser) = connected();
        browser
            .say(json!({
                "method": "Fetch.requestPaused",
                "sessionId": "T",
                "params": { "requestId": "interception-7" },
            }))
            .await;
        let refused = browser.sent().await;
        assert_eq!(refused["method"], "Fetch.failRequest");
        assert_eq!(refused["sessionId"], "T");
        assert_eq!(refused["params"]["requestId"], "interception-7");
        assert_eq!(refused["params"]["errorReason"], "BlockedByClient");
    }

    #[tokio::test]
    async fn a_paused_request_the_rule_lets_through_goes_on() {
        let (connection, mut browser) = connected();
        connection.set_pause_rule(Arc::new(|params: &Value| {
            if params["request"]["method"] == "GET" {
                Paused::Continue
            } else {
                Paused::Fail("not a GET".to_string())
            }
        }));
        browser
            .say(json!({
                "method": "Fetch.requestPaused",
                "sessionId": "T",
                "params": { "requestId": "interception-8", "request": { "method": "GET" } },
            }))
            .await;
        let continued = browser.sent().await;
        assert_eq!(continued["method"], "Fetch.continueRequest");
        assert_eq!(continued["sessionId"], "T");
        assert_eq!(continued["params"]["requestId"], "interception-8");
        assert!(browser.quiet().await, "one answer per pause");
    }

    #[tokio::test]
    async fn a_paused_request_the_rule_fails_is_refused() {
        let (connection, mut browser) = connected();
        connection.set_pause_rule(Arc::new(|_: &Value| Paused::Fail("anything".to_string())));
        browser
            .say(json!({
                "method": "Fetch.requestPaused",
                "sessionId": "T",
                "params": { "requestId": "interception-9", "request": { "method": "POST" } },
            }))
            .await;
        let refused = browser.sent().await;
        assert_eq!(refused["method"], "Fetch.failRequest");
        assert_eq!(refused["sessionId"], "T");
        assert_eq!(refused["params"]["requestId"], "interception-9");
        assert_eq!(refused["params"]["errorReason"], "BlockedByClient");
        assert!(browser.quiet().await, "one answer per pause");
    }

    impl Fake {
        async fn sent_at_last(&mut self) -> Value {
            let message = tokio::time::timeout(VIDEO_HELD_FOR * 4, self.commands.recv())
                .await
                .expect("a command in the end")
                .expect("the connection is open");
            serde_json::from_slice(&message).expect("a command is JSON")
        }
    }

    fn paused_video(request: &str) -> Value {
        json!({
            "method": "Fetch.requestPaused",
            "sessionId": "T",
            "params": { "requestId": request, "resourceType": "Media" },
        })
    }

    #[tokio::test(start_paused = true)]
    async fn a_video_refused_again_and_again_is_held_first() {
        let (connection, mut browser) = connected();
        connection.set_pause_rule(Arc::new(|_: &Value| {
            Paused::Fail(Paused::VIDEO.to_string())
        }));
        for n in 0..VIDEOS_REFUSED_AT_ONCE {
            browser.say(paused_video(&format!("first-{n}"))).await;
            let refused = browser.sent().await;
            assert_eq!(refused["method"], "Fetch.failRequest");
            assert_eq!(refused["params"]["requestId"], format!("first-{n}"));
        }

        browser.say(paused_video("again")).await;
        let asked = tokio::time::Instant::now();
        assert!(browser.quiet().await, "held, not refused yet");
        let refused = browser.sent_at_last().await;
        assert_eq!(refused["method"], "Fetch.failRequest");
        assert_eq!(refused["sessionId"], "T");
        assert_eq!(refused["params"]["requestId"], "again");
        assert_eq!(refused["params"]["errorReason"], "BlockedByClient");
        assert!(asked.elapsed() >= VIDEO_HELD_FOR, "{:?}", asked.elapsed());

        browser
            .say(json!({
                "method": "Fetch.requestPaused",
                "sessionId": "U",
                "params": { "requestId": "elsewhere", "resourceType": "Media" },
            }))
            .await;
        let asked = tokio::time::Instant::now();
        assert_eq!(browser.sent().await["params"]["requestId"], "elsewhere");
        assert!(asked.elapsed() < VIDEO_HELD_FOR);
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_document_is_refused_its_first_videos_at_once() {
        let (connection, mut browser) = connected();
        browser
            .say(json!({
                "method": "Target.attachedToTarget",
                "params": {
                    "sessionId": "T",
                    "targetInfo": { "targetId": "tab", "type": "page" },
                    "waitingForDebugger": false,
                },
            }))
            .await;
        connection.set_pause_rule(Arc::new(|params: &Value| {
            if params["resourceType"] == "Document" {
                Paused::Continue
            } else {
                Paused::Fail(Paused::VIDEO.to_string())
            }
        }));
        for n in 0..VIDEOS_REFUSED_AT_ONCE {
            browser.say(paused_video(&format!("first-{n}"))).await;
            let _ = browser.sent().await;
        }
        let document = |request: &str, frame: &str| {
            json!({
                "method": "Fetch.requestPaused",
                "sessionId": "T",
                "params": { "requestId": request, "resourceType": "Document", "frameId": frame },
            })
        };
        browser.say(document("a frame's", "a frame")).await;
        assert_eq!(browser.sent().await["method"], "Fetch.continueRequest");
        browser.say(paused_video("held")).await;
        assert!(browser.quiet().await, "held, not refused yet");
        assert_eq!(browser.sent_at_last().await["params"]["requestId"], "held");

        browser.say(document("the tab's", "tab")).await;
        assert_eq!(browser.sent().await["method"], "Fetch.continueRequest");
        browser.say(paused_video("after")).await;
        let asked = tokio::time::Instant::now();
        assert_eq!(browser.sent().await["params"]["requestId"], "after");
        assert!(asked.elapsed() < VIDEO_HELD_FOR);
    }

    #[tokio::test(start_paused = true)]
    async fn no_more_videos_are_held_than_the_most() {
        let (connection, mut browser) = connected();
        connection.set_pause_rule(Arc::new(|_: &Value| {
            Paused::Fail(Paused::VIDEO.to_string())
        }));
        for n in 0..VIDEOS_REFUSED_AT_ONCE {
            browser.say(paused_video(&format!("first-{n}"))).await;
            let _ = browser.sent().await;
        }
        for n in 0..VIDEOS_HELD {
            browser.say(paused_video(&format!("held-{n}"))).await;
        }
        browser.say(paused_video("one too many")).await;
        let asked = tokio::time::Instant::now();
        assert_eq!(browser.sent().await["params"]["requestId"], "one too many");
        assert!(asked.elapsed() < VIDEO_HELD_FOR);

        let mut refused = Vec::new();
        for _ in 0..VIDEOS_HELD {
            refused.push(browser.sent_at_last().await["params"]["requestId"].to_string());
        }
        refused.sort();
        refused.dedup();
        assert_eq!(refused.len(), VIDEOS_HELD);
        assert!(asked.elapsed() >= VIDEO_HELD_FOR);
    }

    #[tokio::test]
    async fn a_pause_after_an_event_is_judged_once_the_observer_heard_it() {
        let (connection, mut browser) = connected();
        let refused = Arc::new(Mutex::new(false));
        let heard = Arc::clone(&refused);
        connection.observe(
            "T",
            Arc::new(move |event: &Event| {
                if event.params["response"]["status"] == 429 {
                    *heard.lock().unwrap() = true;
                }
            }),
        );
        let judged = Arc::clone(&refused);
        connection.set_pause_rule(Arc::new(move |_: &Value| {
            if *judged.lock().unwrap() {
                Paused::Fail("after a 429".to_string())
            } else {
                Paused::Continue
            }
        }));
        browser
            .say(json!({
                "method": "Network.responseReceived",
                "sessionId": "T",
                "params": { "requestId": "1", "response": { "status": 429 } },
            }))
            .await;
        browser
            .say(json!({
                "method": "Fetch.requestPaused",
                "sessionId": "T",
                "params": { "requestId": "interception-10", "request": { "method": "GET" } },
            }))
            .await;
        assert_eq!(browser.sent().await["method"], "Fetch.failRequest");
    }

    #[tokio::test]
    async fn an_observer_hears_its_session_and_the_browser_until_the_session_goes() {
        let (connection, mut browser) = connected();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let told = Arc::clone(&heard);
        connection.observe(
            "T",
            Arc::new(move |event: &Event| {
                told.lock().unwrap().push(event.params["n"].as_u64());
            }),
        );
        for (n, session) in [(1, Some("T")), (2, None), (3, Some("U"))] {
            let mut message = json!({ "method": "Network.dataReceived", "params": { "n": n } });
            if let Some(session) = session {
                message["sessionId"] = json!(session);
            }
            browser.say(message).await;
        }
        browser
            .say(json!({ "method": "Target.detachedFromTarget", "params": { "sessionId": "T" } }))
            .await;
        browser
            .say(
                json!({ "method": "Network.dataReceived", "sessionId": "T", "params": { "n": 4 } }),
            )
            .await;
        let call = spawn_call(&connection, None, "Browser.getVersion");
        let id = browser.sent().await["id"].clone();
        browser.say(json!({ "id": id, "result": {} })).await;
        call.await.unwrap().unwrap();
        assert_eq!(*heard.lock().unwrap(), [Some(1), Some(2)]);
    }

    #[tokio::test]
    async fn events_reach_their_session_and_never_hold_up_answers() {
        let (connection, mut browser) = connected();
        let mut on_a = connection.subscribe(Some("A"), 1);
        let mut on_b = connection.subscribe(Some("B"), 8);

        for n in 0..5 {
            browser
                .say(json!({ "method": "Network.dataReceived", "sessionId": "A", "params": { "n": n } }))
                .await;
        }
        browser
            .say(json!({ "method": "Network.dataReceived", "sessionId": "B", "params": { "n": 99 } }))
            .await;
        let call = spawn_call(&connection, None, "Answered.anyway");
        let id = browser.sent().await["id"].clone();
        browser.say(json!({ "id": id, "result": {} })).await;
        assert!(
            call.await.unwrap().is_ok(),
            "a full subscriber held nothing up"
        );

        assert_eq!(on_a.recv().await.unwrap().params["n"], 0);
        assert!(
            on_a.try_recv().is_err(),
            "the rest did not fit and were dropped"
        );
        assert_eq!(on_b.recv().await.unwrap().params["n"], 99);
    }

    #[tokio::test]
    async fn nothing_the_browser_says_stops_the_reader() {
        let (connection, mut browser) = connected();
        connection.set_on_attach(OnAttach::default());
        let call = spawn_call(&connection, None, "Browser.getVersion");
        let id = browser.sent().await["id"].clone();

        for junk in [
            &b"not json"[..],
            b"",
            b"[]",
            b"{\"id\":\"7\"}",
            b"{\"id\":-1}",
            b"{\"method\":42}",
            b"{\"method\":\"Target.attachedToTarget\"}",
            b"{\"method\":\"Target.attachedToTarget\",\"params\":{\"sessionId\":7}}",
            b"{\"method\":\"Target.detachedFromTarget\",\"params\":null}",
            b"{\"method\":\"Fetch.requestPaused\",\"params\":{}}",
            b"{\"method\":\"Inspector.targetCrashed\"}",
            b"{\"id\":99999,\"error\":{\"code\":-32001}}",
        ] {
            browser
                .frames
                .send(Frame::Message(junk.to_vec()))
                .await
                .unwrap();
        }
        browser
            .frames
            .send(Frame::Oversized {
                head: b"{\"method\":".to_vec(),
            })
            .await
            .unwrap();
        browser
            .say(json!({ "id": id, "result": { "still": "here" } }))
            .await;
        assert_eq!(call.await.unwrap().unwrap()["still"], "here");
        assert!(connection.closed().is_none());
    }

    #[test]
    fn the_id_is_read_off_the_head_of_a_message() {
        assert_eq!(id_in_head(br#"{"id":42,"result":{"#), Some(42));
        assert_eq!(id_in_head(br#"{"method":"Network.x","params":{"#), None);
        assert_eq!(id_in_head(br#"{"id":"#), None);
        assert_eq!(id_in_head(b""), None);
    }
}
