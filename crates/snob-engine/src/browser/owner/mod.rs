//! One owner of the browsers for every command of this user's.
//!
//! **When it cannot be reached** — it would not start, a socket path too long
//! for the platform, a pipe another user took first, an owner of a newer build,
//! or of an older one still serving other commands — the command runs its
//! browser itself until it leaves; a monitor tries the owner again at its next
//! run.
//!
//! **What the browsers log goes to the owner's log**, `browser-owner.log` in
//! the data directory, at the level of the command that started the owner: the
//! app's calls the listener heard refused, among them.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::store::paths::AppPaths;
use crate::store::secrets::SecretStore;
use anyhow::{Context, Result, anyhow, bail};
use snob_core::Pk;
use snob_core::session::Session;
use snob_ig::client::page::{AskFuture, Page, PageError, PageFactory, PushedBack};
use snob_ig::web::{Call, Told};
use tokio::sync::{mpsc, oneshot};

use crate::browser::headless::write_back::Rotated;
use crate::platform::system::sync::lock;

#[cfg(windows)]
mod end_of_session;
mod ipc;
mod server;
mod socket;
mod spawn;

pub use server::{Linger, serve};

/// The hidden command the owner runs as.
pub const COMMAND: &str = crate::platform::system::exe::OWNER;

/// How long a command waits for an owner to answer, one it started included,
/// before it runs its browser itself.
const REACH: Duration = Duration::from_secs(10);

/// How long a request may take beyond its own timeout: the owner may have to
/// start the browser and load the site first.
const ALLOWANCE: Duration = Duration::from_secs(120);

/// How long leaving may take: with nothing to linger for, the owner closes
/// the browsers first.
const LEAVING: Duration = Duration::from_secs(30);

/// How often a command that runs its browsers itself looks whether an account
/// it sent as was signed out of ([`sign_out`]), or a login is moving its
/// profile ([`make_way`]), to close that account's browser: nobody else can
/// reach it to.
const SIGN_OUT_LOOK: Duration = Duration::from_secs(2);

/// How long a push-back the owner told of stops this command's requests as
/// the account's: **no longer than the shortest cooldown one starts**, which
/// the browser that heard it wrote down where every request reads it first.
/// Past it the cooldown holds what still has to be held, and a program that
/// runs the engine for days (a server, the app) is not stopped by a push-back
/// whose cooldown is over.
const HEARD_HOLDS: Duration = snob_core::budget::CHALLENGE_COOLDOWN;

/// What the owner said it heard, per account, and when it said so.
type Heard = Arc<Mutex<HashMap<Pk, (PushedBack, std::time::Instant)>>>;

/// This process's way to the owner, once something has asked for a page.
static REMOTE: OnceLock<Arc<Remote>> = OnceLock::new();

/// Whether somebody is waiting on this command now. See [`attended`].
static ATTENDED: AtomicBool = AtomicBool::new(true);

/// Set by [`decided`]: an engine was opened and chose where requests leave
/// from.
static DECIDED: AtomicBool = AtomicBool::new(false);

/// Says whether somebody is waiting on this command now, so the browsers it
/// uses run at the system's normal pace or efficiently (`power::qos`).
///
/// **Waiting means a person at a terminal.**
pub fn attended(attended: bool) {
    if ATTENDED.swap(attended, Ordering::SeqCst) == attended {
        return;
    }
    crate::browser::headless::attended_here(attended);
    let Some(remote) = REMOTE.get() else {
        return;
    };
    if let Ok(slot) = remote.link.try_lock()
        && let Some(link) = slot.as_ref().filter(|link| link.alive())
    {
        link.tell(&ipc::ToOwner::Attention { attended });
    }
}

/// What [`attended`] said last: `true` until it says otherwise.
pub(crate) fn is_attended() -> bool {
    ATTENDED.load(Ordering::SeqCst)
}

/// Sends every request of every client built from now on through the owner of
/// the browsers.
pub fn install(paths: &AppPaths, start: Option<Vec<OsString>>) {
    // Which binary this is, fixed now rather than at the first request.
    ipc::build();
    let remote = REMOTE
        .get_or_init(|| Arc::new(Remote::new(paths.clone(), start)))
        .clone();
    let factory: PageFactory = Arc::new(move |session: &Session| {
        Arc::new(AsSession {
            remote: Arc::clone(&remote),
            session: session.clone(),
        }) as Arc<dyn Page>
    });
    let _ = snob_ig::client::page::send_every_request_from(factory);
}

/// The owner can be started after all, with `start`: the host that opened
/// the engine with no binary to start found it since
/// (`Engine::look_for_the_helper`). Every request from now on goes through
/// the owner, as if the binary had been there at the open, and the browsers
/// this process started itself meanwhile are closed, whose profiles the
/// owner's start on; until they are, the owner waits for them as it does for
/// any other snob's. Called on a tokio runtime.
pub(crate) fn start_the_owner_with(start: Vec<OsString>) {
    let Some(remote) = REMOTE.get() else {
        return;
    };
    if !remote.starts_the_owner_with(start) {
        return;
    }
    tracing::info!("requests go through the owner of the browsers from now on");
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => {
            runtime.spawn(crate::browser::headless::release_own(None));
        }
        Err(_) => tracing::debug!(
            "no runtime to close this process's own browsers on: they close when idle"
        ),
    }
}

/// Says that an engine was opened and has chosen where every request leaves
/// from, whatever it chose (the owner, a browser of this process's, no
/// browser, nothing at all): [`ensure`] does nothing from now on. Called by
/// the engine's open alone.
pub(crate) fn decided() {
    DECIDED.store(true, Ordering::SeqCst);
}

/// [`install`] for whichever program runs the engine, from the engine's own
/// doors (`Acting::open`, a login's check), so **no front has to remember it**:
/// the owner the binary [`crate::platform::system::exe::start_as`] names runs, or a browser of
/// this process's own when none was named or `SNOB_NO_OWNER` is set. Nothing
/// when `SNOB_NO_BROWSER` is set, nothing over what a front installed first
/// (the command line's, with its globals), and **nothing in a process that
/// opened an engine**, whose transport chose already.
pub fn ensure(paths: &AppPaths) {
    if DECIDED.load(Ordering::SeqCst)
        || crate::platform::system::env::flag("SNOB_NO_BROWSER")
        || snob_ig::client::page::a_page_factory_is_set()
    {
        return;
    }
    let start = (crate::platform::system::exe::was_named()
        && !crate::platform::system::env::flag("SNOB_NO_OWNER"))
    .then(start_line);
    install(paths, start);
}

/// What the owner the engine starts for a front is started with: the
/// engine's globals (`exe::globals`), then its hidden command.
pub(crate) fn start_line() -> Vec<OsString> {
    crate::platform::system::exe::Work::BrowserOwner.argv(crate::platform::system::exe::globals())
}

/// Ends a run: leaves the owner's browsers to it and closes this process's
/// own, then writes back what each held for the accounts this command sent
/// as (`headless::write_back`).
pub async fn finish(secrets: &SecretStore, paths: &AppPaths) {
    let mut held = match REMOTE.get() {
        Some(remote) => remote.leave().await,
        None => Vec::new(),
    };
    held.extend(crate::browser::headless::close_own().await);
    crate::browser::headless::write_back::keep(secrets, paths, held);
}

