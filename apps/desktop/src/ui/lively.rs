use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{
    App, Hsla, MouseButton, Transformation, ViewElement, Window, div, px, radians, size, svg,
};

use super::look::{Look, color, color_at, sp};
use crate::state::touch;
use crate::theme::semantic::Theme;
use crate::theme::tokens::{Palette, Rgb, shape};

#[derive(Clone, Copy)]
struct Glyph {
    path: &'static str,
    size: f32,
    ink: Hsla,
    turned: bool,
    on: Option<bool>,
}

#[derive(Clone, Copy)]
enum Corners {
    Radius(f32),
    Round,
}

pub struct Lively {
    wash: Hsla,
    flash: Hsla,
    corners: Corners,
    glyph: Option<Glyph>,
}

impl Lively {
    pub fn on_panel(palette: &Palette) -> Self {
        Self::of(color(palette.hover), color_at(palette.text, 0.1))
    }

    pub fn flat(theme: &Theme) -> Self {
        Self::of(theme.fill.hover.into(), theme.fill.press.into())
    }

    pub fn on_accent(palette: &Palette) -> Self {
        Self::of(
            color_at(palette.panel, 0.12),
            color_at(palette.on_accent, 0.14),
        )
    }

    pub fn tint(palette: &Palette, alpha: f32) -> Self {
        Self::of(
            color_at(palette.text, alpha),
            color_at(palette.text, alpha + 0.06),
        )
    }

    pub fn over(ink: Rgb) -> Self {
        Self::of(color_at(ink, 0.14), color_at(ink, 0.2))
    }

    fn of(wash: Hsla, flash: Hsla) -> Self {
        Self {
            wash,
            flash,
            corners: Corners::Radius(shape::CONTROL_RADIUS),
            glyph: None,
        }
    }

    pub fn round(mut self) -> Self {
        self.corners = Corners::Round;
        self
    }

    pub fn radius(mut self, radius: f32) -> Self {
        self.corners = Corners::Radius(radius);
        self
    }

    pub fn glyph(mut self, path: &'static str, size: f32, ink: Hsla) -> Self {
        self.glyph = Some(Glyph {
            path,
            size,
            ink,
            turned: false,
            on: None,
        });
        self
    }

    pub fn turned(mut self) -> Self {
        if let Some(glyph) = &mut self.glyph {
            glyph.turned = true;
        }
        self
    }

    pub fn on(mut self, on: bool) -> Self {
        if let Some(glyph) = &mut self.glyph {
            glyph.on = Some(on);
        }
        self
    }
}

#[derive(Default)]
struct Touched {
    over: bool,
    from: f32,
    changed: Option<Instant>,
    pressed: Option<Instant>,
    on: Option<bool>,
    popped: Option<Instant>,
}

impl Touched {
    fn wash(&self, now: Instant, reduce: bool) -> f32 {
        match self.changed {
            Some(changed) => touch::wash(self.from, self.over, now - changed, reduce),
            None => 0.0,
        }
    }
}

impl IntoElement for Lively {
    type Element = ViewElement<Self>;

    #[track_caller]
    fn into_element(self) -> Self::Element {
        ViewElement::new(self)
    }
}

impl RenderOnce for Lively {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduce = cx
            .try_global::<Look>()
            .is_some_and(|look| look.settings.reduce_motion);
        let state = window.use_keyed_state("lively", cx, |_, _| Touched::default());
        let now = Instant::now();
        let turned_on = self.glyph.and_then(|glyph| glyph.on);
        let (wash, pressed, popped, moves) = state.update(cx, |touched, _| {
            if let Some(on) = turned_on {
                if on && touched.on == Some(false) {
                    touched.popped = Some(now);
                }
                touched.on = Some(on);
            }
            let pressed = touched.pressed.and_then(|at| touch::press(now - at));
            if pressed.is_none() {
                touched.pressed = None;
            }
            let popped = touched.popped.and_then(|at| touch::pop(now - at, reduce));
            if popped.is_none() {
                touched.popped = None;
            }
            let moves = pressed.is_some()
                || popped.is_some()
                || touched.changed.is_some_and(|changed| {
                    touch::wash_moves(touched.from, touched.over, now - changed, reduce)
                });
            (touched.wash(now, reduce), pressed, popped, moves)
        });
        if moves {
            super::frames::ask(window);
        }

        let rounded = |layer: gpui_kit::Div| match self.corners {
            Corners::Radius(radius) => layer.rounded(px(radius)),
            Corners::Round => layer.rounded_full(),
        };
        let pressed = pressed.unwrap_or(0.0);
        let came = state.clone();
        let went_in = state;
        rounded(div())
            .id("lively")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .when(wash > 0.0, |layer| layer.bg(self.wash.opacity(wash)))
            .on_hover(move |over, _, cx| {
                came.update(cx, |touched, cx| {
                    let now = Instant::now();
                    touched.from = touched.wash(now, reduce);
                    touched.over = *over;
                    touched.changed = Some(now);
                    cx.notify();
                });
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                went_in.update(cx, |touched, cx| {
                    touched.pressed = Some(Instant::now());
                    cx.notify();
                });
            })
            .when(pressed > 0.0, |layer| {
                layer.child(
                    rounded(div())
                        .absolute()
                        .inset_0()
                        .bg(self.flash.opacity(pressed)),
                )
            })
            .when_some(self.glyph, |layer, glyph| {
                let scale = touch::dip(pressed, reduce) * popped.unwrap_or(1.0);
                let mut turn = Transformation::scale(size(scale, scale));
                if glyph.turned {
                    turn = turn.with_rotation(radians(std::f32::consts::PI));
                }
                layer.child(
                    svg()
                        .path(glyph.path)
                        .size(sp(glyph.size))
                        .flex_none()
                        .text_color(glyph.ink)
                        .when(scale != 1.0 || glyph.turned, |drawing| {
                            drawing.with_transformation(turn)
                        }),
                )
            })
    }
}
