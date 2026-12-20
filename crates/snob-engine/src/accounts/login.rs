use std::path::Path;
use std::sync::Arc;

use crate::store::fs_security::{is_safe_to_remove, remove_tree_patiently};
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::registry::Registry;
use crate::store::secrets::{Backend, SecretStore};
use anyhow::{Context, Result};
use snob_core::doc::ViewerRef;
use snob_core::doc::accounts::{Checked, Kept, SignedIn};
use snob_core::session::Session;
use snob_ig::error::IgError;
use snob_ig::login::{self, BrowserCookies, LoginError, ValidationOutcome};
use snob_ig::pace::CancelToken;

use crate::accounts::relay::Relay;
use crate::browser::Browser;
use crate::browser::headless::ProfileMark;
use crate::browser::headless::profile::{self, ProfileSwap};
use crate::browser::{cdp, owner};
use crate::foundations::host::{self, Notices, Progress, Wait};
use crate::session::app::{Held, OpenConfig, Viewer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Paste,
    Browser,
    Remote,
}

#[derive(Debug, Clone)]
pub struct Agent {
    pub user_agent: String,
    pub pinned: bool,
    pub browser: Option<String>,
}

impl Agent {
    pub fn pinned(user_agent: String) -> Self {
        Self {
            user_agent,
            pinned: true,
            browser: None,
        }
    }

    pub fn of(browser: &Browser) -> Self {
        Self {
            user_agent: browser.user_agent(),
            pinned: false,
            browser: Some(browser.name.to_string()),
        }
    }
}

#[derive(Debug)]
pub struct NoBrowser;

impl std::fmt::Display for NoBrowser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(
            "no Chromium-based browser was found installed, and this needs one to open.\n\
             Use \"snob login --paste\" instead.",
        )
    }
}

impl std::error::Error for NoBrowser {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Confirmed,
    Unconfirmed,
    Skipped(Held),
}

#[derive(Debug, Clone)]
pub struct Stored {
    pub viewer: Viewer,
    pub check: Check,
    pub kept_in: String,
    pub kept: Kept,
    pub accounts: usize,
    pub was_active: Option<Viewer>,
    pub stays_signed_in: Option<Viewer>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub stored: String,
    pub unconfirmed: Option<String>,
    pub active: Option<String>,
    pub stays_signed_in: Option<String>,
}

impl Stored {
    pub fn said(&self) -> Said {
        let now = self.viewer.label();
        let (stored, unconfirmed) = match &self.check {
            Check::Confirmed => (
                format!("Session stored for {now} in the {}.", self.kept_in),
                None,
            ),
            Check::Unconfirmed => (
                format!("Session stored in the {}.", self.kept_in),
                Some(
                    "it could not be confirmed with Instagram because it is throttling \
                     requests. The session is probably valid; check in a few minutes \
                     with \"snob whoami\"."
                        .to_string(),
                ),
            ),
            Check::Skipped(held) => (
                format!("Session stored in the {}.", self.kept_in),
                Some(format!(
                    "it was not checked: {}. Nothing is spent until then \u{2014} not even the \
                     single request this would cost. Check it with \"snob whoami\" once it \
                     lifts.",
                    crate::foundations::sentences::held_until(held)
                )),
            ),
        };
        let moved = self.accounts > 1
            && self
                .was_active
                .as_ref()
                .is_none_or(|was| was.pk != self.viewer.pk);
        let active = moved.then(|| match &self.was_active {
            Some(was) => format!("Active account: {now} (was {})", was.label()),
            None => format!("Active account: {now}"),
        });
        let stays_signed_in = self.stays_signed_in.as_ref().map(|other| {
            format!(
                "{} stays signed in; \"snob logout --account {}\" signs it out.",
                other.label(),
                other.pk
            )
        });
        Said {
            stored,
            unconfirmed,
            active,
            stays_signed_in,
        }
    }

