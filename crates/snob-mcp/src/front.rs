//! The MCP server's in-process engine environment and per-call [`Front`].
//!
//! Every inline tool runs on `snob-engine` on the server's one runtime
//! ([`on_the_engine`]), raced in the originating request task so:
//! - progress updates from `snob_engine::runtime::host::Progress` flow through
//!   an unbounded channel to `peer.notify_progress(...)` in the request task;
//! - notices from `snob_engine::runtime::host::Notices` are scoped via
//!   `host::with_notices(...)` per task and never leak between concurrent calls;
//! - cancellation links both the per-call `context.ct` and the server's
//!   `closing` token into a single `CancelToken` handed to the engine;
//! - consent is never prompted here (`NobodyToAsk`): MCP elicitation / HMAC
//!   tickets in `seal` confirm actions before the engine is entered.
//!
//! **The engine opens at the first call, once** ([`ServerEnv::engine`]): a
//! server a client only lists settles nothing and starts nothing, and it
//! installs no signal handler of its own (`http.rs` keeps the one it has).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context as _, Result};
use rmcp::Peer;
use rmcp::RoleServer;
use rmcp::model::{ProgressNotificationParam, ProgressToken};
use snob_core::Epoch;
use snob_core::model::{ListKind, StopReason};
use snob_engine::api::CancelToken;
use snob_engine::browser::owner;
use snob_engine::runtime::account::{AccountList, Registry, list_accounts, resolve_if_any};
use snob_engine::runtime::app::{App, OpenConfig};
use snob_engine::runtime::host::{self, Front, NobodyToAsk, Notices, Progress, Served, Wait};
use snob_engine::runtime::pager::{Event, Limited};
use snob_engine::runtime::paths::{AccountPaths, AppPaths};
use snob_engine::runtime::secrets::SecretStore;
use snob_engine::runtime::sentences;
use snob_engine::runtime::tls::Trust;
use snob_engine::{Engine, EngineConfig, Helper, Layout, Transport};
use tokio::sync::{OnceCell, mpsc};

use crate::HEARTBEAT;
use crate::child::Launch;

/// What the MCP server shares across inline calls: resolved filesystem paths,
/// secret storage, global child arguments, and the engine, opened at the
/// first call.
pub struct ServerEnv {
    pub exe: PathBuf,
    pub globals: Vec<OsString>,
    pub paths: AppPaths,
    pub secrets: SecretStore,
    pub isolated: bool,
    /// How long a call may wait for the request budget (`Waits::call`).
    max_wait: Duration,
    /// The day's cap on an agent's writes (`--max-writes-per-day`).
    writes_a_day: u32,
    /// The server's stop, which every call's cancel is a child of.
    stop: CancelToken,
    engine: OnceCell<Engine>,
}

impl std::fmt::Debug for ServerEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerEnv")
            .field("exe", &self.exe)
            .field("paths", &self.paths)
            .field("isolated", &self.isolated)
            .finish_non_exhaustive()
    }
}

impl ServerEnv {
    /// Builds an environment from `launch`, discovering paths (or honoring an
    /// isolated root flag in `launch.globals`) without starting any browser yet.
    pub fn from_launch(launch: &Launch, secrets: Option<&SecretStore>) -> Result<Self> {
        let isolated_root = isolated_root_in(&launch.globals);
        let isolated = isolated_root.is_some();
        let no_keyring = isolated || launch.globals.iter().any(|arg| arg == "--no-keyring");
        let paths = match &isolated_root {
            Some(root) => AppPaths::rooted_at(root),
            None => AppPaths::discover()?,
        };
        let secrets = match secrets {
            Some(store) => store.clone(),
            None => {
                let store = SecretStore::new(paths.clone(), no_keyring);
                match &isolated_root {
                    Some(root) => store.with_service(&isolated_service_for(root)),
                    None => store,
                }
            }
        };
        Ok(Self {
            exe: launch.exe.clone(),
            globals: launch.globals.clone(),
            paths,
            secrets,
            isolated,
            max_wait: crate::MAX_WAIT,
            writes_a_day: snob_engine::runtime::mcp_acts::WRITES_A_DAY,
            stop: CancelToken::default(),
            engine: OnceCell::new(),
        })
    }

