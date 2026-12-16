//! The login browser, against a real browser.
//!
//! Everything else about `cdp` and `pipe` is tested without one — the framing,
//! the reply matching, the inheritance blob, the argument quoting. What cannot
//! be tested that way is what matters most about the transport: that Chromium
//! finds the protocol where we put it, and that no loopback port exists.
//!
//! **Skipped when no browser is installed**, rather than failed. A machine with
//! no Chromium is a machine where `snob login --browser` is not an option
//! anyway, and a test that cannot run there should say nothing rather than
//! something false. Where one must start — CI on Windows and macOS sets
//! `SNOB_TEST_REQUIRE_BROWSER` — a browser that will not fails the test.
//!
//! Nothing here logs into anything or loads Instagram: the browser runs on an
//! empty profile under a temporary directory, the login window on a page of
//! the test's own (`a_login_page_of_our_own`), and is asked one question.
//!
//! **On Windows every test runs on a desktop of its own**, which nobody sees
//! (`desktop`); elsewhere the flows leave this binary out (docs/testing.md).

use std::future::Future;
use std::path::PathBuf;

// Only the job-object test below uses this, and that test is Windows-only, so
// on every other platform the import is dead and `-D warnings` says so.
#[cfg(windows)]
use std::time::Duration;

use snob_engine::api::CancelToken;
use snob_engine::browser::{self, cdp};
use snob_engine::local::paths::AppPaths;

#[cfg(windows)]
#[path = "browser_pipe/desktop.rs"]
mod desktop;

/// What a test shows where a window would go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    /// A window: the watching must hear it on the test's own desktop.
    AWindow,
    Nothing,
}

/// Runs a test's body out of the person's sight: on Windows in a copy of
/// this binary on a desktop of its own, watched (`desktop`); elsewhere here.
fn out_of_sight(test: &str, shows: Shows, body: impl Future<Output = ()>) {
    #[cfg(windows)]
    if !desktop::is_the_copy() {
        drop(body);
        return desktop::run(test, shows);
    }
    let _ = (test, shows);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(body);
}

/// The desktop a test is given is one the person does not see: a window
/// shown there is heard there, and nothing of it on theirs.
#[cfg(windows)]
#[test]
fn a_window_shown_on_a_tests_own_desktop_is_not_on_the_persons() {
    out_of_sight(
        "a_window_shown_on_a_tests_own_desktop_is_not_on_the_persons",
        Shows::AWindow,
        async { desktop::show_a_window_for_a_moment() },
    );
}

/// And the watch on the person's desktop fails a test on what it sees there:
/// pointed at the test's own, it fails the window shown on it.
#[cfg(windows)]
#[test]
fn a_window_on_the_desktop_watched_as_the_persons_fails_the_test() {
    const NAME: &str = "a_window_on_the_desktop_watched_as_the_persons_fails_the_test";
    if desktop::is_the_copy() {
        return desktop::show_a_window_for_a_moment();
    }
    let failed = std::panic::catch_unwind(|| {
        desktop::run_taking_its_own_for_the_persons(NAME, Shows::AWindow);
    });
    let why = failed.expect_err("a window on the person's desktop fails the test");
    let why = why
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| why.downcast_ref::<&str>().map(|why| why.to_string()))
        .unwrap_or_default();
    assert!(
        why.starts_with("the test put this on the person's desktop: ")
            && why.contains("snob test: where the windows go"),
        "{why}"
    );
}

/// Says why a test that needs a browser does not run, or fails it where one
/// is required.
fn skip(why: &str) {
    let required = snob_engine::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER");
    assert!(!required, "{why}, and SNOB_TEST_REQUIRE_BROWSER needs one");
    eprintln!("{why}; skipping");
}

