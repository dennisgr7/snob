use std::sync::Arc;
use std::time::Duration;

use crate::store::paths::AppPaths;
use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use snob_core::Pk;
use snob_core::session::Session;
use snob_core::telemetry::{BrowserEvent, Event};
use snob_ig::client::page::PushedBack;
use snob_ig::pace::CancelToken;

use super::identity::{machine_hints, metadata};
use super::live::{Live, ReelsTab};
use super::profile::{self, ProfileMark};
use super::{Account, COMMAND_TIMEOUT, guard, listen};
use crate::browser::Browser;
use crate::browser::cdp::{Cdp, OnAttach, PauseRule};
use crate::platform::system::sync::lock;

const LISTENING_BUFFER: u64 = 1024 * 1024;

pub(crate) const SCREEN: (u32, u32) = (1920, 1080);

const TASKBAR: u32 = 48;

pub(super) async fn for_requests(
    paths: &AppPaths,
    heard: &tokio::sync::broadcast::Sender<(Pk, PushedBack)>,
    session: &Session,
    account: &Account,
) -> Result<Live> {
    let (profile, _) = profile::for_account(paths, session.ds_user_id)?;
    let made_by = ProfileMark::read(&profile).browser;
    let made_it = made_by.as_deref().and_then(|path| {
        crate::browser::detect_all()
            .into_iter()
            .find(|b| b.path == path)
    });
    let browser = made_it
        .or_else(|| {
            session
                .browser
                .as_deref()
                .and_then(crate::browser::detect_named)
        })
        .or_else(crate::browser::detect)
        .ok_or_else(|| {
            told(BrowserEvent::Missing, None, None);
            anyhow!(
                "snob sends its requests from a browser, and no Chrome, Edge, Brave or \
                 Chromium was found on this machine.\n\
                 Install Chrome, Edge or Brave (or Chromium on Linux), or set \
                 SNOB_NO_BROWSER=1 to send them directly — which Instagram can tell \
                 apart from a browser."
            )
        })?;
    refuse_root()?;
    let user_agent = browser.user_agent();

    let hints = machine_hints(&browser, paths).await;

    let flags = windowless_flags(&user_agent);
    let cancel = CancelToken::default();
    let began = std::time::Instant::now();
    let launched = crate::browser::cdp::launch_headless(&browser, &profile, &flags)
        .with_context(|| format!("could not start {} without a window", browser.name))?;
    let cdp = Cdp::connect(launched, &cancel).await?;
    reached("the browser answers");
    let mut mark = ProfileMark::read(&profile);
    if mark.browser.as_deref() != Some(browser.path.as_path()) {
        mark.browser = Some(browser.path.clone());
        mark.write(&profile);
    }

    let listened = Arc::new(listen::Shared::default());
    let armed = Arc::new(guard::Armed::default());
    cdp.connection()
        .set_pause_rule(pause_rule(Arc::clone(&listened), Arc::clone(&armed)));
    let (
        Tab {
            session: tab,
            target: tab_target,
        },
        _,
        dress,
    ) = match dressed(&cdp, &browser, hints.as_ref(), true).await {
        Ok(dressed) => dressed,
        Err(e) => {
            if e.is::<NoTab>() {
                cdp.close().await;
            }
            return Err(e);
        }
    };

    reached("its tab is ready");
    told(
        BrowserEvent::Launched,
        Some(&browser),
        Some(crate::telemetry::millis(began.elapsed())),
    );
    attentive(&cdp, &tab).await?;
    cdp.browser_call(
        "Target.setDiscoverTargets",
        json!({ "discover": true, "filter": [{ "type": "page" }] }),
    )
    .await?;
    *lock(&account.listened) = Some(Arc::clone(&listened));
    let mut latched = listened.latch.heard();
    let tell = heard.clone();
    let pk = session.ds_user_id;
    tokio::spawn(async move {
        let cause = match latched.wait_for(Option::is_some).await {
            Ok(cause) => cause.clone(),
            Err(_) => return,
        };
        if let Some(cause) = cause {
            told(BrowserEvent::PushBack, None, None);
            let _ = tell.send((pk, cause));
        }
    });
    let account_paths = paths.account(pk);
    listen::listen(
        cdp.connection(),
        snob_ig::client::page::Tab::Account,
        tab.clone(),
        tab_target,
        Arc::clone(&listened),
        account_paths.clone(),
    );

    Ok(Live {
        cdp,
        profile,
        account: super::live::TabState::new(tab),
        checked: false,
        mark,
        listened,
        armed,
        account_paths,
        mode: None,
        dress,
        reels: None,
        home: None,
        posts: super::live::ServedPosts::default(),
        stories: super::live::ServedStories::default(),
        home_moved: false,
        signed_out_held: false,
        signed_out_context: None,
    })
}

