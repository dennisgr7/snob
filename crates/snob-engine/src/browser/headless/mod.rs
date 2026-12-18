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
//! **`signed_out` loads a profile's document for nobody signed in**: in a
//! tab of a browser context of its own, no cookie and no script, closed once
//! read.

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
mod guard;
mod identity;
pub(crate) mod launch;
mod listen;
mod live;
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

/// How long a browser is kept after its last request while the command that
/// uses it says nobody waits (`owner::attended`): the app at rest or put
/// away beside the clock, a run of the monitor. Instagram's page goes on
/// working in it, and the home document was seen to keep a third of a
/// processor core busy with nobody looking (December 2026).
///
/// **Longer than anything a walk waits between two requests**, so none
/// starts a browser again that it would have found open: a step is slowed to
/// a minute at most (`snob_ig::pace`: `SLOW_CEILING`, the last of
/// `RECONNECT_WAITS_SECS`), and a sitting's pause, five minutes at least,
/// outlasted [`IDLE`] already. Somebody back between the two finds a browser
/// starting and its document loaded again, as after five minutes before.
pub const IDLE_UNATTENDED: Duration = Duration::from_secs(2 * 60);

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
    // The reaper sleeps until the first browser idles out, which is sooner
    // now, or later.
    headless.started.notify_one();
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
    let held = match HEADLESS.get() {
        Some(headless) => headless.close().await,
        None => Vec::new(),
    };
    identity::probes_closed().await;
    held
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
    /// When it last finished a request, or started: monotonic and wall clock
    /// together, because `Instant` pauses during sleep on Linux and macOS
    /// while counting through it on Windows.
    used: std::sync::Mutex<Option<(std::time::Instant, std::time::SystemTime)>>,
}

/// How long ago `used` was, accounting for time spent asleep on systems where
/// `Instant` pauses during suspend. A wall clock moved backwards is ignored.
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

    /// Whether its browser has gone [`IDLE`] since its last request, which
    /// the reaper of a process without an owner closes it after, what it
    /// heard with it.
    fn idled_out(&self) -> bool {
        lock(&self.used).is_some_and(|at| {
            elapsed_since(at, std::time::Instant::now(), std::time::SystemTime::now()) >= IDLE
        })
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
    /// How long until the first of them has been idle for as long as it is
    /// kept, when one is open: the next moment there may be something to
    /// close.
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
    /// Somebody waits on it ([`Headless::attend`], [`attended_here`]).
    pub(crate) attended: bool,
}

impl Open {
    /// How much longer it is kept under a command that uses it, idle as it
    /// is: [`IDLE`] from its last request, [`IDLE_UNATTENDED`] when nobody
    /// waits. `None` once that is over.
    pub(crate) fn left_in_use(&self) -> Option<Duration> {
        let kept = if self.attended { IDLE } else { IDLE_UNATTENDED };
        Self::left(kept, self.idle)
    }

    /// How much longer something kept for `kept` and idle for `idle` stays.
    pub(crate) fn left(kept: Duration, idle: Duration) -> Option<Duration> {
        kept.checked_sub(idle).filter(|left| !left.is_zero())
    }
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

    /// Closes each browser once it has been idle for [`IDLE`], or for
    /// [`IDLE_UNATTENDED`] when nobody waits on this process, on a task of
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
                let next = headless.reap(Open::left_in_use).await.next;
                drop(headless);
                match next {
                    Some(wait) => {
                        tokio::select! {
                            () = tokio::time::sleep(wait) => {}
                            () = started.notified() => {}
                        }
                    }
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
        crate::platform::system::power::qos::Mode::for_attention(self.is_attended(pk))
    }

    /// Whether anybody waits on the account's browser, as last said.
    fn is_attended(&self, pk: Pk) -> bool {
        lock(&self.attended)
            .get(&pk)
            .copied()
            .unwrap_or_else(|| self.attended_otherwise.load(Ordering::SeqCst))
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
        if pk.is_none() {
            identity::probes_closed().await;
        }
    }

