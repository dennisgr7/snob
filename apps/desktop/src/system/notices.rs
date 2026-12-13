//! The system's notifications, each shown by the system's own center: a
//! toast on Windows (`windows.rs`), a notification of the desktop's server
//! on Linux and the BSDs (`linux.rs`), one of Notification Center on macOS
//! (`macos.rs`).
//!
//! **Not through GPUI**: its notification holds words and buttons alone,
//! and a run of an automation is told with a bar that fills, the picture it
//! saved and a button that shows it in its folder. One center, so that on
//! macOS, where an app has one delegate, every notification of the app is
//! answered in one place.
//!
//! **What a system cannot show is left out there, never refused**
//! ([`Shows`]): a notification is always its words at least, and what the
//! words say in place of a bar is decided where they are written
//! (`state::notices`).
//!
//! | | Windows 10 and 11 | macOS | Linux and the BSDs |
//! |---|---|---|---|
//! | A bar that fills | yes, changed in place | no | where the server draws the `value` hint |
//! | Changed without coming up again | yes | no | the same servers |
//! | A picture | yes, round for an account's | yes | where the server says `icon-static` |
//! | Buttons | yes | yes, under "Options" | where the server says `actions` |
//! | Pressed with the app closed | nothing | starts the app | nothing |
//!
//! **A picture is shown as a small copy** ([`small`]): a system reads the
//! whole file it is handed for a picture an inch wide, Windows refuses one
//! past 3 MB, and macOS takes the file away.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use snob_engine::platform::system::sync::lock;

use super::{Act, Notice, Notification, Picture, Progress, Shows};

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
#[path = "notices/linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "notices/macos.rs"]
mod platform;
#[cfg(windows)]
#[path = "notices/windows.rs"]
mod platform;

/// What the app is to the system's center.
pub struct Identity {
    /// Its id: the AppUserModelID on Windows, the desktop entry on Linux.
    pub id: String,
    /// Its name, as the center says whose notification this is.
    pub name: String,
    /// A folder of the app's own, for the files a center is handed by path.
    pub kept: PathBuf,
}

/// A notification as a center is handed it: what it cannot show it leaves
/// out.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Toast {
    /// What tells it apart: one with the tag of another takes its place.
    pub tag: String,
    pub title: String,
    pub body: String,
    pub progress: Option<Progress>,
    pub picture: Option<Picture>,
    /// Its buttons' words; a press answers with the place in this list.
    pub buttons: Vec<String>,
}

impl Toast {
    /// Whether it tells of something going on, which a center keeps apart
    /// from what is worth reading later: nothing of it stays once the app
    /// is gone.
    pub fn passing(&self) -> bool {
        self.progress.is_some()
    }
}

/// What a center calls when a notification is pressed, from any thread:
/// its tag, and the button's place, none for the notification itself.
pub(crate) type Answered = Arc<dyn Fn(&str, Option<usize>) + Send + Sync>;

/// What tells the notification about `about` apart.
pub fn tag(about: &Notice) -> String {
    match about {
        Notice::SessionExpired => "session-expired".to_string(),
        Notice::UpdateReady => "update-ready".to_string(),
        Notice::ClientAsking => "client-asking".to_string(),
        Notice::Run { automation } => format!("run:{automation}"),
        Notice::WhileAway => "while-away".to_string(),
    }
}

/// What each notification shown is about and what its buttons do, by tag.
type Shown = Arc<Mutex<HashMap<String, (Notice, Vec<Act>)>>>;

/// The system's center, and what was shown through it.
pub struct Center {
    center: Option<platform::Center>,
    shown: Shown,
}

impl Center {
    /// The center of this system, calling `opened` from any thread when a
    /// notification or a button of one is pressed.
    pub fn new(identity: &Identity, opened: impl Fn(Notice, Act) + Send + Sync + 'static) -> Self {
        let shown = Shown::default();
        let answered: Answered = {
            let shown = Arc::clone(&shown);
            Arc::new(move |tag, button| {
                if let Some((about, act)) = answer(&lock(&shown), tag, button) {
                    opened(about, act);
                }
            })
        };
        Self {
            center: platform::Center::new(identity, answered),
            shown,
        }
    }

    pub fn show(&self, notification: &Notification) {
        let Some(center) = &self.center else {
            return;
        };
        let toast = self.keep(notification);
        center.show(&toast);
    }

