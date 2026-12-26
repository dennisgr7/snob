use crate::store::paths::AccountPaths;
use serde_json::json;
use snob_ig::allowlist::Operation;
use snob_ig::model::web::RouteAnswer;
use snob_ig::web::Ask;

use super::*;

fn never_signed_out(root: &std::path::Path) -> AppPaths {
    let paths = AppPaths::rooted_at(root);
    for pk in [42, 43] {
        crate::store::fs_security::create_private_dir(&paths.account(Pk::new(pk)).dir()).unwrap();
    }
    paths
}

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
    *account.used.lock().unwrap() = Some((long_ago, std::time::SystemTime::now()));
    assert_eq!(headless.heard_for(pk), None);
}

#[test]
fn idle_time_counts_sleep_by_the_wall_clock_and_ignores_a_clock_set_back() {
    let start = std::time::Instant::now();
    let wall_start = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let after_sleep = elapsed_since(
        (start, wall_start),
        start + Duration::from_secs(2),
        wall_start + IDLE + Duration::from_secs(60),
    );
    assert!(after_sleep >= IDLE);
    let stepped_back = elapsed_since(
        (start, wall_start),
        start + Duration::from_secs(10),
        wall_start - Duration::from_secs(3_600),
    );
    assert_eq!(stepped_back, Duration::from_secs(10));
}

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

#[tokio::test]
async fn a_request_its_asker_left_starts_no_browser() {
    let server = site(None).await;
    let root = tempfile::tempdir().unwrap();
    let headless = Headless::new(never_signed_out(root.path()));
    let session = made("42%3Aleft%3A1", 1_000);

    let sent = headless
        .ask_unless(&session, answer(&server), &AtomicBool::new(true))
        .await;
    assert!(matches!(sent, Err(PageError::NotReady(_))), "{sent:?}");
    assert!(headless.account(Pk::new(42)).live.lock().await.is_none());
    assert_eq!(loads(&server).await + asked(&server).await, 0);
}

#[tokio::test]
async fn a_read_its_asker_left_while_it_waited_is_not_sent() {
    let arrived = Arc::new(AtomicBool::new(false));
    let server = refusing(AnsweredSlowly(Arc::clone(&arrived)), "").await;
    let tmp = tempfile::tempdir().unwrap();
    let headless = Headless::new(never_signed_out(tmp.path()));
    let session = made("42%3Awaited%3A1", 1_000);

    if !started(&headless, &session, answer(&server)).await {
        return;
    }
    arrived.store(false, Ordering::SeqCst);
    let left = AtomicBool::new(false);
    let (first, second) = tokio::join!(headless.ask_as(&session, answer(&server)), async {
        while !arrived.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::join!(
            headless.ask_unless(&session, answer(&server), &left),
            async { left.store(true, Ordering::SeqCst) }
        )
        .0
    });
    first.expect("the request in flight is answered");
    assert!(matches!(second, Err(PageError::NotReady(_))), "{second:?}");
    assert_eq!(asked(&server).await, 2, "the read given up was sent");
    headless
        .ask_as(&session, answer(&server))
        .await
        .expect("the browser answers the next request");
    assert_eq!(loads(&server).await, 1, "the page was loaded again");
    headless.release(None).await;
}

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

fn skip(why: &str) {
    assert!(
        !crate::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER"),
        "{why}, and SNOB_TEST_REQUIRE_BROWSER needs one"
    );
    eprintln!("{why}; skipping");
}

