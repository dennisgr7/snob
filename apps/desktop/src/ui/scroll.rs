use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::{ElementExt as _, ScrollbarHandle};
use gpui_kit::prelude::*;
use gpui_kit::{App, Bounds, Div, Pixels, Point, Size, Window, div, px};

use super::look::{Look, color_at};
use crate::theme::tokens::frame;

#[derive(Clone, Default)]
pub struct Stays {
    tall: Rc<Cell<Pixels>>,
    round: [f32; 2],
}

pub fn stays(key: &'static str, window: &mut Window, cx: &mut App) -> Stays {
    window
        .use_keyed_state(key, cx, |_, _| Stays::default())
        .read(cx)
        .clone()
}

impl Stays {
    pub fn fixed(tall: Pixels) -> Self {
        Self {
            tall: Rc::new(Cell::new(tall)),
            round: [0.0; 2],
        }
    }

    pub fn at_the_panel_top(self, corners: [f32; 2]) -> Self {
        Self {
            round: corners,
            ..self
        }
    }

    pub fn tall(&self, guess: Pixels) -> Pixels {
        let tall = self.tall.get();
        if tall > px(0.) { tall } else { guess }
    }

    pub fn over(&self, heading: impl IntoElement, look: &Look) -> Div {
        let tall = self.tall.clone();
        let veil = if look.translucent() { frame::VEIL } else { 1.0 };
        let [left, right] = self.round;
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .rounded_tl(px(left))
            .rounded_tr(px(right))
            .block_mouse_except_scroll()
            .bg(color_at(look.palette.panel, veil))
            .on_prepaint(move |bounds, window, _| {
                if tall.replace(bounds.size.height) != bounds.size.height {
                    super::frames::ask(window);
                }
            })
            .child(heading)
    }

    pub fn under<H: ScrollbarHandle + Clone>(&self, handle: &H) -> Under<H> {
        Under {
            handle: handle.clone(),
            tall: self.tall.clone(),
        }
    }
}

#[derive(Clone)]
pub struct Under<H> {
    handle: H,
    tall: Rc<Cell<Pixels>>,
}

impl<H: ScrollbarHandle> ScrollbarHandle for Under<H> {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        let mut bounds = self.handle.viewport_bounds();
        let tall = self.tall.get().min(bounds.size.height);
        bounds.origin.y += tall;
        bounds.size.height -= tall;
        bounds
    }

    fn offset(&self) -> Point<Pixels> {
        self.handle.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.handle.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        let mut size = self.handle.content_size();
        size.height = (size.height - self.tall.get()).max(px(0.));
        size
    }

    fn start_drag(&self) {
        self.handle.start_drag();
    }

    fn end_drag(&self) {
        self.handle.end_drag();
    }
}
