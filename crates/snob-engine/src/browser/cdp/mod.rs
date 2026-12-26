use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use snob_ig::login::BrowserCookies;
use snob_ig::pace::CancelToken;

use crate::browser::Browser;
use crate::platform::system::pipe::{BrowserProcess, PipeTransport};
use crate::platform::system::sync::lock;

mod connection;

pub use connection::{CallError, Connection, Event, OnAttach, PauseRule, Paused};

const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

const POLL_INTERVAL: Duration = Duration::from_millis(250);

const POLL_FOR_READY: Duration = Duration::from_millis(100);

const REALTIME_HOSTS: [&str; 2] = ["*edge-chat*", "gateway.*"];

fn realtime_rules() -> String {
    let rules: Vec<String> = REALTIME_HOSTS
        .iter()
        .map(|host| format!("MAP {host} ~NOTFOUND"))
        .collect();
    format!("--host-resolver-rules={}", rules.join(","))
}

pub const CALL_TIMEOUT: Duration = Duration::from_secs(20);

pub fn login_url() -> String {
    snob_ig::client::site().join("accounts/login/").map_or_else(
        |_| format!("{}/accounts/login/", snob_ig::BASE_URL),
        String::from,
    )
}

pub struct Launched {
    process: BrowserProcess,
    transport: PipeTransport,
    profile: PathBuf,
    windowless: bool,
    held: std::fs::File,
}

pub fn launch(browser: &Browser, profile: &Path) -> Result<Launched> {
    launch_in(
        browser,
        profile,
        &["--test-type".to_string()],
        &login_url(),
        false,
    )
}

pub fn launch_headless(browser: &Browser, profile: &Path, flags: &[String]) -> Result<Launched> {
    launch_in(browser, profile, flags, "about:blank", true)
}

#[cfg(unix)]
fn clear_a_lock_left_by_another_host(profile: &Path) {
    let Ok(target) = std::fs::read_link(profile.join("SingletonLock")) else {
        return;
    };
    let target = target.to_string_lossy();
    let Some((host, _pid)) = target.rsplit_once('-') else {
        return;
    };
    let ours = crate::browser::headless::profile::this_host();
    if ours.is_empty() || host == ours {
        return;
    }
    tracing::debug!(%host, %ours, "clearing a profile lock left by another host");
    for name in ["SingletonLock", "SingletonSocket", "SingletonCookie"] {
        let _ = std::fs::remove_file(profile.join(name));
    }
}

fn launch_in(
    browser: &Browser,
    profile: &Path,
    flags: &[String],
    start_at: &str,
    windowless: bool,
) -> Result<Launched> {
    crate::store::fs_security::create_private_dir(profile)
        .with_context(|| format!("could not create {}", profile.display()))?;
    let Some(held) = crate::browser::headless::profile::hold(profile).with_context(|| {
        format!(
            "could not lock the browser profile at {}",
            profile.display()
        )
    })?
    else {
        let said = if windowless {
            windowless_died_early(Some(PROFILE_IN_USE), profile)
        } else {
            died_early(Some(PROFILE_IN_USE), profile)
        };
        return Err(ProfileInUse {
            said,
            handed_over: false,
        }
        .into());
    };
    #[cfg(unix)]
    clear_a_lock_left_by_another_host(profile);

    if windowless {
        crate::browser::headless::caches::trim(profile);
    }
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    keep_passwords_unsaved(profile);

    let mut arguments = vec![
        format!("--user-data-dir={}", profile.display()),
        "--remote-debugging-pipe".to_string(),
        "--disable-blink-features=AutomationControlled".to_string(),
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        features_off(windowless).to_string(),
        "--disable-component-update".to_string(),
        "--disable-extensions".to_string(),
        "--disable-default-apps".to_string(),
        "--disable-sync".to_string(),
        realtime_rules(),
    ];
    if windowless {
        arguments.push("--disable-renderer-backgrounding".to_string());
    }
    arguments.extend(flags.iter().cloned());
    arguments.push(start_at.to_string());

    let (mut process, transport) = crate::platform::system::pipe::spawn(&browser.path, &arguments)
        .with_context(|| format!("could not start {}", browser.name))?;
    process.hand_down(&held);

    Ok(Launched {
        process,
        transport,
        profile: profile.to_path_buf(),
        windowless,
        held,
    })
}

