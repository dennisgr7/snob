use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::store::paths::AppPaths;
use snob_core::Pk;
use snob_core::session::Session;
use snob_ig::client::page::{PageError, PushedBack, Tab};
use snob_ig::web::{Ask, Call, Told};

use crate::platform::system::sync::lock;

mod answer;
pub(crate) mod caches;
mod guard;
mod identity;
mod idle_tabs;
pub(crate) mod launch;
mod listen;
mod live;
#[cfg(test)]
mod measure;
pub mod profile;
mod signed_out;
mod site;
mod tab;
pub(crate) mod write_back;

use answer::answer_on;
pub use launch::{RemoteLogin, for_a_remote_login};
pub(crate) use launch::{SCREEN, refuse_root};
use live::Live;
pub use profile::ProfileMark;
use profile::sync_cookies;
use site::{host_of, on_the_site};
use tab::navigate;

const LOAD_TIMEOUT: Duration = Duration::from_secs(45);

const SETTLE: Duration = Duration::from_millis(1_500);

const COMMAND_TIMEOUT: Duration = crate::browser::cdp::CALL_TIMEOUT;

pub const IDLE: Duration = Duration::from_secs(5 * 60);

const MODE_AGAIN: Duration = Duration::from_secs(30);

const PROFILE_RETRY: Duration = Duration::from_secs(5);

const PROFILE_LETTING_GO: Duration = Duration::from_secs(10);

const LETTING_GO_PAUSES: (Duration, Duration) =
    (Duration::from_millis(250), Duration::from_secs(1));

const APP_CALLS_PATIENCE: Duration = Duration::from_secs(8);

const APP_CALLS_POLL: Duration = Duration::from_millis(250);

const LOOKED_AT_EVERY: Duration = Duration::from_secs(60);

const APP_CALLS_QUIET: Duration = Duration::from_secs(1);

const PAGE_WIRE_CAP: u64 =
    (crate::platform::system::pipe::MAX_MESSAGE_BYTES - 2 * 1024 * 1024) as u64;

static HEADLESS: OnceLock<Arc<Headless>> = OnceLock::new();

pub(crate) fn local(paths: &AppPaths) -> Arc<Headless> {
    HEADLESS
        .get_or_init(|| Arc::new(Headless::new(paths.clone())))
        .clone()
}

pub(crate) fn alone(paths: &AppPaths) -> Arc<Headless> {
    let headless = local(paths);
    headless.waits.store(true, Ordering::SeqCst);
    headless
        .attended_otherwise
        .store(crate::browser::owner::is_attended(), Ordering::SeqCst);
    headless.keep_reaping();
    headless
}

struct NotReaping(Arc<AtomicBool>);

impl Drop for NotReaping {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub(crate) fn attended_here(attended: bool) {
    let Some(headless) = HEADLESS.get() else {
        return;
    };
    headless
        .attended_otherwise
        .store(attended, Ordering::SeqCst);
    for (pk, account) in headless.every_account() {
        if let Ok(mut slot) = account.live.try_lock()
            && let Some(live) = slot.as_mut()
        {
            headless.keep_mode(pk, live);
        }
    }
}

#[cfg(feature = "testing")]
fn forced_mode() -> Option<crate::platform::system::power::qos::Mode> {
    match std::env::var("SNOB_TEST_QOS").ok()?.as_str() {
        "eco" => Some(crate::platform::system::power::qos::Mode::Eco),
        "normal" => Some(crate::platform::system::power::qos::Mode::Normal),
        _ => None,
    }
}

fn letting_go(handed_over: bool, waited: Duration) -> Option<Duration> {
    let (shortest, longest) = LETTING_GO_PAUSES;
    let pause = waited.clamp(shortest, longest);
    (!handed_over && waited + pause <= PROFILE_LETTING_GO).then_some(pause)
}

pub(crate) async fn release_own(pk: Option<Pk>) {
    if let Some(headless) = HEADLESS.get() {
        headless.release(pk).await;
    }
}

pub(crate) async fn close_own() -> Vec<write_back::Rotated> {
    let held = match HEADLESS.get() {
        Some(headless) => headless.close().await,
        None => Vec::new(),
    };
    identity::probes_closed().await;
    held
}

pub(crate) async fn jars_own() -> Vec<write_back::Rotated> {
    match HEADLESS.get() {
        Some(headless) => headless.jars().await,
        None => Vec::new(),
    }
}

pub(crate) struct Headless {
    paths: AppPaths,
    accounts: std::sync::Mutex<HashMap<Pk, Arc<Account>>>,
    heard: tokio::sync::broadcast::Sender<(Pk, PushedBack)>,
    waits: AtomicBool,
    started: Arc<tokio::sync::Notify>,
    reaping: Arc<AtomicBool>,
    attended: std::sync::Mutex<HashMap<Pk, bool>>,
    attended_otherwise: AtomicBool,
}

#[derive(Default)]
struct Account {
    live: tokio::sync::Mutex<Option<Live>>,
    listened: std::sync::Mutex<Option<Arc<listen::Shared>>>,
    used: std::sync::Mutex<Option<(std::time::Instant, std::time::SystemTime)>>,
}

fn elapsed_since(
    used: (std::time::Instant, std::time::SystemTime),
    now: std::time::Instant,
    wall_now: std::time::SystemTime,
) -> Duration {
    let mono = now.saturating_duration_since(used.0);
    let wall = wall_now.duration_since(used.1).unwrap_or(Duration::ZERO);
    mono.max(wall)
}

impl Account {
    fn listened(&self) -> Option<Arc<listen::Shared>> {
        lock(&self.listened).clone()
    }