    /// Closes the open browsers `left` has no time for, never one answering a
    /// request, and says how many are still open, busy ones included, and
    /// when the first of them is next to be looked at: how much longer `left`
    /// keeps it.
    pub(crate) async fn reap(&self, left: impl Fn(&Open) -> Option<Duration>) -> Reaped {
        let mut open = 0;
        let mut next: Option<Duration> = None;
        let mut sooner = |wait: Duration| next = Some(next.map_or(wait, |next| next.min(wait)));
        for (pk, account) in self.every_account() {
            let Ok(mut slot) = account.live.try_lock() else {
                open += 1;
                sooner(IDLE_UNATTENDED);
                continue;
            };
            let Some(live) = slot.as_ref() else {
                continue;
            };
            let state = Open {
                pk,
                idle: account.idle(),
                latched: live.listened.latch.get().is_some(),
                attended: self.is_attended(pk),
            };
            match left(&state) {
                None => {
                    tracing::debug!(account = %pk, idle = ?state.idle, latched = state.latched, attended = state.attended, "closing a browser");
                    account.close(&mut slot).await;
                }
                Some(left) => {
                    open += 1;
                    sooner(left);
                }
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
        self.ask_unless(session, call, &AtomicBool::new(false))
            .await
    }

    /// [`Self::ask_as`] for a request whose asker may stop waiting, which
    /// `left` then says: **one not sent yet is not sent**, no browser is
    /// started for it, and the account's next request does not wait behind
    /// it. One already sent is answered as any other; nothing reads the
    /// answer.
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
        // The origin alone from here on: every address the call becomes is
        // made from it, and a path or a query handed in with it is dropped.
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
            // Whatever failed once a push-back was heard, the push-back is
            // the answer.
            told.map_err(|e| live.listened.latch.get().map_or(e, PageError::PushedBack))
        })
        .await
    }

    /// Runs `step` on the account's own browser as `session`, once the tab
    /// `tab` picks is ready on `origin` ([`Self::ready`]), with the world a
    /// fetch is sent from.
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
        tab: impl Fn(&Live) -> Tab,
        left: &AtomicBool,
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
            // Its turn came, or a browser started, after its asker left.
            if left.load(Ordering::SeqCst) {
                return Err(nobody_waits());
            }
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
            if slot.is_some()
                && profile::is_claimed(&self.paths.browser_profile_for(session.ds_user_id))
            {
                // A login is moving the profile (`owner::make_way`): the
                // browser goes, and the next starts on the login's.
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
                // Starting takes seconds, which a sign-out may have come in.
                continue;
            }
            let live = slot.as_mut().expect("a browser was started above");
            let tab = tab(live);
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
            // The tab stays where it was made ready, for the next request.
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
            // A browser that failed once is not trusted with the next request:
            // it may be gone.
            account.close(&mut slot).await;
        }
        result
    }

    /// Everything before a request itself is written: the session in the
    /// browser, the tab `tab` on `origin`, and the world a fetch is sent
    /// from. The reels tab and the home tab are opened the first time each
    /// is asked for.
    ///
    /// **The account's tab loads the home page first too**, as a person's
    /// browser opens on it, the first time it is asked for: a profile's
    /// queries go from whatever page the tab is on. Once the home tab holds
    /// the home document that is a second load of it in the same browser,
    /// once per browser: the price of a scan's walk and the home feed never
    /// taking each other's document away (each would otherwise reload its
    /// own page on every turn).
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
                if let Some(home) = live.home.as_mut() {
                    home.origin = String::new();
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
            // The site the listener counts, when it is not Instagram's own.
            *lock(&live.listened.site) = host_of(&origin);
            navigate(&live.cdp, &live.account.tab, &format!("{origin}/")).await?;
            launch::reached("the site loaded");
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
        launch::told(snob_core::telemetry::BrowserEvent::Failed, None, None);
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

/// What a request not sent because its asker left ends as. Nothing reads it:
/// the asker is gone.
fn nobody_waits() -> PageError {
    tracing::debug!("a request nobody waits for any more was not sent");
    PageError::NotReady("nobody waits for the answer any more".into())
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
mod tests;
