use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Window, WindowBounds};
use tokio::sync::mpsc;

#[cfg(target_os = "macos")]
mod appkit;
pub mod audio;
pub mod chosen;
#[cfg(all(feature = "testing", windows))]
pub mod hidden;
#[cfg(any(
    windows,
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
mod holds;
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod media;
pub mod memory;
pub mod native;
pub mod notices;
pub(crate) mod parse;
#[cfg(feature = "testing")]
pub mod simulated;
pub mod tray;
#[cfg(all(feature = "testing", target_os = "macos"))]
pub mod unconstrained;
pub mod video_surface;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "macos")]
pub use appkit::name_the_window_menu;

pub fn set_app_id(id: &str) {
    #[cfg(windows)]
    windows::set_app_id(id);
    #[cfg(not(windows))]
    let _ = id;
}

pub fn choose_where(
    system: &dyn System,
    proposed: &str,
    button: String,
    window: &mut Window,
    cx: &mut App,
) -> tokio::sync::oneshot::Receiver<Option<chosen::Chosen>> {
    use chosen::Chosen;
    let (asked, kind): (_, fn(PathBuf) -> Chosen) = match system.choose_a_file(proposed, window, cx)
    {
        Some(asked) => (asked, Chosen::File),
        None => (system.choose_folder(Some(button), cx), Chosen::Folder),
    };
    let (answer, answered) = tokio::sync::oneshot::channel();
    cx.background_executor()
        .spawn(async move {
            let _ = answer.send(asked.await.ok().flatten().map(kind));
        })
        .detach();
    answered
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub dark: bool,
    pub more_contrast: bool,
    pub reduce_motion: bool,
    pub reduce_transparency: bool,
    pub saving_battery: bool,
    pub plugged_in: bool,
    pub text_scale: f32,
    pub locale: String,
    pub material: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dark: false,
            more_contrast: false,
            reduce_motion: false,
            reduce_transparency: false,
            saving_battery: false,
            plugged_in: false,
            text_scale: 1.0,
            locale: "en".to_string(),
            material: false,
        }
    }
}