/// A browser on an empty profile under a temporary directory, in a window on
/// the login page or headless, with the directory and the profile, which
/// have to outlive it. `None`, said, when there is none to start.
///
/// **A browser that will not start is skipped, not failed.** The Ubuntu CI
/// runner has Chrome installed and cannot run it: no display, and no user
/// namespaces for its sandbox, so it exits 1 before reading the pipe. Making
/// that green would mean passing `--no-sandbox` from `cdp::launch`, which is
/// production code and would hand every real user a browser with its sandbox
/// off to satisfy a test. The Windows and macOS runners start a browser and
/// run every assertion.
async fn started(headless: bool) -> Option<(tempfile::TempDir, PathBuf, cdp::Cdp)> {
    let Some(found) = browser::detect() else {
        skip("no browser installed");
        return None;
    };

    let temporary = tempfile::tempdir().expect("a temporary directory");
    let profile = AppPaths::rooted_at(temporary.path()).browser_profile_for(snob_core::Pk::new(1));
    let launched = if headless {
        cdp::launch_headless(&found, &profile, &["--headless=new".to_string()])
    } else {
        #[cfg(feature = "testing")]
        let _ = a_login_page_of_our_own();
        cdp::launch(&found, &profile)
    };
    let started = match launched {
        Ok(launched) => cdp::Cdp::connect(launched, &CancelToken::default()).await,
        Err(e) => Err(e),
    };
    match started {
        Ok(cdp) => Some((temporary, profile, cdp)),
        Err(e) => {
            skip(&format!("the browser found here will not start ({e})"));
            None
        }
    }
}

/// Points every client, and so the login window `cdp::launch` opens, at a
/// page this process serves on a loopback port: no test reaches Instagram.
/// Its address.
#[cfg(feature = "testing")]
fn a_login_page_of_our_own() -> &'static str {
    use std::io::{Read, Write};

    static SERVED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SERVED.get_or_init(|| {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a loopback port");
        let base = format!("http://{}/", listener.local_addr().expect("its address"));
        std::thread::spawn(move || {
            let page = "<!doctype html><title>snob test: a login page</title>";
            for mut stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                let (mut request, mut chunk) = (Vec::new(), [0u8; 1024]);
                while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => request.extend_from_slice(&chunk[..read]),
                    }
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{page}",
                    page.len()
                );
            }
        });
        snob_engine::foundations::ig::point_every_client_at(base.parse().expect("an address"))
            .expect("pointed once");
        base
    })
}

/// Waits until the browser's one page is on `base`, and fails if any page is
/// ever on Instagram.
#[cfg(feature = "testing")]
async fn the_login_window_is_on(cdp: &cdp::Cdp, base: &str) {
    let mut pages = Vec::new();
    for _ in 0..50 {
        let targets = cdp
            .browser_call("Target.getTargets", serde_json::json!({}))
            .await
            .expect("it lists its pages");
        pages = targets["targetInfos"]
            .as_array()
            .expect("a list of targets")
            .iter()
            .filter(|target| target["type"] == "page")
            .filter_map(|target| target["url"].as_str().map(String::from))
            .collect();
        assert!(
            !pages.iter().any(|url| url.contains("instagram.com")),
            "a test loaded Instagram: {pages:?}"
        );
        if pages.iter().any(|url| url.starts_with(base)) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the login window is not on {base}: {pages:?}");
}

/// The one thing that has to be true of the transport: a browser we started
/// speaks the protocol over the pipe, and there is no port anywhere. Why a
/// port is the danger is told in `pipe.rs`.
///
/// Only the `testing` build can point its login window elsewhere than
/// Instagram's login page, so the build as shipped does not run it.
#[test]
#[cfg_attr(
    not(feature = "testing"),
    ignore = "it would load instagram.com: only the testing build points the login window elsewhere"
)]
fn the_browser_answers_on_the_pipe_and_opens_no_port() {
    out_of_sight(
        "the_browser_answers_on_the_pipe_and_opens_no_port",
        Shows::AWindow,
        async {
            let Some((_temporary, profile, cdp)) = started(false).await else {
                return;
            };

            let user_agent = cdp.user_agent().await.expect("it reports its User-Agent");
            assert!(
                user_agent.contains("Mozilla/5.0"),
                "that is not a User-Agent: {user_agent}"
            );

            // The file a browser listening on a port writes, and the one anything
            // looking for the port would read. `launch` removes a stale copy before
            // starting, so its absence here means this browser did not write one.
            let active_port = profile.join("DevToolsActivePort");
            assert!(
                !active_port.exists(),
                "the browser wrote {} , so it is listening on a port after all",
                active_port.display()
            );

            // And the port itself, asked of the operating system rather than inferred
            // from the absence of a file. The browser process is the one that would
            // listen; its renderers do not.
            #[cfg(windows)]
            assert_eq!(
                listening_ports(cdp.browser_pid()),
                Vec::<String>::new(),
                "the browser is listening on a socket, which the pipe is there to prevent"
            );

            #[cfg(feature = "testing")]
            the_login_window_is_on(&cdp, a_login_page_of_our_own()).await;

            cdp.close().await;
        },
    );
}

