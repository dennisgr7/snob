//! The post viewer's life on its page: a post or a reel of a profile's tab
//! opened over the page from its tile, by a press, Enter or Space.
//!
//! **Nothing opens yet**: the tile's press comes here, and the viewer that
//! reads and shows the post is still to be built on this seam.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{Bounds, Context, Pixels, Window};

use super::Shell;
use crate::state::profile::Tab;

impl Shell {
    /// Opens the post at `at` of the profile shown's `tab`, growing from
    /// `origin`, where the page drew its tile. Its tile's focus is the
    /// page's (`ProfilePage::tile_button`), where focus goes back.
    ///
    /// For now it opens nothing, sends nothing and moves no focus.
    pub(crate) fn open_the_post(
        &mut self,
        tab: Tab,
        at: usize,
        origin: Rc<Cell<Bounds<Pixels>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = (origin, window, cx);
        #[cfg(feature = "testing")]
        {
            self.post_asked = Some((tab, at));
        }
        #[cfg(not(feature = "testing"))]
        let _ = (tab, at);
    }

    /// The post last asked to open, by its tab and its place there.
    #[cfg(feature = "testing")]
    pub fn post_asked(&self) -> Option<(Tab, usize)> {
        self.post_asked
    }
}