/// Writes back what each browser this process sent as an account through
/// holds, **leaving the link and the browsers as they are**: for a program
/// that runs the engine for days (a server, the app), which reaches
/// [`finish`] only when it leaves, and never when it is killed. Only the
/// accounts sent as since the last write-back are asked, and a request
/// another call has in flight on a browser is waited for, never cut.
pub async fn write_back(secrets: &SecretStore, paths: &AppPaths) {
    let mut held = match REMOTE.get() {
        Some(remote) => remote.kept().await,
        None => Vec::new(),
    };
    held.extend(crate::browser::headless::jars_own().await);
    crate::browser::headless::write_back::keep(secrets, paths, held);
}

/// Closes the account's browser, or every one, and waits for it to close:
/// before something removes or replaces the profiles they are on, or when a
/// browser holds a session that is not to be sent again.
pub async fn release(paths: &AppPaths, pk: Option<Pk>) {
    if let Ok(link) = Link::open(paths, None, Arc::default()).await
        && let Err(e) = link
            .call(|id| ipc::ToOwner::Release { id, pk }, LEAVING)
            .await
    {
        tracing::debug!(error = %e, "the owner of the browsers did not close them");
    }
    crate::browser::headless::release_own(pk).await;
}

/// Signs the accounts out for every process on this machine, before their sessions and
/// profiles go: a command still running as one of them, typed, the monitor's or an agent's,
/// holds its session in memory, and would start the browser again on the profile being
/// removed and write that session into it. **Every session the account has now**, the one
/// stored and any a login replaced while a walk still held it: only a later login's own is
/// let in again (`AccountPaths::admit_session`).
pub fn sign_out(paths: &AppPaths, leaving: &[Pk]) {
    sign_out_for(paths, leaving, false);
}

/// [`sign_out`], omitting paths on this computer from any warning when
/// `omit_paths` is set, as it is for an agent.
pub fn sign_out_for(paths: &AppPaths, leaving: &[Pk], omit_paths: bool) {
    for pk in leaving {
        if let Err(e) = paths.account(*pk).sign_out() {
            let detail = if omit_paths {
                e.kind().to_string()
            } else {
                e.to_string()
            };
            crate::foundations::host::warn(&format!(
                "could not mark account {pk} as signed out ({detail}); a command still running \
                 as it may go on sending until it ends"
            ));
        }
    }
}

/// Whether `session` may no longer be sent as, by anybody: its account was
/// signed out of here ([`sign_out`]) and no login since let this session in, or
/// the account's directory is gone, as `purge` leaves it, or was made again
/// since and no login let this session in there
/// (`AccountPaths::refuses_session`).
pub fn signed_out(paths: &AppPaths, session: &Session) -> bool {
    paths
        .account(session.ds_user_id)
        .refuses_session(session.created_at)
}

/// Waits, up to [`LEAVING`], for the browsers another snob runs itself on these
/// profiles to close, before they are removed: told their account was signed
/// out, such a process closes its own within [`SIGN_OUT_LOOK`] and the request
/// it has in flight, and a browser closing writes into its profile, which would
/// make a removed one again: a profile is free once the last process of its
/// browser is gone, not when Chromium lets go of its own lock
/// (`profile::BROWSER_LOCK`). Whether every one was let go of in time.
pub async fn let_go_of(profiles: &[PathBuf]) -> bool {
    let_go_of_within(profiles, LEAVING).await
}

