//! The app's backend on the real engine, against the fake Instagram: what a
//! screen is answered when a person signs in, changes account and signs out,
//! and what is written down while it happens.
//!
//! No window, and no browser started: the engine sends from `reqwest` in a
//! sandbox, as the command line's own sandboxed tests do. A browser has to
//! be installed all the same, since a pasted session is sent as one.

#![cfg(feature = "testing")]

use std::sync::{Arc, OnceLock};

use snob_core::Pk;
use snob_core::secret::Secret;
use snob_desktop::backend::engine::EngineBackend as Engine;
use snob_desktop::backend::{
    Account, AuthBackend, AutomationsBackend, ProfileBackend, ScansBackend, SessionCheck,
    SessionChecked, SignIn, Storage, StorageBackend,
};
use snob_desktop::runtime::Runtime;
use snob_desktop::state::flow::{Found, Update};
use snob_desktop::state::prefs::Prefs;
use snob_engine::accounts::login::Failure;
use snob_engine::browser;
use snob_engine::local::storage::Kind;
use snob_engine::platform::log;
use snob_engine::sandbox::Sandbox;
use snob_fake_ig::world::{self, World};
use tempfile::TempDir;

/// The one fake Instagram of this process, which every client is pointed at
/// once: served from a thread of its own, since the app's runtime is not
/// the tests'.
fn world() -> &'static World {
    static WORLD: OnceLock<World> = OnceLock::new();
    WORLD.get_or_init(|| {
        let (said, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime for the fake Instagram");
            runtime.block_on(async {
                let world = World::new();
                let server = world.serve_rest().await;
                said.send((world, server.uri())).expect("somebody waiting");
                std::future::pending::<()>().await;
            });
        });
        let (world, address) = heard.recv().expect("the fake Instagram started");
        snob_engine::foundations::ig::point_every_client_at(address.parse().expect("an address"))
            .expect("pointed once");
        world
    })
}

/// The log of this process, written as the app writes it: one for every
/// test, since a subscriber is the process's.
fn logged() -> &'static (TempDir, log::Detail, Arc<log::Files>) {
    static LOG: OnceLock<(TempDir, log::Detail, Arc<log::Files>)> = OnceLock::new();
    LOG.get_or_init(|| {
        use tracing_subscriber::layer::SubscriberExt as _;
        use tracing_subscriber::util::SubscriberInitExt as _;

        let root = tempfile::tempdir().unwrap();
        let paths = snob_engine::local::paths::AppPaths::rooted_at(root.path());
        let started = log::start(&paths, None).unwrap();
        let files = started.layer.files();
        tracing_subscriber::registry().with(started.layer).init();
        (root, started.detail, files)
    })
}

/// An app's backend in a sandbox of its own, or none, said, where no
/// browser is installed.
fn backend() -> Option<(TempDir, Sandbox, Engine)> {
    let (root, sandbox) = sandbox()?;
    let engine = opened_on(&sandbox);
    Some((root, sandbox, engine))
}

/// A sandbox of its own with nothing in it yet, or none, said, where no
/// browser is installed.
fn sandbox() -> Option<(TempDir, Sandbox)> {
    world();
    if browser::detect().is_none() {
        let required = snob_engine::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER");
        assert!(!required, "no browser is installed, and one is required");
        eprintln!("no browser is installed; skipping");
        return None;
    }
    let root = tempfile::tempdir().unwrap();
    let sandbox = Sandbox::under(root.path(), None, false).unwrap();
    sandbox.paths.ensure_dirs().unwrap();
    Some((root, sandbox))
}

/// The app's backend on the engine of `sandbox`, opened as the app opens it,
/// with no `snob` beside it.
fn opened_on(sandbox: &Sandbox) -> Engine {
    let runtime = Arc::new(Runtime::start().unwrap());
    let (_, detail, files) = logged();
    let engine = snob_desktop::backend::engine::open(
        &runtime,
        sandbox.paths.clone(),
        sandbox.secrets(),
        None,
    )
    .expect("the engine opens");
    Engine::new(
        engine,
        runtime,
        (detail.clone(), Arc::clone(files)),
        "snob desktop, in a test".to_string(),
    )
}