fn features_off(windowless: bool) -> &'static str {
    if windowless {
        "--disable-features=Translate,SpareRendererForSitePerProcess"
    } else {
        "--disable-features=Translate"
    }
}

fn keep_passwords_unsaved(profile: &Path) {
    if let Err(e) = seed_preferences(profile) {
        tracing::warn!(
            error = format!("{e:#}"),
            "could not turn the password manager off in the browser's profile"
        );
    }
}

fn seed_preferences(profile: &Path) -> Result<()> {
    let dir = profile.join("Default");
    crate::store::fs_security::create_private_dir(&dir)
        .with_context(|| format!("could not create {}", dir.display()))?;
    let file = dir.join("Preferences");
    let mut preferences = match std::fs::read(&file) {
        Ok(bytes) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(preferences @ Value::Object(_)) => preferences,
            _ => return Ok(()),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e).with_context(|| format!("could not read {}", file.display())),
    };
    if !without_saved_passwords(&mut preferences) {
        return Ok(());
    }
    let beside = dir.join("Preferences.snob");
    std::fs::write(&beside, serde_json::to_vec(&preferences)?)
        .with_context(|| format!("could not write {}", beside.display()))?;
    std::fs::rename(&beside, &file)
        .with_context(|| format!("could not replace {}", file.display()))?;
    Ok(())
}

fn without_saved_passwords(preferences: &mut Value) -> bool {
    let Some(top) = preferences.as_object_mut() else {
        return false;
    };
    let mut changed = false;
    let offer = top
        .entry("credentials_enable_service")
        .or_insert(Value::Null);
    if *offer != false {
        *offer = Value::Bool(false);
        changed = true;
    }
    let profile = top.entry("profile").or_insert_with(|| json!({}));
    if !profile.is_object() {
        *profile = json!({});
    }
    if let Some(profile) = profile.as_object_mut() {
        let manager = profile
            .entry("password_manager_enabled")
            .or_insert(Value::Null);
        if *manager != false {
            *manager = Value::Bool(false);
            changed = true;
        }
    }
    changed
}

const PROFILE_IN_USE: i32 = 21;

#[derive(Debug)]
pub struct ProfileInUse {
    said: String,
    handed_over: bool,
}

impl ProfileInUse {
    pub fn handed_over(&self) -> bool {
        self.handed_over
    }
}

impl std::fmt::Display for ProfileInUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

impl std::error::Error for ProfileInUse {}

#[derive(Debug)]
pub struct WindowClosed;

impl std::fmt::Display for WindowClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the browser window was closed before anybody logged in")
    }
}

impl std::error::Error for WindowClosed {}

#[derive(Debug)]
pub struct NobodyLoggedIn;

impl std::fmt::Display for NobodyLoggedIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no login happened within {} minutes",
            LOGIN_TIMEOUT.as_secs() / 60
        )
    }
}

impl std::error::Error for NobodyLoggedIn {}

fn died_early(code: Option<i32>, profile: &Path) -> String {
    match code {
        Some(0 | PROFILE_IN_USE) => format!(
            "the browser closed straight away, which means one is already open on snob's \
             profile at {}.\n\
             Close that window and try again, or use \"snob login --paste\".",
            profile.display()
        ),
        None => "the browser was killed before it answered.\n\
                 Try again, or use \"snob login --paste\"."
            .to_string(),
        Some(code) => format!(
            "the browser exited with code {code} instead of starting.\n\
             Try \"snob login --paste\" instead."
        ),
    }
}

