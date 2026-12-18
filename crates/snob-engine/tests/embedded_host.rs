//! The next front, as a test: a host that links the engine and owns nothing
//! of a terminal. It opens the engine with no signal handler, no binary to
//! start and no browser (`Transport::PlainHttp`), and holds the door to what
//! such a host needs: its own stop, calls that come and go on one account, a
//! cooldown that starts nothing, a start refused for want of a helper, and
//! one engine per process.
//!
//! **Each test is a process of its own** (nextest's way, which CI runs):
//! the engine is opened once a process, its stop is the process's root and
//! closing it cancels that root, so under `cargo test`, where the tests
//! share one process, a second test's open is refused outside a `testing`
//! build, and in one runs under a root an earlier test canceled.

use std::sync::{Arc, Mutex};

use snob_core::Pk;
use snob_core::doc::error::Reason;
use snob_core::outcome::Outcome;
use snob_core::session::{Session, SessionOrigin};
use snob_engine::api::{CancelToken, Failure, Front, Notices, WhenHeld, Who};
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::SecretStore;
use snob_engine::platform::system::{exe, interrupt};
use snob_engine::{Engine, EngineConfig, Helper, Layout, Opened, Transport};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

/// What the engine said outside any call, kept for the test to read.
#[derive(Default)]
struct Kept(Mutex<Vec<String>>);

impl Notices for Kept {
    fn info(&self, line: &str) {
        self.0.lock().unwrap().push(line.to_string());
    }

    fn warn(&self, line: &str) {
        self.0.lock().unwrap().push(format!("warning: {line}"));
    }
}

impl Kept {
    fn said(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

/// A host's config: `paths` and their own secrets, nothing to start, no
/// browser, nobody waiting, the host's own stop and notices.
fn host(paths: &AppPaths, stop: &CancelToken, notices: Arc<Kept>) -> EngineConfig {
    paths.ensure_dirs().unwrap();
    let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
        "snob-ig-test-embedded-host-{}",
        std::process::id()
    ));
    EngineConfig {
        helper: None,
        transport: Transport::PlainHttp,
        layout: Layout::Settle,
        attended: false,
        notices,
        stop: stop.clone(),
        ..EngineConfig::new(paths.clone(), secrets)
    }
}

/// An engine opened on a directory of its own, with its stop.
async fn opened() -> (tempfile::TempDir, Engine, CancelToken, Arc<Kept>) {
    let tmp = tempfile::tempdir().unwrap();
    let stop = CancelToken::default();
    let notices = Arc::new(Kept::default());
    let Opened { engine, .. } = Engine::open(host(
        &AppPaths::rooted_at(tmp.path()),
        &stop,
        notices.clone(),
    ))
    .await
    .expect("the engine opens");
    (tmp, engine, stop, notices)
}

/// Account `pk` signed in on `engine`'s directory by its files alone, made
/// the active one.
fn signed_in(engine: &Engine, pk: u64) -> AccountPaths {
    let me = engine.paths().account(Pk::new(pk));
    let session = Session::from_sessionid(&format!("{pk}%3Aabc%3A1"), UA, SessionOrigin::Paste)
        .expect("a session");
    me.admit_session(session.created_at).unwrap();
    engine.secrets().session_of(&me).save(&session).unwrap();
    snob_engine::session::account::register_for_test(engine.paths(), Pk::new(pk), "me", true)
        .unwrap();
    me
}

#[tokio::test]
async fn an_engine_opens_and_closes_without_a_terminal_or_a_handler() {
    let (_tmp, engine, stop, notices) = opened().await;

    assert!(!engine.has_helper());
    assert!(!engine.sends_from_a_browser());
    assert!(
        !snob_ig::client::page::a_page_factory_is_set(),
        "no browser is set up for a host that sends without one"
    );
    assert_eq!(
        snob_ig::client::page::choose_plain_http(false),
        Err(true),
        "the open pinned the transport's choice, which nothing changes after it"
    );
    // The root the engine runs under is the host's stop, not a handler's.
    let root = interrupt::root();
    assert!(!root.is_canceled() && !interrupt::interrupted());
    // A run that names no stop of its own gets a child of it.
    let run = interrupt::run_stop();
    run.cancel();
    assert!(!root.is_canceled() && !interrupt::interrupted());
    stop.cancel();
    assert!(
        root.is_canceled() && interrupt::interrupted(),
        "the host's stop is the process's root"
    );

    snob_engine::foundations::host::info("said outside any call");
    assert_eq!(notices.said(), ["said outside any call"]);
    engine.close().await;
    assert!(engine.stop().is_canceled());
}

