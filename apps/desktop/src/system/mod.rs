//! What the app asks of the operating system and what the system tells it,
//! behind one trait: how the person set the machine up (theme, contrast,
//! motion, transparency, text size), sleep and wake, a shutdown on its way,
//! the network, notifications, the clipboard, the folders files go to, and
//! an account's address on Instagram opened in the person's browser.
//!
//! **A view never calls Windows, macOS or a Linux desktop itself.** It reads
//! [`Settings`] and takes [`Event`]s, which the test build's [`simulated`]
//! system produces on demand, so a sleep of two hours or a shutdown is a line
//! in a scenario and not something done to the machine. Showing a window
//! and bringing it forward are asked here too, so that system can keep its
//! windows off the screen.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Window, WindowBounds};
use tokio::sync::mpsc;

pub mod audio;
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
pub mod native;
pub mod notices;
pub(crate) mod parse;
#[cfg(feature = "testing")]
pub mod simulated;
pub mod tray;
#[cfg(all(feature = "testing", target_os = "macos"))]
pub mod unconstrained;
#[cfg(windows)]
mod windows;

/// Sets the process's explicit desktop application identity where the OS uses
/// one (Windows `SetCurrentProcessExplicitAppUserModelID`, so taskbar grouping
/// and toast notifications bind cleanly to snob).
pub fn set_app_id(id: &str) {
    #[cfg(windows)]
    windows::set_app_id(id);
    #[cfg(not(windows))]
    let _ = id;
}

/// How the person set the system up, as far as the app follows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub dark: bool,
    /// A contrast theme on Windows, "Increase contrast" on macOS, the
    /// portal's `contrast` on Linux.
    pub more_contrast: bool,
    pub reduce_motion: bool,
    /// The system asks for no transparency, or is saving battery: the band
    /// stays opaque.
    pub reduce_transparency: bool,
    /// The battery saver is on: decoration that moves stops.
    pub saving_battery: bool,
    /// The system's text size, where 1 is its default. Followed up to 2.
    pub text_scale: f32,
    /// The language the interface is in: a BCP 47 tag.
    pub locale: String,
    /// The window can be laid on the system's material, and what is
    /// translucent in it shows the material: Windows 11 from 22H2 (build
    /// 22621) with GPUI drawing through DirectComposition. Never in a test
    /// build.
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
            text_scale: 1.0,
            locale: "en".to_string(),
            material: false,
        }
    }
}

impl Settings {
    /// The text scale the app draws at: the system's, held between its
    /// default and twice it.
    pub fn text_scale(&self) -> f32 {
        if self.text_scale.is_finite() {
            self.text_scale.clamp(1.0, 2.0)
        } else {
            1.0
        }
    }
}

/// Something the system said.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// A setting changed while the app is open: followed at once.
    Settings(Settings),
    /// The machine is about to sleep.
    Sleeping,
    /// It is back, after this long.
    Woke { slept: Duration },
    /// The session is ending: a shutdown, a restart, a sign-out.
    ShuttingDown,
    /// The network came or went. **Only what the system says**: the app
    /// never sends a request to find out.
    Online(bool),
    /// Another start of the app handed over to this one.
    Activate,
    /// A notification was pressed, or one of its buttons.
    Opened { about: Notice, act: Act },
    /// The window became visible or hidden (minimized, occluded, or off-screen).
    Visible(bool),
    /// A display was connected, unplugged, resized, or changed scale.
    DisplaysChanged,
    /// The desktop session was locked or unlocked.
    Locked(bool),
}

/// What a notification is about, and so which screen a click on it opens.
/// **One notification a thing it is about**: a newer one takes the place
/// of the one before, so a run's end replaces its progress.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Notice {
    /// The session of the account in use stopped working.
    SessionExpired,
    /// A newer version is fetched and waits for a restart.
    UpdateReady,
    /// A client asks to be allowed over OAuth: opens the agents' section,
    /// where it is allowed with its code or refused. **A click allows
    /// nothing.**
    ClientAsking,
    /// A run of this automation goes, or came to its end.
    Run { automation: String },
    /// What became of the automations while the app was closed.
    WhileAway,
}

/// What pressing a notification, or a button of it, does.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Act {
    /// The app comes forward on what the notification is about: the
    /// notification itself pressed does this.
    Open,
    /// The file is shown in its folder, or the folder opened.
    Reveal(PathBuf),
}

/// A button of a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub does: Act,
    pub label: String,
}

/// How far what a notification is about has got.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// From 0 to 1; none when nothing says how far, which is drawn as
    /// something going on.
    pub done: Option<f32>,
    /// What is being done ("Reading followers of @someone").
    pub status: String,
    /// How far in the thing's own numbers ("1,200 of 5,400"), said in
    /// place of a percentage.
    pub count: Option<String>,
}