    /// Replaces the secret store (used by HTTP mode, which already built a
    /// `SecretStore` from CLI wiring).
    pub fn with_secrets(&self, secrets: &SecretStore) -> Self {
        Self {
            exe: self.exe.clone(),
            globals: self.globals.clone(),
            paths: self.paths.clone(),
            secrets: secrets.clone(),
            isolated: self.isolated,
            max_wait: self.max_wait,
            writes_a_day: self.writes_a_day,
            stop: self.stop.clone(),
            engine: OnceCell::new(),
        }
    }

    /// The engine this server opens, waiting at most `max_wait` for the
    /// budget in a call, capped at `writes_a_day` writes, and stopped by `stop`.
    #[must_use]
    pub fn serving(mut self, max_wait: Duration, writes_a_day: u32, stop: CancelToken) -> Self {
        self.max_wait = max_wait;
        self.writes_a_day = writes_a_day;
        self.stop = stop;
        self
    }

    /// The engine, opened at the first call and **once, whatever calls come
    /// together**: the browsers' owner, the jobs and an automation's run are
    /// this binary with the server's flags, a pending layout is settled, the
    /// trust is the one this run was started with, and nobody is waiting
    /// on the other side.
    pub async fn engine(&self) -> Result<&Engine> {
        self.engine
            .get_or_try_init(|| async { Ok(Engine::open(self.config()?).await?.engine) })
            .await
    }

    /// Whether [`Self::engine`] has opened the engine, which asking does not.
    pub fn opened(&self) -> bool {
        self.engine.initialized()
    }

    /// What [`Self::engine`] opens the engine with.
    pub(crate) fn config(&self) -> Result<EngineConfig> {
        Ok(EngineConfig {
            paths: self.paths.clone(),
            secrets: self.secrets.clone(),
            trust: trust_in(&self.globals)?,
            helper: Some(Helper {
                program: self.exe.clone(),
                globals: settings_from_globals(&self.globals),
                owner_globals: owner_globals(&self.globals),
            }),
            transport: Transport::from_env(),
            layout: Layout::Settle,
            attended: false,
            limits: OpenConfig {
                max_wait: Some(self.max_wait),
                spend_alone: true,
            },
            writes_a_day: self.writes_a_day,
            notices: Arc::new(TracingNotices),
            stop: self.stop.clone(),
        })
    }

    /// Closes the browsers this server's engine used, when it opened one.
    pub async fn shutdown(&self) {
        if let Some(engine) = self.engine.get() {
            engine.close().await;
        }
    }

    /// Writes back what the browsers kept current for the accounts a call
    /// sent as, with every browser and the link to their owner left as they
    /// are: **a server runs for days, or is killed**, and would otherwise
    /// store what they rotated only when it leaves ([`Self::shutdown`]).
    pub async fn write_back(&self) {
        if self.engine.initialized() {
            owner::write_back(&self.secrets, &self.paths).await;
        }
    }

    /// Resolves the account named by `acting_account` (already combining
    /// `as_account` and server `pinned`), or the active one, returning
    /// `sentences::no_session` when none is registered.
    pub fn resolve_account(&self, acting_account: Option<&str>) -> Result<AccountPaths> {
        let registry = Registry::load(&self.paths)?;
        let viewer =
            resolve_if_any(acting_account, None, &registry)?.ok_or_else(sentences::no_session)?;
        Ok(self.paths.account(viewer.pk))
    }

    /// Resolves the account when any is signed in, returning `None` when none
    /// is registered (e.g. `snob_status` / `snob_whoami` with no session).
    pub fn resolve_optional_account(
        &self,
        acting_account: Option<&str>,
    ) -> Result<Option<AccountPaths>> {
        let registry = Registry::load(&self.paths)?;
        Ok(resolve_if_any(acting_account, None, &registry)?
            .map(|viewer| self.paths.account(viewer.pk)))
    }

    /// The pk of the account `acting_account` resolves to now, the active
    /// one when it names none; `None` when no account is registered.
    pub fn resolve_pk(&self, acting_account: Option<&str>) -> Result<Option<snob_core::Pk>> {
        let registry = Registry::load(&self.paths)?;
        Ok(resolve_if_any(acting_account, None, &registry)?.map(|viewer| viewer.pk))
    }

