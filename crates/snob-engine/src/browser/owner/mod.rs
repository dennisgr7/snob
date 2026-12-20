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

pub const COMMAND: &str = crate::platform::system::exe::OWNER;

const REACH: Duration = Duration::from_secs(10);

const ALLOWANCE: Duration = Duration::from_secs(120);

const LEAVING: Duration = Duration::from_secs(30);

const SIGN_OUT_LOOK: Duration = Duration::from_secs(2);

const HEARD_HOLDS: Duration = snob_core::budget::CHALLENGE_COOLDOWN;

type Heard = Arc<Mutex<HashMap<Pk, (PushedBack, std::time::Instant)>>>;

static REMOTE: OnceLock<Arc<Remote>> = OnceLock::new();

static ATTENDED: AtomicBool = AtomicBool::new(true);

static DECIDED: AtomicBool = AtomicBool::new(false);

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

pub(crate) fn is_attended() -> bool {
    ATTENDED.load(Ordering::SeqCst)
}

pub fn install(paths: &AppPaths, start: Option<Vec<OsString>>) {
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

pub(crate) fn decided() {
    DECIDED.store(true, Ordering::SeqCst);
}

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

pub(crate) fn start_line() -> Vec<OsString> {
    crate::platform::system::exe::Work::BrowserOwner.argv(crate::platform::system::exe::globals())
}

pub async fn finish(secrets: &SecretStore, paths: &AppPaths) {
    let mut held = match REMOTE.get() {
        Some(remote) => remote.leave().await,
        None => Vec::new(),
    };
    held.extend(crate::browser::headless::close_own().await);
    crate::browser::headless::write_back::keep(secrets, paths, held);
}

pub async fn write_back(secrets: &SecretStore, paths: &AppPaths) {
    let mut held = match REMOTE.get() {
        Some(remote) => remote.kept().await,
        None => Vec::new(),
    };
    held.extend(crate::browser::headless::jars_own().await);
    crate::browser::headless::write_back::keep(secrets, paths, held);
}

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

pub fn sign_out(paths: &AppPaths, leaving: &[Pk]) {
    sign_out_for(paths, leaving, false);
}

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

pub fn signed_out(paths: &AppPaths, session: &Session) -> bool {
    paths
        .account(session.ds_user_id)
        .refuses_session(session.created_at)
}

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

pub async fn quit(paths: &AppPaths) {
    let Ok(mut link) = Link::open(paths, None, Arc::default()).await else {
        return;
    };
    if let Ok(frame) = ipc::frame(&ipc::ToOwner::Retire) {
        let _ = link.outgoing.send(frame);
    }
    let _ = link
        .call(|id| ipc::ToOwner::Release { id, pk: None }, LEAVING)
        .await;
    let owner = link.owner.take();
    drop(link);
    if let Some(owner) = owner {
        let _ = tokio::task::spawn_blocking(move || owner.wait_up_to(LEAVING)).await;
    }
}

#[cfg(any(test, feature = "testing"))]
pub async fn is_running(paths: &AppPaths) -> bool {
    Link::open(paths, None, Arc::default()).await.is_ok()
}

struct Remote {
    paths: AppPaths,
    start: OnceLock<Vec<OsString>>,
    link: tokio::sync::Mutex<Option<Arc<Link>>>,
    heard: Heard,
    told: Mutex<HashMap<Pk, std::time::Instant>>,
    used: Mutex<HashMap<Pk, String>>,
    alone: AtomicBool,
    own: Arc<Mutex<HashMap<Pk, snob_core::Epoch>>>,
    minding: Arc<tokio::sync::Notify>,
    looking: Arc<AtomicBool>,
}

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

    fn through_the_owner(&self) -> Option<&[OsString]> {
        self.start
            .get()
            .map(Vec::as_slice)
            .filter(|_| !self.alone.load(Ordering::SeqCst))
    }

    fn starts_the_owner_with(&self, start: Vec<OsString>) -> bool {
        if self.start.set(start).is_err() {
            return false;
        }
        lock(&self.own).clear();
        true
    }

    async fn link(&self, start: &[OsString]) -> Result<Arc<Link>> {
        let mut slot = self.link.lock().await;
        if let Some(link) = slot.as_ref().filter(|link| link.alive()) {
            return Ok(Arc::clone(link));
        }
        let link = Arc::new(Link::open(&self.paths, Some(start), Arc::clone(&self.heard)).await?);
        link.tell(&ipc::ToOwner::Attention {
            attended: is_attended(),
        });
        *slot = Some(Arc::clone(&link));
        Ok(link)
    }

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

    fn here(&self) -> Arc<crate::browser::headless::Headless> {
        crate::browser::headless::alone(&self.paths)
    }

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

    async fn leave(&self) -> Vec<Rotated> {
        let used: Vec<(Pk, String)> = lock(&self.used).drain().collect();
        lock(&self.heard).clear();
        lock(&self.told).clear();
        lock(&self.own).clear();
        self.alone.store(false, Ordering::SeqCst);
        let Some(link) = self.link.lock().await.take().filter(|link| link.alive()) else {
            return Vec::new();
        };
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

    async fn kept(&self) -> Vec<Rotated> {
        let used: Vec<(Pk, String)> = lock(&self.used).drain().collect();
        if used.is_empty() {
            return Vec::new();
        }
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
        if lock(&self.told).insert(pk, at) != Some(at) {
            tracing::warn!(
                "Instagram pushed back on the page's own calls; which call, and what it answered, is in {}",
                log_of(&self.paths).display()
            );
        }
        Some(heard)
    }
}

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

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<ipc::FromOwner>>>>;

struct Link {
    outgoing: mpsc::UnboundedSender<zeroize::Zeroizing<Vec<u8>>>,
    pending: Pending,
    next: AtomicU64,
    alive: Arc<AtomicBool>,
    tasks: [tokio::task::JoinHandle<()>; 2],
    owner: Option<socket::Owner>,
    ours: bool,
}

impl Drop for Link {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

struct Dies(Arc<AtomicBool>, Pending);

impl Drop for Dies {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
        lock(&self.1).clear();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GivenUp {
    Said,
    Silently,
}

struct Forget<'a> {
    link: &'a Link,
    id: u64,
    given_up: GivenUp,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        let unanswered = lock(&self.link.pending).remove(&self.id).is_some();
        if unanswered && self.given_up == GivenUp::Said && self.link.ours {
            self.link.tell(&ipc::ToOwner::GaveUp { id: self.id });
        }
    }
}

impl Link {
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
                        Some(true) if retired => started = Some(start_one(paths, args)?),
                        Some(true) => bail!(
                            "the owner of the browsers left as soon as it started; {} says why",
                            log_of(paths).display()
                        ),
                    }
                }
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

    fn tell(&self, message: &ipc::ToOwner) {
        if let Ok(frame) = ipc::frame(message) {
            let _ = self.outgoing.send(frame);
        }
    }

    async fn call(
        &self,
        make: impl FnOnce(u64) -> ipc::ToOwner,
        patience: Duration,
    ) -> Result<ipc::FromOwner> {
        self.call_or_give_up(make, patience, GivenUp::Silently)
            .await
    }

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
    Theirs {
        stream: socket::Stream,
        build: String,
        others: usize,
    },
}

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

