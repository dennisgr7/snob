//! What a control that is on or off shows of the change (`state::touch`):
//! the fill of the state it left fading out over the one it took
//! ([`Shift`]), a switch's thumb sliding across and landing ([`Thumb`]),
//! and a box's tick growing into it ([`TickBox`]).
//!
//! **Each keeps the moment of its last change under its control's id**,
//! asks for a frame only while it moves, and **is drawn at rest exactly as
//! the control was without it**. A control first drawn on is on at once,
//! and so is every change under "reduce motion".

use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{App, Hsla, Transformation, ViewElement, Window, div, px, size, svg};

use super::assets;
use super::look::{Look, color, sp};
use crate::state::touch;
use crate::theme::tokens::Palette;

/// What one of them keeps between frames.
struct Turning {
    on: bool,
    /// How far on it was when it last changed, from 0 to 1.
    from: f32,
    changed: Option<Instant>,
}

/// Which of the two ways a change is shown.
#[derive(Clone, Copy)]
enum By {
    /// A fade, as a wash comes and goes.
    Fade,
    /// A slide that lands.
    Slide,
}

/// How far on the control keyed `key` is now, 0 off and 1 on (a slide goes
/// a little past either), and whether it is still on its way.
fn turned(key: &'static str, on: bool, by: By, window: &mut Window, cx: &mut App) -> (f32, bool) {
    let reduce = cx
        .try_global::<Look>()
        .is_some_and(|look| look.settings.reduce_motion);
    let state = window.use_keyed_state(key, cx, |_, _| Turning {
        on,
        from: if on { 1.0 } else { 0.0 },
        changed: None,
    });
    let now = Instant::now();
    let at = |turning: &Turning, elapsed: Duration| match by {
        By::Fade => touch::wash(turning.from, turning.on, elapsed, reduce),
        By::Slide => touch::slide(turning.from, turning.on, elapsed, reduce),
    };
    let (at, moves) = state.update(cx, |turning, _| {
        if turning.on != on {
            let was = turning
                .changed
                .map_or(turning.from, |changed| at(turning, now - changed));
            turning.from = was.clamp(0.0, 1.0);
            turning.on = on;
            turning.changed = Some(now);
        }
        let Some(changed) = turning.changed else {
            return (if on { 1.0 } else { 0.0 }, false);
        };
        let elapsed = now - changed;
        let moves = match by {
            // At once under "reduce motion", as `ui::arrive` is and why.
            By::Fade => !reduce && touch::wash_moves(turning.from, on, elapsed, reduce),
            By::Slide => touch::slide_moves(turning.from, on, elapsed, reduce),
        };
        if !moves {
            turning.from = if on { 1.0 } else { 0.0 };
            turning.changed = None;
            return (turning.from, false);
        }
        (at(turning, elapsed), true)
    });
    if moves {
        super::frames::ask(window);
    }
    (at, moves)
}

/// The fill of the state a control left, fading out over the fill of the
/// one it took, which the control draws itself: **a child laid over all of
/// the control and drawn first**, under its words, as `Lively` is.
pub struct Shift {
    on: bool,
    off_fill: Hsla,
    on_fill: Hsla,
    radius: Option<f32>,
}

impl Shift {
    /// For a control filled `on_fill` when on and `off_fill` when not;
    /// one with no fill of its own is given what shows through it.
    pub fn new(on: bool, off_fill: Hsla, on_fill: Hsla) -> Self {
        Self {
            on,
            off_fill,
            on_fill,
            radius: None,
        }
    }

    /// For a control whose corners are `radius`; without it, a pill.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }
}

impl IntoElement for Shift {
    type Element = ViewElement<Self>;

    #[track_caller]
    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl RenderOnce for Shift {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (at, moves) = turned("shift", self.on, By::Fade, window, cx);
        let layer = div().absolute().inset_0();
        if !moves {
            return layer;
        }
        // Over the fill of the state it took, the other one, as much as
        // is left of it.
        let left = if self.on {
            self.off_fill.opacity(1.0 - at)
        } else {
            self.on_fill.opacity(at)
        };
        match self.radius {
            Some(radius) => layer.rounded(px(radius)),
            None => layer.rounded_full(),
        }
        .bg(left)
    }
}

/// How far a switch's thumb travels from off to on, in logical pixels.
const THUMB_TRAVELS: f32 = 20.0;

/// A switch's thumb, in the switch's own row.
pub struct Thumb {
    on: bool,
    off_fill: Hsla,
    on_fill: Hsla,
}

impl Thumb {
    pub fn new(on: bool, palette: &Palette) -> Self {
        Self {
            on,
            off_fill: color(palette.control_line),
            on_fill: color(palette.on_accent),
        }
    }
}

impl IntoElement for Thumb {
    type Element = ViewElement<Self>;

    #[track_caller]
    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl RenderOnce for Thumb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (at, moves) = turned("thumb", self.on, By::Slide, window, cx);
        let thumb = div().flex_none().size(px(20.)).rounded_full();
        if !moves {
            return thumb
                .bg(if self.on { self.on_fill } else { self.off_fill })
                .when(self.on, |thumb| thumb.ml(px(THUMB_TRAVELS)));
        }
        thumb
            .relative()
            .bg(self.off_fill)
            .ml(px(THUMB_TRAVELS * at))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .bg(self.on_fill.opacity(at.clamp(0.0, 1.0))),
            )
    }
}

/// How small the tick starts, of its size.
const TICK_FROM: f32 = 0.5;

/// The box of a checkbox or of a row that is chosen: filled with the
/// accent and ticked when on, an outline when not.
pub struct TickBox {
    on: bool,
    palette: Palette,
}

impl TickBox {
    pub fn new(on: bool, palette: &Palette) -> Self {
        Self {
            on,
            palette: *palette,
        }
    }
}

impl IntoElement for TickBox {
    type Element = ViewElement<Self>;

    #[track_caller]
    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl RenderOnce for TickBox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = self.palette;
        let (at, moves) = turned("tick", self.on, By::Slide, window, cx);
        let tick = || {
            svg()
                .path(assets::CHECK)
                .size(sp(14.))
                .flex_none()
                .text_color(color(palette.on_accent))
        };
        let boxed = div()
            .flex_none()
            .size(sp(18.))
            .rounded(px(4.))
            .border_1()
            .border_color(color(palette.control_line))
            .flex()
            .items_center()
            .justify_center();
        if !moves {
            return boxed
                .bg(color(if self.on {
                    palette.accent
                } else {
                    palette.panel
                }))
                .children(self.on.then(tick));
        }
        let shown = at.clamp(0.0, 1.0);
        let scale = TICK_FROM + (1.0 - TICK_FROM) * at.max(0.0);
        boxed
            .relative()
            .bg(color(palette.panel))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(3.))
                    .bg(color(palette.accent).opacity(shown)),
            )
            .child(
                tick()
                    .text_color(color(palette.on_accent).opacity(shown))
                    .with_transformation(Transformation::scale(size(scale, scale))),
            )
    }
}