    /// Lists every registered account on this computer.
    pub fn list_accounts(&self, acting_account: Option<&str>) -> Result<AccountList> {
        list_accounts(&self.secrets, &self.paths, acting_account, None)
    }

    /// Opens an [`App`] on `account` with the call's request wait bound, and
    /// the account's spend lock when the call may reach Instagram
    /// ([`McpFront::spends_alone`]).
    pub fn open_app(
        &self,
        account: &AccountPaths,
        front: &McpFront,
        max_wait: Duration,
    ) -> Result<Option<App>> {
        App::open_with(
            &self.secrets.session_of(account),
            account,
            || front.to_host(),
            OpenConfig {
                max_wait: Some(max_wait),
                spend_alone: front.spends_alone,
            },
        )
    }

    /// Resolves `acting_account` and opens an [`App`] ready for online
    /// requests.
    pub fn open_online(
        &self,
        acting_account: Option<&str>,
        max_wait: Duration,
        front: &McpFront,
    ) -> Result<App> {
        let account = self.resolve_account(acting_account)?;
        self.open_app(&account, front, max_wait)?
            .ok_or_else(sentences::no_session)
    }
}

/// What a cached/stored list walk reported through [`Progress::served`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedRecord {
    pub list: ListKind,
    pub from: String,
    pub taken_at: Epoch,
    pub cooldown_until: Option<Epoch>,
    pub reason: StopReason,
    pub own_changes: usize,
    pub limited: Option<Limited>,
    /// How many accounts the walk that served it read in this call, and of
    /// how many the list declared: what the command line's `served` line
    /// says beside it, nothing for a list that was not walked now.
    pub accounts: usize,
    pub of: Option<u64>,
}

/// Progress notification sent from [`McpProgress`] to the originating task.
#[derive(Debug, Clone)]
pub struct ProgressUpdate {
    pub progress: f64,
    pub total: Option<f64>,
    pub message: Option<String>,
}

/// A task-scoped [`Notices`] sink that records warnings/infos and logs them via
/// `tracing` without touching standard output or colliding across requests.
#[derive(Debug, Default)]
pub struct McpNotices {
    /// Each line, and whether it was a warning.
    lines: Mutex<Vec<(bool, String)>>,
}

impl McpNotices {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns any notice lines captured during the call.
    pub fn lines(&self) -> Vec<String> {
        self.held()
            .iter()
            .map(|(warning, line)| {
                if *warning {
                    format!("warning: {line}")
                } else {
                    line.clone()
                }
            })
            .collect()
    }

    /// The warnings alone, as the engine said them: what a call that went
    /// on past something it could not do hands the agent
    /// (`answer::with_warnings`).
    pub fn warnings(&self) -> Vec<String> {
        self.held()
            .into_iter()
            .filter_map(|(warning, line)| warning.then_some(line))
            .collect()
    }

    fn held(&self) -> Vec<(bool, String)> {
        self.lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn push(&self, warning: bool, line: &str) {
        self.lines
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push((warning, line.to_string()));
    }
}

impl Notices for McpNotices {
    fn info(&self, line: &str) {
        tracing::info!(target: "snob_mcp::front", "{line}");
        self.push(false, line);
    }

    fn warn(&self, line: &str) {
        tracing::warn!(target: "snob_mcp::front", "{line}");
        self.push(true, line);
    }
}

/// A [`Progress`] sink mapping engine walk/wait events to `ProgressUpdate`
/// messages and capturing [`ServedRecord`]s for structured JSON output.
pub struct McpProgress {
    tx: mpsc::UnboundedSender<ProgressUpdate>,
    notices: Arc<McpNotices>,
    served: Mutex<Vec<ServedRecord>>,
    seen_total: Mutex<Option<f64>>,
    step_count: Mutex<u64>,
    /// How many accounts the walk under way has read, and of how many.
    read: Mutex<(usize, Option<u64>)>,
}

impl McpProgress {
    pub fn new(tx: mpsc::UnboundedSender<ProgressUpdate>, notices: Arc<McpNotices>) -> Self {
        Self {
            tx,
            notices,
            served: Mutex::new(Vec::new()),
            seen_total: Mutex::new(None),
            step_count: Mutex::new(0),
            read: Mutex::new((0, None)),
        }
    }