/// A `sessionid` of `pk`, told apart from every other test's by `tag`.
fn session_id(pk: u64, tag: &str) -> String {
    format!("{pk}%3A{tag}AbCdEfGh%3A20")
}

fn sign_in(engine: &Engine, session_id: &str) -> SignIn {
    engine
        .sign_in_with(Secret::new(session_id.to_string()), None)
        .blocking_recv()
        .expect("the engine answers")
}

fn signed_in(engine: &Engine, session_id: &str) -> Account {
    match sign_in(engine, session_id) {
        SignIn::Done(account) => account,
        other => panic!("the sign-in ended as {other:?}"),
    }
}

#[test]
fn a_new_computer_has_nobody_and_a_pasted_id_signs_its_account_in() {
    let Some((_root, _sandbox, engine)) = backend() else {
        return;
    };
    let loaded = engine.load().blocking_recv().unwrap();
    assert_eq!(loaded.found, Found::Nobody);
    assert!(loaded.accounts.is_empty());
    assert_eq!(loaded.crash, None);

    let account = signed_in(&engine, &session_id(world::ME, "first"));

    assert_eq!(account.named.pk, Pk::new(world::ME));
    assert_eq!(account.named.username.as_deref(), Some("me"));
    assert_eq!(account.full_name.as_deref(), Some("Invented me"));
    assert_eq!(account.biography.as_deref(), Some("the invented bio of me"));
    assert!(account.active);
    let picture = account.picture.clone().expect("its picture was fetched");
    assert!(std::fs::read(picture).unwrap().starts_with(b"\xff\xd8\xff"));

    // What the next start finds, from files alone.
    let loaded = engine.load().blocking_recv().unwrap();
    assert_eq!(loaded.found, Found::SignedIn(account.named.clone()));
    assert_eq!(loaded.accounts, [account]);
}

/// A computer a snob from before several accounts signed in on: one session
/// and one database in the data directory, and no list of accounts. The
/// app's start opens the engine, which moves them under the account, as the
/// command line's does, before anything reads who is signed in.
#[test]
fn an_app_started_on_an_old_layout_finds_its_account() {
    use snob_core::session::{Session, SessionOrigin};

    let Some((_root, sandbox)) = sandbox() else {
        return;
    };
    let paths = &sandbox.paths;
    let me = paths.account(Pk::new(world::ME));
    let secrets = sandbox.secrets();
    let session = Session::from_sessionid(
        &session_id(world::ME, "older"),
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64)",
        SessionOrigin::Paste,
    )
    .unwrap();
    // Written as the account's own and moved where the old layout kept it:
    // the two files are one format.
    secrets.session_of(&me).save(&session).unwrap();
    std::fs::rename(me.session_file(), paths.data_dir().join("session.json")).unwrap();
    std::fs::remove_dir_all(me.dir()).unwrap();
    assert!(snob_engine::local::layout::pending(paths));

    let engine = opened_on(&sandbox);

    assert!(!snob_engine::local::layout::pending(paths));
    let loaded = engine.load().blocking_recv().unwrap();
    assert!(
        matches!(&loaded.found, Found::SignedIn(named) if named.pk == Pk::new(world::ME)),
        "{:?}",
        loaded.found
    );
}

/// The engine's notices for the person (a warning a walk gives, say) are
/// written in the app's log once it has started, where a diagnostic report
/// finds them: the app has no standard error to write them to.
#[test]
fn engine_notices_reach_the_log() {
    let Some((_root, _sandbox, _engine)) = backend() else {
        return;
    };
    snob_engine::foundations::host::warn("a warning told in a test, Qx7");

    let (_, _, files) = logged();
    assert!(
        files
            .recent(1000)
            .iter()
            .any(|line| line.contains("a warning told in a test, Qx7")),
        "the warning is in no line of the log"
    );
}

