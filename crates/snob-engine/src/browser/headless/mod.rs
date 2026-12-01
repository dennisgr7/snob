//! The browser snob sends its requests from: the Chromium-based browser
//! installed on the machine, headless, on snob's own profile, each request a
//! `fetch()` from an instagram.com tab (docs/instagram.md, "Talking to Instagram").
//! One browser per account, run by the owner (`owner`) or, without one, by the
//! command itself ([`alone`]). Nothing that spends no network starts one.
//!
//! **What a headless Chrome gives away, and what is done about each**
//! (the first four measured on Chromium 141, the rest on Chromium 153 on
//! Linux ARM64, September 2026, from a page's script and a service worker):
//!
//! - `navigator.webdriver` is `true` under the debugging pipe:
//!   `--disable-blink-features=AutomationControlled`, in `cdp`.
//! - The User-Agent says `HeadlessChrome`: `--user-agent` with the launched
//!   browser's own.
//! - That flag blanks the high-entropy client hints: they are asked once of a
//!   browser started without it, and kept ([`identity::machine_hints`]).
//! - `setUserAgentOverride` holds for one target: every target is paused as
//!   it attaches and handed the same override (`cdp::OnAttach`).
//! - `document.hasFocus()` was `false`: focus is emulated.
//! - The screen was all work area: a taskbar's strip is kept.
//! - `(pointer: fine)` and `(hover: hover)` were false: a mouse is declared
//!   through `--blink-settings`.
//! - The requests ran in the page's main world, where a wrapped `fetch` sees
//!   them: they run in an isolated world ([`tab::isolated_world`]).
//!
//! Left knowingly: WebGL is absent headless. No video reaches the page and
//! every request the app sends is judged before it leaves ([`guard`]).
//!
//! **Its parts**: this file keeps the browsers of a process, one an account,
//! and takes each request to a tab that is ready for it ([`Headless`]);
//! `launch` starts a browser and gives it its identity (`identity`), on
//! the account's `profile`; `live` is one while it runs, and builds a
//! request beside its document; `answer` is what the tab says back;
//! `tab` moves it and sends from it; `site` holds it to Instagram's own;
//! `guard` judges what the page sends and `listen` hears what it is
//! told; `write_back` keeps the cookies it rotated. **A second tab is the
//! Reels section's** (`live::ReelsTab`), opened the first time the section
//! asks for something, with the first one's identity, guard and listener:
//! its calls go out from it alone, entering as a person clicks in from home
//! (`answer`), and the account's tab sends none of them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::store::paths::AppPaths;
use snob_core::Pk;
use snob_core::session::Session;
use snob_ig::client::page::{PageError, PushedBack, Tab};
use snob_ig::web::{Call, Told};

use crate::platform::system::sync::lock;

mod answer;
mod guard;
mod identity;
mod launch;
mod listen;
mod live;
pub mod profile;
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

/// How long a navigation may take to finish loading.
const LOAD_TIMEOUT: Duration = Duration::from_secs(45);

/// How long after a page finishes loading before the first request is sent
/// from it: the app bootstraps after `load`, and a request from a page that
/// has not started its own is not what a person's first click looks like.
const SETTLE: Duration = Duration::from_millis(1_500);

/// How long a single browser command may take when it is not a fetch: what
/// any browser command gets.
const COMMAND_TIMEOUT: Duration = crate::browser::cdp::CALL_TIMEOUT;

/// How long a browser is kept after its last request, whether or not a command
/// that used it is still connected: an interactive view left open does not hold
/// a browser for as long as it stays open.
pub const IDLE: Duration = Duration::from_secs(5 * 60);

/// How often an efficient browser's processes are looked at again for the
/// helpers it started since (`Headless::keep_mode`).
const MODE_AGAIN: Duration = Duration::from_secs(30);

/// How often a process with no owner looks again at a profile another snob's
/// browser holds.
const PROFILE_RETRY: Duration = Duration::from_secs(5);

/// How long the owner keeps starting a browser on a profile the one before it
/// has not let go of yet.
///
/// Measured on Windows under load, once in some sixty starts.
const PROFILE_LETTING_GO: Duration = Duration::from_secs(10);

/// The shortest and the longest pause between those starts.
const LETTING_GO_PAUSES: (Duration, Duration) =
    (Duration::from_millis(250), Duration::from_secs(1));

/// How long a call waits for the app's own calls on the tab's document to carry
/// what it copies from them, which they do as the document boots: the app sends
/// its first ones within a second or two of the load.
const APP_CALLS_PATIENCE: Duration = Duration::from_secs(8);

/// How often a call waiting on the app's calls looks again.
const APP_CALLS_POLL: Duration = Duration::from_millis(250);

/// How long the app's calls on a profile document pause before a write is
/// built beside it: a document's boot calls leave within about a second of
/// the load and of each other in the captures of the real app, and a
/// person's click comes after them.
const APP_CALLS_QUIET: Duration = Duration::from_secs(1);

/// The most a page may hand back, measured the way it travels: as a protocol
/// message on the pipe, where every character outside printable ASCII is six
/// bytes (`\uXXXX`) and a quote or backslash two.
const PAGE_WIRE_CAP: u64 =
    (crate::platform::system::pipe::MAX_MESSAGE_BYTES - 2 * 1024 * 1024) as u64;

/// The browsers of this process, once something has asked for them.
static HEADLESS: OnceLock<Arc<Headless>> = OnceLock::new();

/// The browsers this process runs itself, made on first use.
pub(crate) fn local(paths: &AppPaths) -> Arc<Headless> {
    HEADLESS
        .get_or_init(|| Arc::new(Headless::new(paths.clone())))
        .clone()
}

/// The browsers of a process with no owner to send through (`owner::Remote::ask_as` sends through
/// this when it has none), each closed once it has been idle for [`IDLE`]: a walk asleep on the
/// day's budget would otherwise hold its profile against every other command for hours.
///
/// **The reaper wakes when there is something to close, not on a timer.**
pub(crate) fn alone(paths: &AppPaths) -> Arc<Headless> {
    let headless = local(paths);
    headless.waits.store(true, Ordering::SeqCst);
    headless
        .attended_otherwise
        .store(crate::browser::owner::is_attended(), Ordering::SeqCst);
    headless.keep_reaping();
    headless
}

/// Says the reaper ([`Headless::keep_reaping`]) is no longer going, when its
/// task ends however it ends: a task dropped with the runtime it ran on never
/// reaches its last line.
struct NotReaping(Arc<AtomicBool>);

impl Drop for NotReaping {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Whether anybody waits on the browsers this process runs itself, when it
/// runs them without an owner: the command's own answer
/// (`owner::attended`), applied to each now if it is not busy.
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

/// A mode forced from the environment, `SNOB_TEST_QOS=eco` or `normal`, for the
/// measurement in `tests/headless.rs` that compares the two.
#[cfg(feature = "testing")]
fn forced_mode() -> Option<crate::platform::system::power::qos::Mode> {
    match std::env::var("SNOB_TEST_QOS").ok()?.as_str() {
        "eco" => Some(crate::platform::system::power::qos::Mode::Eco),
        "normal" => Some(crate::platform::system::power::qos::Mode::Normal),
        _ => None,
    }
}

/// How long the owner pauses before starting a browser again on a profile still
/// held, having waited `waited` already: the shortest pause, doubling up to the
/// longest, and `None` once the next would go past [`PROFILE_LETTING_GO`].
fn letting_go(handed_over: bool, waited: Duration) -> Option<Duration> {
    let (shortest, longest) = LETTING_GO_PAUSES;
    let pause = waited.clamp(shortest, longest);
    (!handed_over && waited + pause <= PROFILE_LETTING_GO).then_some(pause)
}

/// Closes the account's browser, or every one, among those this process runs
/// itself, if any were started. See `owner::release`.
pub(crate) async fn release_own(pk: Option<Pk>) {
    if let Some(headless) = HEADLESS.get() {
        headless.release(pk).await;
    }
}

/// Closes the browsers this process runs itself, if any were started, the
/// polite way — a browser that is killed can lose the cookies it rotated in
/// the last half minute — and hands back what each held, for
/// [`write_back::keep`] to store.
pub(crate) async fn close_own() -> Vec<write_back::Rotated> {
    match HEADLESS.get() {
        Some(headless) => headless.close().await,
        None => Vec::new(),
    }
}

/// What each browser this process runs itself holds, as [`close_own`] hands
/// it back, **with every browser left open** (`owner::write_back`).
pub(crate) async fn jars_own() -> Vec<write_back::Rotated> {
    match HEADLESS.get() {
        Some(headless) => headless.jars().await,
        None => Vec::new(),
    }
}

/// The browsers, each started on first use.
pub(crate) struct Headless {
    paths: AppPaths,
    /// A browser per account, each on the account's own profile and behind a
    /// lock of its own: one request at a time on a tab — a tab is not a
    /// connection pool, and the pacing never asks for two at once anyway —
    /// and one account's slow start never holds up another's requests.
    accounts: std::sync::Mutex<HashMap<Pk, Arc<Account>>>,
    /// Told the first push-back each browser hears, and for which account.
    heard: tokio::sync::broadcast::Sender<(Pk, PushedBack)>,
    /// Set by [`alone`]: a profile another snob holds is waited for.
    waits: AtomicBool,
    /// Poked when a browser starts, for [`alone`]'s reaper asleep with none
    /// open.
    started: Arc<tokio::sync::Notify>,
    /// Whether that reaper is going.
    reaping: Arc<AtomicBool>,
    /// Per account, whether anybody waits on its browser, as the owner works
    /// it out from the commands connected ([`Headless::attend`]).
    attended: std::sync::Mutex<HashMap<Pk, bool>>,
    /// The same for an account the owner has said nothing about: `false` in
    /// the owner, whose browsers nobody waits on until a command says so; the
    /// command's own answer in a process that runs its browsers itself
    /// ([`attended_here`]).
    attended_otherwise: AtomicBool,
}

/// One account's browser, while it has one.
#[derive(Default)]
struct Account {
    live: tokio::sync::Mutex<Option<Live>>,
    /// Its listener's share, where `Page::heard` can reach it without waiting
    /// on a request in flight.
    listened: std::sync::Mutex<Option<Arc<listen::Shared>>>,
    /// When it last finished a request, or started.
    used: std::sync::Mutex<Option<std::time::Instant>>,
}

impl Account {
    fn listened(&self) -> Option<Arc<listen::Shared>> {
        lock(&self.listened).clone()
    }

    fn touch(&self) {
        *lock(&self.used) = Some(std::time::Instant::now());
    }

    fn idle(&self) -> Duration {
        lock(&self.used).map_or(Duration::MAX, |at| at.elapsed())
    }

    /// Whether its browser has gone [`IDLE`] since its last request, which
    /// the reaper of a process without an owner closes it after, what it
    /// heard with it.
    fn idled_out(&self) -> bool {
        lock(&self.used).is_some_and(|at| at.elapsed() >= IDLE)
    }

    /// Closes the browser in `slot`, if there is one, and forgets what its
    /// listener heard.
    async fn close(&self, slot: &mut Option<Live>) {
        if let Some(live) = slot.take() {
            live.cdp.close().await;
        }
        *lock(&self.listened) = None;
    }
}

/// What [`Headless::reap`] leaves behind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reaped {
    /// The browsers still open, busy ones included.
    pub(crate) open: usize,
    /// How long until the first of them has been idle for [`IDLE`], when one is
    /// open: the next moment there may be something to close.
    pub(crate) next: Option<Duration>,
}

/// An open browser, as the owner decides whether to close it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Open {
    pub(crate) pk: Pk,
    /// How long since its last request finished.
    pub(crate) idle: Duration,
    /// Instagram has pushed back on it.
    pub(crate) latched: bool,
}

impl Headless {
    /// Browsers of a test's own, apart from this process's.
    #[cfg(test)]
    pub(crate) fn apart(paths: &AppPaths) -> Arc<Self> {
        Arc::new(Self::new(paths.clone()))
    }

    /// Where these browsers' accounts are: for a test using this process's,
    /// which are made once with the paths of whichever test asked first.
    #[cfg(test)]
    pub(crate) fn paths(&self) -> &AppPaths {
        &self.paths
    }