    fn read(&self) -> std::sync::MutexGuard<'_, (usize, Option<u64>)> {
        self.read
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Returns every [`ServedRecord`] announced during the run.
    pub fn served_records(&self) -> Vec<ServedRecord> {
        self.served
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn emit(&self, progress: f64, total: Option<f64>, message: Option<String>) {
        let _ = self.tx.send(ProgressUpdate {
            progress,
            total,
            message,
        });
    }

    fn bump(&self, message: String) {
        let mut count = self
            .step_count
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *count = count.saturating_add(1);
        let total = *self
            .seen_total
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.emit(*count as f64, total, Some(message));
    }
}

impl Progress for McpProgress {
    fn event(&self, event: &Event) {
        match event {
            Event::Started { estimated, resumed } => {
                *self.read() = (0, *estimated);
                let total = estimated.map(|n| n as f64);
                *self
                    .seen_total
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = total;
                let msg = if *resumed {
                    "resumed walk".to_string()
                } else {
                    "started walk".to_string()
                };
                self.emit(0.0, total, Some(msg));
            }
            Event::Page {
                number,
                running_total,
                ..
            } => {
                self.read().0 = *running_total;
                let total = *self
                    .seen_total
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                self.emit(
                    *running_total as f64,
                    total,
                    Some(format!("page {number} ({running_total} accounts)")),
                );
            }
            Event::Waiting { duration, .. } => {
                self.bump(format!(
                    "waiting {}",
                    snob_core::duration::format(*duration)
                ));
            }
            Event::Retrying { attempt, after, .. } => {
                self.bump(format!(
                    "retrying (attempt {attempt}) in {}",
                    snob_core::duration::format(*after)
                ));
            }
            Event::Warning(warning) => {
                self.notices.warn(&format!("{warning:?}"));
            }
            Event::Resumed { slept } => {
                self.bump(format!(
                    "resumed after {}",
                    snob_core::duration::format(*slept)
                ));
            }
            Event::Finished { pages, users, .. } => {
                self.read().0 = *users;
                let total = *self
                    .seen_total
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                self.emit(
                    *users as f64,
                    total,
                    Some(format!("finished ({pages} pages, {users} accounts)")),
                );
            }
        }
    }

    fn warn(&self, text: &str) {
        self.notices.warn(text);
    }

    fn waiting(&self, wait: Wait, duration: Duration) {
        let what = match wait {
            Wait::Budget => "waiting for request budget",
            Wait::LinkToOpen => "waiting for link to open",
            Wait::LogIn => "waiting for login",
        };
        self.bump(format!(
            "{what} ({})",
            snob_core::duration::format(duration)
        ));
    }

    fn begin(&self, subject: &str) {
        self.bump(subject.to_string());
    }

    fn walking(&self, list: ListKind) {
        self.bump(format!("walking {list}"));
    }

    fn served(&self, served: &Served<'_>) {
        let (accounts, of) = std::mem::take(&mut *self.read());
        self.served
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(ServedRecord {
                list: served.list,
                from: served.from.to_string(),
                taken_at: served.taken_at,
                cooldown_until: served.cooldown_until,
                reason: served.reason,
                own_changes: served.own_changes,
                limited: served.limited,
                accounts,
                of,
            });
    }

    fn finish(&self) {}

    fn paused(&self, f: &mut dyn FnMut()) {
        f();
    }
}

/// Bundles the MCP front pieces for a single tool invocation.
#[derive(Clone)]
pub struct McpFront {
    pub progress: Arc<McpProgress>,
    pub notices: Arc<McpNotices>,
    pub cancel: CancelToken,
    /// The call may reach Instagram (`tools::Plan::spends`), so it takes the
    /// account's `spend.lock` and refuses while another run holds it. **A
    /// call that sends nothing never takes it**: a stored list, a dry run,
    /// the history, the status.
    pub spends_alone: bool,
}

impl McpFront {
    /// Creates a new front and its progress update receiver for one call.
    pub fn new(
        cancel: CancelToken,
        spends_alone: bool,
    ) -> (Self, mpsc::UnboundedReceiver<ProgressUpdate>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let notices = Arc::new(McpNotices::new());
        let progress = Arc::new(McpProgress::new(tx, Arc::clone(&notices)));
        (
            Self {
                progress,
                notices,
                cancel,
                spends_alone,
            },
            rx,
        )
    }