/// A browser that leaves while a login is waited for was closed by the
/// person, and is said so: not as a profile another browser holds, which is
/// what the same exit means before it has answered.
#[test]
fn a_browser_closed_while_a_login_is_waited_for_is_a_closed_window() {
    out_of_sight(
        "a_browser_closed_while_a_login_is_waited_for_is_a_closed_window",
        Shows::Nothing,
        async {
            let Some((_temporary, _profile, cdp)) = started(true).await else {
                return;
            };
            let cancel = CancelToken::default();

            let (waited, _) = tokio::join!(cdp::wait_for_login(&cdp, &cancel), async {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                let _ = cdp
                    .browser_call("Browser.close", serde_json::json!({}))
                    .await;
            });

            let error = waited.expect_err("nobody logged in");
            assert!(error.is::<cdp::WindowClosed>(), "{error:#}");
        },
    );
}

/// A session set in the browser is seen within a second, so the login
/// window, which has no guard, closes before the app's first pixel would
/// leave it (1.24 s after the session, in the capture of 2026-11-21).
#[test]
fn a_session_set_in_the_browser_is_seen_within_a_second() {
    out_of_sight(
        "a_session_set_in_the_browser_is_seen_within_a_second",
        Shows::Nothing,
        async {
            let Some((_temporary, _profile, cdp)) = started(true).await else {
                return;
            };
            let cancel = CancelToken::default();

            let (waited, set_at) = tokio::join!(cdp::wait_for_login(&cdp, &cancel), async {
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                cdp.browser_call(
                    "Storage.setCookies",
                    serde_json::json!({ "cookies": [{
                        "name": "sessionid",
                        "value": "42%3Aseen%3A1",
                        "domain": ".instagram.com",
                        "path": "/",
                    }] }),
                )
                .await
                .expect("the browser takes the cookie");
                std::time::Instant::now()
            });

            let seen = waited.expect("the session is seen");
            assert_eq!(seen.sessionid.expose(), "42%3Aseen%3A1");
            let after = set_at.elapsed();
            assert!(
                after < std::time::Duration::from_secs(1),
                "seen {after:?} after it was set"
            );
            cdp.close().await;
        },
    );
}

/// The password manager stays off in the profile the browser ran on: the
/// preferences seeded before it started are the ones it read, and it wrote
/// them back as they were when it closed.
#[test]
fn the_browser_keeps_the_password_manager_off() {
    out_of_sight(
        "the_browser_keeps_the_password_manager_off",
        Shows::Nothing,
        async {
            let Some((_temporary, profile, cdp)) = started(true).await else {
                return;
            };
            cdp.user_agent().await.expect("it answers");
            cdp.close().await;

            let file = profile.join("Default").join("Preferences");
            let preferences: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&file).expect("the profile's preferences"))
                    .expect("JSON");
            assert_eq!(
                preferences["credentials_enable_service"], false,
                "{preferences}"
            );
            assert_eq!(
                preferences["profile"]["password_manager_enabled"], false,
                "{preferences}"
            );
        },
    );
}

/// Closing the browser waits for every process it started, not only its own:
/// a helper left running holds the profile, and a browser started next on it
/// can stall.
#[cfg(unix)]
#[tokio::test]
async fn closing_the_browser_leaves_none_of_its_processes() {
    let Some((_temporary, _, cdp)) = started(true).await else {
        return;
    };

    let info = cdp
        .browser_call("SystemInfo.getProcessInfo", serde_json::json!({}))
        .await
        .expect("it lists its processes");
    let pids: Vec<libc::pid_t> = info["processInfo"]
        .as_array()
        .expect("a list of processes")
        .iter()
        .filter_map(|process| process["id"].as_i64())
        .filter_map(|id| libc::pid_t::try_from(id).ok())
        .collect();
    assert!(pids.len() > 1, "a browser runs helpers: {info}");

    cdp.close().await;
    // SAFETY: signal 0 sends nothing; it asks whether the process is there.
    let running = |pid: libc::pid_t| unsafe { libc::kill(pid, 0) } == 0;
    let left: Vec<_> = pids.into_iter().filter(|pid| running(*pid)).collect();
    assert!(left.is_empty(), "still running once closed: {left:?}");
}

