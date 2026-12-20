use crate::store::paths::AppPaths;
use anyhow::Result;
use serde_json::{Value, json};
use snob_ig::pace::CancelToken;

use super::COMMAND_TIMEOUT;
use super::launch::{attach_to_a_tab, reached};
use super::tab::{evaluate, navigate_tab};
use crate::browser::cdp::Cdp;
use crate::platform::system::sync::lock;

static CLOSING: std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>> =
    std::sync::Mutex::new(Vec::new());

const PROBE_PREFIX: &str = "browser-probe-";

fn probe_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix(PROBE_PREFIX)?;
    let (pid, seq) = rest.split_once('-')?;
    seq.parse::<u32>().ok()?;
    pid.parse::<u32>().ok()
}

fn dir_epoch_ms(path: &std::path::Path) -> i64 {
    std::fs::symlink_metadata(path)
        .ok()
        .and_then(|meta| meta.modified().or_else(|_| meta.created()).ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|dur| i64::try_from(dur.as_millis()).ok())
        .unwrap_or(i64::MAX)
}

pub(super) fn clean_stale_probes(paths: &AppPaths) {
    let Ok(entries) = std::fs::read_dir(paths.data_dir()) else {
        return;
    };
    let me = std::process::id();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(pid) = probe_pid(name) else {
            continue;
        };
        if pid == me {
            continue;
        }
        let path = entry.path();
        if !crate::store::db::claim_owner::ended(pid, dir_epoch_ms(&path)) {
            continue;
        }
        if let Err(e) = crate::store::fs_security::remove_tree(&path) {
            tracing::debug!(
                error = %e,
                path = %path.display(),
                "could not remove stale probe profile"
            );
        }
    }
}