fn windowless_died_early(code: Option<i32>, profile: &Path) -> String {
    match code {
        Some(0 | PROFILE_IN_USE) => format!(
            "another snob is using the browser snob sends its requests from (its profile \
             is at {}).\n\
             Wait for that run to finish and try again.",
            profile.display()
        ),
        None => "the browser snob sends its requests from was killed before it started.\n\
                 Try again."
            .to_string(),
        Some(code) => format!(
            "the browser snob sends its requests from exited with code {code} instead of \
             starting."
        ),
    }
}

pub struct Cdp {
    connection: Connection,
    process: std::sync::Mutex<BrowserProcess>,
    profile: PathBuf,
    windowless: bool,
    held: std::fs::File,
}

impl Cdp {
    pub async fn connect(launched: Launched, cancel: &CancelToken) -> Result<Self> {
        let Launched {
            process,
            transport,
            profile,
            windowless,
            held,
        } = launched;
        let cdp = Self {
            connection: Connection::start(transport),
            process: std::sync::Mutex::new(process),
            profile,
            windowless,
            held,
        };
        cdp.wait_until_ready(cancel).await?;
        Ok(cdp)
    }

    async fn wait_until_ready(&self, cancel: &CancelToken) -> Result<()> {
        let deadline = tokio::time::Instant::now() + STARTUP_TIMEOUT;
        let asked = self
            .connection
            .call(None, "Browser.getVersion", json!({}), STARTUP_TIMEOUT);
        tokio::pin!(asked);
        let mut closed = false;

        loop {
            if cancel.is_canceled() {
                bail!("canceled");
            }
            if let Some(left) = self.left_early() {
                return Err(left);
            }
            if closed {
                tokio::time::sleep(POLL_FOR_READY).await;
            } else {
                match tokio::time::timeout(POLL_FOR_READY, &mut asked).await {
                    Ok(Ok(_) | Err(CallError::Refused { .. })) => return Ok(()),
                    Ok(Err(_)) => closed = true,
                    Err(_) => {}
                }
            }
            if tokio::time::Instant::now() >= deadline {
                bail!(
                    "the browser did not answer its debugging pipe within {} seconds",
                    STARTUP_TIMEOUT.as_secs()
                );
            }
        }
    }

    fn left_early(&self) -> Option<anyhow::Error> {
        let ended = lock(&self.process).try_wait().ok().flatten()?;
        let said = if self.windowless {
            windowless_died_early(ended.code, &self.profile)
        } else {
            died_early(ended.code, &self.profile)
        };
        Some(match ended.code {
            Some(code @ (0 | PROFILE_IN_USE)) => ProfileInUse {
                said,
                handed_over: code == 0,
            }
            .into(),
            _ => anyhow!(said),
        })
    }