async fn site(cookie: Option<&str>) -> wiremock::MockServer {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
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

fn refused(delay: Duration) -> wiremock::ResponseTemplate {
    wiremock::ResponseTemplate::new(429)
        .set_body_raw(
            r#"{"message":"Please wait a few minutes"}"#,
            "application/json",
        )
        .set_delay(delay)
}

async fn refusing(answer: impl wiremock::Respond + 'static, script: &str) -> wiremock::MockServer {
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

fn two_accounts(root: &std::path::Path) -> (AppPaths, Headless) {
    let paths = never_signed_out(root);
    for pk in [42, 43] {
        crate::store::db::Store::open(&paths.account(Pk::new(pk))).unwrap();
    }
    (paths.clone(), Headless::new(paths))
}

fn cooldown_left(paths: &AccountPaths) -> Option<Duration> {
    use snob_core::budget::RateBudget;
    let budget = crate::store::db::rate_budget::SqliteRateBudget::open(paths).unwrap();
    let until = budget.cooldown().unwrap()?;
    let left = until.get() - snob_core::clock::now_ms().get();
    Some(Duration::from_millis(u64::try_from(left).unwrap_or(0)))
}

async fn rate_limit_recorded_once(paths: &AccountPaths) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while cooldown_left(paths).is_none() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the push-back was never recorded"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_secs(1)).await;
    let owed = snob_core::budget::RATE_LIMIT_COOLDOWN;
    let left = cooldown_left(paths).unwrap();
    let slack = Duration::from_secs(120);
    assert!(
        left <= owed + slack && left + slack >= owed,
        "a cooldown of {left:?} where one of {owed:?} was owed"
    );
}

fn a_browser_is_installed() -> bool {
    let found = crate::browser::detect().is_some();
    if !found {
        skip("no browser installed");
    }
    found
}

#[tokio::test]
async fn a_probe_answers_before_its_browser_has_closed() {
    if !a_browser_is_installed() {
        return;
    }
    let browser = crate::browser::detect().unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    let profiles = || {
        std::fs::read_dir(paths.data_dir())
            .unwrap()
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("browser-probe-")
            })
            .count()
    };

    let said = match identity::ask_without_the_flag(&browser, &paths).await {
        Ok(said) => said,
        Err(e) => return skip(&format!("the browser found here will not start ({e})")),
    };
    assert!(said.get("brands").is_some(), "{said}");
    assert_eq!(profiles(), 1, "the answer waited for the browser to close");

    identity::probes_closed().await;
    assert_eq!(profiles(), 0, "the probe's profile was left behind");
}

async fn asked(server: &wiremock::MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.url.path() == "/api/v1/friendships/42/following/")
        .count()
}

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

struct RefusedSlowly(Arc<std::sync::atomic::AtomicBool>);

impl wiremock::Respond for RefusedSlowly {
    fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        refused(Duration::from_millis(2_500))
    }
}

struct Gate(Arc<std::sync::atomic::AtomicBool>);

impl wiremock::Respond for Gate {
    fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
        let open = self.0.load(std::sync::atomic::Ordering::SeqCst);
        wiremock::ResponseTemplate::new(200).set_body_string(if open { "open" } else { "shut" })
    }
}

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

struct AnsweredSlowly(Arc<std::sync::atomic::AtomicBool>);

impl wiremock::Respond for AnsweredSlowly {
    fn respond(&self, _: &wiremock::Request) -> wiremock::ResponseTemplate {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        wiremock::ResponseTemplate::new(200)
            .set_body_string("{}")
            .set_delay(Duration::from_millis(1_500))
    }
}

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
    assert_eq!(
        loads(&server).await,
        loaded + 2,
        "no second browser started"
    );
    assert_eq!(asked(&server).await, 2, "the request went out once");
    headless.release(None).await;
}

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