/// No page of a browser without a window runs at the lowest priority, a tab
/// opened behind another included: on a machine with every processor busy it
/// would get no turn, and the browser would answer nothing asked of that tab.
#[cfg(windows)]
#[test]
fn no_page_of_a_windowless_browser_runs_at_the_lowest_priority() {
    out_of_sight(
        "no_page_of_a_windowless_browser_runs_at_the_lowest_priority",
        Shows::Nothing,
        async {
            let Some((_temporary, _, cdp)) = started(true).await else {
                return;
            };
            cdp.browser_call(
                "Target.createTarget",
                serde_json::json!({ "url": "about:blank", "background": true }),
            )
            .await
            .expect("a second tab opens");

            // Chrome lowers a page a moment after it starts it, so they are
            // looked at for a while.
            let mut seen = 0;
            for _ in 0..20 {
                let info = cdp
                    .browser_call("SystemInfo.getProcessInfo", serde_json::json!({}))
                    .await
                    .expect("it lists its processes");
                for process in info["processInfo"].as_array().expect("a list") {
                    let pid = process["id"]
                        .as_u64()
                        .and_then(|id| u32::try_from(id).ok())
                        .expect("a process id");
                    if process["type"] == "renderer"
                        && let Some(class) = priority_class(pid)
                    {
                        seen += 1;
                        assert_ne!(
                            class,
                            windows_sys::Win32::System::Threading::IDLE_PRIORITY_CLASS,
                            "{process}"
                        );
                    }
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert!(seen > 0, "no page's process was found");
            cdp.close().await;
        },
    );
}

/// The priority class of a process, or nothing once it has gone.
#[cfg(windows)]
fn priority_class(pid: u32) -> Option<u32> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        GetPriorityClass, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: opening a process by id for one right; a null handle is checked
    // before use.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    // SAFETY: the handle was opened above and is closed once.
    let class = unsafe {
        let class = GetPriorityClass(process);
        CloseHandle(process);
        class
    };
    (class != 0).then_some(class)
}

/// Every TCP socket this pid is listening on.
///
/// Read from `netstat` rather than from a crate, because what is being checked
/// is what an attacker would see: the operating system's own list of what can
/// be connected to.
#[cfg(windows)]
fn listening_ports(pid: u32) -> Vec<String> {
    let mut netstat = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()),
    );
    netstat.push(r"System32\netstat.exe");
    let output = std::process::Command::new(netstat)
        .args(["-ano", "-p", "TCP"])
        .output()
        .expect("netstat runs");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.contains("LISTENING"))
        .filter(|line| line.split_whitespace().last() == Some(&pid.to_string()))
        .map(|line| line.split_whitespace().nth(1).unwrap_or("?").to_string())
        .collect()
}

/// Snob killed from outside takes the browser with it.
///
/// This is the case no handler of ours can catch — Task Manager, `taskkill /F`,
/// a service manager's stop timeout — and it is what the job object is for.
/// Dropping the `Cdp`, and with it the process handle, is the same kernel
/// event that a killed snob produces: the last handle to the job closes, and
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` empties it. Doing it by drop is what
/// makes the test deterministic rather than a race against a second process.
#[cfg(windows)]
#[test]
fn losing_the_job_handle_takes_the_browser_down() {
    out_of_sight(
        "losing_the_job_handle_takes_the_browser_down",
        Shows::Nothing,
        async {
            let Some(found) = browser::detect() else {
                return skip("no browser installed");
            };

            let temporary = tempfile::tempdir().expect("a temporary directory");
            let profile = temporary.path().join("profile");
            let flags = ["--headless=new".to_string()];
            let launched =
                cdp::launch_headless(&found, &profile, &flags).expect("the browser starts");
            let cdp = cdp::Cdp::connect(launched, &CancelToken::default())
                .await
                .expect("it answers on the pipe");
            let pid = cdp.browser_pid();
            assert!(pid != 0);
            assert!(is_running(pid), "it should be up before we let go of it");

            // Held so the pipe stays open: the browser closing on its pipe would pass
            // this test without the job doing anything.
            let _pipe = cdp.connection().clone();
            // No kill, no close, no polite request: just letting go, which is what
            // being killed from outside amounts to.
            drop(cdp);

            for _ in 0..100 {
                if !is_running(pid) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            panic!("the browser outlived the job it was in");
        },
    );
}

/// Whether a process id still names a live process.
///
/// Asked through the job's own effect rather than by opening the process,
/// because a killed process keeps its id until every handle to it is closed and
/// `OpenProcess` would still succeed on that zombie. `tasklist` reads the live
/// list.
#[cfg(windows)]
fn is_running(pid: u32) -> bool {
    let mut tasklist = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()),
    );
    tasklist.push(r"System32\tasklist.exe");
    let output = std::process::Command::new(tasklist)
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .expect("tasklist runs");
    String::from_utf8_lossy(&output.stdout).contains(&pid.to_string())
}