    async fn was_closed(&self) -> bool {
        for _ in 0..100 {
            let ended = lock(&self.process).try_wait().ok().flatten();
            if let Some(ended) = ended {
                return ended.code == Some(0);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        false
    }

    pub async fn close(self) {
        self.set_mode(crate::platform::system::power::qos::Mode::Normal);
        let _ = self
            .connection
            .call(None, "Browser.close", json!({}), CALL_TIMEOUT)
            .await;
        let mut process = self.process.into_inner().unwrap_or_else(|e| e.into_inner());
        if process.wait_up_to(Duration::from_secs(5)).await.is_none() {
            process.kill();
            process.wait_up_to(Duration::from_secs(5)).await;
        }
        drop(self.held);
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub async fn browser_call(&self, method: &str, params: Value) -> Result<Value> {
        self.connection
            .call(None, method, params, CALL_TIMEOUT)
            .await
            .map_err(|e| self.explained(e))
    }

    pub async fn page_call(
        &self,
        session: &str,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.connection
            .call(Some(session), method, params, timeout)
            .await
            .map_err(|e| self.explained(e))
    }

    fn explained(&self, error: CallError) -> anyhow::Error {
        if let CallError::Closed { method, .. } = &error
            && let Some(left) = self.left_early()
        {
            return anyhow!("{left}\n(while waiting for {method})");
        }
        anyhow::Error::new(error)
    }

    pub(crate) fn set_mode(&self, mode: crate::platform::system::power::qos::Mode) {
        lock(&self.process).set_mode(mode);
    }

    pub fn browser_pid(&self) -> u32 {
        lock(&self.process).id()
    }

    pub async fn user_agent(&self) -> Result<String> {
        let result = self.browser_call("Browser.getVersion", json!({})).await?;
        result
            .get("userAgent")
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| anyhow!("the browser did not report its User-Agent"))
    }

    pub async fn cookies(&self) -> Result<Vec<Value>> {
        let mut result = self.browser_call("Storage.getCookies", json!({})).await?;
        Ok(match result.get_mut("cookies").map(Value::take) {
            Some(Value::Array(cookies)) => cookies,
            _ => Vec::new(),
        })
    }

    pub async fn instagram_cookies(&self) -> Result<Option<BrowserCookies>> {
        Ok(collect(&self.cookies().await?))
    }
}

pub(crate) fn is_instagram(domain: &str) -> bool {
    domain == "instagram.com" || domain.ends_with(".instagram.com")
}

fn collect(cookies: &[Value]) -> Option<BrowserCookies> {
    let site = snob_ig::client::site();
    match site.host_str() {
        Some(host) if !is_instagram(host) => collect_for(cookies, host),
        _ => collect_where(cookies, is_instagram),
    }
}

pub fn collect_for(cookies: &[Value], host: &str) -> Option<BrowserCookies> {
    collect_where(cookies, |domain| {
        let domain = domain.trim_start_matches('.');
        !domain.is_empty() && (host == domain || host.ends_with(&format!(".{domain}")))
    })
}

fn collect_where(cookies: &[Value], ours: impl Fn(&str) -> bool) -> Option<BrowserCookies> {
    let mut found = BrowserCookies::default();

    for cookie in cookies {
        let domain = cookie.get("domain").and_then(Value::as_str).unwrap_or("");
        if !ours(domain) {
            continue;
        }
        let (Some(name), Some(value)) = (
            cookie.get("name").and_then(Value::as_str),
            cookie.get("value").and_then(Value::as_str),
        ) else {
            continue;
        };
        if value.is_empty() {
            continue;
        }

        match name {
            "sessionid" => found.sessionid = value.into(),
            "ds_user_id" => found.ds_user_id = Some(value.to_string()),
            "csrftoken" => found.csrftoken = Some(value.into()),
            "mid" => found.mid = Some(value.to_string()),
            "ig_did" => found.ig_did = Some(value.to_string()),
            "datr" => found.datr = Some(value.to_string()),
            _ => {}
        }
    }

    (!found.sessionid.is_empty()).then_some(found)
}

pub async fn wait_for_login(cdp: &Cdp, cancel: &CancelToken) -> Result<BrowserCookies> {
    let deadline = tokio::time::Instant::now() + LOGIN_TIMEOUT;

    loop {
        if cancel.is_canceled() {
            bail!("canceled");
        }
        match cdp.instagram_cookies().await {
            Ok(Some(seen)) => {
                if cancel.sleep_or_cancel(POLL_INTERVAL).await {
                    bail!("canceled");
                }
                return Ok(match cdp.instagram_cookies().await {
                    Ok(Some(settled)) => settled,
                    _ => seen,
                });
            }
            Ok(None) => {}
            Err(_) if cdp.was_closed().await => return Err(WindowClosed.into()),
            Err(e) => return Err(e),
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(NobodyLoggedIn.into());
        }
        if cancel.sleep_or_cancel(POLL_INTERVAL).await {
            bail!("canceled");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_another_snob_holds_is_not_started_on() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("42");
        std::fs::create_dir_all(&profile).unwrap();
        let _held = crate::browser::headless::profile::hold(&profile)
            .unwrap()
            .expect("nobody holds it yet");
        let nowhere = Browser::at(&tmp.path().join("no-browser").to_string_lossy(), "158.0");

        let refused = launch_headless(&nowhere, &profile, &[])
            .err()
            .expect("refused");
        let in_use = refused
            .downcast_ref::<ProfileInUse>()
            .expect("the profile in use");
        assert!(!in_use.handed_over());
        assert!(
            !profile.join("Default").exists(),
            "the profile was prepared"
        );
    }

    #[test]
    fn a_browser_with_no_window_keeps_no_spare_page_process() {
        let spare = "SpareRendererForSitePerProcess";
        assert!(features_off(true).contains(spare));
        assert!(!features_off(false).contains(spare));
        for windowless in [true, false] {
            assert!(
                features_off(windowless).starts_with("--disable-features=Translate"),
                "Chrome reads the last --disable-features alone"
            );
        }
    }

    #[test]
    fn the_password_manager_is_off_before_the_browser_reads_the_profile() {
        let read = |file: &Path| -> Value {
            serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
        };
        let off = |preferences: &Value| {
            preferences["credentials_enable_service"] == false
                && preferences["profile"]["password_manager_enabled"] == false
        };

        let temporary = tempfile::tempdir().unwrap();
        let profile = temporary.path().join("profile");
        let file = profile.join("Default").join("Preferences");
        keep_passwords_unsaved(&profile);
        assert!(off(&read(&file)), "{}", read(&file));

        std::fs::write(
            &file,
            r#"{"credentials_enable_service":true,"profile":{"name":"Person 1","password_manager_enabled":true},"intl":{"accept_languages":"es"}}"#,
        )
        .unwrap();
        keep_passwords_unsaved(&profile);
        let merged = read(&file);
        assert!(off(&merged), "{merged}");
        assert_eq!(merged["profile"]["name"], "Person 1");
        assert_eq!(merged["intl"]["accept_languages"], "es");

        let seeded = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        keep_passwords_unsaved(&profile);
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            seeded,
            "written again"
        );
        assert!(!profile.join("Default").join("Preferences.snob").exists());

        for foreign in ["not json", "[1, 2]"] {
            std::fs::write(&file, foreign).unwrap();
            keep_passwords_unsaved(&profile);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), foreign);
        }
    }

