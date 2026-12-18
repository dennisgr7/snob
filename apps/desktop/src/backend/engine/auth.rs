//! Accounts, sessions, sign-in, sign-out and pause state on the engine.

use snob_core::doc::sign_out::SignedOut;
use snob_core::doc::whoami::NotChecked;
use snob_core::outcome::Outcome;
use snob_core::secret::Secret;
use snob_core::{Epoch, Pk};
use snob_engine::accounts::login::{self, Agent, ByBrowser, Failure, Opened};
use snob_engine::accounts::logout::Leaving;
use snob_engine::api::CancelToken;
use snob_engine::api::{self, Call, Document as _, WhenHeld, Who};
use snob_engine::browser;
use snob_engine::foundations::host;
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::platform::log;
use snob_engine::platform::system::sync::lock;
use snob_engine::session::account;
use snob_engine::session::app::{OpenConfig, Viewer};

use super::{EngineBackend, accounts_here, only_the_browser_in_use, paused, signed_in};
use crate::backend::reels::Reels as _;
use crate::backend::{
    Account, Answer, AuthBackend, Browsers, Loaded, SessionCheck, SessionChecked, SignIn,
};
use crate::state::flow::{Found, Method, Named};
use crate::state::prefs::{Prefs, Resume, checked_within_a_day};

/// The account `pk` as a view shows it.
fn account_of(paths: &AppPaths, pk: Pk, username: Option<String>, active: bool) -> Account {
    let account = paths.account(pk);
    // The card, and what the cache kept of the account's own page where the
    // card says nothing: a bio the tab's document left out, say.
    let shown = snob_engine::session::cache::shown(paths, pk, pk).unwrap_or_default();
    let said = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
    let picture = account.viewer_picture();
    let kept_at = std::fs::metadata(&picture)
        .and_then(|file| file.modified())
        .ok();
    Account {
        named: Named {
            pk,
            username: said(username.map(|name| snob_core::model::printable(&name))),
        },
        full_name: said(shown.full_name),
        biography: said(shown.biography),
        picture: picture.is_file().then_some(picture),
        picture_kept_at: kept_at,
        active,
    }
}

/// What a failed sign-in is said as.
fn failed(paths: &AppPaths, pk: Option<Pk>, error: &anyhow::Error) -> SignIn {
    let why = login::failure_of(error);
    let until = (why == Failure::PushedBack)
        .then(|| pk.and_then(|pk| paused(paths, pk)))
        .flatten();
    SignIn::Failed {
        why,
        id: log::failed(error),
        until,
    }
}

/// The account that just signed in, with what the browser its check went
/// out from says of it (`viewer::look_again`), then its own profile read
/// once, its counters and both its pictures kept (`viewer::read_after_login`),
/// so the welcome, the menu and its page draw at once. **Not at any other
/// time**: a start reads the files alone, and the day's check of the
/// session only looks at the tab again.
async fn done(
    paths: &AppPaths,
    secrets: &SecretStore,
    viewer: Viewer,
    limits: OpenConfig,
) -> SignIn {
    // **The name the list of accounts keeps when the login's check did not
    // read one** (a push-back on it, a check skipped in a pause): what a
    // start would show, shown from the welcome on rather than once the
    // files are read again.
    let username = viewer.username.filter(|name| !name.is_empty()).or_else(|| {
        let registry = account::load_registry(paths).ok()?;
        account::username(&registry, viewer.pk).map(str::to_string)
    });
    let named = Viewer {
        pk: viewer.pk,
        username: username.clone(),
    };
    login::welcome(paths, secrets, &named, limits).await;
    Prefs::change(paths, |prefs| {
        prefs.expired = prefs.expired.filter(|pk| *pk != viewer.pk);
        // A login is a check that answered.
        prefs.note_checked(viewer.pk, snob_core::clock::now());
    });
    SignIn::Done(account_of(paths, viewer.pk, username, true))
}

/// The sign-out of `pk` alone, **by name, which never widens**: with no
/// list of accounts here it is refused (`no_such_account`), never every
/// account found on disk.
fn leaving(pk: Pk) -> (Call, api::accounts::sign_out::Request) {
    let request = api::accounts::sign_out::Request {
        leaving: Leaving::One(Some(pk.to_string())),
    };
    (Call::quiet(Who::Pk(pk)), request)
}