#[tokio::test]
async fn a_held_account_starts_no_browser() {
    let (_tmp, engine, _stop, _) = opened().await;
    let me = signed_in(&engine, 42);
    snob_engine::session::budget::start_cooldown_for_test(
        &me,
        "throttled",
        std::time::Duration::from_secs(7_200),
    )
    .unwrap();
    let account = engine.account(&Who::Active).expect("the account is here");

    let refused = account
        .begin(Front::quiet(), WhenHeld::Refuse)
        .err()
        .expect("a cooldown is refused before the account is opened");
    assert_eq!(refused.kind(), Outcome::RateLimited, "{refused}");
    assert!(account.held().unwrap().is_some());

    // Opened anyway, to serve what is stored: still no browser of its own.
    let app = account
        .begin(Front::quiet(), WhenHeld::Serve)
        .expect("a held account opens to serve");
    assert!(!app.has_page());
    assert!(
        !snob_ig::client::page::a_page_factory_is_set(),
        "opening an account installed no browser over the engine's transport"
    );
    drop(app);
    let _ = engine.secrets().session_of(&me).delete();
}

#[tokio::test]
async fn with_no_helper_a_job_is_refused_and_nothing_is_started() {
    use snob_engine::jobs::scan::{self, NotStarted, ScanJob};
    let (_tmp, engine, _stop, _) = opened().await;
    let me = signed_in(&engine, 42);

    let refused: Failure = engine
        .helper_needed("a scan")
        .expect_err("no helper, no start");
    assert_eq!(refused.reason(), Some(Reason::NoHelper));
    assert_eq!(refused.kind(), Outcome::Error);

    // The running binary is never started in a helper's place: without the
    // open, `program` would be this test binary.
    assert!(exe::starts_nothing());
    assert!(!exe::has_snob());
    let program = exe::program().expect_err("the host is never started in a helper's place");
    assert!(program.to_string().contains("no_helper"), "{program}");

    // What a job and an automation's run say today (this binary is not
    // named `snob` either): nothing is made or started.
    assert!(matches!(
        scan::start(&me, &ScanJob { target: None }, "embedded host"),
        Err(NotStarted::NoSnob)
    ));
    assert!(!me.jobs_dir().exists(), "no job was made");

    let run = snob_engine::automation::automations::run_now(engine.paths(), "nothing", &[]);
    assert!(run.is_err(), "an automation's run is not started either");
    assert!(
        !engine.paths().data_dir().join("logs").exists(),
        "nothing was started to write a log"
    );
    let _ = engine.secrets().session_of(&me).delete();
}

/// A host whose binary is put in place after it opened the engine: the
/// start that finds none asks again, and from the first answer on the engine
/// has it, and asks no more.
#[tokio::test]
async fn a_helper_found_after_the_open_is_the_engines_from_then_on() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let tmp = tempfile::tempdir().unwrap();
    let stop = CancelToken::default();
    let asked = Arc::new(AtomicUsize::new(0));
    let there = Arc::new(Mutex::new(None::<std::path::PathBuf>));
    let (asks, looks) = (Arc::clone(&asked), Arc::clone(&there));
    let Opened { engine, .. } = Engine::open(EngineConfig {
        find_helper: Some(Arc::new(move || {
            asks.fetch_add(1, Ordering::SeqCst);
            looks.lock().unwrap().clone().map(|program| Helper {
                program,
                globals: vec!["--sandbox-root".into(), "somewhere".into()],
                owner_globals: Vec::new(),
            })
        })),
        ..host(
            &AppPaths::rooted_at(tmp.path()),
            &stop,
            Arc::new(Kept::default()),
        )
    })
    .await
    .expect("the engine opens");

    assert!(!engine.has_helper());
    assert_eq!(asked.load(Ordering::SeqCst), 0, "having one asks nobody");
    let refused = engine.helper_needed("a scan").expect_err("not there yet");
    assert_eq!(refused.reason(), Some(Reason::NoHelper));
    assert!(exe::starts_nothing());
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    let snob = tmp.path().join("snob");
    *there.lock().unwrap() = Some(snob.clone());
    engine
        .helper_needed("a scan")
        .expect("found by the start that needed it");
    assert!(engine.has_helper());
    assert!(!exe::starts_nothing());
    assert_eq!(exe::program().unwrap(), snob);
    assert_eq!(
        exe::globals(),
        ["--sandbox-root", "somewhere"].map(std::ffi::OsString::from)
    );

    // Found once: gone again from where it was, it is still the engine's.
    *there.lock().unwrap() = None;
    assert!(engine.look_for_the_helper());
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

