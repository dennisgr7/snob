use std::path::PathBuf;
#[cfg(not(windows))]
use std::process::Command;

use snob_core::session::Session;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Browser {
    pub name: &'static str,
    pub path: PathBuf,
    pub major_version: u32,
    pub full_version: String,
    suffix: Option<String>,
}

impl Browser {
    pub fn kind(&self) -> snob_core::telemetry::BrowserKind {
        use snob_core::telemetry::BrowserKind;
        match self.name {
            "Chrome" => BrowserKind::Chrome,
            "Edge" => BrowserKind::Edge,
            "Brave" => BrowserKind::Brave,
            "Chromium" => BrowserKind::Chromium,
            _ => BrowserKind::Other,
        }
    }

    pub fn user_agent(&self) -> String {
        self.user_agent_at(self.major_version)
    }

    pub fn user_agent_at(&self, major: u32) -> String {
        let platform = platform();
        let mut ua = format!(
            "Mozilla/5.0 ({platform}) AppleWebKit/537.36 (KHTML, like Gecko) \
             Chrome/{major}.0.0.0 Safari/537.36"
        );
        if let Some(suffix) = &self.suffix {
            ua.push_str(&format!(" {suffix}/{major}.0.0.0"));
        }
        ua
    }

    #[cfg(feature = "testing")]
    pub(crate) fn scripted() -> Self {
        Self {
            name: "Chrome",
            path: PathBuf::from("scripted"),
            major_version: 138,
            full_version: "138.0.0.0".to_string(),
            suffix: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn at(path: &str, full_version: &str) -> Self {
        Self {
            name: "Chrome",
            path: PathBuf::from(path),
            major_version: major_version_from_text(full_version).unwrap_or(0),
            full_version: full_version.to_string(),
            suffix: None,
        }
    }
}

fn platform() -> &'static str {
    #[cfg(windows)]
    {
        "Windows NT 10.0; Win64; x64"
    }
    #[cfg(target_os = "macos")]
    {
        "Macintosh; Intel Mac OS X 10_15_7"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "X11; Linux x86_64"
    }
}

const RECHECK_AFTER_SECS: i64 = 24 * 3600;

pub fn refresh_user_agent(session: &mut Session) -> bool {
    if session.user_agent_pinned {
        return false;
    }

    let now = snob_core::clock::now();
    if session
        .user_agent_checked_at
        .is_some_and(|last| now - last < RECHECK_AFTER_SECS)
    {
        return false;
    }
    session.user_agent_checked_at = Some(now);

    let installed = match &session.browser {
        Some(name) => detect_named(name),
        None => detect(),
    };
    if let Some(installed) = installed
        && let Some(fresh) = bumped_to(&session.user_agent, installed.major_version)
    {
        tracing::debug!(
            from = %session.user_agent,
            to = %fresh,
            "the installed browser moved on; following it"
        );
        session.user_agent = fresh;
    }
    true
}

fn bumped_to(user_agent: &str, major: u32) -> Option<String> {
    let mut fresh = user_agent.to_string();
    let mut changed = false;

    for token in ["Chrome/", "Edg/"] {
        let Some(at) = fresh.find(token) else {
            continue;
        };
        let from = at + token.len();
        let len = fresh[from..]
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(fresh.len() - from);
        if len == 0 {
            continue;
        }
        if fresh[from..from + len] != *major.to_string() {
            fresh.replace_range(from..from + len, &major.to_string());
            changed = true;
        }
    }

    changed.then_some(fresh)
}

pub fn detect() -> Option<Browser> {
    detect_all().into_iter().next()
}

pub fn detect_all() -> Vec<Browser> {
    probe(|_| true)
}

pub fn detect_named(name: &str) -> Option<Browser> {
    probe(|candidate| candidate == name).into_iter().next()
}

fn probe(wanted: impl Fn(&str) -> bool) -> Vec<Browser> {
    let mut found = Vec::new();
    for (name, suffix, paths) in candidates() {
        if !wanted(name) {
            continue;
        }
        for path in paths {
            if !path.is_file() {
                continue;
            }
            if let Some(full_version) = version_of(&path)
                && let Some(major_version) = major_version_from_text(&full_version)
            {
                found.push(Browser {
                    name,
                    path,
                    major_version,
                    full_version,
                    suffix: suffix.clone(),
                });
                break;
            }
        }
    }
    found
}

type Candidate = (&'static str, Option<String>, Vec<PathBuf>);

#[cfg(windows)]
fn candidates() -> Vec<Candidate> {
    let roots: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
        .iter()
        .filter_map(|v| std::env::var_os(v).map(PathBuf::from))
        .collect();

    let under =
        |relative: &str| -> Vec<PathBuf> { roots.iter().map(|r| r.join(relative)).collect() };

    vec![
        (
            "Chrome",
            None,
            under(r"Google\Chrome\Application\chrome.exe"),
        ),
        (
            "Edge",
            Some("Edg".to_string()),
            under(r"Microsoft\Edge\Application\msedge.exe"),
        ),
        (
            "Brave",
            None,
            under(r"BraveSoftware\Brave-Browser\Application\brave.exe"),
        ),
    ]
}

#[cfg(target_os = "macos")]
fn candidates() -> Vec<Candidate> {
    vec![
        (
            "Chrome",
            None,
            vec![PathBuf::from(
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            )],
        ),
        (
            "Edge",
            Some("Edg".to_string()),
            vec![PathBuf::from(
                "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            )],
        ),
        (
            "Brave",
            None,
            vec![PathBuf::from(
                "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
            )],
        ),
    ]
}

#[cfg(all(unix, not(target_os = "macos")))]
fn candidates() -> Vec<Candidate> {
    let on_path = |names: &[&str]| -> Vec<PathBuf> {
        let Some(path) = std::env::var_os("PATH") else {
            return Vec::new();
        };
        std::env::split_paths(&path)
            .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
            .collect()
    };

    vec![
        (
            "Chrome",
            None,
            on_path(&[
                "google-chrome-stable",
                "google-chrome",
                "chromium",
                "chromium-browser",
            ]),
        ),
        (
            "Edge",
            Some("Edg".to_string()),
            on_path(&["microsoft-edge"]),
        ),
        ("Brave", None, on_path(&["brave-browser"])),
    ]
}

#[cfg(windows)]
fn version_of(path: &std::path::Path) -> Option<String> {
    let directory = path.parent()?;
    std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| full_version_from_text(&e.file_name().to_string_lossy()))
        .max_by_key(|v| {
            v.split('.')
                .map(|part| part.parse::<u32>().unwrap_or(0))
                .collect::<Vec<_>>()
        })
}

#[cfg(not(windows))]
fn version_of(path: &std::path::Path) -> Option<String> {
    use std::process::Stdio;

    let child = {
        let _starting = crate::platform::system::pipe::one_start_at_a_time();
        Command::new(path)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    };
    let output = child.ok()?.wait_with_output().ok()?;
    full_version_from_text(&String::from_utf8_lossy(&output.stdout))
}

fn full_version_from_text(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|word| major_version_from_text(word).is_some())
        .map(str::to_string)
}

fn major_version_from_text(text: &str) -> Option<u32> {
    text.split_whitespace()
        .find_map(|word| {
            let major = word.split('.').next()?;
            if word.contains('.') {
                major.parse::<u32>().ok()
            } else {
                None
            }
        })
        .filter(|v| *v > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_reads_the_major_version_from_what_the_browser_prints() {
        assert_eq!(
            major_version_from_text("Google Chrome 151.0.7922.47"),
            Some(151)
        );
        assert_eq!(
            major_version_from_text("Microsoft Edge 140.0.3485.14"),
            Some(140)
        );
        assert_eq!(major_version_from_text("Brave Browser 1.60.114"), Some(1));
        assert_eq!(
            major_version_from_text("Chromium 138.0.7204.100\n"),
            Some(138)
        );
    }

    #[test]
    fn it_does_not_invent_a_version_when_there_is_none() {
        assert_eq!(major_version_from_text(""), None);
        assert_eq!(major_version_from_text("not a browser"), None);
        assert_eq!(major_version_from_text("Chrome 5"), None);
    }

    #[test]
    fn it_keeps_the_whole_version_it_read() {
        assert_eq!(
            full_version_from_text("Chromium 153.0.8010.52 built on Debian GNU/Linux 13 (trixie)")
                .as_deref(),
            Some("153.0.8010.52")
        );
        assert_eq!(
            full_version_from_text("Microsoft Edge 141.0.3537.57 ").as_deref(),
            Some("141.0.3537.57")
        );
        assert_eq!(full_version_from_text("Locales"), None);
    }

    #[test]
    fn it_recognizes_a_version_directory_name() {
        assert_eq!(major_version_from_text("151.0.7922.47"), Some(151));
        assert_eq!(major_version_from_text("Locales"), None);
        assert_eq!(major_version_from_text("SetupMetrics"), None);
    }

    #[test]
    fn the_user_agent_has_the_shape_instagram_expects() {
        let b = Browser {
            name: "Chrome",
            path: PathBuf::new(),
            major_version: 151,
            full_version: "151.0.7922.47".to_string(),
            suffix: None,
        };
        let ua = b.user_agent();
        assert!(ua.starts_with("Mozilla/5.0 ("));
        assert!(ua.contains("Chrome/151.0.0.0"));
        assert!(ua.ends_with("Safari/537.36"));
        assert!(
            snob_core::session::Session::from_sessionid(
                "1%3Aa%3A2",
                &ua,
                snob_core::session::SessionOrigin::Paste
            )
            .is_ok()
        );
    }

    #[test]
    fn edge_appends_its_brand() {
        let b = Browser {
            name: "Edge",
            path: PathBuf::new(),
            major_version: 140,
            full_version: "140.0.3485.54".to_string(),
            suffix: Some("Edg".to_string()),
        };
        assert!(b.user_agent().ends_with("Edg/140.0.0.0"));
    }

    fn session_with(user_agent: &str) -> Session {
        Session::from_sessionid(
            "1%3Aa%3A2",
            user_agent,
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap()
    }

    #[test]
    fn only_the_version_moves() {
        let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
        assert_eq!(
            bumped_to(ua, 151).unwrap(),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36"
        );
    }

    #[test]
    fn a_derivative_has_both_of_its_versions_moved() {
        let edge = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                    (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0";
        let fresh = bumped_to(edge, 151).unwrap();
        assert!(fresh.contains("Chrome/151.0.0.0"), "{fresh}");
        assert!(fresh.contains("Edg/151.0.0.0"), "{fresh}");
    }

    #[test]
    fn nothing_to_change_reports_nothing() {
        let ua = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                  (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36";
        assert_eq!(bumped_to(ua, 151), None);
        let firefox = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:142.0) \
                       Gecko/20100101 Firefox/142.0";
        assert_eq!(bumped_to(firefox, 151), None);
    }

    #[test]
    fn a_pinned_user_agent_is_never_rewritten() {
        let mut session = session_with(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/100.0.0.0 Safari/537.36",
        );
        session.user_agent_pinned = true;
        let before = session.user_agent.clone();

        assert!(!refresh_user_agent(&mut session));
        assert_eq!(session.user_agent, before);
        assert_eq!(session.user_agent_checked_at, None);
    }

    #[test]
    fn a_recent_check_is_not_repeated() {
        let mut session = session_with(
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/100.0.0.0 Safari/537.36",
        );
        session.user_agent_checked_at = Some(snob_core::clock::now());
        assert!(!refresh_user_agent(&mut session));

        let stale =
            snob_core::clock::now() - std::time::Duration::from_secs(RECHECK_AFTER_SECS as u64 + 1);
        session.user_agent_checked_at = Some(stale);
        assert!(refresh_user_agent(&mut session));

        let moved = session.user_agent_checked_at.unwrap();
        assert!(moved > stale, "the check ran, so its timestamp must move");
        assert!(
            !refresh_user_agent(&mut session),
            "and having moved, it is inside the throttling window again"
        );
    }

    #[test]
    fn the_browser_on_this_machine_yields_a_valid_user_agent() {
        let Some(b) = detect() else {
            return;
        };
        assert!(b.major_version > 0);
        let ua = b.user_agent();
        assert!(ua.starts_with("Mozilla/5.0 ("), "{ua}");
        assert!(ua.contains(&format!("Chrome/{}.0.0.0", b.major_version)));
    }
}