pub(super) fn pause_rule(listened: Arc<listen::Shared>, armed: Arc<guard::Armed>) -> PauseRule {
    Arc::new(move |params| {
        let pushed_back = listened.latch.get().is_some();
        let documents = lock(&listened.documents);
        guard::judge_heard(pushed_back, params, documents.rediscovered(), &armed)
    })
}

pub(super) fn reached(step: &str) {
    tracing::info!("{step}");
}

pub(crate) fn told(what: BrowserEvent, browser: Option<&Browser>, ms: Option<u32>) {
    crate::telemetry::record(Event::Browser {
        what,
        browser: browser.map(Browser::kind),
        major: browser.and_then(|browser| u16::try_from(browser.major_version).ok()),
        ms,
    });
}

async fn attentive(cdp: &Cdp, tab: &str) -> Result<()> {
    cdp.page_call(tab, "Inspector.enable", json!({}), COMMAND_TIMEOUT)
        .await?;

    cdp.page_call(
        tab,
        "Network.enable",
        json!({
            "maxTotalBufferSize": LISTENING_BUFFER,
            "maxResourceBufferSize": LISTENING_BUFFER / 4,
            "maxPostDataSize": 65_536,
        }),
        COMMAND_TIMEOUT,
    )
    .await?;
    Ok(())
}

pub(super) async fn open_reels_tab(live: &mut Live) -> Result<()> {
    let opened = open_tab(live, snob_ig::client::page::Tab::Reels).await?;
    live.reels = Some(ReelsTab::new(opened));
    Ok(())
}

pub(super) async fn open_home_tab(live: &mut Live) -> Result<()> {
    let opened = open_tab(live, snob_ig::client::page::Tab::Home).await?;
    live.home = Some(super::live::TabState::of(opened));
    Ok(())
}

async fn open_tab(live: &mut Live, tab: snob_ig::client::page::Tab) -> Result<Tab> {
    let created = live
        .cdp
        .browser_call(
            "Target.createTarget",
            json!({ "url": "about:blank", "background": true }),
        )
        .await?;
    let target = created
        .get("targetId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("the browser opened no second tab"))?;
    let attached = live
        .cdp
        .browser_call(
            "Target.attachToTarget",
            json!({ "targetId": target, "flatten": true }),
        )
        .await?;
    let session = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("the browser would not attach to its second tab"))?;
    for (method, params) in &live.dress {
        live.cdp
            .page_call(&session, method, params.clone(), COMMAND_TIMEOUT)
            .await?;
    }
    live.cdp
        .page_call(
            &session,
            "Target.setAutoAttach",
            json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
            COMMAND_TIMEOUT,
        )
        .await?;
    attentive(&live.cdp, &session).await?;
    listen::listen(
        live.cdp.connection(),
        tab,
        session.clone(),
        target.clone(),
        Arc::clone(&live.listened),
        live.account_paths.clone(),
    );
    Ok(Tab { session, target })
}

async fn dressed(
    cdp: &Cdp,
    browser: &Browser,
    hints: Option<&Value>,
    guarded: bool,
) -> Result<(Tab, String, Vec<(&'static str, Value)>)> {
    let (full_version, user_agent) = running_build(cdp, browser).await?;

    let tab = attach_to_a_tab(cdp).await?;

    let metadata = metadata(&user_agent, &full_version, hints);
    let identity = json!({ "userAgent": user_agent, "userAgentMetadata": metadata });
    let mut page_commands = vec![
        ("Emulation.setUserAgentOverride", identity.clone()),
        (
            "Emulation.setFocusEmulationEnabled",
            json!({ "enabled": true }),
        ),
    ];
    let mut worker_commands = vec![("Network.setUserAgentOverride", identity)];
    if guarded {
        page_commands.push(("Fetch.enable", guard::patterns()));
        worker_commands.push(("Fetch.enable", guard::patterns()));
    }
    cdp.connection().set_on_attach(OnAttach {
        page: page_commands.clone(),
        worker: worker_commands,
    });
    cdp.browser_call(
        "Target.setAutoAttach",
        json!({
            "autoAttach": true,
            "waitForDebuggerOnStart": true,
            "flatten": true,
            "filter": [
                { "type": "service_worker", "exclude": false },
                { "type": "shared_worker", "exclude": false },
                { "exclude": true },
            ],
        }),
    )
    .await?;

    for (method, params) in page_commands.clone() {
        cdp.page_call(&tab.session, method, params, COMMAND_TIMEOUT)
            .await?;
    }
    cdp.page_call(
        &tab.session,
        "Target.setAutoAttach",
        json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true }),
        COMMAND_TIMEOUT,
    )
    .await?;
    Ok((tab, user_agent, page_commands))
}