async fn let_go_of_within(profiles: &[PathBuf], patience: Duration) -> bool {
    use crate::browser::headless::profile::in_use;
    let held = |path: &PathBuf| {
        in_use(path)
            || std::fs::read_dir(path).is_ok_and(|inside| {
                inside
                    .flatten()
                    .any(|entry| entry.path().is_dir() && in_use(&entry.path()))
            })
    };
    let deadline = tokio::time::Instant::now() + patience;
    while profiles.iter().any(held) {
        if tokio::time::Instant::now() >= deadline {
            tracing::debug!("a browser another snob runs itself still holds a profile going");
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    true
}

/// Closes every browser on the profiles a login is about to move, for good
/// until the claims this returns are dropped: no browser starts on them
/// meanwhile (`profile::Claim`), the owner's are closed as [`release`] closes
/// them, and one another snob runs itself is closed within [`SIGN_OUT_LOOK`]
/// and the request it has in flight, as a signed-out account's is. Waits up to
/// [`LEAVING`], for another login's claim and for the browsers; past it, says
/// which profile was not let go of.
pub(crate) async fn make_way(
    paths: &AppPaths,
    profiles: &[PathBuf],
    accounts: &[Pk],
) -> Result<Vec<crate::browser::headless::profile::Claim>> {
    use crate::browser::headless::profile::Claim;
    let deadline = tokio::time::Instant::now() + LEAVING;
    let mut claims = Vec::with_capacity(profiles.len());
    for profile in profiles {
        loop {
            if let Some(claim) = Claim::take(profile)
                .with_context(|| format!("could not claim {}", profile.display()))?
            {
                claims.push(claim);
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                bail!(
                    "another login is moving the browser profile at {}",
                    profile.display()
                );
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    for pk in accounts {
        release(paths, Some(*pk)).await;
    }
    let left = deadline.saturating_duration_since(tokio::time::Instant::now());
    if !let_go_of_within(profiles, left).await {
        bail!(
            "a browser another snob runs on {} did not close within {} seconds",
            profiles
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join(" or "),
            LEAVING.as_secs()
        );
    }
    Ok(claims)
}

/// Closes every browser the owner runs, of whichever build, and has it leave,
/// and waits for it to be gone: before the data directory it keeps its log in
/// is removed, which Windows refuses while the file is open.
pub async fn quit(paths: &AppPaths) {
    let Ok(mut link) = Link::open(paths, None, Arc::default()).await else {
        return;
    };
    // Frames go out in order, so the answer to the release says the owner
    // has read the retire before it.
    if let Ok(frame) = ipc::frame(&ipc::ToOwner::Retire) {
        let _ = link.outgoing.send(frame);
    }
    let _ = link
        .call(|id| ipc::ToOwner::Release { id, pk: None }, LEAVING)
        .await;
    let owner = link.owner.take();
    // Its last command is this one, so it leaves once this link is gone.
    drop(link);
    if let Some(owner) = owner {
        let _ = tokio::task::spawn_blocking(move || owner.wait_up_to(LEAVING)).await;
    }
}

/// Whether an owner is running for these paths. For the tests.
#[cfg(any(test, feature = "testing"))]
pub async fn is_running(paths: &AppPaths) -> bool {
    Link::open(paths, None, Arc::default()).await.is_ok()
}

/// The page every client of this process sends from.
struct Remote {
    paths: AppPaths,
    /// What the owner is started with; unset while this process runs its
    /// browsers itself, which is for good unless the host finds the binary
    /// that starts one ([`start_the_owner_with`]).
    start: OnceLock<Vec<OsString>>,
    link: tokio::sync::Mutex<Option<Arc<Link>>>,
    /// What the owner said it heard, per account, until this command leaves
    /// or for [`HEARD_HOLDS`].
    heard: Heard,
    /// The accounts whose push-back the owner heard this command was pointed
    /// to its log for, once each push-back, by when it was heard.
    told: Mutex<HashMap<Pk, std::time::Instant>>,
    /// The accounts this command sent as, with the fingerprint of the session
    /// it handed: what the owner hands back cookies for only while the
    /// browser holds that very session.
    used: Mutex<HashMap<Pk, String>>,
    /// Set once the owner could not be reached: the browsers are this process's
    /// own until this command leaves.
    alone: AtomicBool,
    /// The accounts this command sent as from browsers of its own, with when
    /// the session it handed was made (what names it, [`signed_out`]), until
    /// it leaves: looked at every [`SIGN_OUT_LOOK`] for a sign-out
    /// ([`Remote::mind`]).
    own: Arc<Mutex<HashMap<Pk, snob_core::Epoch>>>,
    /// Poked when `own` has something again, for the look asleep without.
    minding: Arc<tokio::sync::Notify>,
    /// Whether that look is going.
    looking: Arc<AtomicBool>,
}

/// Says the look for sign-outs ([`Remote::mind`]) is no longer going, when
/// its task ends however it ends.
struct NotLooking(Arc<AtomicBool>);

impl Drop for NotLooking {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Remote {
    fn new(paths: AppPaths, start: Option<Vec<OsString>>) -> Self {
        Self {
            paths,
            start: start.map(OnceLock::from).unwrap_or_default(),
            link: tokio::sync::Mutex::new(None),
            heard: Arc::default(),
            told: Mutex::new(HashMap::new()),
            used: Mutex::new(HashMap::new()),
            alone: AtomicBool::new(false),
            own: Arc::default(),
            minding: Arc::default(),
            looking: Arc::default(),
        }
    }

    /// Notes that this command sends as `session` from a browser of its own,
    /// and looks, every [`SIGN_OUT_LOOK`] until it leaves, whether the account
    /// was signed out of since ([`sign_out`]) or a login is moving its profile
    /// ([`make_way`]): if so the browser is closed at once, rather than at this
    /// command's next request, which a walk resting between sittings sends a
    /// quarter of an hour later.
    fn mind(&self, session: &Session) {
        lock(&self.own).insert(session.ds_user_id, session.created_at);
        self.minding.notify_one();
        if self.looking.swap(true, Ordering::SeqCst) {
            return;
        }
        let (paths, own, minding) = (
            self.paths.clone(),
            Arc::clone(&self.own),
            Arc::clone(&self.minding),
        );
        // A look dropped with the runtime it ran on is started again by the
        // next request.
        let stops = NotLooking(Arc::clone(&self.looking));
        tokio::spawn(async move {
            let _stops = stops;
            loop {
                if lock(&own).is_empty() {
                    minding.notified().await;
                    continue;
                }
                tokio::time::sleep(SIGN_OUT_LOOK).await;
                let gone: Vec<Pk> = lock(&own)
                    .iter()
                    .filter(|(pk, made)| paths.account(**pk).refuses_session(**made))
                    .map(|(pk, _)| *pk)
                    .collect();
                for pk in gone {
                    lock(&own).remove(&pk);
                    tracing::debug!(account = %pk, "the account was signed out of; closing its browser");
                    crate::browser::headless::release_own(Some(pk)).await;
                }
                // Still sent as: its next request starts the browser again,
                // on the profile the login put in place ([`make_way`]).
                let moving: Vec<Pk> = lock(&own)
                    .keys()
                    .filter(|pk| {
                        crate::browser::headless::profile::is_claimed(
                            &paths.browser_profile_for(**pk),
                        )
                    })
                    .copied()
                    .collect();
                for pk in moving {
                    tracing::debug!(account = %pk, "a login is moving the account's profile; closing its browser");
                    crate::browser::headless::release_own(Some(pk)).await;
                }
            }
        });
    }

    /// What the owner is started with, while this process sends through one.
    fn through_the_owner(&self) -> Option<&[OsString]> {
        self.start
            .get()
            .map(Vec::as_slice)
            .filter(|_| !self.alone.load(Ordering::SeqCst))
    }

    /// The owner can be started after all, with `start`: every request from
    /// now on goes through it. Says whether that is new.
    fn starts_the_owner_with(&self, start: Vec<OsString>) -> bool {
        if self.start.set(start).is_err() {
            return false;
        }
        // Nothing of this process's own is left to look after.
        lock(&self.own).clear();
        true
    }

    /// The connection to the owner, made again after one that broke.
    async fn link(&self, start: &[OsString]) -> Result<Arc<Link>> {
        let mut slot = self.link.lock().await;
        if let Some(link) = slot.as_ref().filter(|link| link.alive()) {
            return Ok(Arc::clone(link));
        }
        let link = Arc::new(Link::open(&self.paths, Some(start), Arc::clone(&self.heard)).await?);
        // Before any request on it, so its browser starts in the right mode.
        link.tell(&ipc::ToOwner::Attention {
            attended: is_attended(),
        });
        *slot = Some(Arc::clone(&link));
        Ok(link)
    }

    /// The link to the owner a request as `session` goes through, the
    /// session noted as used; `None` when this process runs the browsers
    /// itself, which it does from the first time the owner could not be
    /// reached.
    async fn through(&self, session: &Session) -> Option<Arc<Link>> {
        let start = self.through_the_owner()?;
        match self.link(start).await {
            Ok(link) => {
                lock(&self.used).insert(session.ds_user_id, session.fingerprint());
                Some(link)
            }
            Err(e) => {
                tracing::debug!(error = %format!("{e:#}"), "the owner of the browsers could not be reached; running one here");
                self.alone.store(true, Ordering::SeqCst);
                None
            }
        }
    }

    /// This process's own browsers.
    fn here(&self) -> Arc<crate::browser::headless::Headless> {
        crate::browser::headless::alone(&self.paths)
    }

    /// Answers `call` as `session`: through the owner, or from this
    /// process's own browser when the owner could not be reached.
    async fn ask_as(&self, session: &Session, call: Call) -> Result<Told, PageError> {
        self.still_signed_in(session).await?;
        let Some(link) = self.through(session).await else {
            self.mind(session);
            return self.here().ask_as(session, call).await;
        };
        let patience = Duration::from_millis(call.timeout_ms) + ALLOWANCE;
        let session = Box::new(session.clone());
        let given_up = if call.ask.writes() {
            GivenUp::Silently
        } else {
            GivenUp::Said
        };
        let call = Box::new(call);
        let said = link
            .call_or_give_up(
                move |id| ipc::ToOwner::Ask { id, session, call },
                patience,
                given_up,
            )
            .await;
        match owner_said(said)? {
            ipc::FromOwner::Told { told, .. } => told.map(|told| *told),
            other => Err(unexpected(&other)),
        }
    }

    /// Refuses a request as `session` once its account was signed out of and no
    /// login let it in again ([`signed_out`]), as a session Instagram no longer
    /// takes: nothing is sent, nothing retries it, and the command ends with
    /// the no-session exit, saying the session was signed out on this computer
    /// (`IgError::SignedOutHere`), not that Instagram expired it.
    async fn still_signed_in(&self, session: &Session) -> Result<(), PageError> {
        if !signed_out(&self.paths, session) {
            return Ok(());
        }
        tracing::debug!(
            account = %session.ds_user_id,
            "the account was signed out of and this session not let in again; nothing more is sent as it"
        );
        crate::browser::headless::release_own(Some(session.ds_user_id)).await;
        Err(PageError::SignedOutHere)
    }

    /// Reads what each browser this command used holds, then leaves them.
    async fn leave(&self) -> Vec<Rotated> {
        let used: Vec<(Pk, String)> = lock(&self.used).drain().collect();
        lock(&self.heard).clear();
        lock(&self.told).clear();
        lock(&self.own).clear();
        self.alone.store(false, Ordering::SeqCst);
        let Some(link) = self.link.lock().await.take().filter(|link| link.alive()) else {
            return Vec::new();
        };
        // A command stopped by Ctrl+C, or a stop key in the interactive
        // browser, does not wait for the cookies: they wait for the request it
        // gave up, which the owner may still be sending.
        let used = if crate::platform::system::interrupt::interrupted() {
            Vec::new()
        } else {
            used
        };
        let held = cookies_of(&link, used).await;
        if let Err(e) = link.call(|id| ipc::ToOwner::Leave { id }, LEAVING).await {
            tracing::debug!(error = %e, "the owner of the browsers did not see this command leave");
        }
        held
    }

    /// What each browser this command sent through holds, for the accounts
    /// sent as since it last asked ([`write_back`]), the link kept open for
    /// the requests still to come.
    async fn kept(&self) -> Vec<Rotated> {
        let used: Vec<(Pk, String)> = lock(&self.used).drain().collect();
        if used.is_empty() {
            return Vec::new();
        }
        // Not held while the owner answers: another call's request on the
        // link must not wait for this.
        let link = self
            .link
            .lock()
            .await
            .as_ref()
            .filter(|link| link.alive())
            .map(Arc::clone);
        match link {
            Some(link) => cookies_of(&link, used).await,
            None => Vec::new(),
        }
    }

    /// What was heard for the account, by the owner or by this process's own
    /// browser.
    fn heard_for(&self, pk: Pk) -> Option<PushedBack> {
        if self.through_the_owner().is_none() {
            return crate::browser::headless::local(&self.paths).heard_for(pk);
        }
        let (heard, at) = {
            let mut heard = lock(&self.heard);
            match heard.get(&pk) {
                Some((cause, at)) if at.elapsed() < HEARD_HOLDS => (cause.clone(), *at),
                Some(_) => {
                    heard.remove(&pk);
                    lock(&self.told).remove(&pk);
                    return None;
                }
                None => return None,
            }
        };
        // Once a push-back: one heard after it, past its cooldown or not,
        // points at the owner's log again.
        if lock(&self.told).insert(pk, at) != Some(at) {
            tracing::warn!(
                "Instagram pushed back on the page's own calls; which call, and what it answered, is in {}",
                log_of(&self.paths).display()
            );
        }
        Some(heard)
    }
}

/// What the owner's browser holds for each account of `used`, as the session
/// handed to it, for [`write_back::keep`].
async fn cookies_of(link: &Link, used: Vec<(Pk, String)>) -> Vec<Rotated> {
    let mut held = Vec::new();
    for (pk, handed) in used {
        let asked = handed.clone();
        match link
            .call(
                |id| ipc::ToOwner::Cookies {
                    id,
                    pk,
                    handed: asked,
                },
                LEAVING,
            )
            .await
        {
            Ok(ipc::FromOwner::Cookies {
                cookies: Some(cookies),
                ..
            }) => held.push(Rotated::new(pk, handed, cookies)),
            Ok(_) => {}
            Err(e) => tracing::debug!(error = %e, "could not read the browser's cookies"),
        }
    }
    held
}

/// The page one client sends from: the owner, as the session the client was
/// built for.
struct AsSession {
    remote: Arc<Remote>,
    session: Session,
}

impl Page for AsSession {
    fn ask(&self, call: Call) -> AskFuture<'_> {
        Box::pin(self.remote.ask_as(&self.session, call))
    }

    fn heard(&self) -> Option<PushedBack> {
        self.remote.heard_for(self.session.ds_user_id)
    }
}

/// Requests waiting for their answers, by id.
type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<ipc::FromOwner>>>>;

/// One connection to the owner.
struct Link {
    /// Whole frames, for the one task that writes them: a request given up
    /// half-way through being written would leave the rest of the stream
    /// unreadable.
    outgoing: mpsc::UnboundedSender<zeroize::Zeroizing<Vec<u8>>>,
    pending: Pending,
    next: AtomicU64,
    alive: Arc<AtomicBool>,
    tasks: [tokio::task::JoinHandle<()>; 2],
    /// The owner's process, where it can be waited for.
    owner: Option<socket::Owner>,
    /// Whether the owner is of this build, and reads all this one says.
    ours: bool,
}

impl Drop for Link {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Held by each of a link's two tasks: **when either ends, however it ends,
/// the link is dead**, and every request still waiting fails now, every later
/// one at once. A task dropped with the runtime it ran on never reaches its
/// last line, and a link that still said it was alive would be handed out
/// again forever.
struct Dies(Arc<AtomicBool>, Pending);

impl Drop for Dies {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
        lock(&self.1).clear();
    }
}

/// Whether the owner is told that a request's caller stopped waiting.
#[derive(Clone, Copy, PartialEq, Eq)]
enum GivenUp {
    /// A read: the owner does not send one it has not sent yet, and the
    /// account's next request does not wait behind it.
    Said,
    Silently,
}

/// Forgets a request whose caller stopped waiting, so its late answer is
/// dropped rather than kept, and says so to the owner when `given_up` asks.
struct Forget<'a> {
    link: &'a Link,
    id: u64,
    given_up: GivenUp,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        // Still there: no answer came, and the link did not die.
        let unanswered = lock(&self.link.pending).remove(&self.id).is_some();
        if unanswered && self.given_up == GivenUp::Said && self.link.ours {
            self.link.tell(&ipc::ToOwner::GaveUp { id: self.id });
        }
    }
}

impl Link {
    /// Connects, starting the owner when nobody is listening and `start` says
    /// how, and checks it is an owner of this build.
    async fn open(paths: &AppPaths, start: Option<&[OsString]>, heard: Heard) -> Result<Self> {
        let deadline = tokio::time::Instant::now() + REACH;
        let mut started: Option<spawn::Started> = None;
        let mut retired = false;
        loop {
            match socket::connect(paths).await {
                Ok(stream) => match handshake(stream, &ipc::build()).await {
                    Ok(Handshake::Ours(stream)) => {
                        if start.is_some() && started.is_none() {
                            tracing::debug!(
                                log = %log_of(paths).display(),
                                "the owner of the browsers was running already; the browsers log there, at the level of the command that started it"
                            );
                        }
                        return Ok(Self::over(stream, heard, true));
                    }
                    // Asked already, and still taking commands for a moment.
                    Ok(Handshake::Theirs { .. }) if retired => {}
                    Ok(Handshake::Theirs { stream, .. }) if start.is_none() => {
                        return Ok(Self::over(stream, heard, false));
                    }
                    Ok(Handshake::Theirs {
                        mut stream,
                        build,
                        others,
                    }) => {
                        if others > 0 || !ipc::older(&build, &ipc::build()) {
                            let why = if others > 0 {
                                "still serving other commands"
                            } else {
                                "a newer one"
                            };
                            tracing::warn!(
                                other = %build,
                                "the owner of the browsers is another build of snob, {why}; this command runs its own browser"
                            );
                            bail!("the owner of the browsers running is another build of snob");
                        }
                        ipc::write(&mut stream, &ipc::frame(&ipc::ToOwner::Retire)?).await?;
                        retired = true;
                        started = None;
                    }
                    // An owner on its way out, most likely: it stopped
                    // listening as this connected.
                    Err(e) => {
                        tracing::debug!(error = %format!("{e:#}"), "no answer from the owner")
                    }
                },
                Err(e) if socket::nobody_there(&e) => {
                    let Some(args) = start else {
                        bail!("no owner of the browsers is running");
                    };
                    match started.as_ref().map(spawn::Started::gone) {
                        None => started = Some(start_one(paths, args)?),
                        Some(false) => {}
                        // It found the name still held by the owner it
                        // replaces, which lets go of it in a moment.
                        Some(true) if retired => started = Some(start_one(paths, args)?),
                        Some(true) => bail!(
                            "the owner of the browsers left as soon as it started; {} says why",
                            log_of(paths).display()
                        ),
                    }
                }
                // On Windows the pipe of an owner just asked to leave lasts
                // until its last connection has closed.
                Err(e) if retired => {
                    tracing::debug!(error = %e, "the retiring owner still holds its name")
                }
                Err(e) => return Err(e).context("could not reach the owner of the browsers"),
            }
            if tokio::time::Instant::now() >= deadline {
                bail!(
                    "the owner of the browsers did not answer within {} seconds",
                    REACH.as_secs()
                );
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn over(stream: socket::Stream, heard: Heard, ours: bool) -> Self {
        let owner = socket::owner_of(&stream);
        let (mut from, mut to) = tokio::io::split(stream);
        let pending: Pending = Arc::default();
        let alive = Arc::new(AtomicBool::new(true));
        let (outgoing, mut queue) = mpsc::unbounded_channel::<zeroize::Zeroizing<Vec<u8>>>();
        let writer = {
            let dies = Dies(Arc::clone(&alive), Arc::clone(&pending));
            tokio::spawn(async move {
                let _dies = dies;
                while let Some(frame) = queue.recv().await {
                    if ipc::write(&mut to, &frame).await.is_err() {
                        return;
                    }
                }
            })
        };
        let reader = {
            let dies = Dies(Arc::clone(&alive), Arc::clone(&pending));
            let pending = Arc::clone(&pending);
            tokio::spawn(async move {
                let _dies = dies;
                loop {
                    let body = match ipc::read_body(&mut from).await {
                        Ok(Some(body)) => body,
                        Ok(None) | Err(_) => break,
                    };
                    // An owner of another build may say what this one cannot
                    // read; the link is not lost over it.
                    match serde_json::from_slice::<ipc::FromOwner>(&body) {
                        Ok(ipc::FromOwner::Heard { pk, cause }) => {
                            lock(&heard).insert(pk, (cause, std::time::Instant::now()));
                        }
                        Ok(message) => {
                            let waiting = message.id().and_then(|id| lock(&pending).remove(&id));
                            if let Some(waiting) = waiting {
                                let _ = waiting.send(message);
                            }
                        }
                        // Not said with the parser's words, which can quote
                        // the message, and a message can carry a session.
                        Err(_) => tracing::debug!("skipped a message from the owner"),
                    }
                }
            })
        };
        Self {
            outgoing,
            pending,
            next: AtomicU64::new(1),
            alive,
            tasks: [writer, reader],
            owner,
            ours,
        }
    }

    fn alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst) && !self.tasks.iter().any(|task| task.is_finished())
    }

    /// Sends `message`, which has no answer, and does not wait.
    fn tell(&self, message: &ipc::ToOwner) {
        if let Ok(frame) = ipc::frame(message) {
            let _ = self.outgoing.send(frame);
        }
    }

    /// Sends what `make` builds with a fresh id and waits for its answer.
    async fn call(
        &self,
        make: impl FnOnce(u64) -> ipc::ToOwner,
        patience: Duration,
    ) -> Result<ipc::FromOwner> {
        self.call_or_give_up(make, patience, GivenUp::Silently)
            .await
    }

    /// [`Self::call`], the owner told as `given_up` says when the caller stops
    /// waiting before the answer: dropped, or out of `patience`.
    async fn call_or_give_up(
        &self,
        make: impl FnOnce(u64) -> ipc::ToOwner,
        patience: Duration,
        given_up: GivenUp,
    ) -> Result<ipc::FromOwner> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (answered, answer) = oneshot::channel();
        lock(&self.pending).insert(id, answered);
        let _forget = Forget {
            link: self,
            id,
            given_up,
        };
        if !self.alive() {
            bail!("the connection to it is closed");
        }
        let frame = ipc::frame(&make(id))?;
        self.outgoing
            .send(frame)
            .map_err(|_| anyhow!("the connection to it is closed"))?;
        match tokio::time::timeout(patience, answer).await {
            Ok(Ok(message)) => Ok(message),
            Ok(Err(_)) => bail!("it went away before answering"),
            Err(_) => bail!("no answer within {} seconds", patience.as_secs()),
        }
    }
}

enum Handshake {
    Ours(socket::Stream),
    /// An owner of another build, serving `others` commands besides this one.
    Theirs {
        stream: socket::Stream,
        build: String,
        others: usize,
    },
}

/// Says this is the binary `build`, and hears who the owner is.
async fn handshake(mut stream: socket::Stream, build: &str) -> Result<Handshake> {
    let hello = ipc::frame(&ipc::ToOwner::Hello {
        build: build.to_string(),
    })?;
    ipc::write(&mut stream, &hello).await?;
    let welcome = tokio::time::timeout(
        Duration::from_secs(5),
        ipc::read::<ipc::FromOwner>(&mut stream),
    )
    .await
    .context("it did not answer")??;
    match welcome {
        Some(ipc::FromOwner::Welcome { build: theirs, .. }) if theirs == build => {
            Ok(Handshake::Ours(stream))
        }
        Some(ipc::FromOwner::Welcome {
            build: theirs,
            others,
        }) => Ok(Handshake::Theirs {
            stream,
            build: theirs,
            others,
        }),
        Some(other) => bail!(
            "it answered with a message of another kind ({})",
            other.kind()
        ),
        None => bail!("it closed the connection"),
    }
}

/// Where the owner writes what it logs.
fn log_of(paths: &AppPaths) -> PathBuf {
    std::path::absolute(paths.data_dir())
        .unwrap_or_else(|_| paths.data_dir().to_path_buf())
        .join("browser-owner.log")
}

/// Starts an owner, from this very binary, in the background.
fn start_one(paths: &AppPaths, args: &[OsString]) -> Result<spawn::Started> {
    // An owner started as root could only fail, the browser refusing root,
    // and would leave root's files in a data directory the user's own owners
    // then cannot open. The browser this process starts instead says why.
    crate::browser::headless::refuse_root()?;
    crate::store::fs_security::create_private_dir(paths.data_dir())?;
    let program = crate::platform::system::exe::program()
        .context("could not find this program to start it")?;
    let started = spawn::spawn(&program, args, &log_of(paths))
        .context("could not start the owner of the browsers")?;
    // Said, because an owner left in the command's job ends with it: a
    // client that ends its process tree takes the browsers along.
    tracing::debug!(
        left_job = started.left_job,
        "started the owner of the browsers"
    );
    Ok(started)
}

/// What the owner said, or the link's failure as the browser's.
fn owner_said(said: Result<ipc::FromOwner>) -> Result<ipc::FromOwner, PageError> {
    said.map_err(|e| PageError::Browser(format!("the owner of the browsers: {e}")))
}

/// An answer of the owner's that is not the one asked for.
fn unexpected(other: &ipc::FromOwner) -> PageError {
    PageError::Browser(format!(
        "the owner of the browsers answered with a message of another kind ({})",
        other.kind()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Connects as the binary `build`, once the owner listens.
    async fn reach(paths: &AppPaths, build: &str) -> Handshake {
        let deadline = tokio::time::Instant::now() + REACH;
        while tokio::time::Instant::now() < deadline {
            if let Ok(stream) = socket::connect(paths).await {
                return handshake(stream, build).await.expect("the owner answers");
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("no owner listened");
    }

    /// A command that ran its browser itself, the owner out of reach, tries
    /// the owner again once it has left: a monitor's next run is not held to
    /// what kept its last one from it.
    #[tokio::test]
    async fn a_command_that_fell_back_tries_the_owner_again_after_leaving() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let remote = Remote::new(paths.clone(), Some(Vec::new()));
        assert!(remote.through_the_owner().is_some());
        remote.alone.store(true, Ordering::SeqCst);
        assert!(
            remote.through_the_owner().is_none(),
            "not for the rest of this run"
        );
        assert!(remote.leave().await.is_empty());
        assert!(
            remote.through_the_owner().is_some(),
            "and the next run tries it first"
        );

        let own = Remote::new(paths, None);
        own.leave().await;
        assert!(
            own.through_the_owner().is_none(),
            "SNOB_NO_OWNER is for good"
        );
    }

    /// A process that ran its browsers itself for want of a binary to start
    /// the owner with goes through the owner once the host found one, and
    /// looks after no browser of its own from then on.
    #[tokio::test]
    async fn a_binary_found_later_sends_every_request_through_the_owner() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let remote = Remote::new(paths, None);
        lock(&remote.own).insert(Pk::new(42), snob_core::Epoch::new(1));
        assert!(remote.through_the_owner().is_none());

        assert!(remote.starts_the_owner_with(vec!["__browser-owner".into()]));
        assert_eq!(
            remote.through_the_owner(),
            Some(&["__browser-owner".into()][..])
        );
        assert!(lock(&remote.own).is_empty());
        assert!(
            !remote.starts_the_owner_with(vec!["another".into()]),
            "what it is started with is said once"
        );
        assert_eq!(
            remote.through_the_owner(),
            Some(&["__browser-owner".into()][..])
        );
    }

    /// What the owner said it heard is this command's until it leaves: a
    /// monitor's next run, once the cooldown is over, is not stopped by the
    /// last one's push-back.
    #[tokio::test]
    async fn a_push_back_the_owner_told_of_ends_with_the_command() {
        let root = tempfile::tempdir().unwrap();
        let remote = Remote::new(AppPaths::rooted_at(root.path()), Some(Vec::new()));
        let pk = Pk::new(42);
        remote
            .heard
            .lock()
            .unwrap()
            .insert(pk, (PushedBack::RateLimited, std::time::Instant::now()));
        assert_eq!(remote.heard_for(pk), Some(PushedBack::RateLimited));
        assert!(remote.leave().await.is_empty());
        assert_eq!(remote.heard_for(pk), None);
    }

    /// A program that runs the engine for days and never leaves (a server,
    /// the app) is not stopped by a push-back the owner told of once the
    /// shortest cooldown one starts is over: the cooldown written down holds
    /// what still has to be held.
    #[tokio::test]
    async fn a_push_back_the_owner_told_of_stops_no_request_past_its_cooldown() {
        let root = tempfile::tempdir().unwrap();
        let remote = Remote::new(AppPaths::rooted_at(root.path()), Some(Vec::new()));
        let pk = Pk::new(42);
        let Some(long_ago) =
            std::time::Instant::now().checked_sub(HEARD_HOLDS + Duration::from_secs(1))
        else {
            eprintln!("this machine's clock started too recently to say; skipping");
            return;
        };
        remote
            .heard
            .lock()
            .unwrap()
            .insert(pk, (PushedBack::RateLimited, long_ago));
        assert_eq!(remote.heard_for(pk), None);
        assert!(
            remote.heard.lock().unwrap().is_empty(),
            "and it is let go of"
        );
    }

    /// A push-back the owner tells of after an earlier one points at the
    /// owner's log again, whether the first was let go of past its cooldown
    /// or replaced before anything asked: having said so was the first's.
    #[tokio::test]
    async fn a_push_back_heard_again_is_pointed_at_the_log_again() {
        let root = tempfile::tempdir().unwrap();
        let remote = Remote::new(AppPaths::rooted_at(root.path()), Some(Vec::new()));
        let pk = Pk::new(42);
        let Some(long_ago) =
            std::time::Instant::now().checked_sub(HEARD_HOLDS + Duration::from_secs(1))
        else {
            eprintln!("this machine's clock started too recently to say; skipping");
            return;
        };
        let told_at = |remote: &Remote| remote.told.lock().unwrap().get(&pk).copied();
        let hear = |remote: &Remote, at| {
            remote
                .heard
                .lock()
                .unwrap()
                .insert(pk, (PushedBack::RateLimited, at));
        };
        remote.told.lock().unwrap().insert(pk, long_ago);
        hear(&remote, long_ago);
        assert_eq!(remote.heard_for(pk), None);
        assert_eq!(told_at(&remote), None);

        let first = std::time::Instant::now();
        hear(&remote, first);
        assert_eq!(remote.heard_for(pk), Some(PushedBack::RateLimited));
        assert_eq!(
            told_at(&remote),
            Some(first),
            "said once more, for the new one"
        );
        assert_eq!(remote.heard_for(pk), Some(PushedBack::RateLimited));
        assert_eq!(told_at(&remote), Some(first), "and once only");

        // Another heard while the first still holds, nothing having asked
        // in between: said again too.
        let second = first + Duration::from_millis(1);
        hear(&remote, second);
        assert_eq!(remote.heard_for(pk), Some(PushedBack::RateLimited));
        assert_eq!(told_at(&remote), Some(second));
    }

    /// A program that runs for days writes back what the browsers hold
    /// without leaving: the accounts sent as since it last did are asked,
    /// once, and the link to the owner stays open for the calls still to
    /// come, the owner serving it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_write_back_while_running_keeps_the_link_and_asks_each_account_once() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let owner = tokio::spawn({
            let paths = paths.clone();
            async move { server::run(&paths, Linger::for_a_sandbox(), ipc::build()).await }
        });
        let deadline = tokio::time::Instant::now() + REACH;
        // So the owner, which leaves with its last command, stays.
        let keeper = loop {
            match Link::open(&paths, None, Arc::default()).await {
                Ok(link) => break link,
                Err(e) if tokio::time::Instant::now() >= deadline => panic!("{e:#}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(25)).await,
            }
        };

        // `--list` would be this test binary, listing its tests and gone,
        // were the running owner not found.
        let start = vec![OsString::from("--list")];
        let remote = Remote::new(paths.clone(), Some(start.clone()));
        let link = remote.link(&start).await.unwrap();
        remote
            .used
            .lock()
            .unwrap()
            .insert(Pk::new(42), "handed".to_string());

        // The owner has no browser for it, so nothing to write.
        assert!(remote.kept().await.is_empty());
        assert!(remote.used.lock().unwrap().is_empty(), "asked once");
        assert!(link.alive(), "the link is left open");
        let still = remote.link(&start).await.unwrap();
        assert!(Arc::ptr_eq(&link, &still), "and is the one handed out");
        assert!(!owner.is_finished(), "the owner still serves it");
        assert!(matches!(
            still
                .call(|id| ipc::ToOwner::Release { id, pk: None }, LEAVING)
                .await
                .unwrap(),
            ipc::FromOwner::Done { .. }
        ));

        drop((link, still));
        assert!(remote.leave().await.is_empty());
        drop(keeper);
        tokio::time::timeout(Duration::from_secs(10), owner)
            .await
            .expect("the owner leaves with its last command")
            .unwrap()
            .unwrap();
    }

    /// Says why a test that needs a browser does not run, or fails it where
    /// one is required.
    fn no_browser_here() -> bool {
        let why = if crate::browser::headless::refuse_root().is_err() {
            "running as root, where the browser will not start"
        } else if crate::browser::detect().is_none() {
            "no browser installed"
        } else {
            return false;
        };
        assert!(
            !crate::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER"),
            "{why}, and SNOB_TEST_REQUIRE_BROWSER needs one"
        );
        eprintln!("{why}; skipping");
        true
    }

    /// A read its command stopped waiting for, while another held the
    /// account's browser, is never sent by the owner: the command's next read
    /// is the next the site hears.
    #[tokio::test]
    async fn a_read_the_command_gave_up_is_not_sent_by_the_owner() {
        use snob_ig::web::Ask;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        if no_browser_here() {
            return;
        }
        const READ: &str = "/api/v1/friendships/42/following/";
        let site = MockServer::start().await;
        let document = r#"<!doctype html><title>site</title><script type="application/json">{"define":[["PolarisViewer",[],{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"},1508]]}</script>"#;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(document, "text/html"))
            .mount(&site)
            .await;
        let slow = Duration::from_millis(1_500);
        Mock::given(method("GET"))
            .and(path(READ))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string("{}")
                    .set_delay(slow),
            )
            .mount(&site)
            .await;
        let read = || Call {
            ask: Ask::Rest {
                read: snob_ig::allowlist::Rest::Following(Pk::new(42)),
                query: Vec::new(),
            },
            origin: site.uri(),
            referrer: "/".to_string(),
            claim: "0".to_string(),
            cap: 1024 * 1024,
            timeout_ms: 20_000,
        };
        let session = Session::from_sessionid(
            "42%3Agaveup%3A1",
            "Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0.0.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        paths
            .account(Pk::new(42))
            .admit_session(session.created_at)
            .unwrap();
        let owner = tokio::spawn({
            let paths = paths.clone();
            let engine = crate::browser::headless::Headless::apart(&paths);
            async move { server::run_on(&paths, Linger::for_a_sandbox(), ipc::build(), engine).await }
        });
        let remote = Remote::new(paths.clone(), Some(vec![OsString::from("--list")]));
        match remote.ask_as(&session, read()).await {
            Err(PageError::Browser(e)) => {
                assert!(
                    !crate::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER"),
                    "the browser would not start: {e}"
                );
                eprintln!("the browser found here will not start ({e}); skipping");
                remote.leave().await;
                return;
            }
            told => drop(told.unwrap()),
        }

        let (first, given_up) = tokio::join!(remote.ask_as(&session, read()), async {
            // Asked while the first is with the site, and left before it is
            // answered.
            tokio::time::sleep(slow / 5).await;
            tokio::time::timeout(slow / 5, remote.ask_as(&session, read())).await
        });
        first.unwrap();
        assert!(given_up.is_err(), "the second read was answered");
        remote.ask_as(&session, read()).await.unwrap();
        let reads = site
            .received_requests()
            .await
            .unwrap_or_default()
            .iter()
            .filter(|r| r.url.path() == READ)
            .count();
        assert_eq!(reads, 3, "the read given up reached the site");

        remote.leave().await;
        tokio::time::timeout(Duration::from_secs(30), owner)
            .await
            .expect("the owner leaves with its last command")
            .unwrap()
            .unwrap();
    }

    /// An intent crosses to the owner and is answered from its browser, and
    /// is answered by this process's own browser with no owner to send
    /// through; one the allowlist refuses, handed to the owner straight
    /// over its socket, is refused there without a browser.
    #[tokio::test]
    async fn an_intent_is_answered_through_the_owner_and_without_one() {
        use snob_ig::allowlist::Operation;
        use snob_ig::web::Ask;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        if no_browser_here() {
            return;
        }
        let site = MockServer::start().await;
        let document = r#"<!doctype html><title>site</title><script type="application/json">{"define":[["PolarisViewer",[],{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"},1508]]}</script>"#;
        Mock::given(method("GET"))
            .and(path("/"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(document, "text/html"))
            .mount(&site)
            .await;
        let call = |ask: Ask| Call {
            ask,
            origin: site.uri(),
            referrer: "/".to_string(),
            claim: "0".to_string(),
            cap: 1024 * 1024,
            timeout_ms: 20_000,
        };
        let session = Session::from_sessionid(
            "42%3Aowner%3A1",
            "Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0.0.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        // A command sends only as an account whose directory it opened, and
        // as the session its login let in.
        paths
            .account(Pk::new(42))
            .admit_session(session.created_at)
            .unwrap();
        let owner = tokio::spawn({
            let paths = paths.clone();
            let engine = crate::browser::headless::Headless::apart(&paths);
            async move { server::run_on(&paths, Linger::for_a_sandbox(), ipc::build(), engine).await }
        });

        // Handed over by the client, as every intent is.
        let remote = Remote::new(paths.clone(), Some(vec![OsString::from("--list")]));
        let told = remote.ask_as(&session, call(Ask::Viewer)).await;
        let told = match told {
            Err(PageError::Browser(e)) => {
                assert!(
                    !crate::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER"),
                    "the browser would not start: {e}"
                );
                eprintln!("the browser found here will not start ({e}); skipping");
                remote.leave().await;
                return;
            }
            told => told.unwrap(),
        };
        assert!(
            matches!(&told, Told::Viewer(v) if v.pk == Pk::new(42) && v.username == "me"),
            "{told:?}"
        );
        assert!(
            !remote.alone.load(Ordering::SeqCst),
            "through the owner, not a browser of this process's"
        );

        // A write named as a read, handed to the owner by something that is
        // not the client: refused where it would be built.
        let Handshake::Ours(mut forged) = reach(&paths, &ipc::build()).await else {
            panic!("an owner of this build is ours");
        };
        let follow = Ask::Query {
            operation: Operation::Follow,
            variables: r#"{"target_user_id":"9001"}"#.to_string(),
        };
        let asked = ipc::frame(&ipc::ToOwner::Ask {
            id: 5,
            session: Box::new(session.clone()),
            call: Box::new(call(follow)),
        })
        .unwrap();
        ipc::write(&mut forged, &asked).await.unwrap();
        let answer = loop {
            match ipc::read::<ipc::FromOwner>(&mut forged).await.unwrap() {
                Some(ipc::FromOwner::Heard { .. }) => {}
                other => break other,
            }
        };
        assert!(
            matches!(
                &answer,
                Some(ipc::FromOwner::Told { id: 5, told: Err(PageError::NotAllowed(what)) })
                    if what == "POST /api/graphql"
            ),
            "{answer:?}"
        );
        drop(forged);
        remote.leave().await;
        tokio::time::timeout(Duration::from_secs(30), owner)
            .await
            .expect("the owner leaves with its last command")
            .unwrap()
            .unwrap();
        assert!(
            site.received_requests()
                .await
                .unwrap_or_default()
                .iter()
                .all(|r| r.method.as_str() == "GET"),
            "the refused write never left"
        );

        // With no owner to send through, this process's own browser answers:
        // made once, with whichever test's paths asked first, where the
        // session is let in too.
        crate::browser::headless::alone(&paths)
            .paths()
            .account(Pk::new(42))
            .admit_session(session.created_at)
            .unwrap();
        let alone = Remote::new(paths.clone(), None);
        let told = alone.ask_as(&session, call(Ask::Viewer)).await.unwrap();
        assert!(
            matches!(&told, Told::Viewer(v) if v.pk == Pk::new(42)),
            "{told:?}"
        );
        crate::browser::headless::release_own(Some(Pk::new(42))).await;
    }

    /// Asks as `session` the way a walk still running would, by the command
    /// with no owner and with one, and by the owner handed it straight over
    /// its socket, and asserts each is refused as no session at all, with no
    /// browser started and the profile not made again. Nothing here would
    /// reach a browser, so none is needed: what is not refused fails as
    /// unreachable or as no browser, never as no session.
    async fn refused_everywhere(paths: &AppPaths, session: &Session, when: &str) {
        use snob_ig::web::Ask;

        let call = || Call {
            ask: Ask::Viewer,
            origin: "http://127.0.0.1:9".to_string(),
            referrer: "/".to_string(),
            claim: "0".to_string(),
            cap: 1024,
            timeout_ms: 1_000,
        };

        for start in [None, Some(vec![OsString::from("--list")])] {
            let remote = Remote::new(paths.clone(), start);
            let asked = remote.ask_as(session, call()).await;
            assert!(
                matches!(asked, Err(PageError::SignedOutHere)),
                "{when}: {asked:?}"
            );
            assert!(remote.leave().await.is_empty());
        }

        let owner = tokio::spawn({
            let paths = paths.clone();
            let engine = crate::browser::headless::Headless::apart(&paths);
            async move { server::run_on(&paths, Linger::for_a_sandbox(), ipc::build(), engine).await }
        });
        let Handshake::Ours(mut stream) = reach(paths, &ipc::build()).await else {
            panic!("an owner of this build is ours");
        };
        let message = ipc::ToOwner::Ask {
            id: 1,
            session: Box::new(session.clone()),
            call: Box::new(call()),
        };
        ipc::write(&mut stream, &ipc::frame(&message).unwrap())
            .await
            .unwrap();
        loop {
            match ipc::read::<ipc::FromOwner>(&mut stream).await.unwrap() {
                Some(ipc::FromOwner::Heard { .. }) => {}
                Some(ipc::FromOwner::Told {
                    id: 1,
                    told: Err(PageError::SignedOutHere),
                }) => break,
                other => panic!("{when}: {other:?}"),
            }
        }
        drop(stream);
        tokio::time::timeout(Duration::from_secs(30), owner)
            .await
            .expect("the owner leaves with its last command")
            .unwrap()
            .unwrap();
        assert!(
            !paths.browser_profile_for(session.ds_user_id).exists(),
            "{when}: no browser was started on the profile"
        );
    }

    /// Once the account was signed out of, every session it had is refused
    /// as no session at all, by the command and by the owner, through any
    /// later login: a login's own session is let in, even one whose clock
    /// stood behind the sign-out's, and only it. After a `purge` the same
    /// holds once a login has made the account's directory again.
    #[tokio::test]
    async fn a_session_signed_out_of_is_refused_and_starts_no_browser() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let pk = Pk::new(42);
        let login = |sessionid: &str, at: i64| {
            let mut session = Session::from_sessionid(
                sessionid,
                "Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0.0.0",
                snob_core::session::SessionOrigin::Paste,
            )
            .unwrap();
            session.created_at = snob_core::Epoch::new(at);
            paths.account(pk).admit_session(session.created_at).unwrap();
            session
        };
        // The login a walk still running holds the session of.
        let walking = login("42%3Awalking%3A1", 1_800_000_000);
        assert!(!signed_out(&paths, &walking));

        // `logout`, then a login again pasting the very same sessionid, by a
        // clock set back since.
        sign_out(&paths, &[pk]);
        refused_everywhere(&paths, &walking, "logged out of").await;
        let again = login("42%3Awalking%3A1", 1_700_000_000);
        assert!(!signed_out(&paths, &again), "a login is let in");
        refused_everywhere(&paths, &walking, "logged in again").await;

        // `purge`, then a login, which makes the account's directory again.
        sign_out(&paths, &[pk]);
        std::fs::remove_dir_all(paths.account(pk).dir()).unwrap();
        assert!(signed_out(&paths, &again));
        let third = login("42%3Athird%3A1", 1_800_000_600);
        assert!(!signed_out(&paths, &third));
        refused_everywhere(&paths, &again, "purged and logged in again").await;
    }

    /// A program that runs the engine on a runtime it then drops (one per
    /// call, as a server might) finds the link made there dead, not handed
    /// out again with no task left to read or write it, and the next link
    /// reaches the owner.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_link_whose_runtime_is_gone_is_not_alive() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let owner = tokio::spawn({
            let paths = paths.clone();
            async move { server::run(&paths, Linger::for_a_sandbox(), ipc::build()).await }
        });
        let open = async |paths: &AppPaths| {
            let deadline = tokio::time::Instant::now() + REACH;
            loop {
                match Link::open(paths, None, Arc::default()).await {
                    Ok(link) => return link,
                    Err(e) if tokio::time::Instant::now() >= deadline => panic!("{e:#}"),
                    Err(_) => tokio::time::sleep(Duration::from_millis(25)).await,
                }
            }
        };
        // So the owner, which leaves with its last command, stays for the
        // link made after the stranded one.
        let keeper = open(&paths).await;

        let elsewhere = paths.clone();
        let stranded = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let link = runtime.block_on(open(&elsewhere));
            assert!(link.alive(), "alive while its runtime is");
            drop(runtime);
            link
        })
        .join()
        .unwrap();
        assert!(!stranded.alive(), "its tasks went with its runtime");
        assert!(
            stranded
                .call(|id| ipc::ToOwner::Release { id, pk: None }, LEAVING)
                .await
                .is_err()
        );
        drop(stranded);

        let link = open(&paths).await;
        assert!(matches!(
            link.call(|id| ipc::ToOwner::Release { id, pk: None }, LEAVING)
                .await
                .unwrap(),
            ipc::FromOwner::Done { .. }
        ));
        drop((link, keeper));
        tokio::time::timeout(Duration::from_secs(10), owner)
            .await
            .expect("the owner leaves with its last command")
            .unwrap()
            .unwrap();
    }

    /// A command of another build leaves alone an owner still serving a
    /// command of its own, and an owner asked to leave all the same finishes
    /// with the commands it has before it goes.
    #[tokio::test]
    async fn an_owner_other_commands_use_is_not_retired_from_under_them() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let owner = tokio::spawn({
            let paths = paths.clone();
            async move { server::run(&paths, Linger::for_a_sandbox(), "A".to_string()).await }
        });

        let Handshake::Ours(mut ours) = reach(&paths, "A").await else {
            panic!("an owner of the same build is ours");
        };
        let Handshake::Theirs { build, others, .. } = reach(&paths, "B").await else {
            panic!("an owner of another build is not");
        };
        assert_eq!(build, "A");
        assert_eq!(others, 1, "it says it serves another command");

        // This binary is not `A` either. `--list` is what a regression that
        // retired the owner would start in its place: this test binary,
        // listing its tests and gone.
        let start = [OsString::from("--list")];
        assert!(
            Link::open(&paths, Some(&start), Arc::default())
                .await
                .is_err(),
            "a command of another build runs its own browser"
        );
        assert!(
            matches!(reach(&paths, "A").await, Handshake::Ours(_)),
            "and the owner still takes commands"
        );

        // A first message that is not `Hello` is not answered.
        let mut stranger = socket::connect(&paths).await.unwrap();
        let leave = ipc::frame(&ipc::ToOwner::Leave { id: 1 }).unwrap();
        ipc::write(&mut stranger, &leave).await.unwrap();
        assert!(
            ipc::read::<ipc::FromOwner>(&mut stranger)
                .await
                .unwrap_or(None)
                .is_none()
        );

        // Asked to leave, as a purge asks, it still answers the command it has.
        let Handshake::Theirs { mut stream, .. } = reach(&paths, "B").await else {
            panic!("an owner of another build is not");
        };
        let retire = ipc::frame(&ipc::ToOwner::Retire).unwrap();
        ipc::write(&mut stream, &retire).await.unwrap();
        drop(stream);
        let release = ipc::frame(&ipc::ToOwner::Release { id: 7, pk: None }).unwrap();
        ipc::write(&mut ours, &release).await.unwrap();
        assert!(matches!(
            ipc::read::<ipc::FromOwner>(&mut ours).await.unwrap(),
            Some(ipc::FromOwner::Done { id: 7 })
        ));
        assert!(!owner.is_finished(), "not while a command is connected");

        // And leaves once that command has.
        drop(ours);
        tokio::time::timeout(Duration::from_secs(10), owner)
            .await
            .expect("the owner leaves with its last command")
            .unwrap()
            .unwrap();
    }
}