    pub fn document(&self) -> SignedIn {
        let reference = |viewer: &Viewer| ViewerRef {
            pk: viewer.pk,
            username: viewer.username.clone(),
        };
        let Said {
            stored,
            unconfirmed,
            active,
            stays_signed_in,
        } = self.said();
        let text = [
            Some(stored),
            unconfirmed.map(|why| format!("Warning: {why}")),
            active,
            stays_signed_in,
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join("\n");
        SignedIn {
            account: reference(&self.viewer),
            check: match &self.check {
                Check::Confirmed => Checked::Confirmed,
                Check::Unconfirmed => Checked::Unconfirmed,
                Check::Skipped(_) => Checked::Skipped,
            },
            held_until: match &self.check {
                Check::Skipped(held) => Some(held.until_ms.to_epoch_not_before()),
                Check::Confirmed | Check::Unconfirmed => None,
            },
            kept: self.kept,
            accounts: self.accounts,
            previous: self
                .was_active
                .as_ref()
                .filter(|was| was.pk != self.viewer.pk)
                .map(reference),
            stays_signed_in: self.stays_signed_in.as_ref().map(reference),
            text,
        }
    }
}

#[derive(Debug)]
pub struct Canceled;

impl std::fmt::Display for Canceled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the sign-in was canceled")
    }
}

impl std::error::Error for Canceled {}

pub struct ByBrowser<'a> {
    pub browser: &'a Browser,
    pub user_agent_pinned: bool,
    pub renewing: Option<Viewer>,
    pub method: Method,
}

pub struct Opened<'a> {
    pub profile: &'a Path,
    pub kept_at: &'a Path,
}

#[derive(Clone)]
pub struct Ready {
    pub store: SecretStore,
    pub fell_back: bool,
}

pub fn ready_store(store: SecretStore, paths: &AppPaths) -> Result<Ready> {
    let wanted = store.backend();
    let usable = store.probe_writable().map_err(|e| {
        anyhow::anyhow!(
            "{e}\n\
             There is nowhere to put the session: neither the system keyring nor \
             a file in the data directory could be written."
        )
    })?;
    data_dir_takes_a_file(paths)?;
    Ok(Ready {
        store: store.using(usable),
        fell_back: wanted == Backend::Keyring && usable == Backend::File,
    })
}