    /// Converts this MCP front into the engine's [`Front`] using [`NobodyToAsk`].
    pub fn to_host(&self) -> Front {
        Front {
            progress: Arc::clone(&self.progress) as Arc<dyn Progress>,
            ask: Arc::new(NobodyToAsk),
            notices: Arc::clone(&self.notices) as Arc<dyn Notices>,
            cancel: Some(self.cancel.clone()),
        }
    }
}

/// Runs engine work on the server's own runtime, on a blocking thread of it,
/// with task-scoped `notices`: an engine future need not be `Send`.
///
/// **Never on a runtime of the call's own**: the engine keeps process-wide
/// state bound to the runtime that made it (the link to the owner of the
/// browsers, its reader and writer, the browsers this process runs itself),
/// and a runtime dropped after one call would leave the next one a link
/// whose tasks are gone.
///
/// **A caller that stops waiting stops the work** (`front.cancel`): the SDK
/// drops a call's handler when its client goes, and work nobody waits for
/// would run on unseen while the server leaves under it.
pub async fn on_the_engine<T, Fut>(
    front: &McpFront,
    work: impl FnOnce() -> Fut + Send + 'static,
) -> Result<T>
where
    T: Send + 'static,
    Fut: std::future::Future<Output = Result<T>>,
{
    struct StopsUnwatched(Option<CancelToken>);
    impl Drop for StopsUnwatched {
        fn drop(&mut self) {
            if let Some(cancel) = self.0.take() {
                cancel.cancel();
            }
        }
    }
    let mut unwatched = StopsUnwatched(Some(front.cancel.clone()));
    let notices = Arc::clone(&front.notices) as Arc<dyn Notices>;
    let handle = tokio::runtime::Handle::current();
    let done =
        tokio::task::spawn_blocking(move || handle.block_on(host::with_notices(notices, work())))
            .await;
    unwatched.0 = None;
    done?
}

/// Runs `future` inside the originating request task with task-scoped engine
/// notices, forwarding progress notifications (and heartbeats) via `peer` and
/// bridging both `context_ct` and `server_closing` into `front.cancel`.
pub async fn run_in_front<T, Fut, C>(
    front: McpFront,
    mut rx: mpsc::UnboundedReceiver<ProgressUpdate>,
    call_canceled: C,
    server_closing: CancelToken,
    peer: Peer<RoleServer>,
    token: Option<ProgressToken>,
    future: Fut,
) -> T
where
    Fut: std::future::Future<Output = T>,
    C: std::future::Future<Output = ()>,
{
    let work = host::with_notices(Arc::clone(&front.notices) as Arc<dyn Notices>, future);
    tokio::pin!(work);
    tokio::pin!(call_canceled);

    let mut heartbeat = tokio::time::interval(HEARTBEAT);
    heartbeat.tick().await;
    let started = tokio::time::Instant::now();
    let mut last_progress = Rising::default();
    let mut last_total: Option<f64> = None;
    let mut rx_closed = false;
    let mut peer_closed = false;

    loop {
        tokio::select! {
            biased;
            res = &mut work => {
                while let Ok(update) = rx.try_recv() {
                    if !peer_closed
                        && emit_progress(
                            &peer,
                            token.as_ref(),
                            &mut last_progress,
                            &mut last_total,
                            update,
                        )
                        .await
                        .is_err()
                    {
                        peer_closed = true;
                    }
                }
                return res;
            }
            maybe_update = rx.recv(), if !rx_closed => {
                match maybe_update {
                    Some(update) => {
                        if !peer_closed
                            && emit_progress(
                                &peer,
                                token.as_ref(),
                                &mut last_progress,
                                &mut last_total,
                                update,
                            )
                            .await
                            .is_err()
                        {
                            peer_closed = true;
                        }
                    }
                    None => rx_closed = true,
                }
            }
            _ = heartbeat.tick(), if !peer_closed => {
                if let Some(tok) = &token {
                    let secs = started.elapsed().as_secs();
                    let sent = last_progress.beat();
                    let mut param = ProgressNotificationParam::new(tok.clone(), sent)
                        .with_message(format!("still running after {secs} s"));
                    if let Some(total) = total_beside(last_total, sent) {
                        param = param.with_total(total);
                    }
                    if peer.notify_progress(param).await.is_err() {
                        peer_closed = true;
                    }
                }
            }
            () = &mut call_canceled, if !front.cancel.is_canceled() => {
                front.cancel.cancel();
            }
            () = server_closing.canceled(), if !front.cancel.is_canceled() => {
                front.cancel.cancel();
            }
        }
    }
}

async fn emit_progress(
    peer: &Peer<RoleServer>,
    token: Option<&ProgressToken>,
    last_progress: &mut Rising,
    last_total: &mut Option<f64>,
    update: ProgressUpdate,
) -> Result<(), ()> {
    if update.total.is_some() {
        *last_total = update.total;
    }
    let Some(tok) = token else {
        return Ok(());
    };
    let sent = last_progress.next(update.progress);
    let mut param = ProgressNotificationParam::new(tok.clone(), sent);
    if let Some(total) = total_beside(*last_total, sent) {
        param = param.with_total(total);
    }
    if let Some(msg) = update.message {
        param = param.with_message(msg);
    }
    peer.notify_progress(param).await.map_err(|_| ())
}

/// The progress values one call sends, **each above the one before**, as
/// every revision has it ("The `progress` value MUST increase with each
/// notification"): the engine's own go back to zero when a second list
/// starts, a wait counts its steps from one, and a heartbeat has nothing new
/// to say but that the call is alive.
#[derive(Debug, Default)]
pub(crate) struct Rising {
    last: Option<f64>,
}

impl Rising {
    /// `value` when it is above the last value sent, else a step past that.
    pub(crate) fn next(&mut self, value: f64) -> f64 {
        let next = match self.last {
            Some(last) if value.is_nan() || value <= last => step_past(last),
            Some(_) => value,
            None if value.is_finite() && value >= 0.0 => value,
            None => 0.0,
        };
        self.last = Some(next);
        next
    }