/// Everything the `fmt` layer writes, kept for the test to read.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_second_open_with_another_config_is_refused() {
    let lines = Lines::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer({
            let lines = lines.clone();
            move || lines.clone()
        })
        .finish();
    let _logging = tracing::subscriber::set_default(subscriber);

    let (_tmp, engine, stop, notices) = opened().await;
    let handle = Arc::new(Kept::default());
    let again = Engine::open(host(
        engine.paths(),
        &CancelToken::default(),
        handle.clone(),
    ))
    .await
    .expect("the same config opens another handle on the engine");
    assert_eq!(again.engine.paths().data_dir(), engine.paths().data_dir());

    let other = tempfile::tempdir().unwrap();
    let elsewhere = Arc::new(Kept::default());
    let second = Engine::open(host(
        &AppPaths::rooted_at(other.path()),
        &CancelToken::default(),
        elsewhere.clone(),
    ))
    .await;

    if cfg!(feature = "testing") {
        second.expect("a test build lets a second sandbox open");
        let said = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
        assert!(
            said.contains("a second engine opened with another configuration"),
            "the second open is logged: {said}"
        );
    } else {
        let refused = Failure::of(second.err().expect("another config is refused"));
        assert_eq!(refused.reason(), Some(Reason::EngineOpen), "{refused}");
    }
    // Neither later open set anything for the process: the first open's
    // notices and root stop stand.
    snob_engine::foundations::host::info("still the first one's");
    assert!(handle.said().is_empty() && elsewhere.said().is_empty());
    assert!(
        notices
            .said()
            .contains(&"still the first one's".to_string())
    );
    stop.cancel();
    assert!(interrupt::root().is_canceled());
}

/// The fake Instagram of this process and the server it answers on, served
/// from a thread of its own, since each test has its own runtime.
#[cfg(feature = "testing")]
fn served() -> &'static (snob_fake_ig::world::World, wiremock::MockServer) {
    use snob_fake_ig::world::World;
    static WORLD: std::sync::OnceLock<(World, wiremock::MockServer)> = std::sync::OnceLock::new();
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
                said.send((world, server)).expect("somebody waiting");
                std::future::pending::<()>().await;
            });
        });
        let (world, server) = heard.recv().expect("the fake Instagram started");
        snob_engine::foundations::ig::point_every_client_at(
            server.uri().parse().expect("an address"),
        )
        .expect("pointed once");
        (world, server)
    })
}

/// An engine on a sandbox pointed at the fake Instagram, its account signed
/// in through a pasted session, and spending alone, as an agent's host does.
#[cfg(feature = "testing")]
async fn on_the_fake() -> (tempfile::TempDir, Engine) {
    use snob_engine::accounts::login::{self, Agent};
    use snob_engine::session::app::OpenConfig;
    let root = tempfile::tempdir().unwrap();
    served();
    let sandbox = snob_engine::sandbox::Sandbox::under(root.path(), None, false).unwrap();
    sandbox.paths.ensure_dirs().unwrap();
    let Opened { engine, .. } = Engine::open(EngineConfig {
        helper: None,
        transport: Transport::PlainHttp,
        limits: OpenConfig {
            max_wait: None,
            spend_alone: true,
        },
        notices: Arc::new(Kept::default()),
        ..EngineConfig::new(sandbox.paths.clone(), sandbox.secrets())
    })
    .await
    .expect("the engine opens");
    login::by_paste(
        &format!("{}%3Aembedded%3A20", snob_fake_ig::world::ME),
        Agent::pinned(UA.to_string()),
        None,
        engine.secrets().clone(),
        engine.paths(),
        &CancelToken::default(),
        engine.limits(),
    )
    .await
    .expect("signed in");
    (root, engine)
}

#[cfg(feature = "testing")]
#[tokio::test]
async fn one_account_serves_two_calls_in_a_row() {
    let (_root, engine) = on_the_fake().await;
    let account = engine.account(&Who::Active).expect("signed in");

    for call in ["first", "second"] {
        let app = account
            .begin(Front::quiet(), WhenHeld::Refuse)
            .unwrap_or_else(|e| panic!("the {call} call opens the account: {e}"));
        let someone = app
            .profile_named("someone", None)
            .await
            .unwrap_or_else(|e| panic!("the {call} call reads: {e:#}"));
        assert_eq!(someone.username, "someone");
        // A call's end lets go of the account (its spend.lock among it).
    }
    engine.close().await;
}

#[cfg(feature = "testing")]
#[tokio::test]
async fn a_canceled_call_leaves_the_next_call_alive() {
    let (_root, engine) = on_the_fake().await;
    let account = engine.account(&Who::Active).expect("signed in");

    let first = account
        .begin(Front::quiet(), WhenHeld::Refuse)
        .expect("the first call opens");
    first.cancel().cancel();
    assert!(
        first.profile_named("someone", None).await.is_err(),
        "a canceled call sends nothing more"
    );
    drop(first);
    assert!(!engine.stop().is_canceled() && !interrupt::interrupted());

    // A run opened without a stop of its own is a child of the root too.
    let me = account.paths().clone();
    let direct = snob_engine::session::app::Acting::open(
        &engine.secrets().session_of(&me),
        &me,
        Front::quiet,
    )
    .unwrap()
    .expect("a session is stored");
    direct.cancel().cancel();
    drop(direct);
    assert!(
        !interrupt::root().is_canceled(),
        "stopping one run leaves the root"
    );

    let next = account
        .begin(Front::quiet(), WhenHeld::Refuse)
        .expect("the next call opens");
    let someone = next
        .profile_named("someone", None)
        .await
        .expect("the next call reads");
    assert_eq!(someone.username, "someone");
    drop(next);
    engine.close().await;
}