pub(crate) fn refuse_root() -> Result<()> {
    #[cfg(unix)]
    {
        // SAFETY: `geteuid` takes nothing, touches no memory and cannot fail.
        if unsafe { libc::geteuid() } == 0 {
            anyhow::bail!(
                "snob sends its requests from a browser, and Chromium will not run as root \
                 with its sandbox on.\n\
                 Run snob as an ordinary user, or set SNOB_NO_BROWSER=1 to send the requests \
                 directly — which Instagram can tell apart from a browser."
            );
        }
    }
    Ok(())
}

fn windowless_flags(user_agent: &str) -> Vec<String> {
    vec![
        "--headless=new".to_string(),
        format!("--user-agent={user_agent}"),
        format!(
            "--screen-info={{0,0 {}x{} workAreaBottom={TASKBAR}}}",
            SCREEN.0, SCREEN.1
        ),
        "--window-position=0,0".to_string(),
        format!("--window-size={},{}", SCREEN.0, SCREEN.1 - TASKBAR),
        "--blink-settings=primaryPointerType=4,availablePointerTypes=4,\
         primaryHoverType=2,availableHoverTypes=2"
            .to_string(),
        format!("--disk-cache-size={}", super::caches::PAGES_BYTES),
    ]
}

async fn running_build(cdp: &Cdp, browser: &Browser) -> Result<(String, String)> {
    let version = cdp.browser_call("Browser.getVersion", json!({})).await?;
    let full_version = version
        .get("product")
        .and_then(Value::as_str)
        .and_then(|product| product.split('/').nth(1))
        .unwrap_or_default()
        .to_string();
    let running = full_version
        .split('.')
        .next()
        .and_then(|major| major.parse::<u32>().ok())
        .unwrap_or(browser.major_version);
    let user_agent = browser.user_agent_at(running);
    Ok((full_version, user_agent))
}

pub struct RemoteLogin {
    pub cdp: Cdp,
    pub tab: String,
    pub user_agent: String,
}

pub async fn for_a_remote_login(
    browser: &Browser,
    profile: &std::path::Path,
    paths: &AppPaths,
    cancel: &CancelToken,
) -> Result<RemoteLogin> {
    refuse_root()?;
    let hints = machine_hints(browser, paths).await;
    let flags = windowless_flags(&browser.user_agent());
    let launched = crate::browser::cdp::launch_headless(browser, profile, &flags)
        .with_context(|| format!("could not start {} without a window", browser.name))?;
    let cdp = Cdp::connect(launched, cancel).await?;
    let (Tab { session: tab, .. }, user_agent, _) =
        dressed(&cdp, browser, hints.as_ref(), false).await?;
    Ok(RemoteLogin {
        cdp,
        tab,
        user_agent,
    })
}

pub(super) const TAB_WAIT: Duration = Duration::from_secs(5);

const TAB_ASKED_EVERY: Duration = Duration::from_millis(100);

#[derive(Debug)]
pub(super) struct NoTab {
    seen: Vec<String>,
    waited: Duration,
}

impl std::fmt::Display for NoTab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let seen = if self.seen.is_empty() {
            "none".to_string()
        } else {
            self.seen.join(", ")
        };
        write!(
            f,
            "the browser opened no tab in {} s (its targets: {seen})",
            self.waited.as_secs()
        )
    }
}

impl std::error::Error for NoTab {}

fn first_page(targets: &Value) -> Result<String, Vec<String>> {
    let all = targets
        .get("targetInfos")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let page = all
        .iter()
        .filter(|t| t.get("type").and_then(Value::as_str) == Some("page"))
        .find_map(|t| t.get("targetId").and_then(Value::as_str));
    if let Some(page) = page {
        return Ok(page.to_string());
    }
    let mut seen: Vec<String> = Vec::new();
    for kind in all
        .iter()
        .filter_map(|t| t.get("type").and_then(Value::as_str))
    {
        if !seen.iter().any(|s| s == kind) {
            seen.push(kind.to_string());
        }
    }
    Err(seen)
}

async fn wait_for_a_page<F, Fut>(mut ask: F, wait: Duration, every: Duration) -> Result<String>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<Value>>,
{
    let started = tokio::time::Instant::now();
    let mut said: Option<Vec<String>> = None;
    loop {
        let seen = match first_page(&ask().await?) {
            Ok(page) => return Ok(page),
            Err(seen) => seen,
        };
        let waited = started.elapsed();
        if waited >= wait {
            return Err(NoTab { seen, waited }.into());
        }
        if said.as_ref() != Some(&seen) {
            tracing::debug!(?seen, "no tab yet");
            said = Some(seen);
        }
        tokio::time::sleep(every).await;
    }
}