    /// What a heartbeat sends: a step past the last value, zero before any.
    pub(crate) fn beat(&mut self) -> f64 {
        let next = self.last.map_or(0.0, step_past);
        self.last = Some(next);
        next
    }
}

/// The total sent beside `sent`: none once the value has passed it (a second
/// list's count stepped past the first's end), where a total would read as
/// more than all of it.
fn total_beside(total: Option<f64>, sent: f64) -> Option<f64> {
    total.filter(|total| *total >= sent)
}

/// The next thousandth above `last`, so a count stepped past reads as that
/// count still; past where a thousandth is lost, the next number there is.
fn step_past(last: f64) -> f64 {
    let mut thousandths = (last * 1000.0).floor() + 1.0;
    for _ in 0..2 {
        let next = thousandths / 1000.0;
        if next > last {
            return next;
        }
        thousandths += 1.0;
    }
    last.next_up()
}

fn isolated_root_in(globals: &[OsString]) -> Option<PathBuf> {
    let mut iter = globals.iter();
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        if text == "--sandbox-root" {
            return iter.next().map(PathBuf::from);
        }
        if let Some(rest) = text.strip_prefix("--sandbox-root=") {
            return Some(PathBuf::from(rest));
        }
    }
    None
}

fn isolated_service_for(root: &Path) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in root.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("snob-ig-sandbox-{hash:016x}")
}

fn settings_from_globals(globals: &[OsString]) -> Vec<OsString> {
    let mut out = Vec::new();
    let mut iter = globals.iter();
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        if text == "--account" || text == "--max-wait" {
            let _ = iter.next();
            continue;
        }
        if text.starts_with("--account=") || text.starts_with("--max-wait=") {
            continue;
        }
        out.push(arg.clone());
    }
    out
}

