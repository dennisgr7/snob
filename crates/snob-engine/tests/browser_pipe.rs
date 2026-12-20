use std::future::Future;
use std::path::PathBuf;

#[cfg(windows)]
use std::time::Duration;

use snob_engine::api::CancelToken;
use snob_engine::browser::{self, cdp};
use snob_engine::local::paths::AppPaths;

#[cfg(windows)]
#[path = "browser_pipe/desktop.rs"]
mod desktop;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    AWindow,
    Nothing,
}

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

#[cfg(windows)]
#[test]
fn a_window_shown_on_a_tests_own_desktop_is_not_on_the_persons() {
    out_of_sight(
        "a_window_shown_on_a_tests_own_desktop_is_not_on_the_persons",
        Shows::AWindow,
        async { desktop::show_a_window_for_a_moment() },
    );
}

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

fn skip(why: &str) {
    let required = snob_engine::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER");
    assert!(!required, "{why}, and SNOB_TEST_REQUIRE_BROWSER needs one");
    eprintln!("{why}; skipping");
}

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

            let active_port = profile.join("DevToolsActivePort");
            assert!(
                !active_port.exists(),
                "the browser wrote {} , so it is listening on a port after all",
                active_port.display()
            );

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

            let _pipe = cdp.connection().clone();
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
