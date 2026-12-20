#[cfg(test)]
use std::ffi::OsString;
#[cfg(test)]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use rmcp::Peer;
use rmcp::RoleServer;
use rmcp::model::{ProgressNotificationParam, ProgressToken};
use snob_core::Epoch;
use snob_core::model::{ListKind, StopReason};
use snob_engine::api::CancelToken;
use snob_engine::browser::owner;
use snob_engine::foundations::host::{self, Front, NobodyToAsk, Notices, Progress, Served, Wait};
use snob_engine::foundations::pager::{Event, Limited};
use snob_engine::foundations::sentences;
use snob_engine::foundations::tls::Trust;
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::SecretStore;
use snob_engine::platform::system::sync;
use snob_engine::session::account::{Registry, resolve_if_any};
use snob_engine::session::app::OpenConfig;
use snob_engine::{Engine, EngineConfig, Helper, Layout, Transport};
use tokio::sync::{OnceCell, mpsc};

use crate::HEARTBEAT;

pub struct ServerEnv {
    pub paths: AppPaths,
    pub secrets: SecretStore,
    trust: Trust,
    helper: Option<Helper>,
    transport: Transport,
    max_wait: Duration,
    writes_a_day: u32,
    stop: CancelToken,
    process: snob_core::telemetry::Process,
    engine: OnceCell<Engine>,
}

impl std::fmt::Debug for ServerEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServerEnv")
            .field("paths", &self.paths)
            .field("helper", &self.helper)
            .finish_non_exhaustive()
    }
}

impl ServerEnv {
    pub fn new(config: EngineConfig) -> Self {
        Self {
            paths: config.paths,
            secrets: config.secrets,
            trust: config.trust,
            helper: config.helper,
            transport: config.transport,
            process: config.process,
            max_wait: crate::MAX_WAIT,
            writes_a_day: snob_engine::agents::mcp_acts::WRITES_A_DAY,
            stop: CancelToken::default(),
            engine: OnceCell::new(),
        }
    }

    #[must_use]
    pub fn serving(mut self, max_wait: Duration, writes_a_day: u32, stop: CancelToken) -> Self {
        self.max_wait = max_wait;
        self.writes_a_day = writes_a_day;
        self.stop = stop;
        self
    }

    pub async fn engine(&self) -> Result<&Engine> {
        self.engine
            .get_or_try_init(|| async { Ok(Engine::open(self.config()?).await?.engine) })
            .await
    }

    pub fn opened(&self) -> bool {
        self.engine.initialized()
    }

    pub(crate) fn config(&self) -> Result<EngineConfig> {
        Ok(EngineConfig {
            trust: self.trust.clone(),
            helper: self.helper.clone(),
            transport: self.transport,
            layout: Layout::Settle,
            attended: false,
            limits: OpenConfig {
                max_wait: Some(self.max_wait),
                spend_alone: true,
            },
            writes_a_day: self.writes_a_day,
            notices: Arc::new(TracingNotices),
            stop: self.stop.clone(),
            process: self.process.clone(),
            ..EngineConfig::new(self.paths.clone(), self.secrets.clone())
        })
    }

    pub async fn shutdown(&self) {
        if let Some(engine) = self.engine.get() {
            engine.close().await;
        }
    }

    pub async fn write_back(&self) {
        if self.engine.initialized() {
            owner::write_back(&self.secrets, &self.paths).await;
        }
    }

    pub fn resolve_account(&self, acting_account: Option<&str>) -> Result<AccountPaths> {
        let registry = Registry::load(&self.paths)?;
        let viewer =
            resolve_if_any(acting_account, None, &registry)?.ok_or_else(sentences::no_session)?;
        Ok(self.paths.account(viewer.pk))
    }