/// What the browsers' owner is started with ahead of its command: the
/// sandbox root and `--verbose`, as the server was given them.
fn owner_globals(globals: &[OsString]) -> Vec<OsString> {
    let mut args = Vec::new();
    if let Some(root) = isolated_root_in(globals) {
        args.push(OsString::from("--sandbox-root"));
        args.push(OsString::from(root));
    }
    if globals.iter().any(|arg| arg == "--verbose" || arg == "-v") {
        args.push(OsString::from("--verbose"));
    }
    args
}

/// The trust the command line chose for this run, from the flags it hands
/// every child (`--strict-roots`, each `--tls-extra-root`), its files read
/// again as a child reads them, and only under `--strict-roots`, as the
/// command line reads them: **the engine refuses to open on another**.
fn trust_in(globals: &[OsString]) -> Result<Trust> {
    if !globals.iter().any(|arg| arg == "--strict-roots") {
        return Ok(Trust::Platform);
    }
    let mut extra = Vec::new();
    let mut iter = globals.iter();
    while let Some(arg) = iter.next() {
        let text = arg.to_string_lossy();
        let root = if text == "--tls-extra-root" {
            iter.next().map(PathBuf::from)
        } else {
            text.strip_prefix("--tls-extra-root=").map(PathBuf::from)
        };
        if let Some(root) = root {
            extra.push(
                std::fs::read(&root)
                    .with_context(|| format!("could not read {}", root.display()))?,
            );
        }
    }
    Ok(Trust::Narrow { extra })
}

/// Where the engine's notices said outside any call go: the server's log,
/// never its standard output, which is the protocol's.
struct TracingNotices;

impl Notices for TracingNotices {
    fn info(&self, line: &str) {
        tracing::info!(target: "snob_mcp::front", "{line}");
    }

