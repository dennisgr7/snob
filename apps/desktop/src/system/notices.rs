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

pub struct Identity {
    pub id: String,
    pub name: String,
    pub kept: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Toast {
    pub tag: String,
    pub title: String,
    pub body: String,
    pub progress: Option<Progress>,
    pub picture: Option<Picture>,
    pub buttons: Vec<String>,
}

impl Toast {
    pub fn passing(&self) -> bool {
        self.progress.is_some()
    }
}

pub(crate) type Answered = Arc<dyn Fn(&str, Option<usize>) + Send + Sync>;

pub fn tag(about: &Notice) -> String {
    match about {
        Notice::SessionExpired => "session-expired".to_string(),
        Notice::UpdateReady => "update-ready".to_string(),
        Notice::ClientAsking => "client-asking".to_string(),
        Notice::Run { automation } => format!("run:{automation}"),
        Notice::WhileAway => "while-away".to_string(),
    }
}

type Shown = Arc<Mutex<HashMap<String, (Notice, Vec<Act>)>>>;

pub struct Center {
    center: Option<platform::Center>,
    shown: Shown,
}

impl Center {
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

const SMALL: u32 = 192;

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
    let mut named = std::collections::hash_map::DefaultHasher::new();
    picture.hash(&mut named);
    std::fs::create_dir_all(kept).ok()?;
    let small = kept.join(format!("{:016x}.png", named.finish()));
    made.to_rgba8().save(&small).ok()?;
    Some(small)
}

const KEPT: usize = 32;

pub fn tidy(kept: &Path) {
    let Ok(files) = std::fs::read_dir(kept) else {
        return;
    };
    let mut pictures: Vec<(std::time::SystemTime, PathBuf)> = files
        .flatten()
        .filter(|file| {
            let name = file.file_name();
            let name = name.to_string_lossy();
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

pub fn reveal(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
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
        let _ = path;
        false
    }
}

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