fn document(pk: u64, viewer: &str, spin_t: u64, relay: &str, session_id: &str) -> String {
    let hover = snob_ig::allowlist::Operation::HoverCard;
    let boot = [
        format!("fetch('/api/v1/boot/', {{ headers: {{ 'X-Web-Session-ID': '{session_id}' }} }});"),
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

fn shaped(pk: u64, viewer: &str, spin_t: u64, relay: &str, boot: &str) -> String {
    format!(
        r#"<!doctype html><title>site</title>
<script type="application/json">{{"require":[["ScheduledServerJS","handle",null,[{{"__bbox":{{"define":[["SiteData",[],{{"client_revision":1000000001,"haste_session":"20000.HYP:instagram_web_pkg.2.1...0","hsi":"7000000000000000001","__spin_r":1000000001,"__spin_b":"trunk","__spin_t":{spin_t}}},317],["SiteData",[],{{"client_revision":1000000001,"haste_session":"20000.HYP:instagram_web_pkg.2.1...0","hsi":"7000000000000000001","__spin_r":1000000001,"__spin_b":"trunk","__spin_t":1}},317],["LSD",[],{{"token":"lsd"}},323],["DTSGInitialData",[],{{"token":"{relay}"}},258],["DTSGInitData",[],{{"token":"session","async_get_token":"async"}},3515],["WebBloksVersioningID",[],{{"versioningID":"0123456789abcdef"}},6013],["PolarisViewer",[],{{"data":{{"id":"{pk}","username":"{viewer}","fbid":"17841400000000001"}},"id":"{pk}"}},1508]]}}}}]]]}}</script>
<script>{boot}</script>"#
    )
}

fn app_relay_form(name: &str, doc_id: &str, relay: &str, session_id: &str) -> String {
    let variables = r#"{"id":"2345678901","app_flag":true}"#;
    app_relay_form_with(name, doc_id, relay, session_id, variables)
}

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

#[tokio::test]
async fn the_page_values_are_the_current_documents() {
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

async fn built_from_the_apps_calls(live: &mut Live) -> (snob_ig::web::Built, snob_ig::web::Built) {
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

async fn relay_sent(server: &wiremock::MockServer, variables: &str) -> Vec<Vec<(String, String)>> {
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

fn routes_answer(route: &str, pk: u64) -> String {
    format!(
        r#"for (;;);{{"payload":{{"payloads":{{"{route}":{{"error":false,"result":{{"type":"route_definition","exports":{{"hostableView":{{"props":{{"id":"{pk}"}}}}}}}}}}}}}}}}"#
    )
}

#[tokio::test]
async fn an_intent_is_built_in_the_tab_beside_the_pages_values() {
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, ResponseTemplate};

    let server = site(None).await;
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
        .respond_with(ResponseTemplate::new(200).set_body_string(routes_answer("/someone/", 9001)))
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
    let ask = |ask: Ask, referrer: &str| headless.ask_as(&session, intent(&server, ask, referrer));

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
    let told = ask(
        Ask::Home {
            tray: true,
            feed: false,
        },
        "/",
    )
    .await
    .unwrap();
    assert!(
        matches!(&told, Told::Home(home) if home.path == "/"
            && home.tray.as_deref().is_some_and(|t| t.starts_with(r#""xdt_api__v1__feed__reels_tray""#))
            && home.feed.is_none() && !home.too_large),
        "{told:?}"
    );
    let told = ask(
        Ask::Home {
            tray: false,
            feed: false,
        },
        "/",
    )
    .await
    .unwrap();
    assert!(
        matches!(&told, Told::Home(home) if home.path == "/" && home.tray.is_none()),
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
    let home = Ask::Home {
        tray: true,
        feed: false,
    };
    assert!(matches!(
        ask(home, "/").await.unwrap(),
        Told::Home(home) if home.path == "/"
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
                 'X-FB-Friendly-Name': {}, 'X-IG-App-ID': '111222333444555', \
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
        .filter(|r| field(&form_of(r), "variables") == Some(r#"{"userID":"9001","app_flag":true}"#))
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
    let ask = |ask: Ask, referrer: &str| headless.ask_as(&session, intent(&server, ask, referrer));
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

    headless.release(None).await;
    not_built(follow().await);
    assert_eq!(writes().await.len(), 1, "nothing more was sent");
    headless.release(None).await;
}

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
        "setTimeout(() => {{ {} }}, 500);",
        app_post("/api/graphql", Some(hover.friendly_name()), &late)
    );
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
    let ask = |ask: Ask, referrer: &str| headless.ask_as(&session, intent(&server, ask, referrer));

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

#[tokio::test]
async fn a_name_is_read_from_its_profile_document() {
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
    Mock::given(method("GET"))
        .and(path("/nobody/"))
        .respond_with(ResponseTemplate::new(404).set_body_raw(
            shaped(42, "some.viewer", 1_790_000_003, "relay:three", ""),
            "text/html",
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/hidden/"))
        .respond_with(html(format!(
            r#"{}<script type="application/json">{{"canonicalRouteName":"comet.igweb.PolarisErrorRoute"}}</script>"#,
            shaped(42, "some.viewer", 1_790_000_004, "relay:four", "")
        )))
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

    let waited = std::time::Instant::now();
    let told = pk_of("nobody").await.unwrap();
    let Told::Pk { answer, pk } = told else {
        panic!("a name is answered with a pk: {told:?}");
    };
    assert_eq!(answer.status, 404);
    assert_eq!(pk, RouteAnswer::Error);
    assert!(waited.elapsed() < APP_CALLS_PATIENCE);

    let waited = std::time::Instant::now();
    let told = pk_of("hidden").await.unwrap();
    let Told::Pk { pk, .. } = told else {
        panic!("a name is answered with a pk: {told:?}");
    };
    assert_eq!(pk, RouteAnswer::NoProfile);
    assert!(waited.elapsed() < APP_CALLS_PATIENCE);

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

#[tokio::test]
async fn a_page_not_ready_or_signed_out_sends_nothing() {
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
    let calls = [
        "['/beacon/x', 'beacon']".to_string(),
        post(
            "/api/graphql",
            "SomeBadgeQuery",
            &relay("SomeBadgeQuery", "1000000000000001"),
        ),
        post(
            follow.path(),
            follow.friendly_name(),
            &relay(follow.friendly_name(), follow.doc_id()),
        ),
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

async fn loads(server: &wiremock::MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.url.path() == "/")
        .count()
}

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

fn matches(pattern: &[char], url: &[char]) -> bool {
    match pattern {
        [] => url.is_empty(),
        ['*', rest @ ..] => (0..=url.len()).any(|i| matches(rest, &url[i..])),
        ['?', rest @ ..] => !url.is_empty() && matches(rest, &url[1..]),
        ['\\', c, rest @ ..] | [c, rest @ ..] => url.first() == Some(c) && matches(rest, &url[1..]),
    }
}

fn refused_by_address(url: &str) -> bool {
    let url: Vec<char> = url.chars().collect();
    guard::video_patterns()
        .iter()
        .filter_map(|p| p["urlPattern"].as_str())
        .any(|p| matches(&p.chars().collect::<Vec<_>>(), &url))
}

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

async fn the_fake() -> (snob_fake_ig::world::World, wiremock::MockServer) {
    let world = snob_fake_ig::world::World::new();
    let server = world.serve_web().await;
    (world, server)
}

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
        snob_ig::shortcode::code_of(snob_ig::shortcode::MediaPk::new(3_999_999_999_999_999_999))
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

#[tokio::test]
async fn a_signed_out_look_loads_the_document_alone() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    let server = site(None).await;
    let script = r#"<script>fetch("/ran/"); new Image().src = "/ran.png";</script>"#;
    let route = r#"<script type="application/json">{"canonicalRouteName":"comet.igweb.PolarisLoggedOutDesktopWWWProfileRoute"}</script>"#;
    Mock::given(method("GET"))
        .and(path("/someone/"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(
                    format!("{route}{}{script}", profile_document(Some(9001), None)),
                    "text/html",
                )
                .insert_header("Set-Cookie", "handed=1; Path=/"),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/nobody/"))
        .respond_with(ResponseTemplate::new(404).set_body_raw("<html></html>", "text/html"))
        .mount(&server)
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let headless = Headless::new(never_signed_out(tmp.path()));
    let session = made("42%3Asignedout%3A1", 1_000);
    if !started(&headless, &session, answer(&server)).await {
        return;
    }
    let look = |name: &str| {
        headless.ask_as(
            &session,
            intent(
                &server,
                Ask::SignedOut {
                    name: name.to_string(),
                },
                "/",
            ),
        )
    };
    for (name, expected) in [
        ("someone", RouteAnswer::Pk(Pk::new(9001))),
        ("nobody", RouteAnswer::NoProfile),
        ("someone", RouteAnswer::Pk(Pk::new(9001))),
    ] {
        let told = look(name).await.unwrap();
        let Told::Pk { answer, pk } = told else {
            panic!("a signed-out look is answered with a pk: {told:?}");
        };
        assert_eq!(pk, expected, "{name}");
        assert!(answer.body.is_empty(), "the HTML stays in the browser");
    }

    let received = server.received_requests().await.unwrap_or_default();
    let looks: Vec<_> = received
        .iter()
        .filter(|r| r.url.path() == "/someone/")
        .collect();
    assert_eq!(looks.len(), 2, "one document a look");
    for look in looks {
        let cookie = look
            .headers
            .get("cookie")
            .and_then(|c| c.to_str().ok())
            .unwrap_or_default();
        assert!(!cookie.contains("sessionid"), "{cookie}");
        assert!(!cookie.contains("handed"), "a look keeps nothing: {cookie}");
    }
    assert!(
        received.iter().all(|r| !r.url.path().starts_with("/ran")),
        "the document's scripts never ran"
    );
    headless.release(None).await;
}

async fn home_documents(server: &wiremock::MockServer) -> usize {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.method.as_str() == "GET" && r.url.path() == "/")
        .count()
}

#[tokio::test]
async fn the_window_opens_on_one_home_document_which_a_profile_leaves_alone() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    let server = site(None).await;
    Mock::given(method("GET"))
        .and(path("/second/"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            document(42, "me", 1_790_000_002, "relay:two", "abc123:def456:jkl012"),
            "text/html",
        ))
        .mount(&server)
        .await;
    answer_the_app(&server).await;
    let tmp = tempfile::tempdir().unwrap();
    let headless = Headless::new(never_signed_out(tmp.path()));
    let session = made("42%3Ahome%3A1", 1_000);
    if !started(&headless, &session, intent(&server, Ask::Viewer, "/")).await {
        return;
    }
    let home = Ask::Home {
        tray: true,
        feed: true,
    };
    let told = headless
        .ask_as(&session, intent(&server, home.clone(), "/"))
        .await
        .unwrap();
    assert!(matches!(&told, Told::Home(h) if h.path == "/"), "{told:?}");
    assert_eq!(home_documents(&server).await, 1, "one home document");
    {
        let account = headless.account(Pk::new(42));
        let slot = account.live.lock().await;
        let live = slot.as_ref().expect("the browser");
        assert!(live.home.is_some(), "the home tab is open");
        assert_eq!(live.account.origin, "", "the account's tab loaded nothing");
    }

    let profile = Ask::Document {
        path: "/second/".into(),
    };
    headless
        .ask_as(&session, intent(&server, profile, ""))
        .await
        .unwrap();
    let told = headless
        .ask_as(&session, intent(&server, home, "/"))
        .await
        .unwrap();
    assert!(matches!(&told, Told::Home(h) if h.path == "/"), "{told:?}");
    assert_eq!(home_documents(&server).await, 2);
    headless.release(None).await;
}

async fn pages_open(live: &Live, expected: usize) -> usize {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let found = live
            .cdp
            .browser_call("Target.getTargets", json!({}))
            .await
            .unwrap()["targetInfos"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|target| target["type"] == "page")
            .count();
        if found == expected || std::time::Instant::now() >= deadline {
            return found;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn as_unused_for(headless: &Headless, pk: Pk, tab: Tab, since: Duration) -> bool {
    let account = headless.account(pk);
    let mut slot = account.live.lock().await;
    let state = slot.as_mut().unwrap().tab_state_mut(tab).unwrap();
    match std::time::Instant::now().checked_sub(since) {
        Some(at) => {
            state.used = at;
            true
        }
        None => false,
    }
}

#[tokio::test]
async fn a_tab_nobody_uses_is_closed_and_opened_again_when_asked() {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, ResponseTemplate};

    let server = site(None).await;
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            shaped(
                42,
                "me",
                1,
                "relay",
                "addEventListener('pagehide', () => {
                    navigator.sendBeacon('/ajax/bz?leaving', 'left');
                    fetch('/api/v1/leaving/', { method: 'POST', keepalive: true, body: 'left' });
                });",
            ),
            "text/html",
        ))
        .with_priority(1)
        .mount(&server)
        .await;
    let tmp = tempfile::tempdir().unwrap();
    let headless = Headless::new(never_signed_out(tmp.path()));
    let pk = Pk::new(42);
    let session = made("42%3Aidle%3A1", 1_000);
    if !started(&headless, &session, answer(&server)).await {
        return;
    }
    let home = || {
        intent(
            &server,
            Ask::Home {
                tray: true,
                feed: true,
            },
            "/",
        )
    };
    headless.ask_as(&session, home()).await.unwrap();
    let open = async |expected: usize| {
        let account = headless.account(pk);
        let slot = account.live.lock().await;
        let live = slot.as_ref().expect("the browser stays");
        (live.home.is_some(), pages_open(live, expected).await)
    };
    assert_eq!(open(2).await, (true, 2));

    let unattended = idle_tabs::UNATTENDED;
    headless.attend(pk, true);
    if !as_unused_for(&headless, pk, Tab::Home, unattended).await {
        eprintln!("this machine's clock started too recently to say; skipping");
        return;
    }
    let reaped = headless.reap(|_| false).await;
    assert_eq!(open(2).await, (true, 2), "kept while somebody is there");
    assert!(reaped.next.is_some_and(|next| next <= IDLE - unattended));

    headless.attend(pk, false);
    let reaped = headless.reap(|_| false).await;
    assert_eq!(reaped.open, 1);
    assert_eq!(open(1).await, (false, 1), "the account's tab alone is left");

    headless.ask_as(&session, answer(&server)).await.unwrap();
    assert_eq!(loads(&server).await, 2, "the account's tab was left alone");
    let told = headless.ask_as(&session, home()).await.unwrap();
    assert!(matches!(&told, Told::Home(h) if h.path == "/"), "{told:?}");
    assert_eq!(loads(&server).await, 3, "one document opens it again");
    assert_eq!(open(2).await, (true, 2));
    let sent = server.received_requests().await.unwrap_or_default();
    assert!(
        sent.iter()
            .all(|r| !r.url.path().contains("bz") && !r.url.path().contains("leaving")),
        "what the page sent on its way out was judged as any other call"
    );
    headless.release(None).await;
}
