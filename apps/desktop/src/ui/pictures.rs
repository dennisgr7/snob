//! The pictures drawn from files, counted as they are drawn so that those of
//! a screen no longer shown leave memory and the graphics card
//! (`state::pictures`): every picture a screen draws from the account's
//! cache goes through [`of`], and the shell [`turn`]s as it enters a screen
//! and [`let_go`]es a moment later, once that screen has drawn.
//! A picture a screen makes itself (a frame of a video, a blurred copy) is
//! that screen's to let go of, and is not counted here.
//!
//! **Counted on the window's thread alone**, where everything is drawn: a
//! list in a window of its own counts what it shows too, and [`turn`] has
//! every window draw again, so what such a window shows is of the screen
//! shown however long ago it last drew.

use std::cell::RefCell;
use std::path::Path;

use gpui_kit::{App, Img, ImgResourceLoader, Resource, Window, img};

use crate::state::pictures::Drawn;

thread_local! {
    static DRAWN: RefCell<Drawn> = RefCell::default();
}

/// The picture in `path`, counted as drawn on the screen shown.
pub fn of(path: &Path) -> Img {
    DRAWN.with(|drawn| drawn.borrow_mut().saw(path));
    img(path.to_path_buf())
}

/// Another screen is shown: every window draws again, and so counts what
/// it shows as of this screen.
pub fn turn(cx: &mut App) {
    DRAWN.with(|drawn| drawn.borrow_mut().turn());
    cx.refresh_windows();
}

/// Lets go of what was decoded, and of what the windows hold, of every
/// picture drawn on neither the screen shown nor the one before, but those
/// `kept` says stay. How many went.
pub fn let_go(kept: impl Fn(&Path) -> bool, window: &mut Window, cx: &mut App) -> usize {
    let gone = DRAWN.with(|drawn| drawn.borrow_mut().gone());
    let mut went = 0;
    for path in gone {
        if kept(&path) {
            continue;
        }
        let resource = Resource::from(path);
        if let Some(Ok(image)) = cx.fetch_asset::<ImgResourceLoader>(&resource) {
            cx.drop_image(image, Some(window));
        }
        cx.remove_asset::<ImgResourceLoader>(&resource);
        went += 1;
    }
    went
}