fn log_of(paths: &AppPaths) -> PathBuf {
    std::path::absolute(paths.data_dir())
        .unwrap_or_else(|_| paths.data_dir().to_path_buf())
        .join("browser-owner.log")
}

fn start_one(paths: &AppPaths, args: &[OsString]) -> Result<spawn::Started> {
    crate::browser::headless::refuse_root()?;
    crate::store::fs_security::create_private_dir(paths.data_dir())?;
    let program = crate::platform::system::exe::program()
        .context("could not find this program to start it")?;
    let started = spawn::spawn(&program, args, &log_of(paths))
        .context("could not start the owner of the browsers")?;
    tracing::debug!(
        left_job = started.left_job,
        "started the owner of the browsers"
    );
    Ok(started)
}

fn owner_said(said: Result<ipc::FromOwner>) -> Result<ipc::FromOwner, PageError> {
    said.map_err(|e| PageError::Browser(format!("the owner of the browsers: {e}")))
}

fn unexpected(other: &ipc::FromOwner) -> PageError {
    PageError::Browser(format!(
        "the owner of the browsers answered with a message of another kind ({})",
        other.kind()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let second = first + Duration::from_millis(1);
        hear(&remote, second);
        assert_eq!(remote.heard_for(pk), Some(PushedBack::RateLimited));
        assert_eq!(told_at(&remote), Some(second));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_write_back_while_running_keeps_the_link_and_asks_each_account_once() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        let owner = tokio::spawn({
            let paths = paths.clone();
            async move { server::run(&paths, Linger::for_a_sandbox(), ipc::build()).await }
        });
        let deadline = tokio::time::Instant::now() + REACH;
        let keeper = loop {
            match Link::open(&paths, None, Arc::default()).await {
                Ok(link) => break link,
                Err(e) if tokio::time::Instant::now() >= deadline => panic!("{e:#}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(25)).await,
            }
        };

        let start = vec![OsString::from("--list")];
        let remote = Remote::new(paths.clone(), Some(start.clone()));
        let link = remote.link(&start).await.unwrap();
        remote
            .used
            .lock()
            .unwrap()
            .insert(Pk::new(42), "handed".to_string());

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
        let walking = login("42%3Awalking%3A1", 1_800_000_000);
        assert!(!signed_out(&paths, &walking));

        sign_out(&paths, &[pk]);
        refused_everywhere(&paths, &walking, "logged out of").await;
        let again = login("42%3Awalking%3A1", 1_700_000_000);
        assert!(!signed_out(&paths, &again), "a login is let in");
        refused_everywhere(&paths, &walking, "logged in again").await;

        sign_out(&paths, &[pk]);
        std::fs::remove_dir_all(paths.account(pk).dir()).unwrap();
        assert!(signed_out(&paths, &again));
        let third = login("42%3Athird%3A1", 1_800_000_600);
        assert!(!signed_out(&paths, &third));
        refused_everywhere(&paths, &again, "purged and logged in again").await;
    }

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

        let mut stranger = socket::connect(&paths).await.unwrap();
        let leave = ipc::frame(&ipc::ToOwner::Leave { id: 1 }).unwrap();
        ipc::write(&mut stranger, &leave).await.unwrap();
        assert!(
            ipc::read::<ipc::FromOwner>(&mut stranger)
                .await
                .unwrap_or(None)
                .is_none()
        );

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

        drop(ours);
        tokio::time::timeout(Duration::from_secs(10), owner)
            .await
            .expect("the owner leaves with its last command")
            .unwrap()
            .unwrap();
    }
}