    /// The notification about the same thing changed where it is.
    pub fn change(&self, notification: &Notification) {
        let Some(center) = &self.center else {
            return;
        };
        if center.shows().changes {
            let toast = self.keep(notification);
            center.change(&toast);
        }
    }

    pub fn dismiss(&self, about: &Notice) {
        let tag = tag(about);
        lock(&self.shown).remove(&tag);
        if let Some(center) = &self.center {
            center.dismiss(&tag);
        }
    }

    pub fn shows(&self) -> Shows {
        self.center
            .as_ref()
            .map_or(Shows::WORDS, platform::Center::shows)
    }

    fn keep(&self, notification: &Notification) -> Toast {
        let toast = toast(notification);
        let acts = notification
            .actions
            .iter()
            .map(|action| action.does.clone())
            .collect();
        lock(&self.shown).insert(toast.tag.clone(), (notification.about.clone(), acts));
        toast
    }
}

/// `notification` as a center is handed it.
fn toast(notification: &Notification) -> Toast {
    Toast {
        tag: tag(&notification.about),
        title: notification.title.clone(),
        body: notification.body.clone(),
        progress: notification.progress.clone(),
        picture: notification.picture.clone(),
        buttons: notification
            .actions
            .iter()
            .map(|action| action.label.clone())
            .collect(),
    }
}

/// What a press on the notification `tag` asks: on a button, what that
/// button does, and on the notification itself, opening what it is about.
/// Nothing for a notification this run of the app did not show.
fn answer(
    shown: &HashMap<String, (Notice, Vec<Act>)>,
    tag: &str,
    button: Option<usize>,
) -> Option<(Notice, Act)> {
    let (about, acts) = shown.get(tag)?;
    let act = match button {
        Some(at) => acts.get(at)?.clone(),
        None => Act::Open,
    };
    Some((about.clone(), act))
}

/// How wide and how high a notification's picture is made, in pixels:
/// twice the 48 points Windows draws one at on a display at 200%, and more
/// than any other system shows.
const SMALL: u32 = 192;

/// A small square copy of the picture at `picture`, cut from its middle,
/// as a PNG in `kept`: none when it cannot be read as a picture. **Called
/// off the window's thread**: it reads and decodes a whole file.
pub fn small(picture: &Path, kept: &Path) -> Option<PathBuf> {
    use std::hash::{Hash as _, Hasher as _};

    let read = image::ImageReader::open(picture)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let side = read.width().min(read.height());
    if side == 0 {
        return None;
    }
    let cut = read.crop_imm(
        (read.width() - side) / 2,
        (read.height() - side) / 2,
        side,
        side,
    );
    let made = cut.resize_exact(SMALL, SMALL, image::imageops::FilterType::Triangle);
    // One name a picture, so the same one is written over and not again.
    let mut named = std::collections::hash_map::DefaultHasher::new();
    picture.hash(&mut named);
    std::fs::create_dir_all(kept).ok()?;
    let small = kept.join(format!("{:016x}.png", named.finish()));
    made.to_rgba8().save(&small).ok()?;
    Some(small)
}

/// How many small pictures are kept at most: the newest, by when written.
const KEPT: usize = 32;

/// Removes all but the newest small pictures of `kept`.
pub fn tidy(kept: &Path) {
    let Ok(files) = std::fs::read_dir(kept) else {
        return;
    };
    let mut pictures: Vec<(std::time::SystemTime, PathBuf)> = files
        .flatten()
        .filter(|file| {
            let name = file.file_name();
            let name = name.to_string_lossy();
            // The app's own picture, on Windows, is not one of them.
            name.len() == 20 && name.ends_with(".png")
        })
        .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path())))
        .collect();
    pictures.sort();
    let over = pictures.len().saturating_sub(KEPT);
    for (_, old) in pictures.into_iter().take(over) {
        let _ = std::fs::remove_file(old);
    }
}

/// Shows the file at `path` selected in its folder, in the system's file
/// manager: whether it was asked to.
pub fn reveal(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // Explorer reads its own command line: the path in quotes after
        // the comma, which the usual quoting of an argument would break.
        std::process::Command::new("explorer.exe")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
            .is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .is_ok()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        // No file manager is asked to select on the other systems: the
        // folder is opened instead.
        let _ = path;
        false
    }
}