pub(super) async fn machine_hints(
    browser: &crate::browser::Browser,
    paths: &AppPaths,
) -> Option<Value> {
    let mut known = KnownHints::read(paths);
    if let Some(values) = known.for_browser(browser) {
        return Some(values);
    }
    match ask_without_the_flag(browser, paths).await {
        Ok(values) => {
            if known.remember_answer(browser, &values) {
                known.write(paths);
            }
            Some(values)
        }
        Err(e) => {
            reached("the browser asked about the machine did not say");
            tracing::debug!(error = %e, "could not ask the browser about the machine");
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MachineHints {
    pub browser: std::path::PathBuf,
    pub version: String,
    pub values: Value,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct KnownHints {
    #[serde(default)]
    pub hints: Vec<MachineHints>,
}

impl KnownHints {
    pub fn read(paths: &AppPaths) -> Self {
        std::fs::read(paths.browser_hints_file())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn write(&self, paths: &AppPaths) {
        let path = paths.browser_hints_file();
        let written = serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&path, bytes));
        if let Err(e) = written {
            tracing::debug!(error = %e, path = %path.display(), "could not keep the machine hints");
        }
    }

    pub fn for_browser(&self, browser: &crate::browser::Browser) -> Option<Value> {
        self.hints
            .iter()
            .find(|h| h.browser == browser.path && h.version == browser.full_version)
            .map(|h| h.values.clone())
    }

    pub fn remember(&mut self, hints: MachineHints) {
        self.hints.retain(|h| h.browser != hints.browser);
        self.hints.push(hints);
    }

    pub fn remember_answer(&mut self, browser: &crate::browser::Browser, values: &Value) -> bool {
        let answered = values
            .get("uaFullVersion")
            .and_then(Value::as_str)
            .and_then(|version| version.split('.').next()?.parse::<u32>().ok());
        if answered != Some(browser.major_version) {
            return false;
        }
        self.remember(MachineHints {
            browser: browser.path.clone(),
            version: browser.full_version.clone(),
            values: values.clone(),
        });
        true
    }
}

pub(super) async fn probes_closed() {
    let closing = std::mem::take(&mut *lock(&CLOSING));
    for probe in closing {
        let _ = probe.await;
    }
}

pub(super) async fn ask_without_the_flag(
    browser: &crate::browser::Browser,
    paths: &AppPaths,
) -> Result<Value> {
    struct Throwaway(std::path::PathBuf);

    impl Throwaway {
        async fn gone(mut self) {
            let dir = std::mem::take(&mut self.0);
            let _ = tokio::task::spawn_blocking(move || remove(&dir)).await;
        }
    }

    impl Drop for Throwaway {
        fn drop(&mut self) {
            let dir = std::mem::take(&mut self.0);
            if dir.as_os_str().is_empty() || crate::store::fs_security::remove_tree(&dir).is_ok() {
                return;
            }
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => drop(runtime.spawn_blocking(move || remove(&dir))),
                Err(_) => remove(&dir),
            }
        }
    }

    fn remove(dir: &std::path::Path) {
        if let Err(e) = crate::store::fs_security::remove_tree_patiently(dir) {
            tracing::debug!(error = %e, "could not remove the probe's profile");
        }
    }

    static PROBES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    paths.ensure_dirs()?;
    let cleanup_paths = paths.clone();
    let _ = tokio::task::spawn_blocking(move || clean_stale_probes(&cleanup_paths)).await;
    let n = PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = paths
        .data_dir()
        .join(format!("{PROBE_PREFIX}{}-{n}", std::process::id()));
    crate::store::fs_security::create_fresh_private_dir(&dir)?;
    let dir = Throwaway(dir);
    let cancel = CancelToken::default();
    let flags = ["--headless=new".to_string()];
    let launched = crate::browser::cdp::launch_headless(browser, &dir.0, &flags)?;
    let cdp = Cdp::connect(launched, &cancel).await?;
    reached("the browser asked about the machine answers");
    let found = match attach_to_a_tab(&cdp).await {
        Ok(tab) => probe_platform(&cdp, &tab.session).await,
        Err(e) => Err(e),
    };
    reached("the machine was asked about");
    let closing = tokio::spawn(async move {
        cdp.close().await;
        dir.gone().await;
    });
    let mut probes = lock(&CLOSING);
    probes.retain(|probe| !probe.is_finished());
    probes.push(closing);
    found
}

async fn probe_platform(cdp: &Cdp, tab: &str) -> Result<Value> {
    struct Serving(tokio::task::JoinHandle<()>);

    impl Drop for Serving {
        fn drop(&mut self) {
            self.0.abort();
        }
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let _server = Serving(tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buffer = [0u8; 2048];
                let asked = stream.read(&mut buffer);
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), asked).await;
                let body = "<!doctype html><title>snob</title>";
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    }));

    navigate_tab(cdp, tab, &format!("http://127.0.0.1:{port}/")).await?;
    evaluate(
        cdp,
        tab,
        "navigator.userAgentData.getHighEntropyValues(\
         ['architecture','bitness','model','platformVersion','wow64',\
         'fullVersionList','uaFullVersion','formFactors'])\
         .then(v => Object.assign({ brands: navigator.userAgentData.brands }, v))",
        COMMAND_TIMEOUT,
    )
    .await
}