    pub fn resolve_pk(&self, acting_account: Option<&str>) -> Result<Option<snob_core::Pk>> {
        let registry = Registry::load(&self.paths)?;
        Ok(resolve_if_any(acting_account, None, &registry)?.map(|viewer| viewer.pk))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedRecord {
    pub list: ListKind,
    pub from: String,
    pub taken_at: Epoch,
    pub cooldown_until: Option<Epoch>,
    pub reason: StopReason,
    pub own_changes: usize,
    pub limited: Option<Limited>,
    pub accounts: usize,
    pub of: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct ProgressUpdate {
    pub progress: f64,
    pub total: Option<f64>,
    pub message: Option<String>,
}

#[derive(Debug, Default)]
pub struct McpNotices {
    lines: Mutex<Vec<(bool, String)>>,
}

impl McpNotices {
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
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

    pub fn warnings(&self) -> Vec<String> {
        self.held()
            .into_iter()
            .filter_map(|(warning, line)| warning.then_some(line))
            .collect()
    }

    fn held(&self) -> Vec<(bool, String)> {
        sync::lock(&self.lines).clone()
    }

    fn push(&self, warning: bool, line: &str) {
        sync::lock(&self.lines).push((warning, line.to_string()));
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

pub struct McpProgress {
    tx: mpsc::UnboundedSender<ProgressUpdate>,
    notices: Arc<McpNotices>,
    served: Mutex<Vec<ServedRecord>>,
    seen_total: Mutex<Option<f64>>,
    step_count: Mutex<u64>,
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
        sync::lock(&self.read)
    }

    pub fn served_records(&self) -> Vec<ServedRecord> {
        sync::lock(&self.served).clone()
    }

    fn emit(&self, progress: f64, total: Option<f64>, message: Option<String>) {
        let _ = self.tx.send(ProgressUpdate {
            progress,
            total,
            message,
        });
    }

    fn bump(&self, message: String) {
        let mut count = sync::lock(&self.step_count);
        *count = count.saturating_add(1);
        let total = *sync::lock(&self.seen_total);
        self.emit(*count as f64, total, Some(message));
    }
}

impl Progress for McpProgress {
    fn event(&self, event: &Event) {
        match event {
            Event::Started { estimated, resumed } => {
                *self.read() = (0, *estimated);
                let total = estimated.map(|n| n as f64);
                *sync::lock(&self.seen_total) = total;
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
                let total = *sync::lock(&self.seen_total);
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
                let total = *sync::lock(&self.seen_total);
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
        sync::lock(&self.served).push(ServedRecord {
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

#[derive(Clone)]
pub struct McpFront {
    pub progress: Arc<McpProgress>,
    pub notices: Arc<McpNotices>,
    pub cancel: CancelToken,
}

impl McpFront {
    pub fn new(cancel: CancelToken) -> (Self, mpsc::UnboundedReceiver<ProgressUpdate>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let notices = Arc::new(McpNotices::new());
        let progress = Arc::new(McpProgress::new(tx, Arc::clone(&notices)));
        (
            Self {
                progress,
                notices,
                cancel,
            },
            rx,
        )
    }

    pub fn to_host(&self) -> Front {
        Front {
            progress: Arc::clone(&self.progress) as Arc<dyn Progress>,
            ask: Arc::new(NobodyToAsk),
            notices: Arc::clone(&self.notices) as Arc<dyn Notices>,
            cancel: Some(self.cancel.clone()),
        }
    }
}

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
                        .with_message(crate::answer::document::progress_message(format!(
                            "still running after {secs} s"
                        )));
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
        param = param.with_message(crate::answer::document::progress_message(msg));
    }
    peer.notify_progress(param).await.map_err(|_| ())
}

#[derive(Debug, Default)]
pub(crate) struct Rising {
    last: Option<f64>,
}

impl Rising {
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

    pub(crate) fn beat(&mut self) -> f64 {
        let next = self.last.map_or(0.0, step_past);
        self.last = Some(next);
        next
    }
}

fn total_beside(total: Option<f64>, sent: f64) -> Option<f64> {
    total.filter(|total| *total >= sent)
}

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
pub(crate) fn sandboxed(root: &Path, exe: PathBuf) -> EngineConfig {
    let paths = AppPaths::rooted_at(root);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in root.as_os_str().as_encoded_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let secrets =
        SecretStore::new(paths.clone(), true).with_service(&format!("snob-ig-sandbox-{hash:016x}"));
    let globals: Vec<OsString> = vec!["--sandbox-root".into(), root.into()];
    EngineConfig {
        helper: Some(Helper {
            program: exe,
            globals: globals.clone(),
            owner_globals: globals,
        }),
        transport: Transport::from_env(),
        ..EngineConfig::new(paths, secrets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::EpochMs;
    use snob_core::budget::Sitting;

    #[test]
    fn progress_maps_events_and_records_served_lists() {
        let (front, mut rx) = McpFront::new(CancelToken::default());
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
    fn host_ask_is_nobody_to_ask() {
        let (front, _rx) = McpFront::new(CancelToken::default());
        let host = front.to_host();
        assert!(!host.ask.can_ask());
        assert!(!host.ask.confirm("Continue?").unwrap());
    }
}
