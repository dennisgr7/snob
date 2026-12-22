use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{App, Hsla, Transformation, ViewElement, Window, div, px, size, svg};

use super::assets;
use super::look::{Look, color, sp};
use crate::state::touch;
use crate::theme::tokens::{Palette, shape};

struct Turning {
    on: bool,
    from: f32,
    changed: Option<Instant>,
}

#[derive(Clone, Copy)]
enum By {
    Fade,
    Slide,
}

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
            By::Fade => touch::wash_moves(turning.from, on, elapsed, reduce),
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

pub struct Shift {
    on: bool,
    off_fill: Hsla,
    on_fill: Hsla,
    radius: Option<f32>,
}

impl Shift {
    pub fn new(on: bool, off_fill: Hsla, on_fill: Hsla) -> Self {
        Self {
            on,
            off_fill,
            on_fill,
            radius: None,
        }
    }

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

pub const THUMB: f32 = 20.0;
const THUMB_TRAVELS: f32 = 20.0;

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
        let reduce = cx
            .try_global::<Look>()
            .is_some_and(|look| look.settings.reduce_motion);
        let by = if reduce { By::Fade } else { By::Slide };
        let (at, moves) = turned("thumb", self.on, by, window, cx);
        let thumb = div().flex_none().size(sp(THUMB)).rounded_full();
        if !moves {
            return thumb
                .bg(if self.on { self.on_fill } else { self.off_fill })
                .when(self.on, |thumb| thumb.ml(sp(THUMB_TRAVELS)));
        }
        let traveled = if reduce {
            if self.on { 1.0 } else { 0.0 }
        } else {
            at
        };
        thumb
            .relative()
            .bg(self.off_fill)
            .ml(sp(THUMB_TRAVELS * traveled))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded_full()
                    .bg(self.on_fill.opacity(at.clamp(0.0, 1.0))),
            )
    }
}

const TICK_FROM: f32 = 0.5;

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
            .rounded(px(shape::KEY_RADIUS))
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