#[test]
fn a_session_instagram_rejects_is_a_failure_with_a_code_the_log_holds() {
    let Some((_root, _sandbox, engine)) = backend() else {
        return;
    };
    let dead = session_id(world::ME, "rejected");
    world().refuse(&dead);

    let SignIn::Failed { why, id, until } = sign_in(&engine, &dead) else {
        panic!("a rejected session signs nobody in");
    };

    assert_eq!(why, Failure::Rejected);
    assert_eq!(until, None);
    let (_, _, files) = logged();
    let lines = files.recent(500);
    assert!(
        lines.iter().any(|line| line.contains(&id)),
        "the code {id} is in no line of the log"
    );
    assert_eq!(engine.load().blocking_recv().unwrap().found, Found::Nobody);
}

#[test]
fn what_is_pasted_wrong_is_refused_before_anything_is_sent() {
    let Some((_root, _sandbox, engine)) = backend() else {
        return;
    };
    let SignIn::Failed { why, .. } = sign_in(&engine, "not a session id") else {
        panic!("that is no session");
    };
    assert_eq!(why, Failure::Malformed);
}

#[test]
fn accounts_are_changed_between_and_signed_out_one_at_a_time() {
    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    signed_in(&engine, &session_id(world::ME, "two"));
    let someone = signed_in(&engine, &session_id(world::SOMEONE, "two"));
    assert!(someone.active, "the account that signed in last is in use");

    let names = |accounts: &[Account]| -> Vec<(u64, bool)> {
        accounts
            .iter()
            .map(|a| (a.named.pk.get(), a.active))
            .collect()
    };
    let loaded = engine.load().blocking_recv().unwrap();
    assert_eq!(
        names(&loaded.accounts),
        [(world::SOMEONE, true), (world::ME, false)],
        "the one in use first"
    );

    let switched = engine
        .switch_to(Pk::new(world::ME))
        .blocking_recv()
        .unwrap();
    assert_eq!(
        names(&switched),
        [(world::ME, true), (world::SOMEONE, false)]
    );

    // Signing the one in use out leaves the other, and in use.
    let left = engine
        .sign_out(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("signed out");
    assert_eq!(names(&left), [(world::SOMEONE, true)]);
    let me = sandbox.paths.account(Pk::new(world::ME));
    assert!(!me.viewer_card().exists(), "its card went with its session");
    assert_eq!(
        engine.load().blocking_recv().unwrap().found,
        Found::SignedIn(someone.named.clone())
    );

    let nobody = engine
        .sign_out(Pk::new(world::SOMEONE))
        .blocking_recv()
        .unwrap()
        .expect("signed out");
    assert!(nobody.is_empty());
    assert_eq!(engine.load().blocking_recv().unwrap().found, Found::Nobody);
}

/// The account in use signed out by another process (a `snob logout` in a
/// terminal) while the view still believes it acts as it: **a call that
/// acts as an account is refused** rather than made as the account still
/// signed in here, whose lists would then be walked with no question asked
/// (the view asks from its own idea of the viewer). Once the view reads
/// again who is signed in, it acts as that one.
#[test]
fn a_call_as_an_account_signed_out_elsewhere_is_refused_not_made_as_another() {
    use snob_desktop::backend::{NotStarted, Unread, Walked};
    use snob_desktop::state::flow::Named;
    use snob_desktop::state::profile::Side;
    use snob_engine::api::CancelToken;

    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    let me = signed_in(&engine, &session_id(world::ME, "left")).named;
    let gone = signed_in(&engine, &session_id(world::SOMEONE, "gone")).named;
    snob_engine::browser::owner::sign_out(&sandbox.paths, &[gone.pk]);
    let active = || {
        snob_engine::session::account::load_registry(&sandbox.paths)
            .unwrap()
            .active
    };
    assert_eq!(active(), Some(gone.pk), "the pointer still names it");

    // The view believes it is `gone`, and asks for `me`'s lists: another
    // account's to it, whose yes it gave as `gone`.
    let (walked, shown) = tokio::sync::watch::channel(Walked::default());
    let listed = engine
        .list(
            me.clone(),
            Side::Followers,
            gone.pk,
            walked,
            CancelToken::default(),
        )
        .blocking_recv()
        .unwrap();
    assert_eq!(listed, Err(Unread::NoSession));
    assert!(shown.borrow().people.is_empty(), "nothing was read");
    let cost = engine
        .scan_cost(me.clone(), gone.pk)
        .blocking_recv()
        .unwrap();
    assert_eq!(cost.map(|_| ()), Err(Unread::NoSession));
    let started = engine
        .start_scan(me.clone(), gone.pk)
        .blocking_recv()
        .unwrap();
    assert_eq!(started.map(|_| ()), Err(NotStarted::NoSession));
    for pk in [me.pk, gone.pk] {
        let going = snob_engine::jobs::scan::going(&sandbox.paths.account(pk));
        assert!(matches!(going, Ok(None)), "no job was started: {going:?}");
    }
    // Nor is anything else read as the account left.
    let someone = Named {
        pk: gone.pk,
        username: Some("someone".to_string()),
    };
    assert_eq!(
        engine
            .profile(someone, gone.pk)
            .blocking_recv()
            .unwrap()
            .map(|_| ()),
        Err(Unread::NoSession)
    );
    // The view believing `me` is refused too, while `me` is not in use.
    let cost = engine.scan_cost(me.clone(), me.pk).blocking_recv().unwrap();
    assert_eq!(cost.map(|_| ()), Err(Unread::NoSession));

    // The view reads again who is signed in: `me`, which it acts as now.
    let loaded = engine.load().blocking_recv().unwrap();
    assert_eq!(loaded.found, Found::SignedIn(me.clone()));
    assert_eq!(active(), Some(me.pk));
    let cost = engine.scan_cost(me.clone(), me.pk).blocking_recv().unwrap();
    assert!(cost.is_ok(), "{cost:?}");
    let cost = engine.scan_cost(me, gone.pk).blocking_recv().unwrap();
    assert_eq!(cost.map(|_| ()), Err(Unread::NoSession), "never as `gone`");
}

/// What happened on a real machine: Instagram pushed back on the login's
/// second request, the one that reads the name, so the session came back
/// with none, and the welcome and the menu named the account by its number
/// until the files were read again. A sign-in in a pause, whose check is
/// skipped, comes back the same way, and is how it is made here.
#[test]
fn a_sign_in_whose_check_read_no_name_is_named_as_the_list_of_accounts_names_it() {
    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    signed_in(&engine, &session_id(world::ME, "named"));
    engine
        .sign_out(Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("signed out");

    let account = sandbox.paths.account(Pk::new(world::ME));
    snob_engine::session::budget::start_cooldown_for_test(
        &account,
        "rate_limit",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();

    let again = signed_in(&engine, &session_id(world::ME, "named-again"));

    assert_eq!(again.named.username.as_deref(), Some("me"));
    let loaded = engine.load().blocking_recv().unwrap();
    assert_eq!(
        loaded.accounts.first().map(|account| &account.named),
        Some(&again.named),
        "the same name a start reads from the files"
    );
}

#[test]
fn an_account_whose_session_was_found_dead_is_asked_back_by_name() {
    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    let account = signed_in(&engine, &session_id(world::ME, "expires"));
    Prefs::change(&sandbox.paths, |prefs| {
        prefs.expired = Some(Pk::new(world::ME))
    });

    assert_eq!(
        engine.load().blocking_recv().unwrap().found,
        Found::Expired(account.named.clone())
    );

    // Signing in again as it is what clears it.
    signed_in(&engine, &session_id(world::ME, "renewed"));
    assert_eq!(
        engine.load().blocking_recv().unwrap().found,
        Found::SignedIn(account.named)
    );
}

#[test]
fn no_session_id_reaches_the_log_or_the_diagnostic_report() {
    let Some((_root, _sandbox, engine)) = backend() else {
        return;
    };
    let secret = session_id(world::ME, "PrivateTokenZq");
    signed_in(&engine, &secret);
    let dead = session_id(world::SOMEONE, "PrivateTokenZq");
    world().refuse(&dead);
    sign_in(&engine, &dead);

    let (_, _, files) = logged();
    let lines = files.recent(1000);
    assert!(!lines.is_empty(), "signing in is logged");
    let report = engine.diagnostic_report().blocking_recv().unwrap();
    for written in lines.iter().chain([&report]) {
        assert!(!written.contains("PrivateTokenZq"), "{written}");
    }
    // And the report names nobody.
    assert!(
        !report.contains("@me") && !report.contains("@someone"),
        "{report}"
    );
}

#[test]
fn nothing_newer_is_offered_until_the_app_has_a_release() {
    let Some((_root, _sandbox, engine)) = backend() else {
        return;
    };
    assert_eq!(
        engine.check_for_update().blocking_recv().unwrap(),
        Update::None
    );
    assert_eq!(engine.paused_until().blocking_recv().unwrap(), None);
}

#[test]
fn a_session_is_asked_about_once_a_day_and_one_found_dead_is_asked_back() {
    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    let id = session_id(world::ME, "dies");
    let account = signed_in(&engine, &id);
    let asked = || {
        engine
            .expired_session(SessionCheck::Later)
            .blocking_recv()
            .unwrap()
    };
    assert_eq!(
        asked(),
        SessionChecked::NoBrowserAnswer,
        "it just signed in"
    );

    // Dead from now on, which nobody finds out within the day: nothing is
    // sent to ask.
    world().refuse(&id);
    assert_eq!(asked(), SessionChecked::NoBrowserAnswer);
    assert_eq!(
        engine.load().blocking_recv().unwrap().found,
        Found::SignedIn(account.named.clone())
    );

    // A day later it is asked about, and found dead.
    a_day_passes(&sandbox);
    assert_eq!(asked(), SessionChecked::Expired(account.named.clone()));
    assert_eq!(
        engine.load().blocking_recv().unwrap().found,
        Found::Expired(account.named)
    );
}

/// Without a browser there is none to start, so a window's opening asks no
/// more than the day's check does.
#[test]
fn a_windows_opening_asks_nothing_within_the_day_where_no_browser_sends() {
    let Some((_root, _sandbox, engine)) = backend() else {
        return;
    };
    let id = session_id(world::ME, "opens");
    signed_in(&engine, &id);
    world().refuse(&id);
    assert_eq!(
        engine
            .expired_session(SessionCheck::Opening)
            .blocking_recv()
            .unwrap(),
        SessionChecked::NoBrowserAnswer,
        "nothing was sent to find it dead, and no browser is up"
    );
}

/// Takes a day off every moment the account's session was found to work:
/// what the app noted at its sign-in and the session's own `validated_at`.
fn a_day_passes(sandbox: &Sandbox) -> snob_core::Epoch {
    let a_day_ago = |at: snob_core::Epoch| snob_core::Epoch::new(at.get() - 25 * 60 * 60);
    Prefs::change(&sandbox.paths, |prefs| {
        for checked in &mut prefs.checked {
            checked.at = a_day_ago(checked.at);
        }
    });
    let store = sandbox
        .secrets()
        .session_of(&sandbox.paths.account(Pk::new(world::ME)));
    let mut session = store.load().unwrap().expect("a session is stored");
    let validated = a_day_ago(session.validated_at.expect("the sign-in checked it"));
    session.validated_at = Some(validated);
    store.save(&session).unwrap();
    validated
}

/// **The day's check is whoami's**: a session Instagram takes is marked
/// validated where it is stored, as `snob whoami` marks it, and that is
/// what the next day's check reads.
#[test]
fn the_apps_daily_check_moves_validated_at() {
    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    signed_in(&engine, &session_id(world::ME, "daily"));
    let before = a_day_passes(&sandbox);
    let validated = || {
        sandbox
            .secrets()
            .session_of(&sandbox.paths.account(Pk::new(world::ME)))
            .load()
            .unwrap()
            .expect("a session is stored")
            .validated_at
    };

    assert_eq!(
        engine
            .expired_session(SessionCheck::Later)
            .blocking_recv()
            .unwrap(),
        SessionChecked::NoBrowserAnswer,
        "sent, but from no browser"
    );
    let moved = validated().expect("still validated");
    assert!(moved > before, "{moved:?} after {before:?}");
    assert!(
        Prefs::load(&sandbox.paths)
            .checked
            .iter()
            .all(|checked| checked.at < moved),
        "the check notes nothing of the app's own"
    );

    // The next start the same day reads the move and asks nothing.
    world().refuse(&session_id(world::ME, "daily"));
    assert_eq!(
        engine
            .expired_session(SessionCheck::Later)
            .blocking_recv()
            .unwrap(),
        SessionChecked::NoBrowserAnswer
    );
    assert_eq!(validated(), Some(moved));
}

#[test]
fn a_pasted_session_is_kept_as_the_browser_it_was_said_to_come_from() {
    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    let browsers = engine.browsers().blocking_recv().unwrap();
    assert!(!browsers.found.is_empty(), "one is installed");
    assert_eq!(browsers.last, None, "none was chosen yet");

    // The last one found: with several installed, not the one preferred.
    let chosen = browsers.found.last().unwrap().clone();
    let outcome = engine
        .sign_in_with(
            Secret::new(session_id(world::ME, "browser")),
            Some(chosen.clone()),
        )
        .blocking_recv()
        .unwrap();
    assert!(matches!(outcome, SignIn::Done(_)), "{outcome:?}");

    // What the engine follows as that browser updates is its name, kept
    // with the session.
    let account = sandbox.paths.account(Pk::new(world::ME));
    let session = sandbox
        .secrets()
        .session_of(&account)
        .load()
        .unwrap()
        .expect("a session is stored");
    assert_eq!(session.browser.as_deref(), Some(chosen.as_str()));
    assert!(!session.user_agent_pinned);
    assert_eq!(
        engine.browsers().blocking_recv().unwrap().last,
        Some(chosen),
        "offered first the next time"
    );

    let outcome = engine
        .sign_in_with(
            Secret::new(session_id(world::SOMEONE, "browser")),
            Some("Netscape".to_string()),
        )
        .blocking_recv()
        .unwrap();
    assert!(
        matches!(
            outcome,
            SignIn::Failed {
                why: Failure::NoBrowser,
                ..
            }
        ),
        "a browser that is not installed is none: {outcome:?}"
    );
}

#[test]
fn what_is_kept_is_measured_for_every_account_here_and_clearing_or_forgetting_keeps_the_session() {
    let Some((_root, _sandbox, engine)) = backend() else {
        return;
    };
    let me = signed_in(&engine, &session_id(world::ME, "kept"));
    signed_in(&engine, &session_id(world::SOMEONE, "kept"));
    engine
        .sign_out(Pk::new(world::SOMEONE))
        .blocking_recv()
        .unwrap()
        .expect("signed out");

    let cache = |storage: &Storage| {
        storage
            .kinds
            .iter()
            .find(|(kind, _)| *kind == Kind::Cache)
            .map(|(_, size)| size.bytes)
            .unwrap()
    };
    let storage = engine.storage().blocking_recv().unwrap();
    assert_eq!(storage.kinds.len(), Kind::ALL.len());
    assert!(cache(&storage) > 0, "the account's picture is kept there");
    let disk = storage.disk.expect("the disk is said");
    assert!(disk.free <= disk.total && disk.total > 0);
    let named: Vec<_> = storage
        .accounts
        .iter()
        .map(|held| (held.pk, held.username.as_deref(), held.signed_in))
        .collect();
    assert_eq!(
        named,
        [
            (Pk::new(world::ME), Some("me"), true),
            (Pk::new(world::SOMEONE), Some("someone"), false),
        ],
        "an account signed out is listed after those signed in, said as such"
    );
    let mine = &storage.accounts[0];
    assert!(mine.history.bytes > 0, "its database");
    assert_eq!(
        mine.cache.bytes,
        cache(&storage),
        "the only cache is the account's"
    );

    let cleared = engine
        .clear_cache(Some(Pk::new(world::ME)))
        .blocking_recv()
        .unwrap();
    assert!(cleared.whole);
    assert_eq!(cleared.freed.bytes, mine.cache.bytes);
    assert_eq!(cache(&engine.storage().blocking_recv().unwrap()), 0);

    // A directory with nothing of an account's left in it is not listed.
    std::fs::create_dir_all(_sandbox.paths.account(Pk::new(77)).dir()).unwrap();
    assert_eq!(engine.storage().blocking_recv().unwrap().accounts.len(), 2);

    let forgotten = engine.forget_history(None).blocking_recv().unwrap();
    assert_eq!((forgotten.busy, forgotten.failed), (0, 0));
    let after = engine.storage().blocking_recv().unwrap();
    assert_eq!(after.accounts.len(), 2, "no account's directory goes");
    assert_eq!(
        engine.load().blocking_recv().unwrap().found,
        Found::SignedIn(me.named),
        "the session stays"
    );
}

/// A profile page is `snob profile`'s read, less the stories, and `snob
/// pfp`'s picture: its small picture, its covers and its largest picture are
/// kept in the account's cache, where a clearing finds them.
#[test]
fn a_profile_page_reads_through_the_engine_and_keeps_its_pictures_in_the_cache() {
    use snob_desktop::state::flow::Named;

    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    signed_in(&engine, &session_id(world::ME, "profile"));
    let someone = Named {
        pk: Pk::new(world::SOMEONE),
        username: Some("someone".to_string()),
    };

    let profile = engine
        .profile(someone.clone(), Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the profile is read");
    assert_eq!(profile.named, someone);
    assert!(profile.read);
    assert_eq!(profile.visible, Some(true));
    let titles: Vec<&str> = profile
        .highlights
        .iter()
        .map(|h| h.title.as_str())
        .collect();
    assert_eq!(titles, ["Trips", "Food"]);

    let cache = sandbox.paths.account(Pk::new(world::ME)).cache_dir();
    let picture = profile.picture.expect("its small picture");
    assert!(picture.starts_with(&cache), "{}", picture.display());
    for cover in profile.highlights.iter().filter_map(|h| h.cover.as_ref()) {
        assert!(
            cover.starts_with(cache.join("highlights")),
            "{}",
            cover.display()
        );
    }

    let largest = engine
        .full_picture(someone.clone(), Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("its largest picture");
    assert!(
        largest.starts_with(cache.join("full")),
        "{}",
        largest.display()
    );
    let bytes = engine
        .picture_bytes(someone.clone(), Pk::new(world::ME))
        .blocking_recv()
        .unwrap();
    assert_eq!(
        bytes.as_deref(),
        Some(std::fs::read(&largest).unwrap().as_slice())
    );

    let kept = engine
        .profile_kept(someone, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("what the read answered is kept");
    assert_eq!(kept.followers, profile.followers);
}

/// Where a profile's largest picture is, as its page read named it, is kept
/// in the account's cache: **an app started again finds the picture its page
/// offers**, rather than only its small one.
#[test]
fn a_largest_picture_is_found_after_a_restart() {
    use snob_desktop::state::flow::Named;

    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    signed_in(&engine, &session_id(world::ME, "restart"));
    let someone = Named {
        pk: Pk::new(world::SOMEONE),
        username: Some("someone".to_string()),
    };
    let profile = engine
        .profile(someone.clone(), Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("the profile is read");
    let small = profile.picture.expect("its small picture");
    drop(engine);

    let again = opened_on(&sandbox);
    let largest = again
        .full_picture(someone, Pk::new(world::ME))
        .blocking_recv()
        .unwrap()
        .expect("its largest picture");
    let cache = sandbox.paths.account(Pk::new(world::ME)).cache_dir();
    assert!(
        largest.starts_with(cache.join("full")),
        "the largest, not the small one at {}: {}",
        small.display(),
        largest.display()
    );
}

/// What a scan would cost is priced as the walk will send it, from a page or
/// not, as the command line's dry run and the MCP server price it
/// (`a_client_would_use_a_page`): never from the environment alone.
#[test]
fn a_scan_is_priced_as_the_command_line_prices_the_same_walk() {
    use snob_core::model::{ListKind, StopReason, User};
    use snob_desktop::state::flow::Named;
    use snob_engine::fixtures::{self, SnapshotSeed};

    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    signed_in(&engine, &session_id(world::ME, "priced"));
    let me = sandbox.paths.account(Pk::new(world::ME));
    let db = me.db_file();
    let someone = Pk::new(world::SOMEONE);
    // Both lists of `someone` stored days ago, two thousand long each: a
    // walk long enough that sending from a page shows in the time.
    fixtures::upsert_user_at(&db, &User::named(someone, "someone")).unwrap();
    for kind in [ListKind::Followers, ListKind::Following] {
        fixtures::seed_snapshot_at(
            &db,
            &SnapshotSeed {
                account: someone,
                is_self: false,
                kind,
                declared: Some(2_000),
                members: &[],
                cursor: None,
                reason: StopReason::Completed,
            },
        )
        .unwrap();
    }
    snob_engine::actions::history::shift_snapshot_times_for_test(
        &me,
        Some(someone),
        None,
        3 * 24 * 3600,
    )
    .unwrap();

    let cost = engine
        .scan_cost(
            Named {
                pk: someone,
                username: Some("someone".to_string()),
            },
            Pk::new(world::ME),
        )
        .blocking_recv()
        .unwrap()
        .expect("a cost");

    let priced = |browser: bool| {
        let job = snob_engine::jobs::scan::ScanJob {
            target: Some("someone".to_string()),
        };
        snob_engine::actions::lists::estimate::estimate_for(
            &sandbox.secrets().session_of(&me),
            &me,
            &job.query(),
            &[ListKind::Followers, ListKind::Following],
            browser,
        )
        .unwrap()
        .1
        .seconds
    };
    let page = snob_engine::foundations::ig::a_client_would_use_a_page();
    assert_ne!(priced(page), priced(!page), "the page shows in the time");
    assert_eq!(cost.seconds, priced(page));
}

/// "Run now" of an automation that is not finished is refused as `snob
/// watch start` and `snob_automation_run` refuse it, saying what is
/// missing, and nothing is started.
#[test]
fn an_automation_that_cannot_run_is_refused_as_the_command_line_refuses_it() {
    use snob_core::automation::{Account as Whose, Automation, Read, Step};

    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    let mut unfinished = Automation::new("a1", "Half made");
    unfinished.insert(
        Step::Read {
            account: Some(Whose::own(Some(Pk::new(world::ME)))),
            what: Read::Lists,
            changes: None,
        },
        (0, 0),
    );
    snob_engine::fixtures::save_automation_file(&sandbox.paths, &unfinished).unwrap();

    let refused = engine
        .run_automation("a1".to_string())
        .blocking_recv()
        .unwrap()
        .expect_err("not started");
    assert_eq!(refused, snob_desktop::backend::RunRefused::CannotRun);
    assert!(
        snob_engine::automation::automations::runs(
            &sandbox.paths,
            "a1",
            5,
            snob_core::clock::now()
        )
        .unwrap_or_default()
        .is_empty(),
        "no run began"
    );
}

/// One whose lists another already reads is refused too, from **one read of
/// its problems among the others**, and a finished one is not started by a
/// test build: no run of either begins.
#[test]
fn an_automation_another_already_reads_for_is_refused_and_none_is_started() {
    use snob_core::automation::{Account as Whose, Automation, Read, Step};
    use snob_core::watch::schedule::Spec;

    let Some((_root, sandbox, engine)) = backend() else {
        return;
    };
    let lists = |id: &str| {
        let mut automation = Automation::new(id, id);
        let trigger = automation.insert(
            Step::Schedule {
                when: Spec {
                    every: Some(std::time::Duration::from_secs(6 * 3600)),
                    ..Spec::default()
                },
            },
            (0, 0),
        );
        let action = automation.insert(
            Step::Read {
                account: Some(Whose::own(Some(Pk::new(world::ME)))),
                what: Read::Lists,
                changes: None,
            },
            (260, 0),
        );
        automation.connect(trigger, action).unwrap();
        automation
    };
    let run = |id: &str| {
        engine
            .run_automation(id.to_string())
            .blocking_recv()
            .unwrap()
            .expect_err("not started")
    };
    snob_engine::fixtures::save_automation_file(&sandbox.paths, &lists("a1")).unwrap();
    assert_ne!(
        run("a1"),
        snob_desktop::backend::RunRefused::CannotRun,
        "finished alone"
    );
    snob_engine::fixtures::save_automation_file(&sandbox.paths, &lists("a2")).unwrap();
    for id in ["a1", "a2"] {
        let refused = run(id);
        assert_eq!(refused, snob_desktop::backend::RunRefused::CannotRun);
        assert!(
            snob_engine::automation::automations::runs(
                &sandbox.paths,
                id,
                5,
                snob_core::clock::now()
            )
            .unwrap_or_default()
            .is_empty(),
            "no run began"
        );
    }
}