pub(super) fn start_again(error: &anyhow::Error, relaunched: bool) -> bool {
    !relaunched && error.is::<NoTab>()
}

pub(super) async fn attach_to_a_tab(cdp: &Cdp) -> Result<Tab> {
    let page = wait_for_a_page(
        || cdp.browser_call("Target.getTargets", json!({})),
        TAB_WAIT,
        TAB_ASKED_EVERY,
    )
    .await?;
    let attached = cdp
        .browser_call(
            "Target.attachToTarget",
            json!({ "targetId": page, "flatten": true }),
        )
        .await?;
    let session = attached
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow!("the browser would not attach to its tab"))?;
    Ok(Tab {
        session,
        target: page,
    })
}

pub(super) struct Tab {
    pub(super) session: String,
    pub(super) target: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(kinds: &[(&str, &str)]) -> Value {
        let infos: Vec<Value> = kinds
            .iter()
            .map(|(kind, id)| json!({ "type": kind, "targetId": id }))
            .collect();
        json!({ "targetInfos": infos })
    }

    #[test]
    fn the_pages_cache_is_bounded_and_the_graphics_card_stays_on() {
        let flags = windowless_flags("a browser");
        assert!(
            flags.contains(&"--disk-cache-size=104857600".to_string()),
            "{flags:?}"
        );
        assert!(
            flags.iter().all(|flag| !flag.contains("gpu")),
            "drawing in software changes what a page reads of the machine: {flags:?}"
        );
    }

    #[test]
    fn the_first_tab_is_picked_and_without_one_every_target_type_is_named() {
        let found = first_page(&targets(&[
            ("service_worker", "w"),
            ("page", "first"),
            ("page", "second"),
        ]));
        assert_eq!(found, Ok("first".to_string()));

        let none = first_page(&targets(&[
            ("service_worker", "w1"),
            ("browser", "b"),
            ("service_worker", "w2"),
        ]));
        assert_eq!(
            none,
            Err(vec!["service_worker".to_string(), "browser".to_string()])
        );

        assert_eq!(first_page(&json!({})), Err(Vec::new()));
        assert_eq!(
            first_page(&json!({ "targetInfos": "not a list" })),
            Err(Vec::new())
        );
        assert_eq!(
            first_page(&json!({ "targetInfos": [{ "type": "page" }] })),
            Err(vec!["page".to_string()])
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_tab_that_comes_late_is_waited_for() {
        let started = tokio::time::Instant::now();
        let mut asked = 0;
        let page = wait_for_a_page(
            || {
                asked += 1;
                let shown = if asked < 4 {
                    targets(&[("service_worker", "w")])
                } else {
                    targets(&[("page", "late")])
                };
                async move { Ok(shown) }
            },
            TAB_WAIT,
            TAB_ASKED_EVERY,
        )
        .await
        .unwrap();
        assert_eq!(page, "late");
        assert_eq!(asked, 4);
        assert_eq!(started.elapsed(), TAB_ASKED_EVERY * 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_browser_that_never_opens_a_tab_is_given_up_on_naming_what_it_opened() {
        let started = tokio::time::Instant::now();
        let mut asked = 0u32;
        let error = wait_for_a_page(
            || {
                asked += 1;
                async { Ok(targets(&[("service_worker", "w"), ("browser", "b")])) }
            },
            TAB_WAIT,
            TAB_ASKED_EVERY,
        )
        .await
        .unwrap_err();
        assert!(error.is::<NoTab>(), "{error:#}");
        assert_eq!(
            error.to_string(),
            "the browser opened no tab in 5 s (its targets: service_worker, browser)"
        );
        assert_eq!(started.elapsed(), TAB_WAIT);
        assert_eq!(asked, 51);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_call_for_the_targets_is_not_asked_again() {
        let started = tokio::time::Instant::now();
        let mut asked = 0;
        let error = wait_for_a_page(
            || {
                asked += 1;
                async { Err(anyhow!("the browser stopped answering (Target.getTargets)")) }
            },
            TAB_WAIT,
            TAB_ASKED_EVERY,
        )
        .await
        .unwrap_err();
        assert!(!error.is::<NoTab>(), "{error:#}");
        assert_eq!(asked, 1);
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    #[test]
    fn a_browser_that_shows_no_tab_is_started_once_more_and_no_more() {
        let no_tab = || {
            anyhow::Error::from(NoTab {
                seen: vec!["service_worker".to_string()],
                waited: TAB_WAIT,
            })
            .context("could not dress the tab")
        };
        assert!(start_again(&no_tab(), false));
        assert!(!start_again(&no_tab(), true));
        let other = anyhow!("could not start Chrome without a window");
        assert!(!start_again(&other, false));
    }
}
