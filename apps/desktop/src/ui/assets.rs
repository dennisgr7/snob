//! The app's own drawings, built in: the icons a status, a button or a
//! caption button shows. Each is a mask a view colors by role, never a
//! picture with colors of its own. Beside them, the one picture the app
//! carries ([`DEVELOPER`]).

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

macro_rules! icons {
    ($($name:ident = $file:literal;)*) => {
        $(pub const $name: &str = concat!("icons/", $file);)*

        const ALL: &[(&str, &[u8])] = &[
            $((
                concat!("icons/", $file),
                include_bytes!(concat!("../../assets/icons/", $file)).as_slice(),
            ),)*
        ];
    };
}

icons! {
    OFFLINE = "offline.svg";
    PAUSED = "paused.svg";
    RESUMING = "resuming.svg";
    DOWNLOADING = "downloading.svg";
    UPDATE = "update.svg";
    ERROR = "error.svg";
    SHOW = "show.svg";
    HIDE = "hide.svg";
    INCOGNITO = "incognito.svg";
    CHEVRON = "chevron.svg";
    BACK = "back.svg";
    ADD = "add.svg";
    SETTINGS = "settings.svg";
    HOME = "home.svg";
    SEARCH = "search.svg";
    REELS = "reels.svg";
    AUTOMATIONS = "automations.svg";
    RUN = "run.svg";
    SIGN_OUT = "sign-out.svg";
    WINDOW_MINIMIZE = "window-minimize.svg";
    WINDOW_MAXIMIZE = "window-maximize.svg";
    WINDOW_RESTORE = "window-restore.svg";
    WINDOW_CLOSE = "window-close.svg";
    STEP_SITE = "step-site.svg";
    STEP_TOOLS = "step-tools.svg";
    STEP_COOKIES = "step-cookies.svg";
    STEP_COPY = "step-copy.svg";
    BROWSER = "browser.svg";
    BROWSER_CHROME = "browser-chrome.svg";
    BROWSER_EDGE = "browser-edge.svg";
    BROWSER_BRAVE = "browser-brave.svg";
    MINUS = "minus.svg";
    FIT = "fit.svg";
    SCHEDULE = "schedule.svg";
    ON_DEVICE = "on-device.svg";
    CLIENT_CLAUDE = "client-claude.svg";
    CLIENT_OPENAI = "client-openai.svg";
    CLIENT_CURSOR = "client-cursor.svg";
    CLIENT_META = "client-meta.svg";
    CLIENT_ANTIGRAVITY = "client-antigravity.svg";
    CLIENT_GROK_BOT = "client-grok-bot.svg";
    FOLLOWERS = "followers.svg";
    WEBHOOK = "webhook.svg";
    CONDITION = "condition.svg";
    BRANCH = "branch.svg";
    NOTIFY = "notify.svg";
    PROFILE = "profile.svg";
    GRID = "grid.svg";
    LIST = "list.svg";
    FOLDER = "folder.svg";
    LAYOUT_STACKED = "layout-stacked.svg";
    LAYOUT_SPLIT = "layout-split.svg";
    MORE = "more.svg";
    DOWNLOAD = "download.svg";
    COPY = "copy.svg";
    PASTE = "paste.svg";
    CLOSE = "close.svg";
    NEW_WINDOW = "new-window.svg";
    CAROUSEL = "carousel.svg";
    VIDEO = "video.svg";
    PHOTO = "photo.svg";
    REPOST = "repost.svg";
    MENTION = "mention.svg";
    EDIT = "edit.svg";
    UNDO = "undo.svg";
    REDO = "redo.svg";
    CHECK = "check.svg";
    SELECT = "select.svg";
    PLAY = "play.svg";
    PAUSE = "pause.svg";
    SOUND = "sound.svg";
    MUTED = "muted.svg";
    MUSIC = "music.svg";
    GLASSES = "glasses.svg";
    ADVANCE = "advance.svg";
    LOOP = "loop.svg";
    HEART = "heart.svg";
    HEART_FILLED = "heart-filled.svg";
    BOOKMARK = "bookmark.svg";
    BOOKMARK_FILLED = "bookmark-filled.svg";
    COMMENT = "comment.svg";
    SHARE = "share.svg";
    TRASH = "trash.svg";
    RENAME = "rename.svg";
    AGENTS = "agents.svg";
    INFO = "info.svg";
    GITHUB = "github.svg";
}

/// The developer's picture, shown in the settings' About section: bundled
/// (`assets/about/README.md`), so the app asks nobody for it.
pub const DEVELOPER: &str = "about/dennisgr7.png";

/// The pictures built in, which keep their own colors.
const PICTURES: &[(&str, &[u8])] = &[(
    DEVELOPER,
    include_bytes!("../../assets/about/dennisgr7.png").as_slice(),
)];

/// The drawing of the browser the engine calls `name`: its own mark, drawn
/// plain, or a browser like any other.
pub fn browser(name: &str) -> &'static str {
    match name {
        "Chrome" => BROWSER_CHROME,
        "Edge" => BROWSER_EDGE,
        "Brave" => BROWSER_BRAVE,
        _ => BROWSER,
    }
}

/// What GPUI loads a drawing from.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ALL
            .iter()
            .chain(PICTURES)
            .find(|(name, _)| *name == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ALL
            .iter()
            .chain(PICTURES)
            .filter(|(name, _)| name.starts_with(path))
            .map(|(name, _)| SharedString::from(*name))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_named_is_built_in_and_is_a_drawing() {
        assert_eq!(ALL.len(), 87);
        for (name, bytes) in ALL {
            let loaded = Assets.load(name).unwrap().expect("built in");
            assert_eq!(&*loaded, *bytes);
            assert!(bytes.starts_with(b"<svg "), "{name}");
        }
        assert!(Assets.load("icons/none.svg").unwrap().is_none());
    }

    #[test]
    fn every_picture_named_is_built_in_and_is_a_png() {
        for (name, bytes) in PICTURES {
            let loaded = Assets.load(name).unwrap().expect("built in");
            assert_eq!(&*loaded, *bytes);
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{name}");
        }
    }
}