    #[test]
    fn a_profile_entry_of_the_wrong_shape_does_not_panic() {
        let mut preferences = json!({ "profile": 3 });
        assert!(without_saved_passwords(&mut preferences));
        assert_eq!(preferences["profile"]["password_manager_enabled"], false);
        assert!(!without_saved_passwords(&mut json!([])));
    }

    #[test]
    fn every_realtime_host_is_kept_from_resolving_in_one_switch() {
        assert_eq!(
            realtime_rules(),
            "--host-resolver-rules=MAP *edge-chat* ~NOTFOUND,MAP gateway.* ~NOTFOUND"
        );
    }

    #[test]
    fn a_browser_that_exited_cleanly_names_the_profile() {
        let profile = Path::new("C:/somewhere/browser-profile");
        let said = died_early(Some(0), profile);
        assert!(said.contains("already open"), "{said}");
        assert!(said.contains("browser-profile"), "{said}");
        assert!(said.contains("--paste"), "{said}");
        assert!(
            !said.contains("did not open"),
            "that is the startup timeout, a different failure: {said}"
        );
    }

    #[test]
    fn a_windowless_browser_names_the_other_snob() {
        let profile = Path::new("/home/someone/.local/share/snob/browser-profile");
        let said = windowless_died_early(Some(0), profile);
        assert!(said.contains("another snob"), "{said}");
        assert!(said.contains("browser-profile"), "{said}");
        for wrong in ["window", "--paste"] {
            assert!(!said.contains(wrong), "{wrong}: {said}");
        }
        assert_eq!(windowless_died_early(Some(PROFILE_IN_USE), profile), said);
        let said = windowless_died_early(Some(3), profile);
        assert!(
            said.contains('3') && !said.contains("another snob"),
            "{said}"
        );
    }

    fn cookie(name: &str, value: &str, domain: &str) -> Value {
        json!({ "name": name, "value": value, "domain": domain })
    }

