//! The soft edges of every area that scrolls ([`edges`]): a fade into
//! the frame's color at an edge content is scrolled past. **Read from the
//! scroll as it is painted**, so the frame a scroll draws shows it and none
//! is asked for it.
//!
//! And what stays over the top of such an area ([`Stays`]): a screen's
//! heading, which what scrolls shows through. **Drawn after what scrolls**,
//! which is what puts it over; the area is a tab group and the heading is
//! not, so Tab still comes to the heading first (GPUI orders a group's
//! stops after the stops beside it, whichever was drawn first).

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::{ElementExt as _, ScrollbarHandle};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Canvas, Div, Edges, Pixels, Point, ScrollHandle, Size, Window, canvas, div, fill,
    linear_color_stop, linear_gradient, point, px, size,
};

use super::look::{Look, color_at};
use crate::state::frame::fades;
use crate::theme::tokens::{Rgb, frame};

/// The fades over what `handle` scrolls, where it is in sight: its own
/// bounds less `covered`, what lies over them (the band over the frame's
/// own scroll). **Drawn after what scrolls and before its scrollbar**, in
/// the same parent, so it is over the content and under the thumb; it
/// takes no room, no press and no place in the accessibility tree. None
/// where the frame may not soften the panel.
pub fn edges(handle: &ScrollHandle, covered: Edges<Pixels>, look: &Look) -> Option<Canvas<()>> {
    let top = (look.palette.frame, frame::VEIL);
    faded(handle.clone(), move || covered, px(0.), top, look)
}

/// The fades, the top one in `top`'s color from its alpha: what lies over
/// the top edge goes on into it. The bottom one reaches `beside` further
/// left, over what stands beside the area.
fn faded(
    handle: ScrollHandle,
    covered: impl Fn() -> Edges<Pixels> + 'static,
    beside: Pixels,
    top: (Rgb, f32),
    look: &Look,
) -> Option<Canvas<()>> {
    if !look.translucent() {
        return None;
    }
    let shade = look.palette.frame;
    Some(
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let covered = covered();
                let whole = handle.bounds();
                let seen = Bounds::from_corners(
                    whole.origin + point(covered.left, covered.top),
                    whole.bottom_right() - point(covered.right, covered.bottom),
                );
                if seen.size.width <= px(0.) || seen.size.height <= px(0.) {
                    return;
                }
                let shown = fades(
                    -f32::from(handle.offset().y),
                    f32::from(handle.max_offset().y),
                    true,
                );
                let tall = px(frame::FADE).min(seen.size.height / 2.);
                if shown.top {
                    let band = Bounds::new(seen.origin, size(seen.size.width, tall));
                    // Toward the bottom: the color at the top.
                    window.paint_quad(fill(
                        band,
                        linear_gradient(
                            180.,
                            linear_color_stop(color_at(top.0, top.1), 0.),
                            linear_color_stop(color_at(top.0, 0.), 1.),
                        ),
                    ));
                }
                if shown.bottom {
                    let band = Bounds::new(
                        point(seen.origin.x - beside, seen.bottom() - tall),
                        size(seen.size.width + beside, tall),
                    );
                    window.paint_quad(fill(
                        band,
                        linear_gradient(
                            0.,
                            linear_color_stop(color_at(shade, frame::FADE_ALPHA), 0.),
                            linear_color_stop(color_at(shade, 0.), 1.),
                        ),
                    ));
                }
            },
        )
        .absolute(),
    )
}

/// What stays over the top of an area while the rest of it scrolls under,
/// and how tall it was when it was last drawn: the room what scrolls leaves
/// at its own top, so nothing starts under it.
#[derive(Clone, Default)]
pub struct Stays {
    tall: Rc<Cell<Pixels>>,
    /// The radii of its top corners, left and right.
    round: [f32; 2],
}

/// The [`Stays`] kept under `key` by the view being drawn.
pub fn stays(key: &'static str, window: &mut Window, cx: &mut App) -> Stays {
    window
        .use_keyed_state(key, cx, |_, _| Stays::default())
        .read(cx)
        .clone()
}

impl Stays {
    /// What stays `tall` over an area whoever draws it: a strip of a height
    /// of its own, which need not be drawn to be measured.
    pub fn fixed(tall: Pixels) -> Self {
        Self {
            tall: Rc::new(Cell::new(tall)),
            round: [0.0; 2],
        }
    }

    /// What stays over the top of the panel, rounded as its `corners` are:
    /// where the frame shows through around them, a square strip would
    /// fill them in.
    pub fn at_the_panel_top(self, corners: [f32; 2]) -> Self {
        Self {
            round: corners,
            ..self
        }
    }

    /// How tall it was drawn, or `guess` before it ever was.
    pub fn tall(&self, guess: Pixels) -> Pixels {
        let tall = self.tall.get();
        if tall > px(0.) { tall } else { guess }
    }

    /// `heading` over the top of the area, in the panel's color: what
    /// scrolls under it shows through, unless the system asks for more
    /// contrast or less transparency. **The area's last child**, and the
    /// area `relative`. A press on it never reaches what is under it; the
    /// wheel does.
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

    /// `handle` as the scrollbar under it reads it: the bar is as tall as
    /// what shows under the heading, so the room the list leaves for the
    /// heading is not part of what the bar measures. **A bar given the
    /// handle itself would find more in the list than it shows, and stay on
    /// with nothing hidden.**
    pub fn under<H: ScrollbarHandle + Clone>(&self, handle: &H) -> Under<H> {
        Under {
            handle: handle.clone(),
            tall: self.tall.clone(),
        }
    }

    /// The fades over what `handle` scrolls under it: [`edges`], the top
    /// one going on from it.
    pub fn edges(&self, handle: &ScrollHandle, look: &Look) -> Option<Canvas<()>> {
        self.edges_beside(handle, px(0.), look)
    }

    /// [`Self::edges`], the bottom one reaching `beside` further left than
    /// what scrolls, over what stands beside it, so it does not stop at its
    /// edge; the top one stays over what scrolls.
    pub fn edges_beside(
        &self,
        handle: &ScrollHandle,
        beside: Pixels,
        look: &Look,
    ) -> Option<Canvas<()>> {
        let tall = self.tall.clone();
        let top = (look.palette.panel, frame::VEIL);
        faded(
            handle.clone(),
            move || Edges {
                top: tall.get(),
                ..Edges::default()
            },
            beside,
            top,
            look,
        )
    }
}

/// A scroll handle as the scrollbar under a [`Stays`] reads it
/// ([`Stays::under`]).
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