/// The accounts left once `pk`'s sign-out `ran` (`api::accounts::SignOut`).
/// **A sign-out that left the account signed in here says so**: what runs
/// for it could not be stopped, so nothing went, and the code it was logged
/// under comes back for the person to be told. One that failed after the
/// account was signed out for every process (a profile that would not go)
/// is logged, and the account is gone from the list.
async fn signed_out(
    engine: &snob_engine::Engine,
    paths: &AppPaths,
    pk: Pk,
    ran: Result<SignedOut, api::Failure>,
) -> Result<Vec<Account>, String> {
    if let Err(failure) = ran {
        let error = failure
            .into_error()
            .context("the account was not signed out whole");
        if paths.account(pk).anybody_signed_in() {
            return Err(log::failed(&error));
        }
        log::failed(&error);
    }
    Prefs::change(paths, |prefs| {
        prefs.expired = prefs.expired.filter(|expired| *expired != pk);
        prefs.checked.retain(|checked| checked.pk != pk);
    });
    Ok(signed_in(engine).await)
}

impl AuthBackend for EngineBackend {
    fn load(&self) -> Answer<Loaded> {
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let (accounts, registered_active) = accounts_here(&engine).await;
            let prefs = Prefs::load(&paths);
            let expired = prefs.expired;
            let found = match accounts.first() {
                Some(active) if expired != Some(active.named.pk) => {
                    Found::SignedIn(active.named.clone())
                }
                Some(active) => Found::Expired(active.named.clone()),
                // Nobody signed in: the account last in use is asked back
                // when its session was found dead, and is nobody otherwise.
                None => registered_active
                    .filter(|account| expired == Some(account.pk))
                    .map_or(Found::Nobody, Found::Expired),
            };
            let crash = log::Crash::waiting(&log::dir(&paths)).map(|crash| crash.report);
            let flags = engine
                .run::<api::flags::Flags>(Call::quiet(Who::Nobody), ())
                .await
                .map_or_else(|_| engine.flags(), |told| told.resolved());
            Loaded {
                found,
                accounts,
                crash,
                resume: prefs.resumed(snob_core::clock::now()),
                introduced: prefs.introduced,
                filters_open: prefs.filters_open,
                reels_muted: prefs.reels_muted,
                stories_advance: prefs.stories_advance,
                flags,
            }
        })
    }

    fn browsers(&self) -> Answer<Browsers> {
        let paths = self.paths.clone();
        #[cfg(feature = "testing")]
        let listed = self.listed;
        #[cfg(not(feature = "testing"))]
        let listed = None::<usize>;
        self.runtime.run(move || async move {
            let mut found: Vec<String> = Vec::new();
            for browser in browser::detect_all() {
                if !found.iter().any(|name| name == browser.name) {
                    found.push(browser.name.to_string());
                }
            }
            if let Some(count) = listed {
                found.truncate(count);
                for known in ["Chrome", "Edge", "Brave"] {
                    if found.len() < count && !found.iter().any(|name| name == known) {
                        found.push(known.to_string());
                    }
                }
            }
            let last = Prefs::load(&paths)
                .browser
                .filter(|last| found.contains(last));
            Browsers { found, last }
        })
    }

    fn sign_in_with(&self, session_id: Secret, browser: Option<String>) -> Answer<SignIn> {
        lock(&self.cursors).let_go();
        lock(&self.feed_cursors).let_go();
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let (engine, limits) = (self.engine.clone(), self.engine.limits());
        self.runtime.run(move || async move {
            tracing::info!(method = "paste", "signing in");
            // The session is sent as the browser it was copied from, which
            // the engine keeps following as that browser updates.
            let detected = match &browser {
                Some(name) => browser::detect_named(name),
                None => browser::detect(),
            };
            let Some(browser) = detected else {
                return failed(&paths, None, &anyhow::Error::new(login::NoBrowser));
            };
            // As `snob login` settles it, before anything is sent.
            let stored = match login::ready_store(secrets.clone(), &paths) {
                Ok(ready) => {
                    login::by_paste(
                        session_id.expose(),
                        Agent::of(&browser),
                        None,
                        ready.store,
                        &paths,
                        &CancelToken::default(),
                        limits.clone(),
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            match stored {
                Ok(stored) => {
                    Prefs::change(&paths, |prefs| {
                        prefs.browser = Some(browser.name.to_string());
                    });
                    let done = done(&paths, &secrets, stored.viewer, limits).await;
                    only_the_browser_in_use(&engine).await;
                    done
                }
                Err(e) => {
                    let pk = snob_core::session::Session::from_sessionid(
                        session_id.expose(),
                        "Mozilla/5.0",
                        snob_core::session::SessionOrigin::Paste,
                    )
                    .ok()
                    .map(|session| session.ds_user_id);
                    failed(&paths, pk, &e)
                }
            }
        })
    }

    fn sign_in_in_a_window(&self, renewing: Option<Pk>, stop: CancelToken) -> Answer<SignIn> {
        lock(&self.cursors).let_go();
        lock(&self.feed_cursors).let_go();
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let (engine, limits) = (self.engine.clone(), self.engine.limits());
        self.runtime.run(move || async move {
            tracing::info!(method = "browser", "signing in");
            let Some(browser) = browser::detect() else {
                return failed(&paths, None, &anyhow::Error::new(login::NoBrowser));
            };
            let renewing = renewing.map(|pk| Viewer {
                pk,
                username: account::load_registry(&paths)
                    .ok()
                    .and_then(|registry| account::username(&registry, pk).map(str::to_string)),
            });
            // Before the window opens: a login done in it would have
            // nowhere to go.
            let stored = match login::ready_store(secrets.clone(), &paths) {
                Ok(ready) => {
                    login::by_browser(
                        ByBrowser {
                            browser: &browser,
                            user_agent_pinned: false,
                            renewing: renewing.clone(),
                            method: login::Method::Browser,
                        },
                        ready.store,
                        &paths,
                        &stop,
                        limits.clone(),
                        async |opened: Opened<'_>| {
                            login::in_a_window(
                                &browser,
                                None,
                                opened.profile,
                                &stop,
                                &host::Unwatched,
                            )
                            .await
                        },
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            match stored {
                Ok(Some(stored)) => {
                    let done = done(&paths, &secrets, stored.viewer, limits).await;
                    only_the_browser_in_use(&engine).await;
                    done
                }
                Ok(None) => SignIn::GaveUp,
                // Closing the window is a change of mind.
                Err(e) if login::failure_of(&e) == Failure::WindowClosed => SignIn::GaveUp,
                Err(e) => failed(&paths, renewing.map(|viewer| viewer.pk), &e),
            }
        })
    }

    fn sign_out(&self, pk: Pk) -> Answer<Result<Vec<Account>, String>> {
        lock(&self.cursors).let_go();
        lock(&self.feed_cursors).let_go();
        self.reels.leave();
        let (paths, engine) = (self.paths.clone(), self.engine.clone());
        self.runtime.run(move || async move {
            tracing::info!("signing out");
            // Its jobs first, and their lock held until the session is gone.
            let (call, request) = leaving(pk);
            let ran = engine.run::<api::accounts::SignOut>(call, request).await;
            signed_out(&engine, &paths, pk, ran).await
        })
    }

    fn switch_to(&self, pk: Pk) -> Answer<Vec<Account>> {
        lock(&self.cursors).let_go();
        lock(&self.feed_cursors).let_go();
        self.reels.leave();
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            tracing::info!("changing the account in use");
            let request = api::accounts::use_account::Request {
                target: pk.to_string(),
            };
            // An account no longer listed, or no list of accounts at all, is
            // a switch to nobody: nothing changes and nothing failed.
            if let Err(failure) = engine
                .run::<api::accounts::UseAccount>(Call::quiet(Who::Pk(pk)), request)
                .await
                && failure.reason() != Some(snob_core::doc::error::Reason::NoSuchAccount)
                && failure.kind() != Outcome::NoSession
            {
                log::failed(&failure.into_error());
            }
            only_the_browser_in_use(&engine).await;
            signed_in(&engine).await
        })
    }

    fn paused_until(&self) -> Answer<Option<Epoch>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let request = api::accounts::status::Request {
                sections: snob_engine::accounts::status::Sections {
                    cooldown: true,
                    ..snob_engine::accounts::status::Sections::none()
                },
                update: false,
            };
            engine
                .run::<api::accounts::Status>(Call::quiet(Who::Active), request)
                .await
                .ok()
                .and_then(|report| {
                    report
                        .doc
                        .found
                        .cooldown
                        .flatten()
                        .filter(|cooldown| cooldown.active)
                        .and_then(|cooldown| cooldown.until)
                })
        })
    }

    fn expired_session(&self, check: SessionCheck) -> Answer<SessionChecked> {
        let (paths, engine) = (self.paths.clone(), self.engine.clone());
        self.runtime.run(move || async move {
            let Some(registry) = account::load_registry(&paths).ok() else {
                return SessionChecked::NoBrowserAnswer;
            };
            let Some(pk) = registry.active else {
                return SessionChecked::NoBrowserAnswer;
            };
            let account = paths.account(pk);
            let now = snob_core::clock::now();
            let through_a_browser = snob_engine::foundations::ig::a_client_would_use_a_page();
            // Without a browser there is none to start, and the check is a
            // request of its own: the day's, as ever.
            let starts_the_browser = check == SessionCheck::Opening && through_a_browser;
            if !account.anybody_signed_in()
                || (!starts_the_browser && Prefs::load(&paths).checked_lately(pk, now))
                // Nothing is sent in a pause, this included.
                || paused(&paths, pk).is_some()
            {
                return SessionChecked::NoBrowserAnswer;
            }
            let named = || Named {
                pk,
                username: registry
                    .get(pk)
                    .map(|account| snob_core::model::printable(&account.username))
                    .filter(|name| !name.is_empty()),
            };
            let found_dead = || {
                tracing::info!("the session no longer works");
                Prefs::change(&paths, |prefs| prefs.expired = Some(pk));
                SessionChecked::Expired(named())
            };
            let whoami = |offline| {
                engine.run::<api::accounts::Whoami>(
                    Call::quiet(Who::Pk(pk)),
                    api::accounts::whoami::Request { offline },
                )
            };
            let unknown = |e: &api::Failure| {
                tracing::debug!(error = %e.error(), "the session could not be asked about");
                SessionChecked::NoBrowserAnswer
            };
            // What is stored first, sending nothing: a session Instagram took
            // less than a day ago, at a login or a check on any front, is not
            // asked about again, unless its browser is being started, whose
            // first document answers for nothing more.
            match whoami(true).await {
                // Signed in, and no session kept: as good as dead.
                Ok(stored) if stored.doc.not_checked == Some(NotChecked::NoSession) => {
                    return found_dead();
                }
                Ok(stored) if stored.doc.not_checked == Some(NotChecked::SignedOut) => {
                    return SessionChecked::NoBrowserAnswer;
                }
                Ok(stored)
                    if !starts_the_browser
                        && checked_within_a_day(stored.doc.validated_at, now) =>
                {
                    return SessionChecked::NoBrowserAnswer;
                }
                Ok(_) => {}
                Err(e) => return unknown(&e),
            }
            tracing::info!(
                starts_the_browser,
                "asking whether the session still works"
            );
            match whoami(false).await {
                // Instagram took it, and the check marked it so.
                Ok(checked) if checked.doc.alive == Some(true) => {
                    // The tab the check went out from says the account's
                    // name and picture for nothing: a new picture is fetched
                    // here, and shown once the files are read again.
                    let front = host::Front {
                        notices: host::current_notices(),
                        ..host::Front::quiet()
                    };
                    match engine
                        .account(&Who::Pk(pk))
                        .and_then(|acting| acting.begin(front, WhenHeld::Refuse))
                    {
                        Ok(app) => {
                            snob_engine::accounts::viewer::look_again(&app, &account).await;
                        }
                        Err(e) => {
                            tracing::debug!(error = %e.error(), "the account was not looked at again");
                        }
                    }
                    if through_a_browser {
                        SessionChecked::BrowserAnswered
                    } else {
                        SessionChecked::NoBrowserAnswer
                    }
                }
                Ok(checked) if checked.outcome() == Outcome::NoSession => found_dead(),
                // A push-back, a cooldown, no network, a browser that did
                // not start, anything else: not known, and asked again
                // another time.
                Ok(_) => SessionChecked::NoBrowserAnswer,
                Err(e) => unknown(&e),
            }
        })
    }

    fn remember_method(&self, method: Option<Method>) {
        self.remember(move |prefs| {
            prefs.resume = method.map(|method| Resume {
                method,
                at: snob_core::clock::now(),
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use snob_core::session::{Session, SessionOrigin};

    use super::*;

    /// A sign-out whose jobs would not stop left the account signed in, and
    /// says so with the code it was logged under; one that failed once the
    /// account was signed out is logged, and the account is gone.
    #[test]
    fn a_sign_out_whose_jobs_will_not_stop_says_so() {
        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-desktop-sign-out-{}",
            std::process::id()
        ));
        let pk = Pk::new(42);
        let account = paths.account(pk);
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        account.admit_session(session.created_at).unwrap();
        secrets.session_of(&account).save(&session).unwrap();
        account::register_for_test(&paths, pk, "me", true).unwrap();
        let runtime = crate::runtime::Runtime::start().unwrap();
        let engine = runtime
            .block_on(snob_engine::Engine::open(snob_engine::EngineConfig {
                transport: snob_engine::Transport::Nothing,
                layout: snob_engine::Layout::LeaveAsIs,
                ..snob_engine::EngineConfig::new(paths.clone(), secrets.clone())
            }))
            .unwrap()
            .engine;
        let refused = || {
            Err(api::Failure::from(anyhow::anyhow!(
                "its jobs could not be stopped: the jobs did not answer"
            )))
        };

        let code = runtime
            .block_on(signed_out(&engine, &paths, pk, refused()))
            .expect_err("nothing was signed out");
        assert!(!code.is_empty(), "under the code it was logged as");
        assert!(account.anybody_signed_in(), "still signed in here");
        assert!(secrets.session_of(&account).load().unwrap().is_some());
        assert_eq!(runtime.block_on(signed_in(&engine)).len(), 1);

        account.sign_out().unwrap();
        let left = runtime
            .block_on(signed_out(&engine, &paths, pk, refused()))
            .expect("signed out, a profile left");
        assert!(left.is_empty(), "{left:?}");
    }

    /// The list of accounts gone (another process emptied or deleted it)
    /// while the app still shows an account: **its sign-out is refused and
    /// signs nobody out**, and above all not every account found on disk.
    #[test]
    fn a_sign_out_with_no_list_of_accounts_signs_nobody_else_out() {
        use snob_core::doc::error::Reason;
        use snob_engine::{EngineConfig, Layout, Transport};

        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-desktop-sign-out-unlisted-{}",
            std::process::id()
        ));
        let (me, other) = (Pk::new(42), Pk::new(43));
        for (pk, id) in [(me, "42%3Aabc%3A1"), (other, "43%3Aabc%3A1")] {
            let account = paths.account(pk);
            let session = Session::from_sessionid(id, "Mozilla/5.0", SessionOrigin::Paste).unwrap();
            account.admit_session(session.created_at).unwrap();
            secrets.session_of(&account).save(&session).unwrap();
        }
        let runtime = crate::runtime::Runtime::start().unwrap();
        let engine = runtime
            .block_on(snob_engine::Engine::open(EngineConfig {
                transport: Transport::Nothing,
                layout: Layout::LeaveAsIs,
                ..EngineConfig::new(paths.clone(), secrets.clone())
            }))
            .unwrap()
            .engine;

        let (call, request) = leaving(me);
        let ran = runtime.block_on(engine.run::<api::accounts::SignOut>(call, request));
        let reason = ran.as_ref().err().and_then(api::Failure::reason);
        assert_eq!(reason, Some(Reason::NoSuchAccount));
        for pk in [me, other] {
            let account = paths.account(pk);
            assert!(account.anybody_signed_in(), "{pk} still signed in here");
            assert!(secrets.session_of(&account).load().unwrap().is_some());
        }
        runtime
            .block_on(signed_out(&engine, &paths, me, ran))
            .expect_err("said: nothing was signed out");
    }

    /// The browser of an account not in use is let go of, never the one in
    /// use, and not one with a job of its own queued or running.
    #[test]
    fn only_an_account_not_in_use_and_with_no_job_going_loses_its_browser() {
        use snob_engine::local::paths::JobId;
        use snob_engine::{EngineConfig, Layout, Transport};

        let root = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(root.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-desktop-one-browser-{}",
            std::process::id()
        ));
        let (me, other) = (Pk::new(42), Pk::new(43));
        for (pk, name, id) in [(me, "me", "42%3Aabc%3A1"), (other, "other", "43%3Aabc%3A1")] {
            let account = paths.account(pk);
            let session = Session::from_sessionid(id, "Mozilla/5.0", SessionOrigin::Paste).unwrap();
            account.admit_session(session.created_at).unwrap();
            secrets.session_of(&account).save(&session).unwrap();
            account::register_for_test(&paths, pk, name, pk == me).unwrap();
        }
        let runtime = crate::runtime::Runtime::start().unwrap();
        let engine = runtime
            .block_on(snob_engine::Engine::open(EngineConfig {
                transport: Transport::Nothing,
                layout: Layout::LeaveAsIs,
                ..EngineConfig::new(paths.clone(), secrets.clone())
            }))
            .unwrap()
            .engine;

        assert_eq!(runtime.block_on(super::super::not_in_use(&engine)), [other]);

        // A job made a moment ago and not started yet: queued.
        let account = paths.account(other);
        assert!(account.create_jobs_dir().unwrap());
        let queued = JobId::parse("j0123456789ABCDEFGHJKMNPQRS").unwrap();
        std::fs::create_dir(account.job_dir(&queued)).unwrap();
        assert!(
            runtime
                .block_on(super::super::not_in_use(&engine))
                .is_empty()
        );

        // And the other way round once the other one is in use.
        runtime.block_on(async {
            let request = api::accounts::use_account::Request {
                target: other.to_string(),
            };
            engine
                .run::<api::accounts::UseAccount>(Call::quiet(Who::Pk(other)), request)
                .await
                .unwrap();
        });
        assert_eq!(runtime.block_on(super::super::not_in_use(&engine)), [me]);
    }
}