    #[test]
    fn it_collects_the_session_once_it_appears() {
        let cookies = vec![
            cookie("sessionid", "42%3AAbCd%3A20", ".instagram.com"),
            cookie("ds_user_id", "42", ".instagram.com"),
            cookie("csrftoken", "tok", ".instagram.com"),
            cookie("mid", "m", "instagram.com"),
            cookie("ig_did", "d", ".instagram.com"),
            cookie("datr", "dt", ".instagram.com"),
        ];

        let found = collect(&cookies).unwrap();
        assert_eq!(found.sessionid.expose(), "42%3AAbCd%3A20");
        assert_eq!(found.ds_user_id.as_deref(), Some("42"));
        assert_eq!(
            found
                .csrftoken
                .as_ref()
                .map(snob_core::secret::Secret::expose),
            Some("tok")
        );
        assert_eq!(found.ig_did.as_deref(), Some("d"));
        assert_eq!(found.datr.as_deref(), Some("dt"));
    }

    #[test]
    fn before_the_login_there_is_no_session_yet() {
        let cookies = vec![
            cookie("csrftoken", "tok", ".instagram.com"),
            cookie("mid", "m", ".instagram.com"),
        ];
        assert!(collect(&cookies).is_none());
    }

    #[test]
    fn an_empty_session_cookie_does_not_count_as_a_login() {
        assert!(collect(&[cookie("sessionid", "", ".instagram.com")]).is_none());
    }

    #[test]
    fn other_sites_are_left_alone() {
        let cookies = vec![
            cookie("sessionid", "someone-elses", "notinstagram.com"),
            cookie("sessionid", "also-not", "instagram.com.example.net"),
            cookie("sessionid", "nope", "example.com"),
        ];
        assert!(collect(&cookies).is_none());

        let real = vec![cookie("sessionid", "mine", "www.instagram.com")];
        assert_eq!(collect(&real).unwrap().sessionid.expose(), "mine");
    }

    #[test]
    fn the_cookies_of_a_host_are_the_ones_it_is_sent() {
        let jar = vec![
            cookie("sessionid", "mine", ".instagram.com"),
            cookie("csrftoken", "tok", "www.instagram.com"),
            cookie("datr", "elsewhere", "i.instagram.com"),
            cookie("mid", "no", "notinstagram.com"),
        ];
        let found = collect_for(&jar, "www.instagram.com").unwrap();
        assert_eq!(found.sessionid.expose(), "mine");
        assert_eq!(
            found
                .csrftoken
                .as_ref()
                .map(snob_core::secret::Secret::expose),
            Some("tok")
        );
        assert_eq!(
            found.datr, None,
            "a sibling host's cookie is not this one's"
        );
        assert_eq!(found.mid, None);

        let local = vec![cookie("sessionid", "fake", "127.0.0.1")];
        assert_eq!(
            collect_for(&local, "127.0.0.1").unwrap().sessionid.expose(),
            "fake"
        );
        assert!(collect_for(&local, "127.0.0.2").is_none());
    }

    #[test]
    fn what_killed_the_browser_decides_what_is_said() {
        let profile = std::path::Path::new("/tmp/snob-profile");

        let killed = died_early(None, profile);
        assert!(killed.contains("killed"), "{killed}");
        assert!(
            !killed.contains("already open"),
            "there is no window to close: {killed}"
        );

        let failed = died_early(Some(3), profile);
        assert!(failed.contains("code 3"), "{failed}");
        let failed = died_early(Some(127), profile);
        assert!(failed.contains("127"), "{failed}");
        assert!(!failed.contains("already open"), "{failed}");
    }

    #[test]
    fn the_browser_messages_have_no_source_indentation_in_them() {
        let profile = std::path::Path::new("/tmp/snob-profile");
        for message in [
            died_early(Some(0), profile),
            died_early(None, profile),
            died_early(Some(3), profile),
        ] {
            assert!(
                !message.contains("  "),
                "a run of spaces survived: {message:?}"
            );
            for line in message.lines() {
                assert!(!line.starts_with(' '), "a line is indented: {line:?}");
            }
        }
    }
}