pub(super) fn metadata(user_agent: &str, full_version: &str, platform: Option<&Value>) -> Value {
    let said = platform
        .and_then(|p| p.get("brands"))
        .and_then(Value::as_array)
        .map(|all| {
            all.iter()
                .filter_map(|b| {
                    Some((
                        b.get("brand")?.as_str()?.to_string(),
                        b.get("version")?.as_str()?.to_string(),
                    ))
                })
                .collect::<Vec<_>>()
        })
        .filter(|brands| !brands.is_empty());
    let brands = said
        .or_else(|| snob_ig::client_hints::brand_list(user_agent))
        .unwrap_or_default();
    let full = |version: &str| {
        if version.parse::<u32>().is_ok() && full_version.starts_with(&format!("{version}.")) {
            full_version.to_string()
        } else {
            format!("{version}.0.0.0")
        }
    };
    let field = |name: &str, fallback: &str| {
        platform
            .and_then(|p| p.get(name))
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .unwrap_or(fallback)
            .to_string()
    };
    let said_in_full = platform
        .filter(|p| p.get("uaFullVersion").and_then(Value::as_str) == Some(full_version))
        .and_then(|p| p.get("fullVersionList"))
        .and_then(Value::as_array)
        .filter(|list| !list.is_empty())
        .cloned();
    json!({
        "brands": brands
            .iter()
            .map(|(brand, version)| json!({ "brand": brand, "version": version }))
            .collect::<Vec<_>>(),
        "fullVersionList": said_in_full.unwrap_or_else(|| brands
            .iter()
            .map(|(brand, version)| json!({ "brand": brand, "version": full(version) }))
            .collect::<Vec<_>>()),
        "fullVersion": full_version,
        "platform": snob_ig::client_hints::platform_name(user_agent),
        "platformVersion": field("platformVersion", ""),
        "architecture": field(
            "architecture",
            if cfg!(target_arch = "aarch64") { "arm" } else { "x86" },
        ),
        "model": field("model", ""),
        "mobile": false,
        "bitness": field("bitness", "64"),
        "wow64": platform
            .and_then(|p| p.get("wow64"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        "formFactors": platform
            .and_then(|p| p.get("formFactors"))
            .and_then(Value::as_array)
            .filter(|said| !said.is_empty())
            .cloned()
            .unwrap_or_else(|| vec![json!("Desktop")]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                      (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

    #[test]
    fn the_metadata_names_the_real_browser() {
        let platform = json!({
            "platformVersion": "19.0.0",
            "architecture": "x86",
            "bitness": "64",
            "model": "",
            "wow64": false,
        });
        let m = metadata(UA, "141.0.7390.54", Some(&platform));

        let brands: Vec<&str> = m["brands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["brand"].as_str().unwrap())
            .collect();
        assert!(brands.contains(&"Google Chrome"), "{brands:?}");
        assert!(brands.contains(&"Chromium"), "{brands:?}");
        assert!(!brands.iter().any(|b| b.contains("Headless")), "{brands:?}");

        let full: Vec<(&str, &str)> = m["fullVersionList"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| (b["brand"].as_str().unwrap(), b["version"].as_str().unwrap()))
            .collect();
        assert!(
            full.contains(&("Google Chrome", "141.0.7390.54")),
            "{full:?}"
        );
        assert!(full.contains(&("Chromium", "141.0.7390.54")), "{full:?}");
        assert!(
            full.iter()
                .any(|(b, v)| b.starts_with("Not") && v.ends_with(".0.0.0")),
            "the GREASE entry keeps its own version: {full:?}"
        );

        assert_eq!(m["platform"], "Windows");
        assert_eq!(m["platformVersion"], "19.0.0");
        assert_eq!(m["mobile"], false);
    }

    #[test]
    fn a_chromium_is_not_announced_as_google_chrome() {
        let probed = json!({
            "brands": [
                { "brand": "Chromium", "version": "153" },
                { "brand": "Not_A Brand", "version": "8" },
            ],
            "architecture": "",
            "bitness": "",
            "platformVersion": "",
        });
        let m = metadata(UA, "153.0.8010.52", Some(&probed));

        let brands: Vec<&str> = m["brands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["brand"].as_str().unwrap())
            .collect();
        assert_eq!(brands, ["Chromium", "Not_A Brand"]);
        let full: Vec<&str> = m["fullVersionList"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b["version"].as_str().unwrap())
            .collect();
        assert_eq!(full, ["153.0.8010.52", "8.0.0.0"]);
    }

    #[test]
    fn an_empty_answer_is_not_a_value() {
        let blank = json!({ "architecture": "", "bitness": "", "platformVersion": "" });
        let m = metadata(UA, "141.0.7390.54", Some(&blank));
        assert_eq!(
            m["architecture"],
            if cfg!(target_arch = "aarch64") {
                "arm"
            } else {
                "x86"
            }
        );
        assert_eq!(m["bitness"], "64");
        assert_eq!(m["platformVersion"], "");
    }

    #[test]
    fn the_full_versions_are_the_browsers_own() {
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                    (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36 Edg/141.0.0.0";
        let said = json!({
            "brands": [
                { "brand": "Microsoft Edge", "version": "141" },
                { "brand": "Not?A_Brand", "version": "8" },
                { "brand": "Chromium", "version": "141" },
            ],
            "uaFullVersion": "141.0.3537.57",
            "fullVersionList": [
                { "brand": "Microsoft Edge", "version": "141.0.3537.57" },
                { "brand": "Not?A_Brand", "version": "8.0.0.0" },
                { "brand": "Chromium", "version": "141.0.7390.54" },
            ],
        });
        let m = metadata(edge, "141.0.3537.57", Some(&said));
        assert_eq!(m["fullVersionList"], said["fullVersionList"]);

        let stale = metadata(edge, "141.0.3537.71", Some(&said));
        assert_ne!(stale["fullVersionList"], said["fullVersionList"]);
    }

    #[test]
    fn what_each_browser_said_is_kept_apart() {
        let browser = crate::browser::Browser::at;
        let said = |path: &str, version: &str, n: u64| MachineHints {
            browser: std::path::PathBuf::from(path),
            version: version.to_string(),
            values: json!({ "n": n }),
        };
        let mut known = KnownHints::default();
        known.remember(said("/chrome", "141.0.1", 1));
        known.remember(said("/edge", "141.0.9", 2));
        assert_eq!(
            known.for_browser(&browser("/chrome", "141.0.1")),
            Some(json!({ "n": 1 }))
        );
        assert_eq!(
            known.for_browser(&browser("/edge", "141.0.9")),
            Some(json!({ "n": 2 }))
        );
        assert_eq!(known.for_browser(&browser("/chrome", "142.0.0")), None);

        known.remember(said("/chrome", "142.0.0", 3));
        assert_eq!(known.hints.len(), 2, "the newer answer replaced the older");
        assert_eq!(
            known.for_browser(&browser("/chrome", "142.0.0")),
            Some(json!({ "n": 3 }))
        );
    }

    #[test]
    fn an_answer_from_another_build_is_not_kept() {
        let detected = crate::browser::Browser::at("/chrome", "153.0.8010.52");
        let mut known = KnownHints::default();

        let old_build = json!({ "uaFullVersion": "152.0.7999.10", "brands": [] });
        assert!(!known.remember_answer(&detected, &old_build));
        assert_eq!(known.for_browser(&detected), None);
        assert!(!known.remember_answer(&detected, &json!({ "brands": [] })));
        assert_eq!(known.for_browser(&detected), None, "it did not say which");

        let this_build = json!({ "uaFullVersion": "153.0.8010.52", "brands": [] });
        assert!(known.remember_answer(&detected, &this_build));
        assert_eq!(known.for_browser(&detected), Some(this_build));
    }

    #[test]
    fn the_form_factor_is_stated() {
        assert_eq!(
            metadata(UA, "141.0.7390.54", None)["formFactors"],
            json!(["Desktop"])
        );
        let said = json!({ "formFactors": ["Desktop", "XR"] });
        assert_eq!(
            metadata(UA, "141.0.7390.54", Some(&said))["formFactors"],
            json!(["Desktop", "XR"])
        );
    }

    #[test]
    fn without_the_probe_nothing_is_invented() {
        let m = metadata(UA, "141.0.7390.54", None);
        assert_eq!(m["platformVersion"], "");
        assert_eq!(m["bitness"], "64");
    }

    #[test]
    fn stale_probe_directories_from_exited_processes_are_cleaned_up() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();

        let dead_pid = crate::store::db::claim_owner::tests::exited_child();
        let stale = paths.data_dir().join(format!("{PROBE_PREFIX}{dead_pid}-0"));
        std::fs::create_dir_all(stale.join("Default")).unwrap();
        std::fs::write(stale.join("Default").join("Preferences"), b"{}").unwrap();

        let live = paths
            .data_dir()
            .join(format!("{PROBE_PREFIX}{}-0", std::process::id()));
        std::fs::create_dir_all(&live).unwrap();

        let unrelated = paths.data_dir().join("browser-probe-custom");
        std::fs::create_dir_all(&unrelated).unwrap();

        clean_stale_probes(&paths);

        assert!(!stale.exists(), "stale probe directory should be removed");
        assert!(live.exists(), "current process probe must stay");
        assert!(unrelated.exists(), "unrelated directory must stay");
    }
}