impl Settings {
    pub fn text_scale(&self) -> f32 {
        if self.text_scale.is_finite() {
            self.text_scale.clamp(1.0, 2.0)
        } else {
            1.0
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Settings(Settings),
    Sleeping,
    Woke { slept: Duration },
    ShuttingDown,
    Online(bool),
    Activate,
    Opened { about: Notice, act: Act },
    Visible(bool),
    DisplaysChanged,
    Locked(bool),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Notice {
    SessionExpired,
    UpdateReady,
    ClientAsking,
    Run { automation: String },
    WhileAway,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Act {
    Open,
    Reveal(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub does: Act,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub done: Option<f32>,
    pub status: String,
    pub count: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub path: PathBuf,
    pub round: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub about: Notice,
    pub title: String,
    pub body: String,
    pub progress: Option<Progress>,
    pub picture: Option<Picture>,
    pub actions: Vec<Action>,
}

impl Notification {
    pub fn words(about: Notice, title: String, body: String) -> Self {
        Self {
            about,
            title,
            body,
            progress: None,
            picture: None,
            actions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shows {
    pub progress: bool,
    pub changes: bool,
    pub pictures: bool,
    pub buttons: bool,
}

impl Shows {
    pub const WORDS: Self = Self {
        progress: false,
        changes: false,
        pictures: false,
        buttons: false,
    };

    pub const ALL: Self = Self {
        progress: true,
        changes: true,
        pictures: true,
        buttons: true,
    };
}

pub trait System {
    fn settings(&self) -> Settings;

    fn online(&self) -> Option<bool>;

    fn notify(&self, notification: Notification, cx: &mut App);

    fn renotify(&self, notification: Notification, cx: &mut App);

    fn unnotify(&self, about: &Notice, cx: &mut App);

    fn shows(&self) -> Shows;

    fn pictures_kept_in(&self) -> Option<PathBuf> {
        None
    }

    fn open_folder(&self, folder: &Path, cx: &mut App);

    fn reveal(&self, path: &Path, cx: &mut App) {
        let folder = if path.is_dir() {
            Some(path)
        } else {
            path.parent()
        };
        if let Some(folder) = folder {
            self.open_folder(folder, cx);
        }
    }

    fn copy(&self, text: &str, cx: &mut App);

    fn pasted(&self, cx: &mut App) -> Option<String>;

    fn hold_shutdown(&self, why: &str) -> Box<dyn Send>;

    fn attended(&self, attended: bool);

    fn rest(&self, resting: bool);

    fn restart(&self, cx: &mut App);

    fn events(&self) -> mpsc::UnboundedReceiver<Event>;

    fn sessions_ending(&self) -> mpsc::UnboundedReceiver<()>;

    fn copy_image(&self, bytes: Vec<u8>, cx: &mut App);

    fn downloads(&self) -> Option<PathBuf>;

    fn choose_folder(
        &self,
        button: Option<String>,
        cx: &mut App,
    ) -> tokio::sync::oneshot::Receiver<Option<PathBuf>>;

    fn choose_a_file(
        &self,
        proposed: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<tokio::sync::oneshot::Receiver<Option<PathBuf>>> {
        let _ = (proposed, window, cx);
        None
    }

    fn open_url(&self, url: &str, cx: &mut App);

    fn put(&self, window: &mut Window, bounds: WindowBounds, cx: &mut App) {
        let _ = (bounds, cx);
        window.activate_window();
    }

    fn bring_forward(&self, window: &mut Window, cx: &mut App) {
        let _ = cx;
        window.activate_window();
    }

    fn hide(&self, window: &mut Window) -> bool {
        let _ = window;
        false
    }

    fn shows_windows(&self) -> bool {
        true
    }

    fn minimize(&self, window: &mut Window) {
        window.minimize_window();
    }

    fn zoom(&self, window: &mut Window) {
        window.zoom_window();
    }

    fn close(&self, window: &mut Window) {
        window.remove_window();
    }

    fn audio(&self) -> Arc<dyn audio::Audio>;

    fn displays_changed(&self) {}
}

pub fn profile_address(username: &str) -> Option<String> {
    let name = username.strip_prefix('@').unwrap_or(username);
    snob_core::model::possible_username(name).then(|| format!("{PROFILES}{name}/"))
}

pub fn reel_address(code: &str) -> Option<String> {
    if code.is_empty()
        || code.contains('/')
        || code.contains('.')
        || code.bytes().any(|b| b.is_ascii_whitespace())
    {
        return None;
    }
    let parsed = snob_engine::foundations::shortcode::Shortcode::parse(code).ok()?;
    (parsed.code() == code).then(|| format!("{PROFILES}reel/{code}/"))
}

pub fn post_address(code: &str, reel: bool) -> Option<String> {
    let address = reel_address(code)?;
    Some(if reel {
        address
    } else {
        format!("{PROFILES}p/{code}/")
    })
}

pub fn story_address(username: &str, media: &str) -> Option<String> {
    let name = username.strip_prefix('@').unwrap_or(username);
    (snob_core::model::possible_username(name) && is_a_number(media))
        .then(|| format!("{PROFILES}stories/{name}/{media}/"))
}

pub fn highlight_address(id: &str) -> Option<String> {
    let number = id.strip_prefix("highlight:").unwrap_or(id);
    is_a_number(number).then(|| format!("{PROFILES}stories/highlights/{number}/"))
}

fn is_a_number(text: &str) -> bool {
    (1..=24).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

const PROFILES: &str = "https://www.instagram.com/";

pub fn opens(url: &str) -> bool {
    if crate::state::about::opens(url) {
        return true;
    }
    let Some(rest) = url
        .strip_prefix(PROFILES)
        .and_then(|rest| rest.strip_suffix('/'))
    else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    let made = match parts.as_slice() {
        [name] if !name.starts_with('@') => profile_address(name),
        ["stories", "highlights", number] => {
            highlight_address(number).filter(|_| !number.starts_with("highlight:"))
        }
        ["stories", name, media] if !name.starts_with('@') => story_address(name, media),
        ["p", code] => post_address(code, false),
        ["reel", code] => post_address(code, true),
        _ => None,
    };
    made.as_deref() == Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_scale_is_followed_up_to_twice_the_default() {
        let at = |text_scale: f32| {
            Settings {
                text_scale,
                ..Settings::default()
            }
            .text_scale()
        };
        assert_eq!(at(1.0), 1.0);
        assert_eq!(at(1.5), 1.5);
        assert_eq!(at(3.0), 2.0);
        assert_eq!(at(0.5), 1.0);
        assert_eq!(at(f32::NAN), 1.0);
    }

    #[test]
    fn an_address_is_made_of_a_name_that_can_be_a_username_alone() {
        assert_eq!(
            profile_address("someone").as_deref(),
            Some("https://www.instagram.com/someone/")
        );
        assert_eq!(
            profile_address("@user.name_9").as_deref(),
            Some("https://www.instagram.com/user.name_9/")
        );
        for wrong in [
            "",
            "@",
            ".",
            "..",
            "a/b",
            "a b",
            "a?b=c",
            "\u{e9}mile",
            &"a".repeat(31),
        ] {
            assert_eq!(profile_address(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn only_an_account_s_address_on_instagram_is_opened() {
        assert!(opens("https://www.instagram.com/someone/"));
        for refused in [
            "https://www.instagram.com/",
            "https://www.instagram.com/someone",
            "https://www.instagram.com/@someone/",
            "https://www.instagram.com/someone/?next=x",
            "https://www.instagram.com/someone/p/",
            "https://www.instagram.com/../",
            "https://www.instagram.com/a%2Fb/",
            "http://www.instagram.com/someone/",
            "https://instagram.com/someone/",
            "https://www.instagram.com.example.com/someone/",
            "https://example.com/someone/",
            "file:///C:/Windows/",
            "javascript:alert(1)",
            "",
        ] {
            assert!(!opens(refused), "{refused}");
        }
    }

    #[test]
    fn a_storys_and_a_highlights_address_are_made_of_a_username_and_numbers_alone() {
        assert_eq!(
            story_address("@some.one", "3800000000000000001").as_deref(),
            Some("https://www.instagram.com/stories/some.one/3800000000000000001/")
        );
        assert_eq!(
            highlight_address("highlight:17900000000000001").as_deref(),
            Some("https://www.instagram.com/stories/highlights/17900000000000001/")
        );
        assert_eq!(
            highlight_address("17900000000000001"),
            highlight_address("highlight:17900000000000001")
        );
        for (name, media) in [
            ("someone", ""),
            ("someone", "12a"),
            ("someone", "12/34"),
            ("someone", "-12"),
            ("someone", "1234567890123456789012345"),
            ("some/one", "12"),
            ("", "12"),
        ] {
            assert_eq!(story_address(name, media), None, "{name:?} {media:?}");
        }
        for wrong in [
            "",
            "highlight:",
            "highlight:1a",
            "highlights:12",
            "12/",
            "../12",
        ] {
            assert_eq!(highlight_address(wrong), None, "{wrong:?}");
        }

        for opened in [
            "https://www.instagram.com/stories/someone/3800000000000000001/",
            "https://www.instagram.com/stories/highlights/17900000000000001/",
            "https://www.instagram.com/stories/",
            "https://www.instagram.com/stories/a..b/3800000000000000001/",
        ] {
            assert!(opens(opened), "{opened}");
        }
        for refused in [
            "https://www.instagram.com/stories/someone/",
            "https://www.instagram.com/stories/someone/12/34/",
            "https://www.instagram.com/stories/someone/12a/",
            "https://www.instagram.com/stories/@someone/12/",
            "https://www.instagram.com/stories/highlights/highlight:12/",
            "https://www.instagram.com/stories/highlights/12/?next=x",
            "https://www.instagram.com/stories/a%2Fb/12/",
            "https://www.instagram.com/stories/../12/",
            "https://www.instagram.com/stories/./12/",
        ] {
            assert!(!opens(refused), "{refused}");
        }
    }

    #[test]
    fn a_post_is_opened_at_its_own_address_or_its_reels_and_nothing_else() {
        assert_eq!(
            post_address("DYflVZABgAL", false).as_deref(),
            Some("https://www.instagram.com/p/DYflVZABgAL/")
        );
        assert_eq!(
            post_address("DYflVZABgAL", true).as_deref(),
            Some("https://www.instagram.com/reel/DYflVZABgAL/")
        );
        for wrong in [
            "",
            "short",
            "DYflVZABgAL/extra",
            "../DYflVZABgAL",
            "AAAAAAAAAAA",
        ] {
            assert_eq!(post_address(wrong, false), None, "{wrong:?}");
            assert_eq!(post_address(wrong, true), None, "{wrong:?}");
        }
        for opened in [
            "https://www.instagram.com/p/DYflVZABgAL/",
            "https://www.instagram.com/reel/DYflVZABgAL/",
            "https://www.instagram.com/p/",
            "https://www.instagram.com/reel/",
        ] {
            assert!(opens(opened), "{opened}");
        }
        for refused in [
            "https://www.instagram.com/p/DYflVZABgAL",
            "https://www.instagram.com/p/DYflVZABgAL/?igsh=abc",
            "https://www.instagram.com/p/DYflVZABgAL/liked_by/",
            "https://www.instagram.com/reels/DYflVZABgAL/",
            "https://www.instagram.com/tv/DYflVZABgAL/",
            "https://www.instagram.com/someone/p/DYflVZABgAL/",
            "https://www.instagram.com/p/AAAAAAAAAAA/",
            "https://www.instagram.com/p/../",
        ] {
            assert!(!opens(refused), "{refused}");
        }
    }

    #[test]
    fn a_reel_address_is_made_of_a_bare_shortcode_alone() {
        assert_eq!(
            reel_address("DYflVZABgAL").as_deref(),
            Some("https://www.instagram.com/reel/DYflVZABgAL/")
        );
        assert_eq!(
            reel_address("DdzEShhEWCRnxelCuqsxG5vhMRx3FuF81XXoEM0").as_deref(),
            Some("https://www.instagram.com/reel/DdzEShhEWCRnxelCuqsxG5vhMRx3FuF81XXoEM0/")
        );
        for wrong in [
            "",
            "short",
            " DYflVZABgAL ",
            "-YflVZABgAL",
            "DYflVZABgAL?igsh=abc",
            "DYflVZABgAL#top",
            "DYflVZABgAL/extra",
            "https://www.instagram.com/reel/DYflVZABgAL/",
            "../DYflVZABgAL",
            "AAAAAAAAAAA",
            "zzzzzzzzzzz",
            &"D".repeat(65),
        ] {
            assert_eq!(reel_address(wrong), None, "{wrong:?}");
        }
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        #[test]
        fn reel_address_never_panics_and_builds_only_clean_reel_links(
            input in prop_oneof![
                any::<String>(),
                "[A-Za-z0-9_/:.?=&%#-]{0,80}",
            ],
        ) {
            if let Some(url) = reel_address(&input) {
                assert_eq!(url, format!("https://www.instagram.com/reel/{input}/"));
                assert!(!url.contains('?'));
                assert!(!url.contains('#'));
                assert!(snob_engine::foundations::shortcode::Shortcode::parse(&input).is_ok());
            }
        }

        #[test]
        fn a_story_or_a_highlight_address_never_panics_and_is_always_one_the_app_opens(
            name in prop_oneof![any::<String>(), "[A-Za-z0-9_.@/:?#%-]{0,40}"],
            number in prop_oneof![any::<String>(), "[0-9a-z:/?#.-]{0,30}", "[0-9]{1,24}"],
        ) {
            for url in [story_address(&name, &number), highlight_address(&number)]
                .into_iter()
                .flatten()
            {
                assert!(opens(&url), "{url}");
                assert!(!url.contains('?') && !url.contains('#'));
                assert!(url.split('/').all(|part| part != "." && part != ".."), "{url}");
                assert_eq!(url.matches('/').count(), 6, "{url}");
            }
        }

        #[test]
        fn nothing_is_opened_but_what_an_address_of_the_app_writes(
            url in prop_oneof![
                any::<String>(),
                "https://www\\.instagram\\.com/[A-Za-z0-9_.@/:?#%-]{0,60}",
            ],
        ) {
            if opens(&url) && !crate::state::about::opens(&url) {
                let rest = url.strip_prefix("https://www.instagram.com/").unwrap();
                assert!(rest.ends_with('/'));
                assert!(rest.bytes().all(|b| b.is_ascii_alphanumeric() || b"_./".contains(&b)), "{url}");
                assert!(rest.split('/').all(|part| part != "." && part != ".."), "{url}");
            }
        }
    }
}