fn data_dir_takes_a_file(paths: &AppPaths) -> Result<()> {
    let cannot = || format!("{} cannot be written to", paths.data_dir().display());
    paths.ensure_dirs().with_context(cannot)?;
    let probe = paths.data_dir().join(".write-probe");
    std::fs::write(&probe, b"probe").with_context(cannot)?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

pub async fn welcome(paths: &AppPaths, secrets: &SecretStore, viewer: &Viewer, config: OpenConfig) {
    let account = paths.account(viewer.pk);
    let front = || host::Front {
        notices: host::current_notices(),
        ..host::Front::quiet()
    };
    match crate::session::app::Acting::open_with(
        &secrets.session_of(&account),
        &account,
        front,
        config,
    ) {
        Ok(Some(app)) => {
            crate::accounts::viewer::look_again(&app, &account).await;
            if let Some(name) = viewer.username.as_deref().filter(|name| !name.is_empty()) {
                crate::accounts::viewer::read_after_login(&app, &account, name).await;
            }
        }
        Ok(None) => {}
        Err(e) => tracing::debug!(error = %e, "the account was not read after its login"),
    }
}

pub async fn by_browser(
    login: ByBrowser<'_>,
    store: SecretStore,
    paths: &AppPaths,
    cancel: &CancelToken,
    config: OpenConfig,
    capture: impl AsyncFnOnce(Opened<'_>) -> Result<(BrowserCookies, String)>,
) -> Result<Option<Stored>> {
    by_browser_with(
        login,
        store,
        paths,
        cancel,
        config,
        host::current_notices(),
        capture,
    )
    .await
}

pub async fn by_browser_with(
    login: ByBrowser<'_>,
    store: SecretStore,
    paths: &AppPaths,
    cancel: &CancelToken,
    config: OpenConfig,
    notices: Arc<dyn Notices>,
    capture: impl AsyncFnOnce(Opened<'_>) -> Result<(BrowserCookies, String)>,
) -> Result<Option<Stored>> {
    let ByBrowser {
        browser,
        user_agent_pinned,
        renewing,
        method,
    } = login;
    data_dir_takes_a_file(paths)?;
    let (profile, existed) = match &renewing {
        Some(previous) => {
            owner::release(paths, Some(previous.pk)).await;
            profile::for_account(paths, previous.pk)?
        }
        None => (profile::for_a_login(paths)?, false),
    };
    let kept_at = match &renewing {
        Some(_) => profile.clone(),
        None => paths.browser_profile(),
    };

    let captured = capture(Opened {
        profile: &profile,
        kept_at: &kept_at,
    })
    .await;
    if !existed && (captured.is_err() || cancel.is_canceled()) {
        let profile = profile.clone();
        let notices = Arc::clone(&notices);
        tokio::task::spawn_blocking(move || discard_profile(&profile, &*notices))
            .await
            .context("the profile could not be removed")?;
    }
    if cancel.is_canceled() {
        return Ok(None);
    }
    let (cookies, user_agent) = captured?;

    let mut session = login::session_from_cookies(&cookies, &user_agent)?;
    session.user_agent_pinned = user_agent_pinned;
    session.browser = Some(browser.name.to_string());

    if let Some(previous) = &renewing
        && existed
        && previous.pk != session.ds_user_id
    {
        let previous = previous.label();
        notices.warn(&format!(
            "account {} signed in on the browser profile of {previous}, which is now \
             {}'s: Instagram has seen both sign in from it. {previous} starts from a \
             fresh profile when it logs in again.",
            session.ds_user_id, session.ds_user_id
        ));
    }

    let mut accounts = vec![session.ds_user_id];
    if let Some(previous) = &renewing
        && previous.pk != session.ds_user_id
    {
        accounts.push(previous.pk);
    }
    let target = paths.browser_profile_for(session.ds_user_id);
    let moved = if profile == target {
        Vec::new()
    } else {
        vec![target, profile.clone()]
    };

    let swapped = match owner::make_way(paths, &moved, &accounts).await {
        Ok(claims) => {
            ProfileSwap::replace(paths, &profile, session.ds_user_id).map(|swap| (swap, claims))
        }
        Err(e) => Err(e),
    };
    let (swap, claims) = match swapped {
        Ok((swap, claims)) => (Some(swap), claims),
        Err(e) => {
            notices.warn(&format!(
                "{e:#}\n\
                 The profile the login happened in stays at {}, holding the session, \
                 and the account's requests go out from another; \"snob logout\" \
                 removes it.",
                profile.display()
            ));
            (None, Vec::new())
        }
    };
    let made_it = swap
        .as_ref()
        .map_or(profile.as_path(), |s| s.profile.as_path());
    ProfileMark::after_login(made_it, browser, &session);
    drop(claims);
    let finished = finish_with(
        session,
        store,
        method,
        paths,
        renewing.as_ref(),
        cancel,
        config,
        notices,
    )
    .await;
    if let Some(swap) = swap {
        match &finished {
            Ok(_) => swap.keep(),
            Err(_) => swap.undo(),
        }
    }
    finished.map(Some)
}

fn discard_profile(profile: &Path, notices: &dyn Notices) {
    if !profile.exists() {
        return;
    }
    if !is_safe_to_remove(profile) {
        notices.warn(&format!(
            "{} is too close to the root to remove; delete it by hand",
            profile.display()
        ));
        return;
    }

    if let Err(e) = remove_tree_patiently(profile) {
        notices.warn(&format!(
            "the browser profile at {} could not be removed ({e}). It holds a \
             logged-in session; delete it by hand, or run \
             \"snob logout\" later.",
            profile.display()
        ));
    }
}

pub async fn in_a_window(
    browser: &Browser,
    requested_user_agent: Option<String>,
    profile: &Path,
    cancel: &CancelToken,
    progress: &dyn Progress,
) -> Result<(BrowserCookies, String)> {
    let notices = host::current_notices();
    in_a_window_with(
        browser,
        requested_user_agent,
        profile,
        cancel,
        progress,
        &*notices,
    )
    .await
}

pub async fn in_a_window_with(
    browser: &Browser,
    requested_user_agent: Option<String>,
    profile: &Path,
    cancel: &CancelToken,
    progress: &dyn Progress,
    notices: &dyn Notices,
) -> Result<(BrowserCookies, String)> {
    let cdp = cdp::Cdp::connect(cdp::launch(browser, profile)?, cancel).await?;
    let outcome = collect(
        &cdp,
        browser,
        requested_user_agent,
        cancel,
        progress,
        notices,
    )
    .await;
    cdp.close().await;
    outcome
}

async fn collect(
    cdp: &cdp::Cdp,
    browser: &Browser,
    requested_user_agent: Option<String>,
    cancel: &CancelToken,
    progress: &dyn Progress,
    notices: &dyn Notices,
) -> Result<(BrowserCookies, String)> {
    let user_agent = match requested_user_agent {
        Some(ua) => ua,
        None => cdp.user_agent().await.unwrap_or_else(|e| {
            tracing::debug!(error = %e, "falling back to the rebuilt User-Agent");
            browser.user_agent()
        }),
    };

    let cookies = match cdp.instagram_cookies().await? {
        Some(existing) => {
            notices.info(STILL_LOGGED_IN);
            existing
        }
        None => {
            progress.waiting(Wait::LogIn, cdp::LOGIN_TIMEOUT);
            let captured = cdp::wait_for_login(cdp, cancel).await;
            progress.finish();
            captured?
        }
    };

    Ok((cookies, user_agent))
}

#[cfg(feature = "testing")]
pub async fn scripted_window(cancel: &CancelToken) -> Option<Result<(BrowserCookies, String)>> {
    let script = std::env::var("SNOB_TEST_LOGIN").ok()?;
    let after = std::env::var("SNOB_TEST_LOGIN_AFTER_MS")
        .ok()
        .and_then(|ms| ms.parse().ok())
        .map(std::time::Duration::from_millis);
    if let Some(after) = after {
        tokio::select! {
            () = tokio::time::sleep(after) => {}
            () = cancel.canceled() => return Some(Err(cdp::WindowClosed.into())),
        }
    }
    if script == "closed" {
        return Some(Err(cdp::WindowClosed.into()));
    }
    let cookies = BrowserCookies {
        sessionid: script.into(),
        ds_user_id: None,
        csrftoken: None,
        mid: None,
        ig_did: None,
        datr: None,
    };
    let user_agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                      (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";
    Some(Ok((cookies, user_agent.to_string())))
}

pub const LOGIN_TIMEOUT: std::time::Duration = cdp::LOGIN_TIMEOUT;

pub async fn remotely(
    browser: &Browser,
    requested_user_agent: Option<String>,
    profile: &Path,
    paths: &AppPaths,
    cancel: &CancelToken,
    progress: &dyn Progress,
    relayed: impl FnOnce(&Relay),
) -> Result<(BrowserCookies, String)> {
    let notices = host::current_notices();
    let relay = Relay::bind(paths)?;
    let crate::browser::headless::RemoteLogin {
        cdp,
        tab,
        user_agent,
    } = crate::browser::headless::for_a_remote_login(browser, profile, paths, cancel).await?;
    let user_agent = requested_user_agent.unwrap_or(user_agent);
    let outcome = relay_the_tab(&cdp, &tab, relay, cancel, progress, &*notices, relayed).await;
    cdp.close().await;
    outcome.map(|cookies| (cookies, user_agent))
}

async fn relay_the_tab(
    cdp: &cdp::Cdp,
    tab: &str,
    relay: Relay,
    cancel: &CancelToken,
    progress: &dyn Progress,
    notices: &dyn Notices,
    relayed: impl FnOnce(&Relay),
) -> Result<BrowserCookies> {
    if let Some(existing) = cdp.instagram_cookies().await? {
        notices.info(STILL_LOGGED_IN);
        return Ok(existing);
    }
    cdp.page_call(
        tab,
        "Page.navigate",
        serde_json::json!({ "url": cdp::login_url() }),
        cdp::CALL_TIMEOUT,
    )
    .await?;
    relayed(&relay);
    let captured = relay.serve(cdp, tab, cancel, progress).await;
    progress.finish();
    captured
}

pub const STILL_LOGGED_IN: &str = "This browser profile was still logged in, so that session is the one \
     being stored.\n\
     To sign in as somebody else, run \"snob login --add\".";

pub async fn by_paste(
    sessionid: &str,
    agent: Agent,
    csrftoken: Option<&str>,
    store: SecretStore,
    paths: &AppPaths,
    cancel: &CancelToken,
    config: OpenConfig,
) -> Result<Stored> {
    by_paste_with(
        sessionid,
        agent,
        csrftoken,
        store,
        paths,
        cancel,
        config,
        host::current_notices(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn by_paste_with(
    sessionid: &str,
    agent: Agent,
    csrftoken: Option<&str>,
    store: SecretStore,
    paths: &AppPaths,
    cancel: &CancelToken,
    config: OpenConfig,
    notices: Arc<dyn Notices>,
) -> Result<Stored> {
    let mut session = login::session_from_paste(sessionid, &agent.user_agent)?;
    data_dir_takes_a_file(paths)?;
    session.user_agent_pinned = agent.pinned;
    session.browser = agent.browser;
    if let Some(named) = &session.browser
        && !crate::platform::system::env::flag("SNOB_NO_BROWSER")
        && let Some(maker) =
            ProfileMark::read(&paths.browser_profile_for(session.ds_user_id)).browser
        && maker.is_file()
        && crate::browser::detect_named(named).is_some_and(|b| b.path != maker)
    {
        notices.info(&format!(
            "Requests for this account go out from {}, the browser that made its profile, \
             rather than from {named}: a profile opens only in the browser that made it.",
            maker.display()
        ));
    }
    session.csrftoken = csrftoken
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(Into::into);
    owner::release(paths, Some(session.ds_user_id)).await;
    ProfileMark::forget_session(&paths.browser_profile_for(session.ds_user_id));
    finish_with(
        session,
        store,
        Method::Paste,
        paths,
        None,
        cancel,
        config,
        notices,
    )
    .await
}

pub fn announce_replacement(stored: &Session) {
    let notices = host::current_notices();
    announce_replacement_to(stored, &*notices);
}

pub fn announce_replacement_to(stored: &Session, notices: &dyn Notices) {
    let who = who(stored);
    notices.info(&format!(
        "There is already a session for {who}. Logging in as {who} again replaces it."
    ));
}

fn viewer_of(session: &Session) -> Viewer {
    Viewer {
        pk: session.ds_user_id,
        username: session.username.clone(),
    }
}

fn who(session: &Session) -> String {
    viewer_of(session).label()
}

pub async fn finish(
    session: Session,
    secrets: SecretStore,
    method: Method,
    paths: &AppPaths,
    renewing: Option<&Viewer>,
    cancel: &CancelToken,
    config: OpenConfig,
) -> Result<Stored> {
    finish_with(
        session,
        secrets,
        method,
        paths,
        renewing,
        cancel,
        config,
        host::current_notices(),
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn finish_with(
    mut session: Session,
    secrets: SecretStore,
    method: Method,
    paths: &AppPaths,
    renewing: Option<&Viewer>,
    cancel: &CancelToken,
    config: OpenConfig,
    notices: Arc<dyn Notices>,
) -> Result<Stored> {
    let pk = session.ds_user_id;
    let account = paths.account(pk);
    let existed = account.dir().exists();
    let adopted = match crate::store::layout::adopt(paths, pk) {
        Ok(adopted) => adopted,
        Err(e) => {
            notices.warn(&format!(
                "{e}\nThe data kept from before several accounts could be signed in stays at {}.",
                paths.unclaimed_dir().display()
            ));
            false
        }
    };
    let store = secrets.session_of(&account);
    let previous = store
        .load()
        .ok()
        .flatten()
        .filter(|previous| previous.ds_user_id == pk);
    if let Some(previous) = &previous
        && renewing.is_none_or(|renewing| renewing.pk != pk)
    {
        announce_replacement_to(previous, &*notices);
    }
    let kept = previous.as_ref().map(|previous| previous.created_at);
    if session.username.is_none() {
        session.username = previous.and_then(|previous| previous.username);
    }

    let pacer = crate::session::app::pacer_saying_a_line(
        &account,
        cancel.clone(),
        config.max_wait,
        Arc::clone(&notices),
    )?;
    account.admit_login(session.created_at, kept)?;
    notices.info("Checking the session against Instagram...");
    crate::browser::owner::ensure(paths);
    let validated = login::validate_seeing(&mut session, pacer).await;
    let rejected = matches!(
        &validated,
        Err(LoginError::Instagram(ig)) if ig.invalidates_session()
    );
    let stored = match validated {
        Ok((outcome, face)) => {
            match account.while_signed_in(session.created_at, || store.save(&session)) {
                Ok(Some(())) => {
                    if let Some(face) = face {
                        crate::accounts::viewer::keep(&account, face);
                    }
                    Ok(outcome)
                }
                Ok(None) => Err(anyhow::anyhow!(IgError::SignedOutHere)),
                Err(e) => Err(e.into()),
            }
        }
        Err(e) => Err(match &e {
            LoginError::Instagram(IgError::SignedOutHere) => anyhow::anyhow!(e),
            LoginError::Instagram(ig) if ig.invalidates_session() => {
                anyhow::anyhow!(e).context(match method {
                    Method::Paste => {
                        "Instagram rejected the session. Check that the sessionid was \
                         copied whole and that the User-Agent belongs to the same browser"
                    }
                    Method::Browser | Method::Remote => {
                        "Instagram rejected the session the browser handed over. It may \
                         have been signed out in the meantime; run \"snob logout\" and \
                         log in again"
                    }
                })
            }
            _ => anyhow::anyhow!(e),
        }),
    };
    let outcome = match stored {
        Ok(outcome) => outcome,
        Err(e) => {
            owner::release(paths, Some(pk)).await;
            ProfileMark::forget_session(&paths.browser_profile_for(pk));
            forget_the_attempt(&account, adopted, !existed && rejected, &*notices);
            return Err(e);
        }
    };
    if adopted {
        notices.info(&format!(
            "The data kept from before several accounts could be signed in is {}'s now.",
            who(&session)
        ));
    }

    let username = session.username.clone();
    let mut was_active = None;
    let registry = Registry::update(paths, |registry| {
        was_active = registry.active_account().map(Viewer::from);
        let name = username
            .or_else(|| registry.get(pk).map(|a| a.username.clone()))
            .unwrap_or_default();
        registry.upsert(pk, &name, snob_core::clock::now());
        registry.active = Some(pk);
    })
    .context("the session was stored, but the list of accounts could not be updated")?;

    let check = match outcome {
        ValidationOutcome::Confirmed => Check::Confirmed,
        ValidationOutcome::Unconfirmed => Check::Unconfirmed,
        ValidationOutcome::Skipped { until_ms } => Check::Skipped(
            crate::session::app::pacer_saying_a_line(
                &account,
                cancel.clone(),
                config.max_wait,
                Arc::clone(&notices),
            )
            .and_then(|pacer| crate::session::app::held(&pacer, Some(paths)))
            .ok()
            .flatten()
            .unwrap_or(Held {
                until_ms,
                braked: Vec::new(),
            }),
        ),
    };
    let stays_signed_in = renewing
        .filter(|renewing| renewing.pk != pk)
        .filter(|renewing| {
            secrets
                .session_of(&paths.account(renewing.pk))
                .something_is_stored()
        })
        .cloned();

    Ok(Stored {
        viewer: viewer_of(&session),
        check,
        kept_in: store.describe().to_string(),
        kept: match store.backend() {
            Backend::Keyring => Kept::Keyring,
            Backend::File => Kept::File,
        },
        accounts: registry.accounts.len(),
        was_active,
        stays_signed_in,
    })
}

fn forget_the_attempt(
    account: &AccountPaths,
    adopted: bool,
    made_for_nothing: bool,
    notices: &dyn Notices,
) {
    let listed =
        Registry::load(account).map_or(true, |registry| registry.get(account.pk()).is_some());
    if listed {
        return;
    }
    if adopted {
        if let Err(e) = crate::store::layout::unadopt(account, account.pk()) {
            notices.warn(&format!(
                "{e}\nThe data kept from before several accounts could be signed in stays at {}.",
                account.dir().display()
            ));
        }
    } else if made_for_nothing
        && is_safe_to_remove(&account.dir())
        && let Err(e) = remove_tree_patiently(&account.dir())
    {
        notices.warn(&format!(
            "{} could not be removed: {e}",
            account.dir().display()
        ));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    NoBrowser,
    WindowClosed,
    TimedOut,
    Malformed,
    Rejected,
    Challenge,
    PushedBack,
    Network,
    Other,
}

pub fn failure_of(error: &anyhow::Error) -> Failure {
    for cause in error.chain() {
        if cause.is::<NoBrowser>() {
            return Failure::NoBrowser;
        }
        if cause.is::<cdp::WindowClosed>() {
            return Failure::WindowClosed;
        }
        if cause.is::<cdp::NobodyLoggedIn>() {
            return Failure::TimedOut;
        }
        if cause.is::<snob_core::session::SessionError>() {
            return Failure::Malformed;
        }
        let ig = match cause.downcast_ref::<LoginError>() {
            Some(LoginError::Instagram(ig)) => Some(ig),
            Some(_) => return Failure::Malformed,
            None => cause.downcast_ref::<IgError>(),
        };
        if let Some(ig) = ig {
            return match ig {
                IgError::Challenge { .. } | IgError::Checkpoint { .. } => Failure::Challenge,
                ig if ig.invalidates_session() => Failure::Rejected,
                IgError::RateLimited | IgError::FeedbackRequired => Failure::PushedBack,
                IgError::Network(_) | IgError::Unreachable(_) => Failure::Network,
                _ => Failure::Other,
            };
        }
    }
    Failure::Other
}