    fn warn(&self, line: &str) {
        tracing::warn!(target: "snob_mcp::front", "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::EpochMs;
    use snob_core::budget::Sitting;

    #[test]
    fn progress_maps_events_and_records_served_lists() {
        let (front, mut rx) = McpFront::new(CancelToken::default(), false);
        front.progress.event(&Event::Started {
            estimated: Some(120),
            resumed: false,
        });
        front.progress.event(&Event::Page {
            number: 2,
            received: 12,
            added: 12,
            running_total: 24,
            sitting: Sitting {
                pages: 2,
                last_page_at: EpochMs::new(0),
                rest_until: None,
            },
        });
        front.progress.served(&Served {
            list: ListKind::Followers,
            from: "cache",
            taken_at: Epoch::new(1_700_000_000),
            cooldown_until: None,
            reason: StopReason::Completed,
            own_changes: 1,
            limited: None,
        });

        let first = rx.try_recv().expect("started event");
        assert_eq!(first.progress, 0.0);
        assert_eq!(first.total, Some(120.0));
        assert_eq!(first.message.as_deref(), Some("started walk"));

        let second = rx.try_recv().expect("page event");
        assert_eq!(second.progress, 24.0);
        assert_eq!(second.total, Some(120.0));
        assert_eq!(second.message.as_deref(), Some("page 2 (24 accounts)"));

        let served = front.progress.served_records();
        assert_eq!(served.len(), 1);
        assert_eq!(served[0].from, "cache");
        assert_eq!(served[0].own_changes, 1);
    }

    #[test]
    fn a_total_the_value_has_passed_is_left_out() {
        assert_eq!(total_beside(Some(48.0), 12.0), Some(48.0));
        assert_eq!(total_beside(Some(48.0), 48.0), Some(48.0));
        assert_eq!(total_beside(Some(30.0), 48.001), None);
        assert_eq!(total_beside(None, 1.0), None);
    }

    #[test]
    fn the_first_progress_value_is_a_count_too() {
        assert_eq!(Rising::default().next(f64::NAN), 0.0);
        assert_eq!(Rising::default().next(-3.0), 0.0);
        assert_eq!(Rising::default().next(7.0), 7.0);
    }

    #[test]
    fn every_progress_value_sent_is_above_the_one_before() {
        let mut sent = Rising::default();
        assert_eq!(sent.beat(), 0.0, "a heartbeat before anything says zero");
        // A walk of two lists, with a wait and heartbeats between: the
        // engine's values go back to zero and count steps from one.
        let said = [
            sent.next(0.0),
            sent.next(24.0),
            sent.beat(),
            sent.beat(),
            sent.next(48.0),
            sent.next(0.0),
            sent.next(1.0),
            sent.beat(),
            sent.next(30.0),
            sent.next(f64::NAN),
            sent.next(1e300),
            sent.beat(),
        ];
        let mut last = 0.0;
        for value in said {
            assert!(value > last, "{value} is not above {last} in {said:?}");
            last = value;
        }
        assert_eq!(said[1], 24.0, "a value above the last goes as it is");
        assert_eq!(said[2], 24.001);
        assert_eq!(said[3], 24.002);
        assert_eq!(said[4], 48.0);
        assert_eq!(said[5], 48.001);
        assert_eq!(said[7], 48.003);
        assert_eq!(said[8], 48.004);
    }

    #[tokio::test]
    async fn notices_stay_scoped_per_concurrent_task() {
        let a = Arc::new(McpNotices::new());
        let b = Arc::new(McpNotices::new());
        let ((), ()) = tokio::join!(
            host::with_notices(Arc::clone(&a) as Arc<dyn Notices>, async {
                host::info("from-a");
                tokio::task::yield_now().await;
                host::warn("warn-a");
            }),
            host::with_notices(Arc::clone(&b) as Arc<dyn Notices>, async {
                host::info("from-b");
            }),
        );
        assert_eq!(a.lines(), vec!["from-a", "warning: warn-a"]);
        assert_eq!(b.lines(), vec!["from-b"]);
        assert_eq!(a.warnings(), vec!["warn-a"]);
        assert!(b.warnings().is_empty());
    }

    #[test]
    fn settings_from_globals_strips_account_and_max_wait() {
        let globals = vec![
            "--sandbox-root".into(),
            "/tmp/sb".into(),
            "--account".into(),
            "alice".into(),
            "--max-wait=15s".into(),
            "--no-keyring".into(),
            "--verbose".into(),
        ];
        let settings = settings_from_globals(&globals);
        assert_eq!(
            settings,
            vec![
                OsString::from("--sandbox-root"),
                OsString::from("/tmp/sb"),
                OsString::from("--no-keyring"),
                OsString::from("--verbose"),
            ]
        );
    }

    #[test]
    fn the_owner_is_started_with_the_sandbox_and_verbose_alone() {
        let globals = vec![
            "--sandbox-root".into(),
            "/tmp/sb".into(),
            "--account".into(),
            "alice".into(),
            "--no-keyring".into(),
            "-v".into(),
        ];
        assert_eq!(
            owner_globals(&globals),
            vec![
                OsString::from("--sandbox-root"),
                OsString::from("/tmp/sb"),
                OsString::from("--verbose"),
            ]
        );
        assert!(owner_globals(&[]).is_empty());
    }

    #[test]
    fn the_engine_trusts_what_the_command_line_was_told() {
        let tmp = tempfile::tempdir().unwrap();
        let (one, two) = (tmp.path().join("one.pem"), tmp.path().join("two.pem"));
        std::fs::write(&one, b"one").unwrap();
        std::fs::write(&two, b"two").unwrap();
        assert_eq!(trust_in(&["--no-keyring".into()]).unwrap(), Trust::Platform);
        // Without --strict-roots the extra roots are not read, as the
        // command line does not read them.
        assert_eq!(
            trust_in(&[
                "--tls-extra-root".into(),
                tmp.path().join("gone.pem").into()
            ])
            .unwrap(),
            Trust::Platform
        );
        assert_eq!(
            trust_in(&[
                "--strict-roots".into(),
                "--tls-extra-root".into(),
                one.clone().into(),
                format!("--tls-extra-root={}", two.display()).into(),
            ])
            .unwrap(),
            Trust::Narrow {
                extra: vec![b"one".to_vec(), b"two".to_vec()]
            }
        );
        assert!(
            trust_in(&[
                "--strict-roots".into(),
                "--tls-extra-root".into(),
                tmp.path().join("gone.pem").into(),
            ])
            .is_err()
        );
    }

    #[test]
    fn host_ask_is_nobody_to_ask() {
        let (front, _rx) = McpFront::new(CancelToken::default(), false);
        let host = front.to_host();
        assert!(!host.ask.can_ask());
        assert!(!host.ask.confirm("Continue?").unwrap());
    }
}