    fn new(paths: AppPaths) -> Self {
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

    /// Closes each browser once it has been idle for [`IDLE`], on a task of
    /// the runtime this is called on. **Started again when that task is
    /// gone**: a host that drops the runtime it first ran the engine on
    /// (one per call, as a server might) would otherwise keep every browser,
    /// and what each heard, for as long as it lives.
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
                    Some(wait) => tokio::time::sleep(wait).await,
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

    /// Whether anybody waits on the account's browser: the owner's answer,
    /// worked out from the commands connected, and taken now if the browser
    /// is not busy, or after its request otherwise.
    pub(crate) fn attend(&self, pk: Pk, attended: bool) {
        lock(&self.attended).insert(pk, attended);
        let account = self.account(pk);
        if let Ok(mut slot) = account.live.try_lock()
            && let Some(live) = slot.as_mut()
        {
            self.keep_mode(pk, live);
        }
    }

    /// What the account's browser runs as now (`power::qos`).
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

    /// Moves `live` to the mode the account calls for, when it is not in it
    /// already, and once in a while while it is efficient: the browser starts a
    /// helper for each page it opens, and a helper started since the last time
    /// is not efficient until it is moved too.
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

    /// Every push-back heard from now on, with its account.
    pub(crate) fn hear(&self) -> tokio::sync::broadcast::Receiver<(Pk, PushedBack)> {
        self.heard.subscribe()
    }

    /// What the account's browser has heard, if it is open and heard anything.
    ///
    /// **No longer than the browser would have been kept**: one idle for
    /// [`IDLE`] is closed before its next request ([`Self::on_ready_tab`])
    /// whether or not the reaper got to it, and what it heard goes with it.
    /// A push-back stops the requests that would have kept it open, so a
    /// host that runs the engine for days is not stopped for good by one;
    /// the cooldown the browser wrote down holds what still has to be held.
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

    /// What every open browser holds, each left open, after the request in
    /// flight on it.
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

    /// What the account's browser holds, for the command that is leaving to
    /// write back: nothing unless the browser holds the session that command
    /// handed it, by its fingerprint, since only that one may replace what is
    /// stored ([`write_back`]). Waits for a request in flight.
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

    /// Closes the account's browser, or every one, once the request in flight
    /// on it is answered.
    pub(crate) async fn release(&self, pk: Option<Pk>) {
        for (each, account) in self.every_account() {
            if pk.is_none_or(|pk| pk == each) {
                let mut slot = account.live.lock().await;
                account.close(&mut slot).await;
            }
        }
    }

    /// Closes the open browsers `due` says to, never one answering a request,
    /// and says how many are still open, busy ones included, and when the
    /// first of them idles out.
    pub(crate) async fn reap(&self, due: impl Fn(&Open) -> bool) -> Reaped {
        let mut open = 0;
        let mut next: Option<Duration> = None;
        let mut sooner = |wait: Duration| next = Some(next.map_or(wait, |next| next.min(wait)));
        for (pk, account) in self.every_account() {
            let Ok(mut slot) = account.live.try_lock() else {
                open += 1;
                sooner(IDLE);
                continue;
            };
            let Some(live) = slot.as_ref() else {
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
            }
        }
        Reaped { open, next }
    }

    /// Answers `call` as `session`, from the account's own browser
    /// ([`Self::on_ready_tab`]): the request it asks for built in the tab
    /// beside the page's values and sent, or what the tab's document says
    /// itself ([`answer_on`]).
    ///
    /// **The intent is checked here again**, before a browser is started for
    /// it: whatever handed it over, the owner's socket included, it is held to
    /// the allowlist by the process that would send it.
    pub(crate) async fn ask_as(&self, session: &Session, call: Call) -> Result<Told, PageError> {
        if let Some(what) = snob_ig::allowlist::refused_ask(&call.ask) {
            tracing::error!(request = %what, "refused a call snob may not send");
            return Err(PageError::NotAllowed(what));
        }
        let origin = on_the_site(&call.origin)?;
        // The origin alone from here on: every address the call becomes is
        // made from it, and a path or a query handed in with it is dropped.
        let call = Call {
            origin: origin.clone(),
            ..call
        };
        self.on_ready_tab(session, &origin, call.ask.tab(), async |live, _| {
            let told = answer_on(live, session, &call).await;
            // Whatever failed once a push-back was heard, the push-back is
            // the answer.
            told.map_err(|e| live.listened.latch.get().map_or(e, PageError::PushedBack))
        })
        .await
    }

    /// Runs `step` on the account's own browser as `session`, once its tab
    /// `tab` is ready on `origin` ([`Self::ready`]), with the world a fetch
    /// is sent from.
    ///
    /// **A session its account was signed out of is refused here too**
    /// (`owner::signed_out`), once the account's browser is this request's: a
    /// `logout` or `purge` may have begun while it waited for it, or while the
    /// browser started, and a browser started for it would make the profile
    /// being removed again, with the session's cookies written in
    /// (`sync_cookies`).
    async fn on_ready_tab<T>(
        &self,
        session: &Session,
        origin: &str,
        tab: Tab,
        step: impl AsyncFnOnce(&mut Live, i64) -> Result<T, PageError>,
    ) -> Result<T, PageError> {
        let account = self.account(session.ds_user_id);
        let mut slot = account.live.lock().await;
        if slot.is_some() && account.idled_out() {
            // What the reaper would have closed: not used again, and not
            // held to what it heard.
            account.close(&mut slot).await;
        }
        let mut starts = 0;
        let ready = loop {
            if crate::browser::owner::signed_out(&self.paths, session) {
                tracing::debug!(
                    account = %session.ds_user_id,
                    "the account was signed out of; its browser is not used for this session"
                );
                // One started for it goes; one already running is left to
                // whoever else uses it, a later login's command perhaps, and
                // to the sign-out's own release, which waits for this slot.
                if starts > 0 {
                    account.close(&mut slot).await;
                }
                return Err(PageError::SignedOutHere);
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
                // Starting takes seconds, which a sign-out may have come in.
                continue;
            }
            let live = slot.as_mut().expect("a browser was started above");
            let ready = self.ready(live, session, origin, tab).await;
            // Whatever failed once a push-back was heard, the push-back is the
            // answer.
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
            // A browser that failed once is not trusted with the next request:
            // it may be gone.
            account.close(&mut slot).await;
        }
        result
    }

    /// Everything before a request itself is written: the session in the
    /// browser, the tab `tab` on `origin`, and the world a fetch is sent
    /// from. The reels tab is opened the first time it is asked for.
    async fn ready(
        &self,
        live: &mut Live,
        session: &Session,
        origin: &str,
        tab: Tab,
    ) -> Result<i64, PageError> {
        // Nothing more is sent from a browser Instagram has pushed back on.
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
            // Not carried, it keeps the later login its mark names, and this
            // session is not written in again.
            if carried {
                // A tab already on the site loaded as whoever was there before.
                live.account.origin = String::new();
                if let Some(reels) = live.reels.as_mut() {
                    reels.state.origin = String::new();
                }
            }
            live.checked = true;
        } else if !holds_it && live.holds(session).await {
            // What a write-back stored from this browser comes back as a
            // session of its own, made when the one it was handed was.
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
                // A visit starts on the home page, as a person's does.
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
        if live.account.origin != origin {
            // The site the listener counts, when it is not Instagram's own.
            *lock(&live.listened.site) = host_of(&origin);
            navigate(&live.cdp, &live.account.tab, &format!("{origin}/")).await?;
            // What the first load handed this profile, for the live check:
            // device cookies are never made up, only kept and noted.
            if let (Ok(jar), Some(host)) = (live.cdp.cookies().await, host_of(&origin)) {
                let (held, missing) = profile::device_cookies(&jar, &host);
                tracing::debug!(?held, ?missing, "the device cookies the profile holds");
            }
            live.account.origin = origin;
            // The app has been running on the page since it loaded, and may
            // have been told no in the meantime.
            if let Some(cause) = live.listened.latch.get() {
                return Err(PageError::PushedBack(cause));
            }
        }
        tab::isolated_world(&live.cdp, &live.listened, &mut live.account).await
    }

    /// Starts the browser, in a process with no owner once no other snob's
    /// holds the profile: looked at again every [`PROFILE_RETRY`], until
    /// Ctrl+C. One that shows no tab ([`launch::NoTab`]) is started once more.
    ///
    /// **Asks whether the session was signed out of before every start**
    /// (`owner::signed_out`), and starts nothing once it was: the wait may last
    /// minutes, a `logout` may come in it, and the browser holding the profile
    /// then closes and the profile goes, which a start would make again, or
    /// race the removal of.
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
                // Stopped by the person, not a start that failed.
                return Err(broken(error));
            }
        }
    }

    /// A start given up on, as [`broken`] reports it, and said in the log
    /// first ([`Headless::say_why_not_started`]).
    fn not_started(&self, session: &Session, error: anyhow::Error) -> PageError {
        let said = format!("{error:#}");
        self.say_why_not_started(session, &said, false);
        PageError::Browser(said)
    }

    /// Says in the log why a start failed, and whether it is made `again`.
    /// **A warning in the owner**, whose start is answered to its client
    /// only, so its log is where why it failed is read afterward; a note
    /// where the process reports the failure itself ([`alone`]), which a
    /// terminal would otherwise print twice. A start's errors name the
    /// browser, its profile and its pipe, never the session, which the tab
    /// is handed only once started (`sync_cookies`).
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

/// A failure of the browser, or of driving it, as the page reports one.
fn broken(e: anyhow::Error) -> PageError {
    PageError::Browser(format!("{e:#}"))
}

/// Whether `session` is to be written into a browser that already holds another
/// of the account's, made at `held_since`: only a later login is.
///
/// **Later by the wall clock** when each was made, to the second.
fn newer_login(held_since: Option<snob_core::Epoch>, session: &Session) -> bool {
    held_since.is_none_or(|at| session.created_at > at)
}

#[cfg(test)]
mod tests {
    use crate::store::paths::AccountPaths;
    use serde_json::json;
    use snob_ig::allowlist::Operation;
    use snob_ig::model::web::RouteAnswer;
    use snob_ig::web::Ask;

    use super::*;

    /// Paths at `root` where accounts 42 and 43 have the directory a version
    /// before the signed-in list left (`AccountPaths::signed_in`): never
    /// signed out of, so every session of theirs is sent as.
    fn never_signed_out(root: &std::path::Path) -> AppPaths {
        let paths = AppPaths::rooted_at(root);
        for pk in [42, 43] {
            crate::store::fs_security::create_private_dir(&paths.account(Pk::new(pk)).dir())
                .unwrap();
        }
        paths
    }

    /// A login made later than the session the browser holds replaces it; one
    /// made in the same second, or while the clock stood behind, does not.
    #[test]
    fn only_a_login_made_later_by_the_clock_reaches_an_open_browser() {
        let mut session = Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0.0.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        session.created_at = snob_core::Epoch::new(1_000);
        let at = |secs| Some(snob_core::Epoch::new(secs));
        assert!(newer_login(None, &session), "a browser holding nothing");
        assert!(newer_login(at(999), &session));
        assert!(!newer_login(at(1_000), &session), "the same second");
        assert!(!newer_login(at(1_001), &session), "a clock set back");
    }

    /// What a browser heard goes with it: a browser started after the one a
    /// push-back was heard on is not stopped by it, so a monitor's next run
    /// sends once the cooldown is over.
    #[tokio::test]
    async fn a_push_back_is_forgotten_with_the_browser_that_heard_it() {
        let root = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(root.path()));
        let pk = Pk::new(42);
        let shared = Arc::new(listen::Shared::default());
        assert!(shared.latch.claim(PushedBack::RateLimited));
        *headless.account(pk).listened.lock().unwrap() = Some(shared);
        assert_eq!(headless.heard_for(pk), Some(PushedBack::RateLimited));