/// A small picture a notification shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// A PNG or a JPEG on this computer.
    pub path: PathBuf,
    /// Whether it is an account's picture, drawn round where the system
    /// can.
    pub round: bool,
}

/// A notification: only for what the person is not looking at.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    pub about: Notice,
    pub title: String,
    pub body: String,
    /// A bar under the words, where the system draws one ([`Shows`]).
    pub progress: Option<Progress>,
    pub picture: Option<Picture>,
    /// Its buttons, where the system offers some: three at most.
    pub actions: Vec<Action>,
}

impl Notification {
    /// Words alone, which every system shows.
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

/// What this system's notifications can show beside their words: what one
/// cannot is left out by the system, and what the words must then say is
/// decided from this (`state::notices`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shows {
    /// A bar for [`Progress`].
    pub progress: bool,
    /// A notification shown is changed in place without coming up again
    /// ([`System::renotify`]).
    pub changes: bool,
    pub pictures: bool,
    pub buttons: bool,
}

impl Shows {
    /// Words alone.
    pub const WORDS: Self = Self {
        progress: false,
        changes: false,
        pictures: false,
        buttons: false,
    };

    /// Everything.
    pub const ALL: Self = Self {
        progress: true,
        changes: true,
        pictures: true,
        buttons: true,
    };
}

/// The operating system, as the app uses it. **Used from the window's
/// thread alone**, which is where the real one has to be asked.
pub trait System {
    /// How the system is set up now.
    fn settings(&self) -> Settings;

    /// Whether the system says there is a network: `None` when it does not
    /// say, which is taken as there being one.
    fn online(&self) -> Option<bool>;

    /// Shows a notification, in place of the one about the same thing.
    fn notify(&self, notification: Notification, cx: &mut App);

    /// Changes the notification about the same thing where it is, without
    /// showing it again: its progress and nothing else. **Nothing where the
    /// system cannot** ([`Shows::changes`]), or once the person closed it.
    fn renotify(&self, notification: Notification, cx: &mut App);

    /// Takes the notification about `about` away, if it is still there.
    fn unnotify(&self, about: &Notice, cx: &mut App);

    /// What this system's notifications show beside their words.
    fn shows(&self) -> Shows;

    /// Where a small copy of a picture is made for a notification to show
    /// (`notices::small`); with none, a notification is handed the picture
    /// as it is.
    fn pictures_kept_in(&self) -> Option<PathBuf> {
        None
    }

    /// Opens a folder in the system's file manager.
    fn open_folder(&self, folder: &Path, cx: &mut App);

    /// Shows `path` in its folder, selected where the file manager can; a
    /// folder is opened.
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

    /// Puts `text` on the clipboard.
    fn copy(&self, text: &str, cx: &mut App);

    /// The text on the clipboard, when there is some.
    fn pasted(&self, cx: &mut App) -> Option<String>;

    /// Asks the system to wait before a shutdown, saying `why`, until the
    /// guard is dropped. The system grants seconds at most, and the person
    /// can always force it: nothing may depend on being granted.
    fn hold_shutdown(&self, why: &str) -> Box<dyn Send>;

    /// Tells the system whether somebody is looking at what the app does:
    /// work nobody waits for runs in the system's efficient mode.
    fn attended(&self, attended: bool);

    /// Runs the app's own process at the efficient end of what the system
    /// offers while `resting`, and back (`state::rest`): never the browsers
    /// or the command line it starts.
    fn rest(&self, resting: bool);

    /// Starts the app again in place of this one: after an update.
    fn restart(&self, cx: &mut App);

    /// Everything the system says from now on, to one listener: asked again,
    /// by a window opened again, the new one takes over.
    fn events(&self) -> mpsc::UnboundedReceiver<Event>;

    /// Each end of a session the system says from now on
    /// ([`Event::ShuttingDown`]), to the app itself rather than a window:
    /// heard with no window open. Asked again, the new listener takes over.
    fn sessions_ending(&self) -> mpsc::UnboundedReceiver<()>;

    /// Puts a picture on the clipboard: `bytes` of a PNG, a JPEG or a WebP.
    fn copy_image(&self, bytes: Vec<u8>, cx: &mut App);

    /// The person's folder for downloads, as the system names it.
    fn downloads(&self) -> Option<PathBuf>;

    /// Asks the person, in the system's own dialog, for a folder to put a
    /// file in: none when they cancel.
    fn choose_folder(&self, cx: &mut App) -> tokio::sync::oneshot::Receiver<Option<PathBuf>>;

