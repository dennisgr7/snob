//! A profile's posts under the pointer or keyboard focus: which tile of the
//! grid shows its counts over it and since when, the blurred copy of its
//! small picture drawn under them, and what opens each tile and where it
//! was drawn. **Nothing is sent and nothing written for any of it**: the
//! counts are the tile's (`state::profile::over`), and the copy is made on
//! the CPU, off the window's thread, from the file the tile already shows.
//! It is made the first time the tile is hovered or focused, kept while the
//! page is shown, and let go of as the page is left.
//!
//! A tile is known by its tab and its code, never by its place: a page read
//! on only adds tiles after the others, and the same post may be on two
//! tabs.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{App, Bounds, Context, FocusHandle, Pixels, RenderImage, Window};

use super::pages::{ProfilePage, TabRead};
use crate::player::render_image;
use crate::state::profile::Tab;
use crate::state::stories;

/// The longest side a small picture is reduced to before it is blurred, in
/// pixels, and by how many of them: drawn dimmed, many times its size,
/// under the counts, where only its colors are left to see.
const BLURRED: u32 = 48;
const BLUR: usize = 4;

/// A tile of a profile: its tab and its post's code.
pub(crate) type TileKey = (Tab, String);

/// What the page knows of its tiles under the pointer or focus.
#[derive(Default)]
pub(crate) struct TilesOver {
    /// The tile the pointer is over, and since when.
    hovered: Option<(TileKey, Instant)>,
    /// The tile keyboard focus is on, and since when.
    focused: Option<(TileKey, Instant)>,
    /// Each small picture blurred, by its file.
    blurs: HashMap<PathBuf, Arc<RenderImage>>,
    /// The files being blurred.
    blurring: HashSet<PathBuf>,
    /// Moved on as the blurs are let go of: one made before is not kept.
    era: u64,
    buttons: RefCell<HashMap<TileKey, FocusHandle>>,
    drawn: RefCell<HashMap<TileKey, Rc<Cell<Bounds<Pixels>>>>>,
}

impl ProfilePage {
    /// What opens the post `code` of `tab`: where focus goes back as what it
    /// opened closes.
    pub(crate) fn tile_button(&self, tab: Tab, code: &str, cx: &App) -> FocusHandle {
        self.over
            .buttons
            .borrow_mut()
            .entry((tab, code.to_owned()))
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    /// Where the tile of the post `code` of `tab` was last drawn.
    pub(crate) fn tile_drawn(&self, tab: Tab, code: &str) -> Rc<Cell<Bounds<Pixels>>> {
        self.over
            .drawn
            .borrow_mut()
            .entry((tab, code.to_owned()))
            .or_default()
            .clone()
    }

    /// Since when the post `code` of `tab` shows its counts over it: since
    /// the pointer came over it, or keyboard focus to it.
    pub(crate) fn over_since(&self, tab: Tab, code: &str) -> Option<Instant> {
        let on = |over: &Option<(TileKey, Instant)>| {
            over.as_ref()
                .filter(|((on, at), _)| *on == tab && at == code)
                .map(|(_, since)| *since)
        };
        match (on(&self.over.hovered), on(&self.over.focused)) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        }
    }

    /// The blurred copy of the small picture in `file`, once it is made.
    pub(crate) fn blur_of(&self, file: &Path) -> Option<Arc<RenderImage>> {
        self.over.blurs.get(file).cloned()
    }

    /// The pointer came over the post `code` of `tab`, whose small picture
    /// is `thumb`, or left it.
    pub(crate) fn hover_a_tile(
        &mut self,
        tab: Tab,
        code: &str,
        thumb: Option<PathBuf>,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = (tab, code.to_owned());
        let now = self.over.hovered.as_ref().is_some_and(|(on, _)| *on == key);
        if hovered && !now {
            self.over.hovered = Some((key, Instant::now()));
            if let Some(thumb) = thumb {
                self.blur(thumb, window, cx);
            }
            cx.notify();
        } else if !hovered && now {
            self.over.hovered = None;
            cx.notify();
        }
    }

    /// Follows keyboard focus among the tiles of the tab shown, on a frame
    /// of the page: the tile it is on shows its counts, and a tile left by
    /// it, or focus that came there by the pointer, shows none.
    pub(crate) fn follow_the_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.tab;
        let focused = window
            .last_input_was_keyboard()
            .then(|| {
                self.over
                    .buttons
                    .borrow()
                    .iter()
                    .find(|((on, _), focus)| *on == tab && focus.is_focused(window))
                    .map(|(key, _)| key.clone())
            })
            .flatten();
        let was = self.over.focused.as_ref().map(|(key, _)| key);
        if was == focused.as_ref() {
            return;
        }
        if let Some((_, code)) = &focused
            && let Some(thumb) = self.thumb_of(tab, code)
        {
            self.blur(thumb, window, cx);
        }
        self.over.focused = focused.map(|key| (key, Instant::now()));
        cx.notify();
    }

    /// The small picture of the post `code` of `tab`, as the page shows it.
    fn thumb_of(&self, tab: Tab, code: &str) -> Option<PathBuf> {
        let read = match self.tabs.get(&tab) {
            Some(TabRead::Read(tiles)) => Some(tiles),
            _ => None,
        };
        read.into_iter()
            .chain(self.kept_tabs.get(&tab))
            .flat_map(|tiles| &tiles.tiles)
            .find(|tile| tile.code == code)
            .and_then(|tile| tile.thumb.clone())
    }

    /// Blurs `file` off the window's thread, unless it is or is being.
    fn blur(&mut self, file: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.over.blurs.contains_key(&file) || !self.over.blurring.insert(file.clone()) {
            return;
        }
        let era = self.over.era;
        let blurring = cx.background_executor().spawn({
            let file = file.clone();
            async move { blurred(&file) }
        });
        cx.spawn_in(window, async move |this, cx| {
            let image = blurring.await;
            this.update_in(cx, |page, window, cx| {
                if page.over.era != era {
                    if let Some(image) = image {
                        window.drop_image(image).ok();
                    }
                    return;
                }
                page.over.blurring.remove(&file);
                if let Some(image) = image {
                    page.over.blurs.insert(file, image);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Lets go of every blurred copy and of what is under the pointer or
    /// focus: what leaving the page does.
    pub(crate) fn let_go_of_the_blurs(&mut self, window: &mut Window) {
        self.over.era += 1;
        self.over.blurring.clear();
        self.over.hovered = None;
        self.over.focused = None;
        for (_, image) in self.over.blurs.drain() {
            window.drop_image(image).ok();
        }
    }
}

/// The small picture in `file` reduced, its proportions kept, and blurred.
fn blurred(file: &Path) -> Option<Arc<RenderImage>> {
    let picture = image::load_from_memory(&std::fs::read(file).ok()?).ok()?;
    let small = picture.thumbnail(BLURRED, BLURRED);
    let (wide, tall) = (small.width(), small.height());
    let mut bgra = small.into_rgba8().into_raw();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    stories::blurred(wide as usize, tall as usize, &mut bgra, BLUR);
    render_image(wide, tall, bgra)
}