        headless.release(Some(pk)).await;
        assert_eq!(headless.heard_for(pk), None);
    }

    /// A program that runs its browsers itself for days (the app, a server
    /// with no owner) is not stopped for good by a push-back: once its
    /// browser has idled out it is let go of, whether or not the reaper got
    /// to it, and the cooldown written down holds what still has to be held.
    #[tokio::test]
    async fn a_push_back_heard_here_stops_nothing_past_its_browsers_idle() {
        let root = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(root.path()));
        let pk = Pk::new(42);
        let shared = Arc::new(listen::Shared::default());
        assert!(shared.latch.claim(PushedBack::RateLimited));
        let account = headless.account(pk);
        *account.listened.lock().unwrap() = Some(shared);
        account.touch();
        assert_eq!(headless.heard_for(pk), Some(PushedBack::RateLimited));

        let Some(long_ago) = std::time::Instant::now().checked_sub(IDLE + Duration::from_secs(1))
        else {
            eprintln!("this machine's clock started too recently to say; skipping");
            return;
        };
        *account.used.lock().unwrap() = Some(long_ago);
        assert_eq!(headless.heard_for(pk), None);
    }

    /// A program that runs the engine on a runtime it then drops (one per
    /// call, as a server might) finds the reaper of its own browsers started
    /// again by the next request, not gone for good with that runtime.
    #[tokio::test]
    async fn a_reaper_whose_runtime_is_gone_is_started_again() {
        let root = tempfile::tempdir().unwrap();
        let headless = Headless::apart(&never_signed_out(root.path()));

        let elsewhere = Arc::clone(&headless);
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                elsewhere.keep_reaping();
                tokio::task::yield_now().await;
            });
            assert!(
                elsewhere.reaping.load(Ordering::SeqCst),
                "going while its runtime is"
            );
            drop(runtime);
        })
        .join()
        .unwrap();
        assert!(
            !headless.reaping.load(Ordering::SeqCst),
            "it went with its runtime"
        );

        headless.keep_reaping();
        tokio::task::yield_now().await;
        assert!(
            headless.reaping.load(Ordering::SeqCst),
            "and is started again here"
        );
    }

    /// A call that names another site than snob's is refused before a browser
    /// is started for it, however well its intent reads to the allowlist: the
    /// tab would have gone there to send it.
    #[tokio::test]
    async fn a_request_to_another_site_starts_no_browser() {
        let root = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(root.path()));
        let session = made("42%3Aelsewhere%3A1", 1_000);
        let refused = |error: PageError| {
            assert!(
                matches!(&error, PageError::NotAllowed(what) if what == "a request to another site"),
                "{error:?}"
            );
        };
        for elsewhere in [
            "https://example.com",
            "https://www.instagram.com.example.com",
            "https://www.instagram.com:8443",
            "http://www.instagram.com",
            "https://instagram.com",
            "https://127.0.0.1:9",
            "http://[::1]:9",
            "data:text/html,x",
            "not an address",
        ] {
            let call = Call {
                ask: snob_ig::web::Ask::Viewer,
                origin: elsewhere.to_string(),
                referrer: "/".into(),
                claim: "0".into(),
                cap: 1024,
                timeout_ms: 1_000,
            };
            refused(headless.ask_as(&session, call).await.unwrap_err());
        }
        assert!(headless.account(Pk::new(42)).live.lock().await.is_none());
        assert_eq!(
            on_the_site("https://www.instagram.com/api/v1/x/").unwrap(),
            "https://www.instagram.com"
        );
    }

    /// A session its account was signed out of is refused by the browsers'
    /// holder itself, before a browser is started for it: a request that
    /// passed the command's own look as `logout` began, and waited for the
    /// account's browser meanwhile, makes no profile again with its session
    /// in it. Nothing here reaches a browser, so none is needed.
    #[tokio::test]
    async fn a_session_signed_out_of_starts_no_browser() {
        let server = wiremock::MockServer::start().await;
        let root = tempfile::tempdir().unwrap();
        let paths = never_signed_out(root.path());
        let headless = Headless::new(paths.clone());
        let pk = Pk::new(42);
        paths.account(pk).sign_out().unwrap();

        let error = headless
            .ask_as(&made("42%3Asigned%3A1", 1_000), answer(&server))
            .await
            .unwrap_err();
        assert!(matches!(error, PageError::SignedOutHere), "{error:?}");
        assert!(headless.account(pk).live.lock().await.is_none());
        assert!(!paths.browser_profile_for(pk).exists());
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// A start that waits for another snob's browser to let go of the
    /// profile asks before every try whether the session was signed out of
    /// meanwhile, and starts nothing once it was: not the profile a `logout`
    /// is removing, nor a browser on it. Asked here straight, as a sign-out
    /// that came during the wait finds it; no browser is needed.
    #[tokio::test]
    async fn a_start_waiting_for_the_profile_starts_nothing_once_signed_out() {
        let root = tempfile::tempdir().unwrap();
        let paths = never_signed_out(root.path());
        let headless = Headless::new(paths.clone());
        let pk = Pk::new(42);
        paths.account(pk).sign_out().unwrap();

        let session = made("42%3Awaiting%3A1", 1_000);
        let error = headless
            .start_when_free(&session, &headless.account(pk))
            .await
            .err()
            .expect("nothing is started");
        assert!(matches!(error, PageError::SignedOutHere), "{error:?}");
        assert!(!paths.browser_profile_for(pk).exists());
    }

    /// Says why a test that needs a browser does not run, or fails it where
    /// one is required, as the browser tests under `tests/` do.
    fn skip(why: &str) {
        assert!(
            !crate::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER"),
            "{why}, and SNOB_TEST_REQUIRE_BROWSER needs one"
        );
        eprintln!("{why}; skipping");
    }

    /// A site to send to: its page, which sets `cookie` when given one, and
    /// an answer at `/api/v1/friendships/42/following/`.
    async fn site(cookie: Option<&str>) -> wiremock::MockServer {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        // `set_body_string` would serve it as text/plain, whatever header was
        // set before: a page with no scripts, so no viewer.
        let mut page =
            ResponseTemplate::new(200).set_body_raw(shaped(42, "me", 1, "relay", ""), "text/html");
        if let Some(cookie) = cookie {
            page = page.insert_header("Set-Cookie", cookie);
        }
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(page)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/following/"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        server
    }

    fn answer(server: &wiremock::MockServer) -> Call {
        Call {
            ask: snob_ig::web::Ask::Rest {
                read: snob_ig::allowlist::Rest::Following(Pk::new(42)),
                query: Vec::new(),
            },
            origin: server.uri(),
            referrer: "/".into(),
            claim: "0".into(),
            cap: 1024 * 1024,
            timeout_ms: 20_000,
        }
    }

    fn made(sessionid: &str, at: i64) -> Session {
        let mut session = Session::from_sessionid(
            sessionid,
            "Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0.0.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        session.created_at = snob_core::Epoch::new(at);
        session
    }

    /// Sends the first intent as `session`, which starts the browser, and
    /// says whether it did.
    async fn started(headless: &Headless, session: &Session, call: Call) -> bool {
        if !a_browser_is_installed() {
            return false;
        }
        match headless.ask_as(session, call).await {
            Ok(_) => true,
            Err(PageError::Browser(e)) => {
                skip(&format!("the browser found here will not start ({e})"));
                false
            }
            Err(e) => panic!("{e:?}"),
        }
    }

    /// A browser holding a later login keeps it when a command hands it an
    /// older session, and hands its cookies back for a write-back only to a
    /// command that handed it the session it holds: the older one's command
    /// gets nothing, and so writes nothing over the store.
    #[tokio::test]
    async fn a_browser_hands_back_only_the_session_it_holds() {
        let server = site(None).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let later = made("42%3Alater%3A1", 2_000);
        let older = made("42%3Aolder%3A1", 1_000);

        if !started(&headless, &later, answer(&server)).await {
            return;
        }
        headless.ask_as(&older, answer(&server)).await.unwrap();
        let cookie = last_sessionid(&server).await;
        assert!(cookie.contains("sessionid=42%3Alater%3A1"), "{cookie}");

        let pk = Pk::new(42);
        assert!(
            headless
                .cookies_of(pk, &older.fingerprint())
                .await
                .is_none()
        );
        let held = headless
            .cookies_of(pk, &later.fingerprint())
            .await
            .expect("the cookies of the session it holds");
        assert_eq!(held.sessionid.expose(), "42%3Alater%3A1");
        headless.release(None).await;
    }

    /// What a write-back stored from a browser is a session the browser
    /// holds: the next command hands it as stored, and gets the cookies back
    /// to write again. The site here renames the session as the browser
    /// meets it, as Instagram does a rotated or undecoded one.
    #[tokio::test]
    async fn a_browser_hands_back_what_was_written_back_from_it() {
        let server = site(Some("sessionid=42%3Arotated%3A2; Path=/; HttpOnly")).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let handed = made("42%3Ahanded%3A1", 1_000);
        let pk = Pk::new(42);

        if !started(&headless, &handed, answer(&server)).await {
            return;
        }
        let jar = headless
            .cookies_of(pk, &handed.fingerprint())
            .await
            .expect("the cookies of the session it was handed");
        let stored = write_back::merged(&handed, &handed.fingerprint(), &jar)
            .expect("the renamed session, to store");
        assert_eq!(stored.sessionid.expose(), "42%3Arotated%3A2");

        headless.ask_as(&stored, answer(&server)).await.unwrap();
        let held = headless
            .cookies_of(pk, &stored.fingerprint())
            .await
            .expect("the cookies of the session stored from it");
        assert_eq!(held.sessionid.expose(), "42%3Arotated%3A2");
        headless.release(None).await;
    }

    /// The site's page, renaming the session of whichever account loads it.
    struct RotatesEach;

    impl wiremock::Respond for RotatesEach {
        fn respond(&self, request: &wiremock::Request) -> wiremock::ResponseTemplate {
            let cookie = request
                .headers
                .get("cookie")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            let pk = ["42", "43"]
                .into_iter()
                .find(|pk| {
                    cookie.contains(&format!("sessionid={pk}%3Ahanded%3A1"))
                        || cookie.contains(&format!("sessionid={pk}%3Arotated%3A2"))
                })
                .and_then(|pk| pk.parse::<u64>().ok())
                .unwrap_or(42);
            let page = wiremock::ResponseTemplate::new(200).set_body_raw(
                shaped(pk, &format!("user{pk}"), 1, "relay", ""),
                "text/html",
            );
            if cookie.contains(&format!("sessionid={pk}%3Ahanded%3A1")) {
                page.insert_header(
                    "Set-Cookie",
                    format!("sessionid={pk}%3Arotated%3A2; Path=/; HttpOnly"),
                )
            } else {
                page
            }
        }
    }

    /// Two accounts' browsers rotate their sessions in one run: closing them
    /// stores each account's rotated session in its own place, each profile's
    /// mark follows its own, and neither jar answers for the other's session.
    #[tokio::test]
    async fn two_accounts_rotating_in_one_run_each_keep_their_own() {
        use wiremock::Mock;
        use wiremock::matchers::{method, path};

        let server = site(None).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(RotatesEach)
            .with_priority(1)
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let (paths, headless) = two_accounts(tmp.path());
        let secrets = crate::store::secrets::SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-rotating-{}", std::process::id()));
        let sessions = [
            made("42%3Ahanded%3A1", 1_000),
            made("43%3Ahanded%3A1", 1_000),
        ];
        for session in &sessions {
            let account = paths.account(session.ds_user_id);
            secrets.session_of(&account).save(session).unwrap();
        }

        if !started(&headless, &sessions[0], answer(&server)).await {
            return;
        }
        headless
            .ask_as(&sessions[1], answer(&server))
            .await
            .unwrap();
        // What a command leaving the owner is handed, account by account:
        // each browser's own jar, and none for the other's session.
        for (session, other) in [(&sessions[0], &sessions[1]), (&sessions[1], &sessions[0])] {
            let pk = session.ds_user_id;
            let jar = headless.cookies_of(pk, &session.fingerprint()).await;
            assert_eq!(
                jar.unwrap().sessionid.expose(),
                format!("{pk}%3Arotated%3A2")
            );
            assert!(
                headless
                    .cookies_of(pk, &other.fingerprint())
                    .await
                    .is_none()
            );
        }
        write_back::keep(&secrets, &paths, headless.close().await);

        for pk in [42, 43] {
            let account = paths.account(Pk::new(pk));
            let kept = secrets.session_of(&account).load().unwrap().unwrap();
            assert_eq!(kept.ds_user_id, Pk::new(pk));
            assert_eq!(kept.sessionid.expose(), format!("{pk}%3Arotated%3A2"));
            let mark = ProfileMark::read(&paths.browser_profile_for(Pk::new(pk)));
            assert_eq!(mark.session, Some(kept.fingerprint()), "account {pk}");
        }
    }

    /// Instagram's 429, after `delay`.
    fn refused(delay: Duration) -> wiremock::ResponseTemplate {
        wiremock::ResponseTemplate::new(429)
            .set_body_raw(
                r#"{"message":"Please wait a few minutes"}"#,
                "application/json",
            )
            .set_delay(delay)
    }

    /// A site whose answer to snob's request is `answer`, the page running
    /// the app's `script`.
    async fn refusing(
        answer: impl wiremock::Respond + 'static,
        script: &str,
    ) -> wiremock::MockServer {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(shaped(42, "me", 1, "relay", script), "text/html"),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/following/"))
            .respond_with(answer)
            .with_priority(1)
            .mount(&server)
            .await;
        server
    }

    /// Two accounts, each with its database, and the browsers to send as
    /// them from.
    fn two_accounts(root: &std::path::Path) -> (AppPaths, Headless) {
        let paths = never_signed_out(root);
        for pk in [42, 43] {
            crate::store::db::Store::open(&paths.account(Pk::new(pk))).unwrap();
        }
        (paths.clone(), Headless::new(paths))
    }

    /// How long the account's cooldown has left, if it has one.
    fn cooldown_left(paths: &AccountPaths) -> Option<Duration> {
        use snob_core::budget::RateBudget;
        let budget = crate::store::db::rate_budget::SqliteRateBudget::open(paths).unwrap();
        let until = budget.cooldown().unwrap()?;
        let left = until.get() - snob_core::clock::now_ms().get();
        Some(Duration::from_millis(u64::try_from(left).unwrap_or(0)))
    }

    /// Waits for a 429 to be recorded in the account's database, which is
    /// done on a task of its own, and checks it was recorded once: a cooldown
    /// recorded twice within a day doubles.
    async fn rate_limit_recorded_once(paths: &AccountPaths) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while cooldown_left(paths).is_none() {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the push-back was never recorded"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        // Room for a second recording to land, were there one.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let owed = snob_core::budget::RATE_LIMIT_COOLDOWN;
        let left = cooldown_left(paths).unwrap();
        let slack = Duration::from_secs(120);
        assert!(
            left <= owed + slack && left + slack >= owed,
            "a cooldown of {left:?} where one of {owed:?} was owed"
        );
    }

    /// Whether a browser is here to test with.
    fn a_browser_is_installed() -> bool {
        let found = crate::browser::detect().is_some();
        if !found {
            skip("no browser installed");
        }
        found
    }

    /// How many of snob's requests reached the site.
    async fn asked(server: &wiremock::MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path() == "/api/v1/friendships/42/following/")
            .count()
    }

    /// A push-back on snob's own request is recorded by the process holding
    /// the browser, once, in the database of the account it was sent as and
    /// no other, and nothing more is sent from that browser.
    #[tokio::test]
    async fn snobs_own_push_back_is_recorded_once_in_its_accounts_database() {
        if !a_browser_is_installed() {
            return;
        }
        let server = refusing(refused(Duration::ZERO), "").await;
        let tmp = tempfile::tempdir().unwrap();
        let (paths, headless) = two_accounts(tmp.path());
        let session = made("42%3Aown%3A1", 1_000);

        match headless.ask_as(&session, answer(&server)).await {
            Err(PageError::PushedBack(PushedBack::RateLimited)) => {}
            Err(PageError::Browser(e)) => {
                skip(&format!("the browser found here will not start ({e})"));
                return;
            }
            other => panic!("{other:?}"),
        }
        rate_limit_recorded_once(&paths.account(Pk::new(42))).await;
        assert_eq!(cooldown_left(&paths.account(Pk::new(43))), None);

        assert!(matches!(
            headless.ask_as(&session, answer(&server)).await,
            Err(PageError::PushedBack(PushedBack::RateLimited))
        ));
        assert_eq!(asked(&server).await, 1, "nothing more was sent");
        rate_limit_recorded_once(&paths.account(Pk::new(42))).await;
        headless.release(None).await;
    }

    /// Refuses snob's request slowly, and says at once that it has arrived.
    struct RefusedSlowly(Arc<std::sync::atomic::AtomicBool>);

    impl wiremock::Respond for RefusedSlowly {
        fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            refused(Duration::from_millis(2_500))
        }
    }

    /// Open once snob's request has arrived.
    struct Gate(Arc<std::sync::atomic::AtomicBool>);

    impl wiremock::Respond for Gate {
        fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
            let open = self.0.load(std::sync::atomic::Ordering::SeqCst);
            wiremock::ResponseTemplate::new(200).set_body_string(if open { "open" } else { "shut" })
        }
    }

    /// Heard first by the listener, on a call of the app's refused while
    /// snob's own request was on its way, a push-back is recorded once:
    /// snob's own 429, answered after, finds the latch claimed.
    #[tokio::test]
    async fn a_push_back_the_listener_heard_first_is_recorded_once() {
        use wiremock::Mock;
        use wiremock::matchers::{method, path};

        if !a_browser_is_installed() {
            return;
        }
        let arrived = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server = refusing(
            RefusedSlowly(Arc::clone(&arrived)),
            "const wait = () => fetch('/gate').then(r => r.text()).then(t =>
               t === 'open' ? fetch('/api/v1/app-call/') : setTimeout(wait, 50));
             wait();",
        )
        .await;
        Mock::given(method("GET"))
            .and(path("/gate"))
            .respond_with(Gate(Arc::clone(&arrived)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/app-call/"))
            .respond_with(refused(Duration::ZERO))
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let (paths, headless) = two_accounts(tmp.path());

        match headless
            .ask_as(&made("42%3Aheard%3A1", 1_000), answer(&server))
            .await
        {
            Err(PageError::PushedBack(PushedBack::RateLimited)) => {}
            Err(PageError::Browser(e)) => {
                skip(&format!("the browser found here will not start ({e})"));
                return;
            }
            other => panic!("{other:?}"),
        }
        let app_called = server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .any(|r| r.url.path() == "/api/v1/app-call/");
        assert!(
            app_called,
            "the app's call was refused while snob's was on its way"
        );
        rate_limit_recorded_once(&paths.account(Pk::new(42))).await;
        assert_eq!(cooldown_left(&paths.account(Pk::new(43))), None);
        headless.release(None).await;
    }

    /// Answers snob's request after a moment, and says at once that it has
    /// arrived.
    struct AnsweredSlowly(Arc<std::sync::atomic::AtomicBool>);

    impl wiremock::Respond for AnsweredSlowly {
        fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            wiremock::ResponseTemplate::new(200)
                .set_body_string("{}")
                .set_delay(Duration::from_millis(1_500))
        }
    }

    /// The session the site was last sent on snob's request.
    async fn last_sessionid(server: &wiremock::MockServer) -> String {
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .rev()
            .find(|r| r.url.path() == "/api/v1/friendships/42/following/")
            .and_then(|r| r.headers.get("cookie"))
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string()
    }

    /// Closing an account's browser waits for the request in flight on it,
    /// and the next request, a new login's, starts a browser on the same
    /// profile that sends it.
    #[tokio::test]
    async fn a_browser_closed_mid_request_answers_it_and_the_next_starts_fresh() {
        let arrived = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let server = refusing(AnsweredSlowly(Arc::clone(&arrived)), "").await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let first = made("42%3Afirst%3A1", 1_000);
        let second = made("42%3Asecond%3A1", 2_000);

        if !started(&headless, &first, answer(&server)).await {
            return;
        }
        arrived.store(false, std::sync::atomic::Ordering::SeqCst);
        let answered = std::sync::atomic::AtomicBool::new(false);
        let (first_sent, released) = tokio::join!(
            async {
                let result = headless.ask_as(&first, answer(&server)).await;
                answered.store(true, std::sync::atomic::Ordering::SeqCst);
                result
            },
            async {
                while !arrived.load(std::sync::atomic::Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                headless.release(Some(Pk::new(42))).await;
                let waited = answered.load(std::sync::atomic::Ordering::SeqCst);
                (waited, headless.ask_as(&second, answer(&server)).await)
            }
        );
        first_sent.expect("the request in flight is answered");
        let (waited, next) = released;
        assert!(waited, "the browser was closed under its request");
        next.expect("the next request starts a browser that sends it");
        let cookie = last_sessionid(&server).await;
        assert!(cookie.contains("sessionid=42%3Asecond%3A1"), "{cookie}");
        assert_eq!(asked(&server).await, 3);
        headless.release(None).await;
    }

    /// A browser started for a request that stops answering before the
    /// request is sent — as a fresh one on a profile its predecessor's
    /// helpers still held did, on `Page.getFrameTree` — is closed and one
    /// more is started, and the request goes out once.
    #[tokio::test]
    async fn a_fresh_browser_that_stalls_before_sending_is_started_again() {
        let server = site(None).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Astall%3A1", 1_000);

        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        headless.release(Some(Pk::new(42))).await;
        let loaded = loads(&server).await;
        tab::STALL_FRAME_TREE.set(true);
        let sent = headless.ask_as(&session, answer(&server)).await;
        assert!(!tab::STALL_FRAME_TREE.get(), "the stall was never met");
        sent.expect("a second browser sends it");
        // Each browser started loads the site; the stalled one again would not.
        assert_eq!(
            loads(&server).await,
            loaded + 2,
            "no second browser started"
        );
        assert_eq!(asked(&server).await, 2, "the request went out once");
        headless.release(None).await;
    }

    /// A fresh browser that fails before sending once Instagram has pushed
    /// back on it is not started again: the push-back is the answer, and
    /// neither the site nor the request is asked for again.
    #[tokio::test]
    async fn a_fresh_browser_pushed_back_on_before_sending_is_not_started_again() {
        let server = site(None).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Aheard%3A1", 1_000);

        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        headless.release(Some(Pk::new(42))).await;
        let loaded = loads(&server).await;
        tab::HEARD_BEFORE_STALL.set(Some(PushedBack::RateLimited));
        tab::STALL_FRAME_TREE.set(true);
        let sent = headless.ask_as(&session, answer(&server)).await;
        assert!(!tab::STALL_FRAME_TREE.get(), "the stall was never met");
        assert!(
            matches!(sent, Err(PageError::PushedBack(PushedBack::RateLimited))),
            "{sent:?}"
        );
        assert_eq!(loads(&server).await, loaded + 1, "a second browser started");
        assert_eq!(asked(&server).await, 1, "the request went out");
        headless.release(None).await;
    }

    /// A document shaped like a logged-in one as viewer `pk`: the modules the
    /// values are read from, made up, and a boot script that sends calls the
    /// way the app's carry what the document does not — a REST call with the
    /// web session id, a Relay query of the registry's with the rest of its
    /// form and the document's own token, and a route call's envelope.
    fn document(pk: u64, viewer: &str, spin_t: u64, relay: &str, session_id: &str) -> String {
        let hover = snob_ig::allowlist::Operation::HoverCard;
        let boot = [
            format!(
                "fetch('/api/v1/boot/', {{ headers: {{ 'X-Web-Session-ID': '{session_id}' }} }});"
            ),
            app_post(
                "/api/graphql",
                Some(hover.friendly_name()),
                &app_relay_form(hover.friendly_name(), hover.doc_id(), relay, session_id),
            ),
            app_post(
                "/ajax/bulk-route-definitions/",
                None,
                &app_routes_form(relay),
            ),
        ]
        .join("\n");
        shaped(pk, viewer, spin_t, relay, &boot)
    }

    /// A document shaped like a logged-in one as viewer `pk`, which runs
    /// `boot` as it loads.
    fn shaped(pk: u64, viewer: &str, spin_t: u64, relay: &str, boot: &str) -> String {
        format!(
            r#"<!doctype html><title>site</title>
<script type="application/json">{{"require":[["ScheduledServerJS","handle",null,[{{"__bbox":{{"define":[["SiteData",[],{{"client_revision":1000000001,"haste_session":"20000.HYP:instagram_web_pkg.2.1...0","hsi":"7000000000000000001","__spin_r":1000000001,"__spin_b":"trunk","__spin_t":{spin_t}}},317],["SiteData",[],{{"client_revision":1000000001,"haste_session":"20000.HYP:instagram_web_pkg.2.1...0","hsi":"7000000000000000001","__spin_r":1000000001,"__spin_b":"trunk","__spin_t":1}},317],["LSD",[],{{"token":"lsd"}},323],["DTSGInitialData",[],{{"token":"{relay}"}},258],["DTSGInitData",[],{{"token":"session","async_get_token":"async"}},3515],["WebBloksVersioningID",[],{{"versioningID":"0123456789abcdef"}},6013],["PolarisViewer",[],{{"data":{{"id":"{pk}","username":"{viewer}","fbid":"17841400000000001"}},"id":"{pk}"}},1508]]}}}}]]]}}</script>
<script>{boot}</script>"#
        )
    }

    /// A Relay form of the app's for `name` under `doc_id`, made up in the
    /// capture's shape: every field a call built like it copies, its counter
    /// at `c`, and the document's own token and web session id.
    fn app_relay_form(name: &str, doc_id: &str, relay: &str, session_id: &str) -> String {
        let variables = r#"{"id":"2345678901","app_flag":true}"#;
        app_relay_form_with(name, doc_id, relay, session_id, variables)
    }

    /// [`app_relay_form`], with the app's `variables`.
    fn app_relay_form_with(
        name: &str,
        doc_id: &str,
        relay: &str,
        session_id: &str,
        variables: &str,
    ) -> String {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("av", "17841400000000001"),
                ("__d", "www"),
                ("__user", "0"),
                ("__a", "1"),
                ("__req", "c"),
                ("__hs", "20000.HYP:instagram_web_pkg.2.1...0"),
                ("dpr", "1"),
                ("__ccg", "EXCELLENT"),
                ("__rev", "1000000001"),
                ("__s", session_id),
                ("__hsi", "7000000000000000001"),
                ("__dyn", "7xeUmwlE"),
                ("__csr", "gP4ll"),
                ("__hsdp", ""),
                ("__hblp", ""),
                ("__sjsp", "g4o"),
                ("__comet_req", "7"),
                ("fb_dtsg", relay),
                ("jazoest", "21234"),
                ("lsd", "lsd"),
                ("__spin_r", "1000000001"),
                ("__spin_b", "trunk"),
                ("__spin_t", "1790000001"),
                ("fb_api_caller_class", "RelayModern"),
                ("fb_api_req_friendly_name", name),
                ("server_timestamps", "true"),
                ("variables", variables),
                ("doc_id", doc_id),
            ])
            .finish()
    }

    /// A route call's form of the app's, its counter at `b`.
    fn app_routes_form(relay: &str) -> String {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("route_urls[0]", "/someone/"),
                ("routing_namespace", "igx_www"),
                ("__d", "www"),
                ("__user", "0"),
                ("__a", "1"),
                ("__req", "b"),
                ("fb_dtsg", relay),
                ("jazoest", "21234"),
                ("lsd", "lsd"),
            ])
            .finish()
    }

    /// A line of script that posts `form` to `path` as the app does,
    /// announcing `name` when it is a Relay call.
    fn app_post(path: &str, name: Option<&str>, form: &str) -> String {
        let mut headers = json!({
            "Content-Type": "application/x-www-form-urlencoded",
            "X-FB-LSD": "lsd",
        });
        if let Some(name) = name {
            headers["X-FB-Friendly-Name"] = json!(name);
        }
        format!(
            "fetch({}, {{ method: 'POST', headers: {headers}, body: {} }});",
            json!(path),
            json!(form)
        )
    }

    /// Answers the calls a [`document`]'s boot script sends.
    async fn answer_the_app(server: &wiremock::MockServer) {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        Mock::given(method("GET"))
            .and(path("/api/v1/boot/"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(server)
            .await;
        for posted in ["/api/graphql", "/ajax/bulk-route-definitions/"] {
            Mock::given(method("POST"))
                .and(path(posted))
                .respond_with(ResponseTemplate::new(200).set_body_raw("{}", "application/json"))
                .mount(server)
                .await;
        }
    }

    /// The values are read from the document the tab loaded, with the web
    /// session id its app sent, and read again when the tab loads another.
    #[tokio::test]
    async fn the_page_values_are_the_current_documents() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        let html = |body: String| ResponseTemplate::new(200).set_body_raw(body, "text/html");
        // Ahead of `site`'s own page.
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(html(document(
                42,
                "first.viewer",
                1_790_000_001,
                "relay:one",
                "abc123:def456:ghi789",
            )))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/second/"))
            .respond_with(html(document(
                42,
                "second.viewer",
                1_790_000_002,
                "relay:two",
                "abc123:def456:jkl012",
            )))
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Avalues%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let read = || async {
            let account = headless.account(Pk::new(42));
            let mut slot = account.live.lock().await;
            let live = slot.as_mut().expect("the browser");
            live.page_values(Tab::Account)
                .await
                .expect("the page's values")
        };

        let first = read().await;
        let viewer = first.viewer.expect("the viewer");
        assert_eq!(viewer.username, "first.viewer");
        assert_eq!(viewer.pk, Pk::new(42));
        assert_eq!(first.site.expect("SiteData").spin_t, "1790000001");
        assert_eq!(
            first.relay_dtsg.as_ref().map(|t| t.expose()),
            Some("relay:one")
        );
        assert_eq!(first.bloks_version.as_deref(), Some("0123456789abcdef"));
        assert_eq!(first.web_session.as_deref(), Some("abc123:def456:ghi789"));

        let told = headless
            .ask_as(
                &session,
                intent(
                    &server,
                    Ask::Document {
                        path: "/second/".into(),
                    },
                    "/",
                ),
            )
            .await
            .unwrap();
        assert!(matches!(told, Told::Document { .. }), "{told:?}");
        let second = read().await;
        assert_eq!(second.viewer.expect("the viewer").username, "second.viewer");
        assert_eq!(second.site.expect("SiteData").spin_t, "1790000002");
        assert_eq!(
            second.relay_dtsg.as_ref().map(|t| t.expose()),
            Some("relay:two")
        );
        assert_eq!(second.web_session.as_deref(), Some("abc123:def456:jkl012"));
        headless.release(None).await;
    }

    /// A document the app loads by itself, with nothing sent by snob, is the
    /// one the values are read from next: never the old document's values
    /// beside the new one's web session.
    #[tokio::test]
    async fn the_page_values_follow_a_document_the_app_loads_by_itself() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        let html = |body: String| ResponseTemplate::new(200).set_body_raw(body, "text/html");
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(html(document(
                42,
                "first.viewer",
                1_790_000_001,
                "relay:one",
                "abc123:def456:ghi789",
            )))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(html(document(
                42,
                "reloaded.viewer",
                1_790_000_002,
                "relay:two",
                "abc123:def456:jkl012",
            )))
            .with_priority(2)
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Areload%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let account = headless.account(Pk::new(42));
        let mut slot = account.live.lock().await;
        let live = slot.as_mut().expect("the browser");
        let first = live.page_values(Tab::Account).await.unwrap();
        assert_eq!(first.viewer.expect("the viewer").username, "first.viewer");
        let first_loader = live
            .account
            .world
            .clone()
            .expect("the first document's world")
            .0;

        tab::evaluate(
            &live.cdp,
            &live.account.tab,
            "setTimeout(() => location.reload(), 0)",
            COMMAND_TIMEOUT,
        )
        .await
        .unwrap();
        // Until the reloaded document's DOM and app call have both settled:
        // mid-reload reads can fail transiently while the previous execution
        // context is torn down.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let mut last_error = None;
        let reloaded = loop {
            match live.page_values(Tab::Account).await {
                Ok(values)
                    if values.web_session.as_deref() == Some("abc123:def456:jkl012")
                        && values
                            .viewer
                            .as_ref()
                            .is_some_and(|v| v.username == "reloaded.viewer") =>
                {
                    break values;
                }
                Ok(_) => {}
                Err(error) => last_error = Some(error),
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the page never reloaded (last error: {last_error:?})"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        // The first document's calls are its own still, and not the new one's.
        let loader = &live
            .account
            .world
            .as_ref()
            .expect("the reloaded document's world")
            .0;
        assert_ne!(*loader, first_loader);
        let kept = lock(&live.listened.documents)
            .get(&first_loader)
            .and_then(|document| document.web_session.clone());
        assert_eq!(kept.as_deref(), Some("abc123:def456:ghi789"));

        assert_eq!(
            reloaded.viewer.expect("the viewer").username,
            "reloaded.viewer"
        );
        assert_eq!(reloaded.site.expect("SiteData").spin_t, "1790000002");
        assert_eq!(
            reloaded.relay_dtsg.as_ref().map(|t| t.expose()),
            Some("relay:two")
        );
        assert_eq!(
            reloaded.web_session.as_deref(),
            Some("abc123:def456:jkl012")
        );
        drop(slot);
        headless.release(None).await;
    }

    /// Once the tab is on the site, the document it is on holds what the
    /// app's calls on it carried — the Relay form, the route envelope, the
    /// counter after the app's, the variables of a registry query — and a
    /// call built from it copies them: the browser hands each call's form to
    /// the listener.
    #[tokio::test]
    async fn the_apps_calls_are_kept_by_the_document_that_sent_them() {
        use snob_ig::allowlist::Operation;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        let page = document(
            42,
            "some.viewer",
            1_790_000_001,
            "relay:one",
            "abc123:def456:ghi789",
        );
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(page, "text/html"))
            .with_priority(1)
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Acalls%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let account = headless.account(Pk::new(42));
        let mut slot = account.live.lock().await;
        let live = slot.as_mut().expect("the browser");

        let hover = Operation::HoverCard;
        let (relay, routes) = built_from_the_apps_calls(live).await;
        assert_eq!(relay.field("__req"), Some("d"), "after the app's c");
        assert_eq!(relay.field("__dyn"), Some("7xeUmwlE"));
        assert_eq!(relay.field("__sjsp"), Some("g4o"));
        assert_eq!(relay.field("__ccg"), Some("EXCELLENT"));
        assert_eq!(relay.field("__s"), Some("abc123:def456:ghi789"));
        assert_eq!(relay.field("fb_dtsg"), Some("relay:one"));
        assert_eq!(routes.field("routing_namespace"), Some("igx_www"));
        assert_eq!(routes.field("__req"), Some("d"));
        assert_eq!(
            lock(&live.listened.documents).template(hover),
            Some(r#"{"id":"2345678901","app_flag":true}"#)
        );
        drop(slot);
        headless.release(None).await;
    }

    /// A Relay call of the app's that the tab's guard refuses still leaves
    /// its form on the document that sent it: the browser tells of a request
    /// before it pauses it. So a document whose only Relay call is refused
    /// is not one a call can never be built on.
    #[tokio::test]
    async fn a_call_the_guard_refuses_still_leaves_its_form() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let invented = "SomeBadgeQuery";
        let boot = [
            app_post(
                "/api/graphql",
                Some(invented),
                &app_relay_form(
                    invented,
                    "1000000000000001",
                    "relay:one",
                    "abc123:def456:ghi789",
                ),
            ),
            app_post(
                "/ajax/bulk-route-definitions/",
                None,
                &app_routes_form("relay:one"),
            ),
        ]
        .join("\n");
        let page = shaped(42, "some.viewer", 1_790_000_001, "relay:one", &boot);
        let server = site(None).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(page, "text/html"))
            .with_priority(1)
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Arefused%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let account = headless.account(Pk::new(42));
        let mut slot = account.live.lock().await;
        let live = slot.as_mut().expect("the browser");

        let (relay, _) = built_from_the_apps_calls(live).await;
        assert_eq!(relay.field("__dyn"), Some("7xeUmwlE"));
        assert_eq!(relay.field("__req"), Some("d"));
        let refused = server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path() == "/api/graphql")
            .count();
        assert_eq!(refused, 0, "the invented call never left");
        drop(slot);
        headless.release(None).await;
    }

    /// A Relay query of the registry's and a route call, built from the
    /// tab's current document and the app's calls kept for it, once both
    /// can be: the app sends its calls as its document boots.
    async fn built_from_the_apps_calls(
        live: &mut Live,
    ) -> (snob_ig::web::Built, snob_ig::web::Built) {
        use snob_ig::web::{AppCalls, Context};

        let hover = snob_ig::allowlist::Operation::HoverCard;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        loop {
            let values = live.page_values(Tab::Account).await.unwrap();
            let loader = live.account.world.clone().expect("the document's world").0;
            let calls = lock(&live.listened.documents)
                .get(&loader)
                .map(|document| document.calls.clone());
            if let Some(calls) = calls {
                let context = |app: &mut AppCalls| -> (Result<_, _>, Result<_, _>) {
                    let mut relay = app.clone();
                    let mut routes = app.clone();
                    let relay = Context {
                        page: &values,
                        app: &mut relay,
                        csrf: None,
                        claim: "0",
                    }
                    .relay(hover, r#"{"id":"2345678901"}"#, None, "/", None);
                    let routes = Context {
                        page: &values,
                        app: &mut routes,
                        csrf: None,
                        claim: "0",
                    }
                    .bulk_route_definitions(&["/someone/"], "/");
                    (relay, routes)
                };
                if let (Ok(relay), Ok(routes)) = context(&mut calls.clone()) {
                    return (relay, routes);
                }
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the app's calls never reached the document it is on"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// An intent for the tab, as `server`'s client would hand it over.
    fn intent(server: &wiremock::MockServer, ask: Ask, referrer: &str) -> Call {
        Call {
            ask,
            origin: server.uri(),
            referrer: referrer.to_string(),
            claim: "0".to_string(),
            cap: 1024 * 1024,
            timeout_ms: 20_000,
        }
    }

    /// The form of a POST `server` received.
    fn form_of(request: &wiremock::Request) -> Vec<(String, String)> {
        url::form_urlencoded::parse(&request.body)
            .into_owned()
            .collect()
    }

    fn field<'a>(form: &'a [(String, String)], name: &str) -> Option<&'a str> {
        form.iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The Relay forms `server` received whose variables are `variables`:
    /// snob's, told from the app's by what they ask.
    async fn relay_sent(
        server: &wiremock::MockServer,
        variables: &str,
    ) -> Vec<Vec<(String, String)>> {
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.method.as_str() == "POST" && r.url.path() == "/api/graphql")
            .map(form_of)
            .filter(|form| field(form, "variables") == Some(variables))
            .collect()
    }

    /// A route definitions answer naming `pk` for `route`, invented in the
    /// Comet shape.
    fn routes_answer(route: &str, pk: u64) -> String {
        format!(
            r#"for (;;);{{"payload":{{"payloads":{{"{route}":{{"error":false,"result":{{"type":"route_definition","exports":{{"hostableView":{{"props":{{"id":"{pk}"}}}}}}}}}}}}}}}}"#
        )
    }

    /// Each kind of intent, answered by the tab on a document whose app has
    /// sent its calls: the viewer and the tray from the document; a query
    /// built after the app's counter from the document's own tokens; a REST
    /// read with the app's web session id; a name through the route
    /// definitions; a profile loaded, with its bundles and without its HTML.
    /// And a plain request the allowlist refuses never reaches the site.
    #[tokio::test]
    async fn an_intent_is_built_in_the_tab_beside_the_pages_values() {
        use wiremock::matchers::{body_string_contains, method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        // The CSRF token a request built like the app's carries is the
        // cookie's, which the site hands out with its page.
        let html = |body: String| {
            ResponseTemplate::new(200)
                .set_body_raw(body, "text/html")
                .insert_header("Set-Cookie", "csrftoken=from-the-cookie; Path=/")
        };
        let home = document(
            42,
            "some.viewer",
            1_790_000_001,
            "relay:one",
            "abc123:def456:ghi789",
        ) + r#"<script type="application/json">{"preload":{"data":{"xdt_api__v1__feed__reels_tray":{"tray":[{"id":"9001","user":{"username":"someone"},"latest_reel_media":1700000000,"seen":0},{"id":"9002","latest_reel_media":1700000000,"seen":0}]}}}}</script>"#;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(html(home))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/someone/"))
            .respond_with(html(
                shaped(42, "some.viewer", 1_790_000_002, "relay:two", "")
                    + r#"<script type="application/json">{"bundle":"https:\/\/static.cdninstagram.com\/rsrc.php\/v4\/yX\/r\/invented.js"}</script>"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/ajax/bulk-route-definitions/"))
            .and(body_string_contains("route_urls%5B0%5D=%2Fsomeone%2F"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(routes_answer("/someone/", 9001)),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/9001/following/"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"users":[]}"#))
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Aasks%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let ask =
            |ask: Ask, referrer: &str| headless.ask_as(&session, intent(&server, ask, referrer));

        let told = ask(Ask::Viewer, "/").await.unwrap();
        assert!(
            matches!(&told, Told::Viewer(v) if v.pk == Pk::new(42) && v.username == "some.viewer"),
            "{told:?}"
        );
        let told = ask(Ask::Tray, "/").await.unwrap();
        assert!(
            matches!(&told, Told::Tray(Some(ids)) if ids == &["9001", "9002"]),
            "{told:?}"
        );

        let hover = r#"{"userID":"9001"}"#;
        let told = ask(
            Ask::Query {
                operation: Operation::HoverCard,
                variables: hover.into(),
            },
            "/someone/",
        )
        .await
        .unwrap();
        assert!(
            matches!(&told, Told::Answer(a) if a.status == 200),
            "{told:?}"
        );
        let sent = relay_sent(&server, hover).await;
        assert_eq!(sent.len(), 1);
        let form = &sent[0];
        assert_eq!(field(form, "__req"), Some("d"), "after the app's c");
        assert_eq!(field(form, "av"), Some("17841400000000001"));
        assert_eq!(field(form, "lsd"), Some("lsd"));
        assert_eq!(field(form, "fb_dtsg"), Some("relay:one"));
        assert_eq!(field(form, "__s"), Some("abc123:def456:ghi789"));

        let told = ask(
            Ask::Rest {
                read: snob_ig::allowlist::Rest::Following(Pk::new(9001)),
                query: vec![("count".into(), "12".into())],
            },
            "/someone/",
        )
        .await
        .unwrap();
        assert!(
            matches!(&told, Told::Answer(a) if a.body == r#"{"users":[]}"#),
            "{told:?}"
        );
        let received = server.received_requests().await.unwrap_or_default();
        let rest = received
            .iter()
            .find(|r| r.url.path() == "/api/v1/friendships/9001/following/")
            .expect("the REST read");
        assert_eq!(rest.url.query(), Some("count=12"));
        assert_eq!(
            rest.headers
                .get("x-web-session-id")
                .and_then(|v| v.to_str().ok()),
            Some("abc123:def456:ghi789")
        );

        let told = ask(
            Ask::Pk {
                name: "someone".into(),
            },
            "/",
        )
        .await
        .unwrap();
        assert!(
            matches!(&told, Told::Pk { pk: RouteAnswer::Pk(pk), .. } if *pk == Pk::new(9001)),
            "{told:?}"
        );

        // A document the allowlist refuses: nothing reaches the site.
        let error = ask(
            Ask::Document {
                path: "/stories/someone/".into(),
            },
            "/",
        )
        .await
        .unwrap_err();
        assert!(matches!(error, PageError::NotAllowed(_)), "{error:?}");
        let received = server.received_requests().await.unwrap_or_default();
        assert!(
            received.iter().all(|r| r.url.path() != "/someone/"),
            "the profile was loaded"
        );

        let told = ask(
            Ask::Document {
                path: "/someone/".into(),
            },
            "/",
        )
        .await
        .unwrap();
        let Told::Document { answer, bundles } = told else {
            panic!("a document is answered as one: {told:?}");
        };
        assert_eq!(answer.status, 200);
        assert!(answer.body.is_empty(), "the HTML stays in the tab");
        assert_eq!(
            bundles,
            ["https://static.cdninstagram.com/rsrc.php/v4/yX/r/invented.js"]
        );
        // The tab is on the profile, whose document preloads no tray.
        assert!(matches!(
            ask(Ask::Tray, "/").await.unwrap(),
            Told::Tray(None)
        ));

        let received = server.received_requests().await.unwrap_or_default();
        for never in ["/api/v1/web/something/", "/stories/someone/"] {
            assert!(
                received.iter().all(|r| r.url.path() != never),
                "{never} was reached"
            );
        }
        headless.release(None).await;
    }

    /// A read is built the way the app builds it on the page the tab is on:
    /// the `Referer` and the route are the tab's, though it was asked from a
    /// profile it never went to; the app's flags, its identifiers and the
    /// number it sent the read under (which the registry does not hold) are
    /// copied; and of the app's own calls the tab lets out the boot reads it
    /// names and no other.
    #[tokio::test]
    async fn a_read_follows_the_page_the_tab_is_on_and_what_the_app_sent() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let moved = "1000000000000777";
        let hover = Operation::HoverCard;
        let promotion = "QuickPromotionSupportIGSchemaBatchFetchQuery";
        let post = |name: &str, doc_id: &str, variables: &str| {
            let form =
                app_relay_form_with(name, doc_id, "relay:one", "abc123:def456:ghi789", variables)
                    + "&__crn=comet.igweb.PolarisFeedRoute";
            format!(
                "fetch('/api/graphql', {{ method: 'POST', headers: {{ \
                 'Content-Type': 'application/x-www-form-urlencoded', 'X-FB-LSD': 'lsd', \
                 'X-FB-Friendly-Name': {}, 'X-IG-Acting-ID': '111222333444555', \
                 'X-ASBD-ID': '777888' }}, body: {} }});",
                json!(name),
                json!(form)
            )
        };
        let boot = [
            post(
                hover.friendly_name(),
                moved,
                r#"{"userID":"1","app_flag":true}"#,
            ),
            post(
                promotion,
                "28774579702164828",
                r#"{"scale":1,"surface_nux_ids":["1"],"trigger_context":null}"#,
            ),
            post(
                "PolarisInventedBadgeQuery",
                "1000000000000001",
                r#"{"x":1}"#,
            ),
            app_post(
                "/ajax/bulk-route-definitions/",
                None,
                &app_routes_form("relay:one"),
            ),
        ]
        .join("\n");
        let page = shaped(42, "some.viewer", 1_790_000_001, "relay:one", &boot);
        let server = site(None).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(page, "text/html")
                    .insert_header("Set-Cookie", "csrftoken=from-the-cookie; Path=/"),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Afollows%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let asked = r#"{"userID":"9001"}"#;
        let told = headless
            .ask_as(
                &session,
                intent(
                    &server,
                    Ask::Query {
                        operation: hover,
                        variables: asked.into(),
                    },
                    "/someone/",
                ),
            )
            .await
            .unwrap();
        assert!(
            matches!(&told, Told::Answer(a) if a.status == 200),
            "{told:?}"
        );

        let received = server.received_requests().await.unwrap_or_default();
        let ours: Vec<&wiremock::Request> = received
            .iter()
            .filter(|r| r.method.as_str() == "POST" && r.url.path() == "/api/graphql")
            .filter(|r| {
                field(&form_of(r), "variables") == Some(r#"{"userID":"9001","app_flag":true}"#)
            })
            .collect();
        assert_eq!(
            ours.len(),
            1,
            "{:?}",
            received.iter().map(|r| r.url.path()).collect::<Vec<_>>()
        );
        let form = form_of(ours[0]);
        assert_eq!(field(&form, "doc_id"), Some(moved));
        assert_eq!(field(&form, "__crn"), Some("comet.igweb.PolarisFeedRoute"));
        let header = |name: &str| ours[0].headers.get(name).and_then(|v| v.to_str().ok());
        assert_eq!(
            header("referer"),
            Some(format!("{}/", server.uri()).as_str()),
            "from the page the tab is on"
        );
        assert_eq!(header("x-ig-app-id"), Some("111222333444555"));
        assert_eq!(header("x-asbd-id"), Some("777888"));

        // The app's own boot reads: the promotion is let out, the invented
        // badge is not.
        let named = |name: &str| {
            received
                .iter()
                .filter(|r| r.method.as_str() == "POST")
                .filter(|r| field(&form_of(r), "fb_api_req_friendly_name") == Some(name))
                .count()
        };
        assert_eq!(named(promotion), 1, "the app's promotion read");
        assert_eq!(
            named("PolarisInventedBadgeQuery"),
            0,
            "a call the app invented"
        );
        headless.release(None).await;
    }

    /// A file is fetched by the tab and comes back whole, bytes of every
    /// value, as base64; one past the cap comes back without a body, one
    /// from nowhere the rule allows is never fetched, and the answer is not
    /// read as Instagram's.
    #[tokio::test]
    async fn an_asset_is_fetched_by_the_tab_and_comes_back_whole() {
        use base64::Engine as _;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        let bytes: Vec<u8> = (0..=255u8).cycle().take(100_000).collect();
        Mock::given(method("GET"))
            .and(path("/pic.bin"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(bytes.clone(), "image/jpeg"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/big.bin"))
            .respond_with(
                ResponseTemplate::new(200).set_body_raw(vec![7u8; 1024 * 1024 + 1], "image/jpeg"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/gone.bin"))
            .respond_with(ResponseTemplate::new(403).set_body_string("expired"))
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Aassets%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let asset = |name: &str| {
            headless.ask_as(
                &session,
                intent(
                    &server,
                    Ask::Asset {
                        url: format!("{}/{name}", server.uri()),
                    },
                    "/",
                ),
            )
        };

        let Told::Asset(whole) = asset("pic.bin").await.unwrap() else {
            panic!("an asset is answered as one");
        };
        assert_eq!(whole.status, 200);
        assert!(!whole.too_large);
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&whole.body)
            .unwrap();
        assert_eq!(decoded, bytes);

        let Told::Asset(big) = asset("big.bin").await.unwrap() else {
            panic!("an asset is answered as one");
        };
        assert!(big.too_large && big.body.is_empty(), "past the call's cap");

        // A status is the answer, and is no push-back of Instagram's.
        let Told::Asset(gone) = asset("gone.bin").await.unwrap() else {
            panic!("an asset is answered as one");
        };
        assert_eq!(gone.status, 403);

        let refused = headless
            .ask_as(
                &session,
                intent(
                    &server,
                    Ask::Asset {
                        url: "https://evil.test/x.jpg".into(),
                    },
                    "/",
                ),
            )
            .await;
        assert!(
            matches!(refused, Err(PageError::NotAllowed(_))),
            "{refused:?}"
        );

        let received = server.received_requests().await.unwrap_or_default();
        let fetched = received
            .iter()
            .find(|r| r.url.path() == "/pic.bin")
            .expect("the file was asked of the server");
        let header = |name: &str| fetched.headers.get(name).and_then(|v| v.to_str().ok());
        assert_eq!(header("sec-fetch-mode"), Some("cors"));
        assert_eq!(header("sec-fetch-dest"), Some("empty"));
        assert_eq!(
            header("referer"),
            Some(format!("{}/", server.uri()).as_str())
        );
        assert!(
            received
                .iter()
                .all(|r| r.url.host_str() != Some("evil.test"))
        );
        headless.release(None).await;
    }

    /// The owner log names, once for the document, the token the app's
    /// Relay and Comet calls carry: on the boot document, `DTSGInitialData`'s.
    /// And a query of an operation the app sent too names the keys each
    /// side's variables lack. Names only, never a token or a value.
    #[tokio::test]
    async fn the_boot_documents_token_is_named_in_the_owner_log() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        #[derive(Clone, Default)]
        struct Lines(Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Lines {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                lock(&self.0).extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let server = site(None).await;
        let home = document(
            42,
            "some.viewer",
            1_790_000_001,
            "relay:one",
            "abc123:def456:ghi789",
        );
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(home, "text/html")
                    .insert_header("Set-Cookie", "csrftoken=from-the-cookie; Path=/"),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let lines = Lines::default();
        let writer = lines.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .finish();
        // Every task of this test runs on its one thread. A second
        // dispatcher, alive for the test, keeps a test logging on another
        // thread meanwhile from caching the token's line as unwanted.
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let _logged = tracing::subscriber::set_default(subscriber);
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Atoken%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let hover = Ask::Query {
            operation: Operation::HoverCard,
            variables: r#"{"userID":"9001"}"#.into(),
        };
        for _ in 0..2 {
            let told = headless
                .ask_as(&session, intent(&server, hover.clone(), "/"))
                .await
                .unwrap();
            assert!(matches!(told, Told::Answer(_)), "{told:?}");
        }
        headless.release(None).await;

        let said = String::from_utf8(lock(&lines.0).clone()).unwrap();
        let said_of = |what: &str| -> Vec<String> {
            said.lines()
                .filter(|line| line.contains(what))
                .map(str::to_string)
                .collect()
        };
        let token = said_of("the token the app's Relay and Comet calls carry");
        assert_eq!(token.len(), 1, "once for the document: {said}");
        assert!(token[0].contains("token=Relay"), "{}", token[0]);
        let keys = said_of("the keys snob's variables and the app's each lack");
        assert_eq!(keys.len(), 2, "{said}");
        assert!(
            keys[0].contains(r#"ours_lack=["id", "app_flag"]"#)
                && keys[0].contains(r#"apps_lack=["userID"]"#),
            "{}",
            keys[0]
        );
        for line in token.iter().chain(&keys) {
            for never in ["relay:one", "session", "9001", "2345678901"] {
                assert!(!line.contains(never), "{never} in {line}");
            }
        }
    }

    /// A document shaped like the profile of `pk` as viewer 42, whose app
    /// sends its own profile query by `app_id` as it boots, when given one.
    fn profile_document(pk: Option<u64>, app_id: Option<u64>) -> String {
        let profile = Operation::ProfilePage;
        let boot = app_id
            .map(|id| {
                app_post(
                    "/api/graphql",
                    Some(profile.friendly_name()),
                    &app_relay_form_with(
                        profile.friendly_name(),
                        profile.doc_id(),
                        "relay:two",
                        "abc123:def456:jkl012",
                        &format!(r#"{{"id":"{id}","a_flag_the_app_sends":true}}"#),
                    ),
                )
            })
            .unwrap_or_default();
        let props = pk
            .map(|pk| {
                format!(
                    r#"<script type="application/json">{{"require":[["RouteProps",null,null,[{{"rootView":{{"props":{{"id":"{pk}","page_logging":"profile"}}}}}}]]]}}</script>"#
                )
            })
            .unwrap_or_default();
        shaped(42, "some.viewer", 1_790_000_002, "relay:two", &boot) + &props
    }

    /// A write is built only on the profile document its command loaded,
    /// while the tab is still on it. Asked before any profile, once another
    /// page was loaded in between, as a second command on the account loads
    /// one, or once the browser was closed and a fresh one started on the
    /// home page, it is not built and nothing is sent. On the profile loaded
    /// again, it goes, made from it.
    #[tokio::test]
    async fn a_write_is_built_only_on_the_document_it_is_made_from() {
        use snob_ig::graphql::{Mutation, PROFILE_ROUTE};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        let html = |body: String| {
            ResponseTemplate::new(200)
                .set_body_raw(body, "text/html")
                .insert_header("Set-Cookie", "csrftoken=from-the-cookie; Path=/")
        };
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(html(document(
                42,
                "some.viewer",
                1_790_000_001,
                "relay:one",
                "abc123:def456:ghi789",
            )))
            .with_priority(1)
            .mount(&server)
            .await;
        for (at, pk) in [("/someone/", 9001), ("/other/", 9003)] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(html(profile_document(Some(pk), Some(pk))))
                .mount(&server)
                .await;
        }
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Awrites%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let ask =
            |ask: Ask, referrer: &str| headless.ask_as(&session, intent(&server, ask, referrer));
        let follow = || {
            ask(
                Ask::Write {
                    mutation: Mutation::Follow,
                    variables: r#"{"target_user_id":"9001","container_module":"profile"}"#.into(),
                    doc_id: Mutation::Follow.seed_doc_id().into(),
                    route: PROFILE_ROUTE.into(),
                },
                "/someone/",
            )
        };
        let load = |at: &str| {
            ask(
                Ask::Document {
                    path: at.to_string(),
                },
                "/",
            )
        };
        let writes = async || -> Vec<wiremock::Request> {
            server
                .received_requests()
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|r| {
                    r.method.as_str() == "POST"
                        && field(&form_of(r), "fb_api_req_friendly_name")
                            == Some(Mutation::Follow.friendly_name())
                })
                .collect()
        };
        let not_built = |told: Result<Told, PageError>| {
            assert!(matches!(&told, Err(PageError::NotReady(_))), "{told:?}");
        };

        not_built(follow().await);
        load("/someone/").await.unwrap();
        load("/other/").await.unwrap();
        not_built(follow().await);
        assert!(writes().await.is_empty(), "nothing was sent");

        load("/someone/").await.unwrap();
        let told = follow().await.unwrap();
        assert!(
            matches!(&told, Told::Answer(a) if a.status == 200),
            "{told:?}"
        );
        let sent = writes().await;
        assert_eq!(sent.len(), 1);
        assert_eq!(
            field(&form_of(&sent[0]), "__crn"),
            Some(PROFILE_ROUTE),
            "on the profile's route"
        );
        assert!(
            sent[0]
                .headers
                .get("referer")
                .and_then(|r| r.to_str().ok())
                .is_some_and(|r| r.ends_with("/someone/")),
            "made from the profile"
        );

        // The browser closed while the command waited: the next starts on
        // the home page, and builds nothing there.
        headless.release(None).await;
        not_built(follow().await);
        assert_eq!(writes().await.len(), 1, "nothing more was sent");
        headless.release(None).await;
    }

    /// A write asked after a profile document comes after the app's calls
    /// on it, one that leaves after the tab's [`SETTLE`] among them: its
    /// `__req` is past every one of theirs.
    #[tokio::test]
    async fn a_write_follows_the_apps_calls_on_the_profile() {
        use snob_ig::graphql::{Mutation, PROFILE_ROUTE};
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        let hover = Operation::HoverCard;
        let late = app_relay_form_with(
            hover.friendly_name(),
            hover.doc_id(),
            "relay:two",
            "abc123:def456:jkl012",
            r#"{"userID":"9001"}"#,
        )
        .replace("__req=c", "__req=d");
        let later = format!(
            "setTimeout(() => {{ {} }}, 2000);",
            app_post("/api/graphql", Some(hover.friendly_name()), &late)
        );
        // The app's boot, with a call that leaves half a second after the
        // tab has settled on the document.
        let boot = profile_document(None, Some(9001));
        let profile = format!(
            "{}{later}</script>",
            boot.strip_suffix("</script>")
                .expect("the boot ends the document")
        );
        Mock::given(method("GET"))
            .and(path("/someone/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(profile, "text/html")
                    .insert_header("Set-Cookie", "csrftoken=from-the-cookie; Path=/"),
            )
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Asettled%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let ask =
            |ask: Ask, referrer: &str| headless.ask_as(&session, intent(&server, ask, referrer));

        ask(
            Ask::Document {
                path: "/someone/".into(),
            },
            "/",
        )
        .await
        .unwrap();
        let told = ask(
            Ask::Write {
                mutation: Mutation::Follow,
                variables: r#"{"target_user_id":"9001","container_module":"profile"}"#.into(),
                doc_id: Mutation::Follow.seed_doc_id().into(),
                route: PROFILE_ROUTE.into(),
            },
            "/someone/",
        )
        .await
        .unwrap();
        assert!(
            matches!(&told, Told::Answer(a) if a.status == 200),
            "{told:?}"
        );
        let received = server.received_requests().await.unwrap_or_default();
        let named = |name: &str| {
            received
                .iter()
                .position(|r| field(&form_of(r), "fb_api_req_friendly_name") == Some(name))
        };
        let write = named(Mutation::Follow.friendly_name()).expect("the write");
        let the_late_call = named(hover.friendly_name()).expect("the app's late call");
        assert!(the_late_call < write, "the app's late call came first");
        assert_eq!(
            field(&form_of(&received[write]), "__req"),
            Some("e"),
            "past the app's c and d"
        );
        headless.release(None).await;
    }

    /// With no route call of the app's to copy, a name is read from its
    /// profile document: the route props it embeds, checked against the
    /// id of the app's own profile query when it sends one, and two
    /// sources that disagree are no answer. The profile query snob sends
    /// after it copies the app's variables, with only the id its own.
    #[tokio::test]
    async fn a_name_is_read_from_its_profile_document() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        // The CSRF token a request built like the app's carries is the
        // cookie's, which the site hands out with its page.
        let html = |body: String| {
            ResponseTemplate::new(200)
                .set_body_raw(body, "text/html")
                .insert_header("Set-Cookie", "csrftoken=from-the-cookie; Path=/")
        };
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(html(shaped(
                42,
                "some.viewer",
                1_790_000_001,
                "relay:one",
                "",
            )))
            .with_priority(1)
            .mount(&server)
            .await;
        for (at, pk, app) in [
            ("/someone/", Some(9001), Some(9001)),
            ("/props.only/", Some(9002), None),
            ("/other/", Some(9003), Some(9004)),
        ] {
            Mock::given(method("GET"))
                .and(path(at))
                .respond_with(html(profile_document(pk, app)))
                .mount(&server)
                .await;
        }
        // Instagram's page for a name nobody owns: the app's, with a 404.
        Mock::given(method("GET"))
            .and(path("/nobody/"))
            .respond_with(ResponseTemplate::new(404).set_body_raw(
                shaped(42, "some.viewer", 1_790_000_003, "relay:three", ""),
                "text/html",
            ))
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Anames%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let ask = |ask: Ask| headless.ask_as(&session, intent(&server, ask, "/"));
        let pk_of = |name: &str| {
            ask(Ask::Pk {
                name: name.to_string(),
            })
        };

        for (name, expected) in [
            ("someone", RouteAnswer::Pk(Pk::new(9001))),
            ("props.only", RouteAnswer::Pk(Pk::new(9002))),
            ("other", RouteAnswer::Error),
        ] {
            let told = pk_of(name).await.unwrap();
            let Told::Pk { answer, pk } = told else {
                panic!("a name is answered with a pk: {told:?}");
            };
            assert_eq!(pk, expected, "{name}");
            assert!(answer.body.is_empty(), "the HTML stays in the tab");
        }

        // A name nobody owns: its 404 is handed back, with no wait for a
        // profile query the app never sends from it.
        let waited = std::time::Instant::now();
        let told = pk_of("nobody").await.unwrap();
        let Told::Pk { answer, pk } = told else {
            panic!("a name is answered with a pk: {told:?}");
        };
        assert_eq!(answer.status, 404);
        assert_eq!(pk, RouteAnswer::Error);
        assert!(waited.elapsed() < APP_CALLS_PATIENCE);

        // Back on a profile whose app sent its query, snob's copies it.
        pk_of("someone").await.unwrap();
        let told = ask(Ask::Query {
            operation: Operation::ProfilePage,
            variables: r#"{"id":"9005"}"#.into(),
        })
        .await
        .unwrap();
        assert!(
            matches!(&told, Told::Answer(a) if a.status == 200),
            "{told:?}"
        );
        let copied = r#"{"id":"9005","a_flag_the_app_sends":true}"#;
        assert_eq!(relay_sent(&server, copied).await.len(), 1);
        headless.release(None).await;
    }

    /// A page the app's calls have not filled sends nothing, says it is not
    /// ready once the wait is over, and keeps its browser; a page signed out
    /// sends nothing either, and says so.
    #[tokio::test]
    async fn a_page_not_ready_or_signed_out_sends_nothing() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(None).await;
        // The CSRF token a request built like the app's carries is the
        // cookie's, which the site hands out with its page.
        let html = |body: String| {
            ResponseTemplate::new(200)
                .set_body_raw(body, "text/html")
                .insert_header("Set-Cookie", "csrftoken=from-the-cookie; Path=/")
        };
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(html(shaped(
                42,
                "some.viewer",
                1_790_000_001,
                "relay:one",
                "",
            )))
            .with_priority(1)
            .mount(&server)
            .await;
        let signed_out = shaped(42, "some.viewer", 1_790_000_001, "relay:one", "").replace(
            r#"["PolarisViewer",[],{"data":{"id":"42","username":"some.viewer","fbid":"17841400000000001"},"id":"42"},1508]"#,
            r#"["PolarisViewer",[],{"data":null,"id":null},1508]"#,
        );
        assert!(signed_out.contains(r#"{"data":null,"id":null}"#));
        Mock::given(method("GET"))
            .and(path("/gone/"))
            .respond_with(html(signed_out))
            .mount(&server)
            .await;
        answer_the_app(&server).await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Aready%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let ask = |ask: Ask| headless.ask_as(&session, intent(&server, ask, "/"));
        let hover = || Ask::Query {
            operation: Operation::HoverCard,
            variables: r#"{"userID":"9001"}"#.into(),
        };

        let waited = std::time::Instant::now();
        let error = ask(hover()).await.unwrap_err();
        assert!(
            matches!(&error, PageError::NotReady(what) if what == "the web session id"),
            "{error:?}"
        );
        assert!(waited.elapsed() >= APP_CALLS_PATIENCE);
        assert!(
            headless.account(Pk::new(42)).live.lock().await.is_some(),
            "the browser is kept"
        );
        assert!(matches!(ask(Ask::Viewer).await.unwrap(), Told::Viewer(_)));

        // A document served to nobody is loaded, and answered as logged out.
        let error = ask(Ask::Document {
            path: "/gone/".into(),
        })
        .await
        .unwrap_err();
        assert!(matches!(error, PageError::LoggedOut), "{error:?}");
        let error = ask(hover()).await.unwrap_err();
        assert!(matches!(error, PageError::LoggedOut), "{error:?}");
        let error = ask(Ask::Viewer).await.unwrap_err();
        assert!(matches!(error, PageError::LoggedOut), "{error:?}");
        let error = ask(Ask::Pk {
            name: "someone".into(),
        })
        .await
        .unwrap_err();
        assert!(matches!(error, PageError::LoggedOut), "{error:?}");

        let requests = server.received_requests().await.unwrap_or_default();
        assert!(
            !requests.iter().any(|r| r.url.path() == "/someone/"),
            "no profile is loaded for a name"
        );
        let posted = server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.method.as_str() == "POST")
            .count();
        assert_eq!(posted, 0, "nothing was sent");
        headless.release(None).await;
    }

    /// The page fills in the CSRF token and the claim only where a request
    /// names them: a Relay call gets no claim though the page keeps one, and
    /// a route call no CSRF token, as the app sends them.
    #[tokio::test]
    async fn the_page_adds_no_header_a_request_does_not_carry() {
        use snob_ig::allowlist::{Operation, Rest};
        use snob_ig::web::Ask;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let server = site(Some("csrftoken=from-the-cookie; Path=/")).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "csrftoken=from-the-cookie; Path=/")
                    .set_body_raw(
                        document(42, "me", 1, "relay", "abc123:def456:ghi789"),
                        "text/html",
                    ),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        for posted in ["/api/graphql", "/ajax/bulk-route-definitions/"] {
            Mock::given(method("POST"))
                .and(path(posted))
                .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path("/api/v1/boot/"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Aheaders%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        {
            let account = headless.account(Pk::new(42));
            let slot = account.live.lock().await;
            let live = slot.as_ref().expect("the browser");
            tab::evaluate(
                &live.cdp,
                &live.account.tab,
                "sessionStorage.setItem('www-claim-v2', 'hmac.kept-by-the-page')",
                COMMAND_TIMEOUT,
            )
            .await
            .unwrap();
        }
        for sent in [
            intent(
                &server,
                Ask::Query {
                    operation: Operation::HoverCard,
                    variables: r#"{"id":"2345678901"}"#.into(),
                },
                "/",
            ),
            intent(
                &server,
                Ask::Pk {
                    name: "someone".into(),
                },
                "/",
            ),
            intent(
                &server,
                Ask::Rest {
                    read: Rest::Following(Pk::new(42)),
                    query: Vec::new(),
                },
                "/",
            ),
        ] {
            headless.ask_as(&session, sent).await.unwrap();
        }

        let received = server.received_requests().await.unwrap_or_default();
        let last = |at: &str| {
            let request = received
                .iter()
                .rev()
                .find(|r| r.url.path() == at)
                .unwrap_or_else(|| panic!("nothing reached {at}"));
            let header = |name: &str| {
                request
                    .headers
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string)
            };
            (header("x-csrftoken"), header("x-ig-www-claim"))
        };
        let cookie = Some("from-the-cookie".to_string());
        assert_eq!(last("/api/graphql"), (cookie.clone(), None));
        assert_eq!(last("/ajax/bulk-route-definitions/"), (None, None));
        assert_eq!(
            last("/api/v1/friendships/42/following/"),
            (cookie, Some("hmac.kept-by-the-page".to_string()))
        );
        headless.release(None).await;
    }

    /// The owner log says, for each read that carries a claim, which claim
    /// went out (`0`, the one snob kept, or the one the page keeps under
    /// `www-claim-v2`) and whether its answer handed out a new one. Never the
    /// claim.
    #[tokio::test]
    async fn which_claim_a_read_carried_is_named_in_the_owner_log() {
        use snob_ig::allowlist::Rest;
        use snob_ig::web::Ask;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        #[derive(Clone, Default)]
        struct Lines(Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Lines {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                lock(&self.0).extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let server = site(Some("csrftoken=from-the-cookie; Path=/")).await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/followers/"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/friendships/42/mutual_followers/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string("{}")
                    .insert_header("x-ig-set-www-claim", "hmac.handed-out"),
            )
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Aclaims%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let lines = Lines::default();
        let writer = lines.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .finish();
        // Every task of this test runs on its one thread. A second
        // dispatcher, alive for the test, keeps a test logging on another
        // thread meanwhile from caching the claim's line as unwanted.
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let _logged = tracing::subscriber::set_default(subscriber);
        let read = |read: Rest, claim: &str| Call {
            ask: Ask::Rest {
                read,
                query: Vec::new(),
            },
            origin: server.uri(),
            referrer: "/".into(),
            claim: claim.to_string(),
            cap: 1024 * 1024,
            timeout_ms: 20_000,
        };
        let pk = Pk::new(42);
        for (rest, claim) in [
            (Rest::Followers(pk), "0"),
            (Rest::Followers(pk), "hmac.kept-by-snob"),
            (Rest::MutualFollowers(pk), "0"),
            (Rest::Followers(pk), "0"),
        ] {
            headless.ask_as(&session, read(rest, claim)).await.unwrap();
        }
        headless.release(None).await;

        let said = String::from_utf8(lock(&lines.0).clone()).unwrap();
        let claims: Vec<&str> = said
            .lines()
            .filter(|line| line.contains("the claim a read from the tab carried"))
            .collect();
        assert_eq!(claims.len(), 4, "{said}");
        for (line, (sent, set)) in claims.iter().zip([
            ("sent=0", "set=false"),
            ("sent=snob", "set=false"),
            ("sent=0", "set=true"),
            ("sent=page", "set=false"),
        ]) {
            assert!(
                line.contains(sent) && line.contains(set),
                "{sent} {set}: {line}"
            );
            assert!(!line.contains("hmac"), "never the claim: {line}");
        }
    }

    /// The guard on the wire: what the page's own script sends is paused and
    /// judged before it leaves, whatever its address. A Relay call the
    /// registry does not name, a follow snob did not send, a POST off the
    /// API's paths, a beacon, the view-count, sync and event-log paths and the
    /// app's beacons (a GET of them included), a piece of video and the
    /// page's report of its content security policy never reach the site; a
    /// query of the registry's and a REST read do.
    #[tokio::test]
    async fn the_tab_lets_out_only_what_the_allowlist_names() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let hover = snob_ig::allowlist::Operation::HoverCard;
        let follow = snob_ig::allowlist::Operation::Follow;
        let relay = |name: &str, doc_id: &str| {
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("fb_api_req_friendly_name", name),
                    ("variables", r#"{"id":"2345678901"}"#),
                    ("doc_id", doc_id),
                ])
                .finish()
        };
        let post = |to: &str, name: &str, form: &str| {
            format!(
                "['{to}', {{ method: 'POST', headers: {{ 'Content-Type': \
                 'application/x-www-form-urlencoded', 'X-FB-Friendly-Name': '{name}' }}, \
                 body: '{form}' }}]"
            )
        };
        // One after the other, so that once the last has arrived every one
        // before it has been judged.
        let calls = [
            // A beacon, which the browser sends when it will.
            "['/beacon/x', 'beacon']".to_string(),
            post(
                "/api/graphql",
                "SomeBadgeQuery",
                &relay("SomeBadgeQuery", "1000000000000001"),
            ),
            // A write the app sends on its own, as snob would send it.
            post(
                follow.path(),
                follow.friendly_name(),
                &relay(follow.friendly_name(), follow.doc_id()),
            ),
            // Off every path the API is known under.
            post("/web/likes/1/like/", "", "a=b"),
            post("/stories/reel/seen", "", "a=b"),
            post("/video/x/", "", "a=b"),
            post("/sync/instagram/", "", "a=b"),
            post("/logging_client_events", "", "a=b"),
            "['/logging_client_events?e=1', {}]".to_string(),
            "['/video/x/?m=1', {}]".to_string(),
            "['/ajax/bz?__a=1', {}]".to_string(),
            "['/ajax/qm/?__a=1', {}]".to_string(),
            "['/clip.mp4?part=1', {}]".to_string(),
            post(
                "/api/graphql",
                hover.friendly_name(),
                &relay(hover.friendly_name(), hover.doc_id()),
            ),
            "['/api/v1/probe/', {}]".to_string(),
        ];
        // The picture its policy refuses makes the page report it. The
        // document is the viewer's, for the read that starts the browser.
        let script = format!(
            "(async () => {{ \
             for (const [to, how] of [{}]) {{ try {{ \
             if (how === 'beacon') navigator.sendBeacon(to, 'a=b'); else await fetch(to, how); \
             }} catch (e) {{}} }} \
             }})();",
            calls.join(", ")
        );
        let page = format!(
            "{}<img src=\"/refused.png\">",
            shaped(42, "me", 1, "relay", &script)
        );
        let server = site(None).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(page, "text/html")
                    .insert_header(
                        "Content-Security-Policy",
                        "img-src 'none'; report-uri /csp-report",
                    ),
            )
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Aguard%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let received = loop {
            let received = server.received_requests().await.unwrap_or_default();
            if received.iter().any(|r| r.url.path() == "/api/v1/probe/") {
                // A moment more for the beacon, which is not awaited.
                tokio::time::sleep(Duration::from_millis(500)).await;
                break server.received_requests().await.unwrap_or_default();
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the page's last call never arrived"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let reached: Vec<String> = received
            .iter()
            .filter(|r| r.url.path() != "/")
            .map(|r| {
                let form = String::from_utf8_lossy(&r.body);
                let name = url::form_urlencoded::parse(form.as_bytes())
                    .find(|(n, _)| n == "fb_api_req_friendly_name")
                    .map(|(_, v)| format!(" {v}"))
                    .unwrap_or_default();
                format!("{} {}{name}", r.method, r.url.path())
            })
            .collect();
        for out in [
            format!("POST /api/graphql {}", hover.friendly_name()),
            "GET /api/v1/probe/".to_string(),
        ] {
            assert!(reached.contains(&out), "{out} never arrived: {reached:?}");
        }
        let the_apps_write = format!("POST {} {}", follow.path(), follow.friendly_name());
        for kept in [
            "POST /beacon/x",
            "POST /api/graphql SomeBadgeQuery",
            &the_apps_write,
            "POST /web/likes/1/like/",
            "POST /stories/reel/seen",
            "POST /video/x/",
            "POST /sync/instagram/",
            "POST /logging_client_events",
            "GET /logging_client_events",
            "GET /video/x/",
            "GET /ajax/bz",
            "GET /ajax/qm/",
            "GET /clip.mp4",
            "POST /csp-report",
        ] {
            assert!(
                !reached.iter().any(|r| r == kept),
                "{kept} got out: {reached:?}"
            );
        }
        headless.release(None).await;
    }

    /// The realtime hosts, `edge-chat` and the gateway, are out of reach of
    /// the tab and of every worker it starts, by WebSocket and by HTTP alike:
    /// the browser is started unable to resolve them (`cdp`,
    /// `--host-resolver-rules`), since a handshake is not a request `Fetch`
    /// pauses. `edge-chat.localhost` and `gateway.localhost` are loopback to
    /// Chromium without the rule, so an attempt not refused would reach this
    /// site; the reads made after the attempts do, so the attempts were made.
    #[tokio::test]
    async fn the_realtime_host_is_out_of_reach_of_the_tab_and_its_workers() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, ResponseTemplate};

        let script = r#"
            const hosts = [['edge-chat', '/realtime', '/edge-chat'], ['gateway', '/ws/realtime', '/gateway']];
            const attempts = (who) => `(async () => {
                for (const [host, socketPath, httpPath] of ${JSON.stringify(hosts)}) {
                    const name = host + '.localhost:' + '${location.port}';
                    const socket = new WebSocket('ws://' + name + socketPath + '/' + '${who}');
                    await new Promise((done) => {
                        socket.onerror = socket.onclose = socket.onopen = done;
                        setTimeout(done, 2000);
                    });
                    try { await fetch('http://' + name + httpPath + '/' + '${who}'); } catch (e) {}
                }
                await fetch('${location.origin}/api/v1/probe/${who}/');
            })()`;
            const code = new Blob([attempts('worker')], { type: 'text/javascript' });
            new Worker(URL.createObjectURL(code));
            eval(attempts('page'));
        "#;
        // The viewer's document, for the read that starts the browser.
        let page = shaped(42, "me", 1, "relay", script);
        let server = site(None).await;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(page, "text/html"))
            .with_priority(1)
            .mount(&server)
            .await;
        let tmp = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(tmp.path()));
        let session = made("42%3Asocket%3A1", 1_000);
        if !started(&headless, &session, answer(&server)).await {
            return;
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let received = loop {
            let received = server.received_requests().await.unwrap_or_default();
            let arrived = |probe: &str| received.iter().any(|r| r.url.path() == probe);
            if arrived("/api/v1/probe/page/") && arrived("/api/v1/probe/worker/") {
                break received;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the reads after the sockets never arrived: {:?}",
                received.iter().map(|r| r.url.path()).collect::<Vec<_>>()
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        };
        let sockets: Vec<&str> = received
            .iter()
            .map(|r| r.url.path())
            .filter(|path| {
                ["/realtime/", "/edge-chat/", "/ws/", "/gateway/"]
                    .iter()
                    .any(|reached| path.starts_with(reached))
            })
            .collect();
        assert!(
            sockets.is_empty(),
            "the realtime host was reached: {sockets:?}"
        );
        headless.release(None).await;
    }

    /// How many times the site's page was loaded.
    async fn loads(server: &wiremock::MockServer) -> usize {
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path() == "/")
            .count()
    }

    /// The owner starts a browser again on a held profile soon, then less
    /// often, and gives up past its patience; never after a browser that
    /// handed over.
    #[test]
    fn a_profile_still_held_is_tried_again_for_a_while() {
        let mut waited = Duration::ZERO;
        let mut pauses = Vec::new();
        while let Some(pause) = letting_go(false, waited) {
            pauses.push(pause);
            waited += pause;
        }
        let ms = |ms| Duration::from_millis(ms);
        assert_eq!(pauses[..4], [ms(250), ms(250), ms(500), ms(1000)]);
        assert!(pauses.iter().all(|p| *p <= LETTING_GO_PAUSES.1));
        assert!(waited <= PROFILE_LETTING_GO);
        assert!(
            waited + LETTING_GO_PAUSES.1 > PROFILE_LETTING_GO,
            "it waits out its patience: {waited:?}"
        );

        assert_eq!(letting_go(true, Duration::ZERO), None, "handed over");
    }

    /// A protocol URL pattern, matched as the browser matches it: `*` any
    /// run, `?` one character, `\` the next one as itself.
    fn matches(pattern: &[char], url: &[char]) -> bool {
        match pattern {
            [] => url.is_empty(),
            ['*', rest @ ..] => (0..=url.len()).any(|i| matches(rest, &url[i..])),
            ['?', rest @ ..] => !url.is_empty() && matches(rest, &url[1..]),
            ['\\', c, rest @ ..] | [c, rest @ ..] => {
                url.first() == Some(c) && matches(rest, &url[1..])
            }
        }
    }

    fn refused_by_address(url: &str) -> bool {
        let url: Vec<char> = url.chars().collect();
        guard::video_patterns()
            .iter()
            .filter_map(|p| p["urlPattern"].as_str())
            .any(|p| matches(&p.chars().collect::<Vec<_>>(), &url))
    }

    /// Every piece of video on the CDN is refused by its address, and a
    /// username with `.mp4` in it is not: snob asks about names like that.
    #[test]
    fn video_is_refused_by_address_and_a_name_is_not() {
        for video in [
            "https://instagram.fmad3-1.fna.fbcdn.net/o1/v/t16/f2/m86/AQ.mp4?stp=dst&bytestart=0",
            "https://scontent.cdninstagram.com/v/t50/x.m3u8?oh=1",
            "http://127.0.0.1:8080/v/t16/piece.webm?byteend=999",
        ] {
            assert!(refused_by_address(video), "{video}");
        }
        for own in [
            "https://www.instagram.com/clips.mp4/",
            "https://www.instagram.com/api/v1/users/web_profile_info/?username=clips.mp4",
            "https://www.instagram.com/api/v1/users/web_profile_info/?username=x.webm&count=1",
        ] {
            assert!(!refused_by_address(own), "{own}");
        }
    }

    /// The fake Instagram, served to this test alone.
    async fn the_fake() -> (snob_fake_ig::world::World, wiremock::MockServer) {
        let world = snob_fake_ig::world::World::new();
        let server = world.serve_web().await;
        (world, server)
    }

    /// The Reels section's calls `server` received, in order, whoever sent
    /// them: whether the app did, which (the container, a page, the
    /// navigation to the feed) and from where.
    async fn section_calls(server: &wiremock::MockServer) -> Vec<(bool, &'static str, String)> {
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.method.as_str() == "POST")
            .filter_map(|r| {
                let form = form_of(r);
                let name = field(&form, "fb_api_req_friendly_name");
                let label = if name == Some(Operation::ClipsHome.friendly_name()) {
                    "container"
                } else if name == Some(Operation::ClipsHomePage.friendly_name()) {
                    "page"
                } else if r.url.path() == "/ajax/navigation/"
                    && field(&form, "route_url") == Some(snob_ig::allowlist::REELS)
                {
                    "navigation"
                } else if r.url.path() == snob_ig::web::UNIFIED_CVC {
                    "report"
                } else {
                    return None;
                };
                let referer = r
                    .headers
                    .get("referer")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_string();
                Some((snob_fake_ig::world::is_the_apps(r), label, referer))
            })
            .collect()
    }

    /// The Reels section enters as a person clicks into it from home, from
    /// a tab of its own: the container from the home page, the tab moved to
    /// `/reels/`, the navigation from there, then the next page from the
    /// address of the reel made current, under the feed's route, naming that
    /// reel. A page asked before the navigation, or from an address no reel
    /// has, sends nothing. One home document is loaded for it, the reels
    /// tab's: the account's tab is not moved.
    #[tokio::test]
    async fn the_section_enters_as_a_person_clicks_in() {
        use snob_ig::allowlist::REELS;
        use snob_ig::model::clips::Connection;

        if !a_browser_is_installed() {
            return;
        }
        let (world, server) = the_fake().await;
        let root = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(root.path()));
        let session = made(
            &format!("{}%3Areels-entry%3A20", snob_fake_ig::world::ME),
            1_000,
        );
        let told = async |ask: Ask, referrer: &str| {
            headless
                .ask_as(&session, intent(&server, ask, referrer))
                .await
        };
        let home = match told(snob_ig::web::clips_home(), "/").await {
            Ok(Told::Answer(answer)) => answer,
            Err(PageError::Browser(e)) => {
                skip(&format!("the browser found here will not start ({e})"));
                return;
            }
            other => panic!("{other:?}"),
        };
        let first = Connection::read(&home.body).expect("the container's page");
        assert_eq!(first.items.len(), snob_fake_ig::clips::FIRST_PAGE);
        let reel = &first.items[0];
        let from = format!("{REELS}{}/", reel.media.code.clone().unwrap());
        let after = first.end_cursor.clone().unwrap();
        let next_page = || snob_ig::web::clips_page(&after, &[reel.served()]);
        let early = told(next_page(), &from).await;
        assert!(
            matches!(early, Err(PageError::NotReady(_))),
            "a page before the navigation: {early:?}"
        );
        match told(snob_ig::web::reels_navigation(), REELS).await {
            Ok(Told::Answer(answer)) => assert_eq!(answer.status, 200),
            other => panic!("{other:?}"),
        }
        let elsewhere = told(next_page(), "/someone/").await;
        assert!(
            matches!(elsewhere, Err(PageError::NotAllowed(_))),
            "a page from no reel's address: {elsewhere:?}"
        );
        let page = match told(next_page(), &from).await {
            Ok(Told::Answer(answer)) => answer,
            other => panic!("{other:?}"),
        };
        let next = Connection::read(&page.body).expect("the next page");
        assert_eq!(next.items.len(), snob_fake_ig::clips::NEXT_PAGE);

        let start = snob_ig::web::PlayStart {
            muted: true,
            start_ms: 0,
            played_ms: 0,
        };
        let play = || {
            let id = snob_ig::web::PlayId::of([1, 2, 3, 4, 5, 6, 7, 8]);
            snob_ig::web::played(reel.served(), start, id)
        };
        let astray = told(play(), "/someone/").await;
        assert!(
            matches!(astray, Err(PageError::NotAllowed(_))),
            "a report from no reel's address: {astray:?}"
        );
        match told(play(), &from).await {
            Ok(Told::Answer(answer)) => assert_eq!(answer.status, 200),
            other => panic!("{other:?}"),
        }

        // What crosses to the tab is data: a report or a page made up on its
        // way, naming a reel the tab's own pages did not serve, a report
        // from another reel's address, or one reported again, sends nothing.
        let never = snob_ig::shortcode::MediaPk::new(3_999_999_999_999_999_999);
        let never_from = format!("{REELS}{}/", snob_ig::shortcode::code_of(never));
        let made_up: Ask = serde_json::from_value(serde_json::json!({ "Played": {
            "pk": never.get(),
            "start": { "muted": true, "start_ms": 0, "played_ms": 0 },
            "play": "f0909090909090909",
        }}))
        .unwrap();
        let listed: Ask = serde_json::from_value(serde_json::json!({ "Reels": { "Page": {
            "after": next.end_cursor.as_ref().unwrap().as_str(),
            "shown": [reel.served().pk().get(), never.get()],
        }}}))
        .unwrap();
        let second = &first.items[1];
        let second_from = format!("{REELS}{}/", second.media.code.clone().unwrap());
        for (why, ask, referrer) in [
            ("a reel never served", made_up, never_from.as_str()),
            ("reported again", play(), from.as_str()),
            ("from another reel's address", play(), second_from.as_str()),
            ("a list naming a reel never served", listed, from.as_str()),
        ] {
            let refused = told(ask, referrer).await;
            assert!(
                matches!(refused, Err(PageError::NotAllowed(_))),
                "{why}: {refused:?}"
            );
        }

        let origin = server.uri();
        assert_eq!(
            section_calls(&server).await,
            [
                (false, "container", format!("{origin}/")),
                (false, "navigation", format!("{origin}{REELS}")),
                (false, "page", format!("{origin}{from}")),
                (false, "report", format!("{origin}{from}")),
            ]
        );
        let reported = world.play_reports();
        assert_eq!(reported.len(), 1);
        assert_eq!(reported[0].vi, reel.served().pk().get().to_string());
        assert!(!reported[0].apps);
        let heard = world.clips_calls();
        assert_eq!(heard[1].shown, [reel.served().pk().get().to_string()]);
        assert_eq!(
            heard[1].route.as_deref(),
            Some(snob_ig::graphql::CLIPS_ROUTE)
        );
        assert_eq!(world.navigations(), [REELS]);
        let homes = server
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.method.as_str() == "GET" && r.url.path() == "/")
            .count();
        assert_eq!(homes, 1, "the reels tab's home page alone");
        let wrong = world.audit(&server, &[]).await;
        assert!(wrong.is_empty(), "{wrong:?}");
        headless.release(None).await;
    }

    /// A reel's comments are read from the reels tab, armed past its guard,
    /// from the address of a reel its own pages served, under the feed's
    /// route: the popover's count, the first page, the next after the cursor
    /// it handed out, and a thread. One of a reel never served, or from
    /// another reel's address, sends nothing.
    #[tokio::test]
    async fn a_reels_comments_go_out_from_its_address_and_no_other() {
        use snob_ig::allowlist::REELS;
        use snob_ig::model::clips::Connection;
        use snob_ig::model::comments::CommentsPage;

        if !a_browser_is_installed() {
            return;
        }
        let (world, server) = the_fake().await;
        let root = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(root.path()));
        let session = made(
            &format!("{}%3Areels-comments%3A20", snob_fake_ig::world::ME),
            1_000,
        );
        let told = async |ask: Ask, referrer: &str| {
            headless
                .ask_as(&session, intent(&server, ask, referrer))
                .await
        };
        let answered = async |ask: Ask, referrer: &str| match told(ask, referrer).await {
            Ok(Told::Answer(answer)) if answer.status == 200 => answer.body,
            other => panic!("{other:?}"),
        };
        let home = match told(snob_ig::web::clips_home(), "/").await {
            Ok(Told::Answer(answer)) => answer,
            Err(PageError::Browser(e)) => {
                skip(&format!("the browser found here will not start ({e})"));
                return;
            }
            other => panic!("{other:?}"),
        };
        let first = Connection::read(&home.body).expect("the container's page");
        answered(snob_ig::web::reels_navigation(), REELS).await;
        let reel = first.items[0].served();
        let from = format!("{REELS}{}/", first.items[0].media.code.clone().unwrap());

        answered(snob_ig::web::reel_comments_header(reel), &from).await;
        let page =
            CommentsPage::read_comments(&answered(snob_ig::web::reel_comments(reel), &from).await)
                .expect("a first page");
        let cursor = page.end_cursor.clone().expect("a cursor");
        answered(snob_ig::web::reel_comments_after(reel, &cursor), &from).await;
        let threaded = page
            .comments
            .iter()
            .find(|comment| comment.child_comment_count.unwrap_or(0) > 0)
            .expect("a thread");
        answered(snob_ig::web::reel_replies(reel, threaded.pk), &from).await;

        let second = &first.items[1];
        let second_from = format!("{REELS}{}/", second.media.code.clone().unwrap());
        let never: Ask = serde_json::from_value(serde_json::json!({ "Reels": { "Comments": {
            "reel": 3_999_999_999_999_999_999u64, "read": "First",
        }}}))
        .unwrap();
        let never_from = format!(
            "{REELS}{}/",
            snob_ig::shortcode::code_of(snob_ig::shortcode::MediaPk::new(
                3_999_999_999_999_999_999
            ))
        );
        for (why, ask, referrer) in [
            ("a reel never served", never, never_from.as_str()),
            (
                "from another reel's address",
                snob_ig::web::reel_comments(reel),
                second_from.as_str(),
            ),
        ] {
            let refused = told(ask, referrer).await;
            assert!(
                matches!(refused, Err(PageError::NotAllowed(_))),
                "{why}: {refused:?}"
            );
        }

        let calls = world.comment_calls();
        let operations: Vec<Operation> = calls.iter().map(|call| call.operation).collect();
        assert_eq!(
            operations,
            [
                Operation::ReelCommentsHeader,
                Operation::ReelComments,
                Operation::ReelCommentsPage,
                Operation::ReelReplies,
            ]
        );
        let origin = server.uri();
        for call in &calls {
            assert!(!call.apps);
            assert_eq!(call.referrer, format!("{origin}{from}"));
            assert_eq!(call.route.as_deref(), Some(snob_ig::graphql::CLIPS_ROUTE));
        }
        let wrong = world.audit(&server, &[]).await;
        assert!(wrong.is_empty(), "{wrong:?}");
        headless.release(None).await;
    }

    /// A cold `/reels/` or `/reels/<code>/` document, whose app pages the
    /// feed by itself at once as the web's does and reports the reel it
    /// opens on, gets nothing of the feed's out of either tab: the guard
    /// fails its page and its report on their way out, and the rest of its
    /// boot goes on.
    #[tokio::test]
    async fn a_cold_reels_document_sends_no_clips_call_of_its_own() {
        if !a_browser_is_installed() {
            return;
        }
        let (world, server) = the_fake().await;
        let root = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(root.path()));
        let pk = Pk::new(snob_fake_ig::world::ME);
        let session = made(&format!("{pk}%3Areels-cold%3A20"), 1_000);
        match headless
            .ask_as(&session, intent(&server, Ask::Viewer, "/"))
            .await
        {
            Ok(_) => {}
            Err(PageError::Browser(e)) => {
                skip(&format!("the browser found here will not start ({e})"));
                return;
            }
            Err(e) => panic!("{e:?}"),
        }
        let origin = server.uri();
        let cold = [
            format!("{origin}/reels/"),
            format!("{origin}/reels/{}/", snob_fake_ig::clips::reel_code(5)),
        ];
        {
            let account = headless.account(pk);
            let mut slot = account.live.lock().await;
            let live = slot.as_mut().expect("the browser started above");
            for document in &cold {
                tab::navigate(&live.cdp, &live.account.tab, document)
                    .await
                    .unwrap();
            }
            launch::open_reels_tab(live).await.unwrap();
            let reels_tab = live
                .reels
                .as_ref()
                .expect("the reels tab opened")
                .state
                .tab
                .clone();
            for document in &cold {
                tab::navigate(&live.cdp, &reels_tab, document)
                    .await
                    .unwrap();
            }
        }
        // The app's boot calls leave as each document loads, its page of the
        // feed in the same script as its hover card: waited for until each
        // document's has come, then a moment more for the page to arrive,
        // were it let out.
        let booted = async || {
            server
                .received_requests()
                .await
                .unwrap_or_default()
                .iter()
                .filter(|r| snob_fake_ig::world::is_the_apps(r))
                .filter(|r| {
                    field(&form_of(r), "fb_api_req_friendly_name")
                        == Some(Operation::HoverCard.friendly_name())
                })
                .count()
        };
        let waited = std::time::Instant::now();
        while booted().await < 5 {
            assert!(
                waited.elapsed() < Duration::from_secs(30),
                "the app booted on each document ({})",
                booted().await
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(section_calls(&server).await, []);
        assert!(world.clips_calls().is_empty());
        assert!(world.navigations().is_empty());
        assert!(
            world.play_reports().is_empty(),
            "the page's own play report"
        );
        headless.release(None).await;
    }

    /// Browsing past `KEPT_DOCUMENTS` on the account tab never evicts the
    /// reels document's app calls, so the feed's visit goes on; once the
    /// reels tab's own calls for that document are let go of, a page of the
    /// feed is refused at once as a visit that is over, sending nothing, and
    /// the container asked again starts another.
    #[tokio::test]
    async fn a_page_whose_document_was_let_go_of_starts_the_visit_over() {
        use snob_ig::allowlist::REELS;
        use snob_ig::model::clips::Connection;

        if !a_browser_is_installed() {
            return;
        }
        let (_world, server) = the_fake().await;
        let root = tempfile::tempdir().unwrap();
        let headless = Headless::new(never_signed_out(root.path()));
        let pk = Pk::new(snob_fake_ig::world::ME);
        let session = made(&format!("{pk}%3Areels-let-go%3A20"), 1_000);
        let told = async |ask: Ask, referrer: &str| {
            headless
                .ask_as(&session, intent(&server, ask, referrer))
                .await
        };
        let home = match told(snob_ig::web::clips_home(), "/").await {
            Ok(Told::Answer(answer)) => answer,
            Err(PageError::Browser(e)) => {
                skip(&format!("the browser found here will not start ({e})"));
                return;
            }
            other => panic!("{other:?}"),
        };
        let first = Connection::read(&home.body).expect("the container's page");
        let reel = &first.items[0];
        let from = format!("{REELS}{}/", reel.media.code.clone().unwrap());
        let after = first.end_cursor.clone().unwrap();
        match told(snob_ig::web::reels_navigation(), REELS).await {
            Ok(Told::Answer(answer)) => assert_eq!(answer.status, 200),
            other => panic!("{other:?}"),
        }
        let origin = server.uri();
        {
            let account = headless.account(pk);
            let mut slot = account.live.lock().await;
            let live = slot.as_mut().expect("the browser started above");
            let reels = live
                .reels
                .as_ref()
                .expect("the reels tab opened")
                .state
                .loader();
            let kept = |live: &Live| lock(&live.listened.documents).get(&reels).is_some();
            for _ in 0..(listen::KEPT_DOCUMENTS + 2) {
                tab::navigate(&live.cdp, &live.account.tab, &format!("{origin}/"))
                    .await
                    .unwrap();
            }
            assert!(
                kept(&*live),
                "account tab browsing evicted the reels document's calls"
            );
        }
        let next = match told(snob_ig::web::clips_page(&after, &[reel.served()]), &from).await {
            Ok(Told::Answer(answer)) => answer,
            other => panic!("the visit went on after account tab browsing: {other:?}"),
        };
        assert_eq!(next.status, 200);
        {
            let account = headless.account(pk);
            let mut slot = account.live.lock().await;
            let live = slot.as_mut().expect("the browser started above");
            let reels = live
                .reels
                .as_ref()
                .expect("the reels tab opened")
                .state
                .loader();
            let mut documents = lock(&live.listened.documents);
            for n in 0..listen::KEPT_DOCUMENTS {
                documents.entry(Tab::Reels, &format!("evict-{n}"));
            }
            assert!(
                documents.get(&reels).is_none(),
                "the reels document's calls were let go of"
            );
        }
        let asked = std::time::Instant::now();
        let page = told(snob_ig::web::clips_page(&after, &[reel.served()]), &from).await;
        assert!(
            matches!(page, Err(PageError::NotReady(_))),
            "a page on a document let go of: {page:?}"
        );
        assert!(asked.elapsed() < APP_CALLS_PATIENCE, "refused at once");
        match told(snob_ig::web::clips_home(), "/").await {
            Ok(Told::Answer(answer)) => assert_eq!(answer.status, 200),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            section_calls(&server).await,
            [
                (false, "container", format!("{origin}/")),
                (false, "navigation", format!("{origin}{REELS}")),
                (false, "page", format!("{origin}{from}")),
                (false, "container", format!("{origin}/")),
            ]
        );
        headless.release(None).await;
    }
}