    /// Opens `url` in the person's default browser, as any link would:
    /// **only an account's address on Instagram** ([`profile_address`])
    /// **and the addresses the settings name of snob and of whose work it
    /// carries** (`state::about`), anything else refused ([`opens`]). Their
    /// browser is handed the address and nothing else: snob neither drives
    /// it nor reads it.
    fn open_url(&self, url: &str, cx: &mut App);

    /// Puts a window opened hidden on the screen at `bounds`, in front.
    fn put(&self, window: &mut Window, bounds: WindowBounds, cx: &mut App) {
        let _ = (bounds, cx);
        window.activate_window();
    }

    /// Brings a window to the front: another start handed over, or a
    /// notification was clicked.
    fn bring_forward(&self, window: &mut Window, cx: &mut App) {
        let _ = cx;
        window.activate_window();
    }

    /// Takes the window off the screen without closing it, and says whether
    /// it did: for an app that stays beside the clock, where the system can
    /// show the same window again as it was ([`Self::bring_forward`]). Only
    /// Windows does; elsewhere such a window closes.
    fn hide(&self, window: &mut Window) -> bool {
        let _ = window;
        false
    }

    /// Whether a window the app opens goes on the screen: always, but in a
    /// test build's hidden run (`hidden`).
    fn shows_windows(&self) -> bool {
        true
    }

    /// Minimizes the window: its caption button, whatever pressed it.
    fn minimize(&self, window: &mut Window) {
        window.minimize_window();
    }

    /// Maximizes the window, or gives it back its size: its caption button.
    fn zoom(&self, window: &mut Window) {
        window.zoom_window();
    }

    /// Closes the window as the system's own button does: its caption
    /// button pressed by a click, which is how a screen reader presses it.
    /// On Windows the window is asked, so one that stays beside the clock
    /// is hidden ([`Self::hide`]) whatever pressed the button.
    fn close(&self, window: &mut Window) {
        window.remove_window();
    }

    /// Sound output for the Reels player (`audio::Audio`), handed to its
    /// pacing thread.
    fn audio(&self) -> Arc<dyn audio::Audio>;

    /// Refreshes OS-owned visuals (such as the Windows tray icon's DPI-sized
    /// `HICON`) after displays or scale factors change.
    fn displays_changed(&self) {}
}

/// Where Instagram shows `username`'s profile: none for what cannot be a
/// username (`snob_core::model::possible_username`), so the address is
/// never another page's.
pub fn profile_address(username: &str) -> Option<String> {
    let name = username.strip_prefix('@').unwrap_or(username);
    snob_core::model::possible_username(name).then(|| format!("{PROFILES}{name}/"))
}

/// Where Instagram shows the reel named by `code`:
/// `https://www.instagram.com/reel/<code>/` and nothing else. Refused for
/// anything that is not a bare shortcode (`snob_engine::foundations::shortcode::Shortcode`).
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

/// Where Instagram shows the post named by `code`: `/reel/<code>/` for a
/// reel, `/p/<code>/` for any other, and nothing else. Refused for what
/// [`reel_address`] refuses.
pub fn post_address(code: &str, reel: bool) -> Option<String> {
    let address = reel_address(code)?;
    Some(if reel {
        address
    } else {
        format!("{PROFILES}p/{code}/")
    })
}

/// Where Instagram shows the story numbered `media` of `username`:
/// `https://www.instagram.com/stories/<username>/<media>/` and nothing
/// else. None for a name that cannot be a username, or a number that is
/// not one.
pub fn story_address(username: &str, media: &str) -> Option<String> {
    let name = username.strip_prefix('@').unwrap_or(username);
    (snob_core::model::possible_username(name) && is_a_number(media))
        .then(|| format!("{PROFILES}stories/{name}/{media}/"))
}

/// Where Instagram shows the highlight `id` (`highlight:<number>`, or the
/// number alone): `https://www.instagram.com/stories/highlights/<number>/`
/// and nothing else.
pub fn highlight_address(id: &str) -> Option<String> {
    let number = id.strip_prefix("highlight:").unwrap_or(id);
    is_a_number(number).then(|| format!("{PROFILES}stories/highlights/{number}/"))
}

/// Whether `text` is one of Instagram's numbers: digits alone, and no more
/// of them than one has.
fn is_a_number(text: &str) -> bool {
    (1..=24).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// What every address the app opens begins with.
const PROFILES: &str = "https://www.instagram.com/";

/// Whether `url` is one the app may open: an account's address on
/// Instagram, a story's, a highlight's or a post's, as [`profile_address`],
/// [`story_address`], [`highlight_address`] and [`post_address`] write
/// them, one of the addresses the settings name (`state::about::opens`),
/// and nothing more.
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
        // An account called "highlights" has its stories at the same
        // address a highlight has, so either way it is one of the two.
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