/// A center for a system the app shows no notification on.
#[cfg(not(any(
    windows,
    target_os = "macos",
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
)))]
mod platform {
    use super::{Answered, Identity, Shows, Toast};

    pub(super) struct Center;

    impl Center {
        pub(super) fn new(_: &Identity, _: Answered) -> Option<Self> {
            None
        }
        pub(super) fn show(&self, _: &Toast) {}
        pub(super) fn change(&self, _: &Toast) {}
        pub(super) fn dismiss(&self, _: &str) {}
        pub(super) fn shows(&self) -> Shows {
            Shows::WORDS
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Action;

    #[test]
    fn a_runs_progress_and_its_end_are_one_notification() {
        let run = Notice::Run {
            automation: "abcd1234".into(),
        };
        assert_eq!(tag(&run), "run:abcd1234");
        let every = [
            Notice::SessionExpired,
            Notice::UpdateReady,
            run,
            Notice::Run {
                automation: "ef567890".into(),
            },
            Notice::WhileAway,
        ];
        let mut tags: Vec<String> = every.iter().map(tag).collect();
        tags.sort();
        tags.dedup();
        assert_eq!(tags.len(), every.len(), "each thing its own");
    }

    #[test]
    fn a_picture_is_shown_as_a_small_square_cut_from_its_middle() {
        let tmp = tempfile::tempdir().unwrap();
        let wide = tmp.path().join("wide.png");
        let mut picture = image::RgbaImage::from_pixel(600, 300, image::Rgba([0, 0, 0, 255]));
        for x in 150..450 {
            for y in 0..300 {
                picture.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        picture.save(&wide).unwrap();

        let kept = tmp.path().join("kept");
        let made = small(&wide, &kept).unwrap();
        let read = image::open(&made).unwrap().to_rgba8();
        assert_eq!((read.width(), read.height()), (SMALL, SMALL));
        assert_eq!(read.get_pixel(2, 2).0, [255, 0, 0, 255], "the middle alone");
        assert_eq!(
            small(&wide, &kept),
            Some(made),
            "the same picture, one file"
        );

        let text = tmp.path().join("notes.png");
        std::fs::write(&text, "not a picture").unwrap();
        assert_eq!(small(&text, &kept), None);
        assert_eq!(small(&tmp.path().join("missing.jpg"), &kept), None);
    }

    #[test]
    fn only_the_newest_small_pictures_are_kept() {
        let tmp = tempfile::tempdir().unwrap();
        for at in 0..KEPT + 5 {
            std::fs::write(tmp.path().join(format!("{at:016x}.png")), "x").unwrap();
        }
        std::fs::write(tmp.path().join("snob.png"), "the app's own").unwrap();
        tidy(tmp.path());
        let left = std::fs::read_dir(tmp.path()).unwrap().count();
        assert_eq!(left, KEPT + 1);
        assert!(tmp.path().join("snob.png").exists());
    }

    #[test]
    fn a_press_is_answered_with_what_the_notification_or_its_button_does() {
        let about = Notice::Run {
            automation: "abcd1234".into(),
        };
        let folder = PathBuf::from("saved");
        let notification = Notification {
            actions: vec![
                Action {
                    does: Act::Open,
                    label: "Open".into(),
                },
                Action {
                    does: Act::Reveal(folder.clone()),
                    label: "Show in folder".into(),
                },
            ],
            ..Notification::words(about.clone(), "Daily".into(), "Done".into())
        };
        let made = toast(&notification);
        assert_eq!(made.buttons, ["Open", "Show in folder"]);
        assert!(!made.passing());

        let mut shown = HashMap::new();
        shown.insert(
            made.tag.clone(),
            (about.clone(), vec![Act::Open, Act::Reveal(folder.clone())]),
        );
        assert_eq!(
            answer(&shown, &made.tag, None),
            Some((about.clone(), Act::Open))
        );
        assert_eq!(
            answer(&shown, &made.tag, Some(1)),
            Some((about, Act::Reveal(folder)))
        );
        assert_eq!(answer(&shown, &made.tag, Some(7)), None, "no such button");
        assert_eq!(answer(&shown, "run:other", None), None, "not shown here");
    }
}