    fn touch(&self) {
        *lock(&self.used) = Some((std::time::Instant::now(), std::time::SystemTime::now()));
    }

    fn idle(&self) -> Duration {
        lock(&self.used).map_or(Duration::MAX, |at| {
            elapsed_since(at, std::time::Instant::now(), std::time::SystemTime::now())
        })
    }

    fn idled_out(&self) -> bool {
        lock(&self.used).is_some_and(|at| {
            elapsed_since(at, std::time::Instant::now(), std::time::SystemTime::now()) >= IDLE
        })
    }

    async fn close(&self, slot: &mut Option<Live>) {
        if let Some(live) = slot.take() {
            live.cdp.close().await;
        }
        *lock(&self.listened) = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reaped {
    pub(crate) open: usize,
    pub(crate) next: Option<Duration>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Open {
    pub(crate) pk: Pk,
    pub(crate) idle: Duration,
    pub(crate) latched: bool,
}

impl Headless {
    #[cfg(test)]
    pub(crate) fn apart(paths: &AppPaths) -> Arc<Self> {
        Arc::new(Self::new(paths.clone()))
    }

    #[cfg(test)]
    pub(crate) fn paths(&self) -> &AppPaths {
        &self.paths
    }

    fn new(paths: AppPaths) -> Self {
        let cleanup_paths = paths.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => drop(runtime.spawn_blocking(move || {
                identity::clean_stale_probes(&cleanup_paths);
            })),
            Err(_) => identity::clean_stale_probes(&cleanup_paths),
        }
        Self {
            paths,
            accounts: std::sync::Mutex::new(HashMap::new()),
            heard: tokio::sync::broadcast::Sender::new(16),
            waits: AtomicBool::new(false),
            started: Arc::default(),
            reaping: Arc::default(),
            attended: std::sync::Mutex::new(HashMap::new()),
            attended_otherwise: AtomicBool::new(false),
        }
    }

    fn keep_reaping(self: &Arc<Self>) {
        if self.reaping.swap(true, Ordering::SeqCst) {
            return;
        }
        let stops = NotReaping(Arc::clone(&self.reaping));
        let reaped = Arc::downgrade(self);
        let started = Arc::clone(&self.started);
        tokio::spawn(async move {
            let _stops = stops;
            loop {
                let Some(headless) = reaped.upgrade() else {
                    return;
                };
                let next = headless.reap(|open| open.idle >= IDLE).await.next;
                drop(headless);
                match next {
                    Some(wait) => tokio::time::sleep(wait.min(LOOKED_AT_EVERY)).await,
                    None => started.notified().await,
                }
            }
        });
    }

    fn account(&self, pk: Pk) -> Arc<Account> {
        Arc::clone(lock(&self.accounts).entry(pk).or_default())
    }

    fn every_account(&self) -> Vec<(Pk, Arc<Account>)> {
        lock(&self.accounts)
            .iter()
            .map(|(pk, account)| (*pk, Arc::clone(account)))
            .collect()
    }

    pub(crate) fn attend(&self, pk: Pk, attended: bool) {
        lock(&self.attended).insert(pk, attended);
        let account = self.account(pk);
        if let Ok(mut slot) = account.live.try_lock()
            && let Some(live) = slot.as_mut()
        {
            self.keep_mode(pk, live);
        }
    }

    pub(crate) fn mode_of(&self, pk: Pk) -> crate::platform::system::power::qos::Mode {
        #[cfg(feature = "testing")]
        if let Some(forced) = forced_mode() {
            return forced;
        }
        let attended = lock(&self.attended)
            .get(&pk)
            .copied()
            .unwrap_or_else(|| self.attended_otherwise.load(Ordering::SeqCst));
        crate::platform::system::power::qos::Mode::for_attention(attended)
    }

    fn keep_mode(&self, pk: Pk, live: &mut Live) {
        let wanted = self.mode_of(pk);
        let due = match live.mode {
            None => true,
            Some((mode, _)) if mode != wanted => true,
            Some((mode, at)) => {
                mode == crate::platform::system::power::qos::Mode::Eco && at.elapsed() >= MODE_AGAIN
            }
        };
        if due {
            tracing::debug!(account = %pk, mode = ?wanted, "the browser's processor mode");
            live.cdp.set_mode(wanted);
            live.mode = Some((wanted, std::time::Instant::now()));
        }
    }

    pub(crate) fn hear(&self) -> tokio::sync::broadcast::Receiver<(Pk, PushedBack)> {
        self.heard.subscribe()
    }

    pub(crate) fn heard_for(&self, pk: Pk) -> Option<PushedBack> {
        let account = lock(&self.accounts).get(&pk).cloned()?;
        if account.idled_out() {
            return None;
        }
        account.listened()?.latch.get()
    }

    async fn close(&self) -> Vec<write_back::Rotated> {
        let mut held = Vec::new();
        for (pk, account) in self.every_account() {
            let mut slot = account.live.lock().await;
            if let Some(live) = slot.as_ref()
                && let Some(rotated) = live.jar(pk).await
            {
                held.push(rotated);
            }
            account.close(&mut slot).await;
        }
        held
    }

    async fn jars(&self) -> Vec<write_back::Rotated> {
        let mut held = Vec::new();
        for (pk, account) in self.every_account() {
            let slot = account.live.lock().await;
            if let Some(live) = slot.as_ref()
                && let Some(rotated) = live.jar(pk).await
            {
                held.push(rotated);
            }
        }
        held
    }

    pub(crate) async fn cookies_of(
        &self,
        pk: Pk,
        handed: &str,
    ) -> Option<snob_ig::login::BrowserCookies> {
        let account = self.account(pk);
        let slot = account.live.lock().await;
        let live = slot.as_ref()?;
        if live.held() != Some(handed) {
            return None;
        }
        live.cookies().await
    }

    pub(crate) async fn release(&self, pk: Option<Pk>) {
        for (each, account) in self.every_account() {
            if pk.is_none_or(|pk| pk == each) {
                let mut slot = account.live.lock().await;
                account.close(&mut slot).await;
            }
        }
        if pk.is_none() {
            identity::probes_closed().await;
        }
    }

    pub(crate) async fn reap(&self, due: impl Fn(&Open) -> bool) -> Reaped {
        let mut open = 0;
        let mut next: Option<Duration> = None;
        let mut sooner = |wait: Duration| next = Some(next.map_or(wait, |next| next.min(wait)));
        for (pk, account) in self.every_account() {
            let Ok(mut slot) = account.live.try_lock() else {
                open += 1;
                sooner(idle_tabs::UNATTENDED);
                continue;
            };
            let Some(live) = slot.as_mut() else {
                continue;
            };
            let state = Open {
                pk,
                idle: account.idle(),
                latched: live.listened.latch.get().is_some(),
            };
            if due(&state) {
                tracing::debug!(account = %pk, idle = ?state.idle, latched = state.latched, "closing a browser");
                account.close(&mut slot).await;
            } else {
                open += 1;
                sooner(IDLE.saturating_sub(state.idle));
                if let Some(wait) = idle_tabs::close(live, self.mode_of(pk)).await {
                    sooner(wait);
                }
            }
        }
        Reaped { open, next }
    }

    pub(crate) async fn ask_as(&self, session: &Session, call: Call) -> Result<Told, PageError> {
        self.ask_unless(session, call, &AtomicBool::new(false))
            .await
    }

    pub(crate) async fn ask_unless(
        &self,
        session: &Session,
        call: Call,
        left: &AtomicBool,
    ) -> Result<Told, PageError> {
        if let Some(what) = snob_ig::allowlist::refused_ask(&call.ask) {
            tracing::error!(request = %what, "refused a call snob may not send");
            return Err(PageError::NotAllowed(what));
        }
        let origin = on_the_site(&call.origin)?;
        let call = Call {
            origin: origin.clone(),
            ..call
        };
        let pick = |live: &Live| match call.ask {
            Ask::Viewer => live.viewer_tab(&origin),
            _ => call.ask.tab(),
        };
        self.on_ready_tab(session, &origin, pick, left, async |live, _| {
            let told = answer_on(live, session, &call).await;
            told.map_err(|e| live.listened.latch.get().map_or(e, PageError::PushedBack))
        })
        .await
    }

    async fn on_ready_tab<T>(
        &self,
        session: &Session,
        origin: &str,
        tab: impl Fn(&Live) -> Tab,
        left: &AtomicBool,
        step: impl AsyncFnOnce(&mut Live, i64) -> Result<T, PageError>,
    ) -> Result<T, PageError> {
        let account = self.account(session.ds_user_id);
        let mut slot = account.live.lock().await;
        if slot.is_some() && account.idled_out() {
            account.close(&mut slot).await;
        }
        let mut starts = 0;
        let ready = loop {
            if left.load(Ordering::SeqCst) {
                return Err(nobody_waits());
            }
            if crate::browser::owner::signed_out(&self.paths, session) {
                tracing::debug!(
                    account = %session.ds_user_id,
                    "the account was signed out of; its browser is not used for this session"
                );
                if starts > 0 {
                    account.close(&mut slot).await;
                }
                return Err(PageError::SignedOutHere);
            }
            if slot.is_some()
                && profile::is_claimed(&self.paths.browser_profile_for(session.ds_user_id))
            {
                tracing::debug!(account = %session.ds_user_id, "a login is moving the account's profile; closing its browser");
                account.close(&mut slot).await;
            }
            if slot.is_none() {
                let started = self.start_when_free(session, &account).await?;
                starts += 1;
                account.touch();
                *slot = Some(started);
                self.started.notify_one();
                if let Some(live) = slot.as_mut() {
                    self.keep_mode(session.ds_user_id, live);
                }
                continue;
            }
            let live = slot.as_mut().expect("a browser was started above");
            let tab = tab(live);
            let ready = self.ready(live, session, origin, tab).await;
            if let Some(used) = live.tab_state_mut(tab) {
                used.used = std::time::Instant::now();
            }
            let ready =
                ready.map_err(|e| live.listened.latch.get().map_or(e, PageError::PushedBack));
            match ready {
                Err(PageError::Browser(e)) if starts == 1 => {
                    tracing::warn!(
                        account = %session.ds_user_id,
                        error = %e,
                        "a browser just started failed before sending; starting another"
                    );
                    account.close(&mut slot).await;
                }
                ready => break ready,
            }
        };
        let result = match ready {
            Ok(_) if left.load(Ordering::SeqCst) => Err(nobody_waits()),
            Ok(world) => {
                let live = slot.as_mut().expect("the tab was made ready above");
                step(live, world).await
            }
            Err(e) => Err(e),
        };
        account.touch();
        if let Some(live) = slot.as_mut() {
            self.keep_mode(session.ds_user_id, live);
        }
        if let Err(PageError::Browser(_)) = &result {
            account.close(&mut slot).await;
        }
        result
    }

    async fn ready(
        &self,
        live: &mut Live,
        session: &Session,
        origin: &str,
        tab: Tab,
    ) -> Result<i64, PageError> {
        if let Some(cause) = live.listened.latch.get() {
            return Err(PageError::PushedBack(cause));
        }
        let origin = origin.to_string();
        let given = session.fingerprint();
        let held_since = live.checked.then(|| live.mark.made.unwrap_or_default());
        let holds_it = live.held() == Some(given.as_str());
        if !holds_it && newer_login(held_since, session) {
            let mut mark = live.mark.clone();
            let carried = sync_cookies(live, session, &origin, &mut mark)
                .await
                .map_err(broken)?;
            if mark != live.mark {
                mark.write(&live.profile);
                live.mark = mark;
            }
            if carried {
                live.account.origin = String::new();
                if let Some(reels) = live.reels.as_mut() {
                    reels.state.origin = String::new();
                }
                if let Some(home) = live.home.as_mut() {
                    home.origin = String::new();
                }
            }
            live.checked = true;
        } else if !holds_it && live.holds(session).await {
            live.mark.handed(session);
            live.mark.write(&live.profile);
        }
        if tab == Tab::Reels {
            if live.reels.is_none() {
                launch::open_reels_tab(live).await.map_err(broken)?;
            }
            let Some(reels) = live.reels.as_mut() else {
                return Err(PageError::Browser("the reels tab did not open".into()));
            };
            if reels.state.origin != origin {
                *lock(&live.listened.site) = host_of(&origin);
                reels.entered = live::Entered::No;
                navigate(&live.cdp, &reels.state.tab, &format!("{origin}/")).await?;
                reels.state.origin = origin;
                if let Some(cause) = live.listened.latch.get() {
                    return Err(PageError::PushedBack(cause));
                }
            }
            return tab::isolated_world(&live.cdp, &live.listened, &mut reels.state).await;
        }
        if tab == Tab::Home {
            if live.home.is_none() {
                launch::open_home_tab(live).await.map_err(broken)?;
            }
            let Some(home) = live.home.as_mut() else {
                return Err(PageError::Browser("the home tab did not open".into()));
            };
            if home.origin != origin {
                *lock(&live.listened.site) = host_of(&origin);
                navigate(&live.cdp, &home.tab, &format!("{origin}/")).await?;
                if let (Ok(jar), Some(host)) = (live.cdp.cookies().await, host_of(&origin)) {
                    let (held, missing) = profile::device_cookies(&jar, &host);
                    tracing::debug!(?held, ?missing, "the device cookies the profile holds");
                }
                home.origin = origin;
                if let Some(cause) = live.listened.latch.get() {
                    return Err(PageError::PushedBack(cause));
                }
            }
            return tab::isolated_world(&live.cdp, &live.listened, home).await;
        }
        if live.account.origin != origin {
            *lock(&live.listened.site) = host_of(&origin);
            navigate(&live.cdp, &live.account.tab, &format!("{origin}/")).await?;
            launch::reached("the site loaded");
            if let (Ok(jar), Some(host)) = (live.cdp.cookies().await, host_of(&origin)) {
                let (held, missing) = profile::device_cookies(&jar, &host);
                tracing::debug!(?held, ?missing, "the device cookies the profile holds");
            }
            live.account.origin = origin;
            if let Some(cause) = live.listened.latch.get() {
                return Err(PageError::PushedBack(cause));
            }
        }
        tab::isolated_world(&live.cdp, &live.listened, &mut live.account).await
    }

    async fn start_when_free(
        &self,
        session: &Session,
        account: &Account,
    ) -> Result<Live, PageError> {
        let mut told = false;
        let mut waited = Duration::ZERO;
        let mut relaunched = false;
        loop {
            if crate::browser::owner::signed_out(&self.paths, session) {
                return Err(PageError::SignedOutHere);
            }
            let error = match launch::for_requests(&self.paths, &self.heard, session, account).await
            {
                Err(e) => e,
                Ok(started) => return Ok(started),
            };
            if launch::start_again(&error, relaunched) {
                self.say_why_not_started(session, &format!("{error:#}"), true);
                relaunched = true;
                continue;
            }
            let Some(in_use) = error.downcast_ref::<crate::browser::cdp::ProfileInUse>() else {
                return Err(self.not_started(session, error));
            };
            if !self.waits.load(Ordering::SeqCst) {
                let Some(pause) = letting_go(in_use.handed_over(), waited) else {
                    return Err(self.not_started(session, error));
                };
                tracing::debug!(
                    waited_ms = waited.as_millis(),
                    "the profile is still held; starting the browser again shortly"
                );
                tokio::time::sleep(pause).await;
                waited += pause;
                continue;
            }
            if !told {
                crate::foundations::host::info(&format!(
                    "Another snob is using {}'s browser; waiting for it to finish (Ctrl+C to stop)",
                    crate::foundations::sentences::label(
                        session.ds_user_id,
                        session.username.as_deref()
                    )
                ));
                told = true;
            }
            if crate::platform::system::interrupt::root()
                .sleep_or_cancel(PROFILE_RETRY)
                .await
            {
                return Err(broken(error));
            }
        }
    }

    fn not_started(&self, session: &Session, error: anyhow::Error) -> PageError {
        launch::told(snob_core::telemetry::BrowserEvent::Failed, None, None);
        let said = format!("{error:#}");
        self.say_why_not_started(session, &said, false);
        PageError::Browser(said)
    }

    fn say_why_not_started(&self, session: &Session, said: &str, again: bool) {
        let account = &session.ds_user_id;
        let next = if again {
            "starting it once more"
        } else {
            "giving up"
        };
        if self.waits.load(Ordering::SeqCst) {
            tracing::info!(%account, error = %said, next, "the browser could not be started");
        } else {
            tracing::warn!(%account, error = %said, next, "the browser could not be started");
        }
    }
}

fn nobody_waits() -> PageError {
    tracing::debug!("a request nobody waits for any more was not sent");
    PageError::NotReady("nobody waits for the answer any more".into())
}

fn broken(e: anyhow::Error) -> PageError {
    PageError::Browser(format!("{e:#}"))
}

fn newer_login(held_since: Option<snob_core::Epoch>, session: &Session) -> bool {
    held_since.is_none_or(|at| session.created_at > at)
}

#[cfg(test)]
mod tests;
