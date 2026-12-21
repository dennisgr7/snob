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

const BLURRED: u32 = 48;
const BLUR: usize = 4;

pub(crate) type TileKey = (Tab, String);

#[derive(Default)]
pub(crate) struct TilesOver {
    hovered: Option<(TileKey, Instant)>,
    focused: Option<(TileKey, Instant)>,
    left: Option<(TileKey, Instant)>,
    blurs: HashMap<PathBuf, Arc<RenderImage>>,
    blurring: HashSet<PathBuf>,
    era: u64,
    buttons: RefCell<HashMap<TileKey, FocusHandle>>,
    drawn: RefCell<HashMap<TileKey, Rc<Cell<Bounds<Pixels>>>>>,
}

impl ProfilePage {
    pub(crate) fn tile_button(&self, tab: Tab, code: &str, cx: &App) -> FocusHandle {
        self.over
            .buttons
            .borrow_mut()
            .entry((tab, code.to_owned()))
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    pub(crate) fn tile_drawn(&self, tab: Tab, code: &str) -> Rc<Cell<Bounds<Pixels>>> {
        self.over
            .drawn
            .borrow_mut()
            .entry((tab, code.to_owned()))
            .or_default()
            .clone()
    }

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

    pub(crate) fn left_since(&self, tab: Tab, code: &str) -> Option<Instant> {
        self.over
            .left
            .as_ref()
            .filter(|((on, at), _)| *on == tab && at == code)
            .map(|(_, since)| *since)
    }

    fn leave(&mut self, key: TileKey) {
        let still =
            |over: &Option<(TileKey, Instant)>| over.as_ref().is_some_and(|(on, _)| *on == key);
        if !still(&self.over.hovered) && !still(&self.over.focused) {
            self.over.left = Some((key, Instant::now()));
        }
    }

    pub(crate) fn blur_of(&self, file: &Path) -> Option<Arc<RenderImage>> {
        self.over.blurs.get(file).cloned()
    }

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
            self.over.left = None;
            self.over.hovered = Some((key, Instant::now()));
            if let Some(thumb) = thumb {
                self.blur(thumb, window, cx);
            }
            cx.notify();
        } else if !hovered && now {
            self.over.hovered = None;
            self.leave(key);
            cx.notify();
        }
    }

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
        let was = std::mem::replace(
            &mut self.over.focused,
            focused.map(|key| (key, Instant::now())),
        );
        if let Some((was, _)) = was {
            self.leave(was);
        }
        cx.notify();
    }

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

    pub(crate) fn let_go_of_the_blurs(&mut self, window: &mut Window) {
        self.over.era += 1;
        self.over.blurring.clear();
        self.over.hovered = None;
        self.over.focused = None;
        self.over.left = None;
        for (_, image) in self.over.blurs.drain() {
            window.drop_image(image).ok();
        }
    }
}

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
