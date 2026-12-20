use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Div, FontWeight, PowerMode, Window, div, px};

use crate::state::search;
use crate::theme::tokens::Scheme;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts;
use crate::ui::shell::{Phase, Shell};

struct Born(Instant);

fn ripples(seconds: f32, moving: bool, shown: f32, look: &Look) -> Div {
    let palette = look.palette;
    let ink = match (look.scheme, look.settings.more_contrast) {
        (_, true) => 0.5,
        (Scheme::Light, false) => 0.28,
        (Scheme::Dark, false) => 0.36,
    } * shown;
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .children(search::ripples(seconds, moving).map(|ripple| {
            div()
                .absolute()
                .size(sp(ripple.size))
                .rounded_full()
                .border_1()
                .border_color(color_at(palette.accent, ink * ripple.ink))
        }))
}

pub fn render(
    shell: &mut Shell,
    phase: Phase,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look::now(cx).clone();
    let palette = look.palette;
    let off_center = shell.panel_off_center(cx);
    let resting = shell.is_resting();
    let now = cx.background_executor().now();
    let saving = look.settings.saving_battery || cx.power_mode() == PowerMode::LowPower;
    let moving = window.is_window_active() && !resting && !saving && !look.settings.reduce_motion;
    let born = window.use_keyed_state("search-born", cx, |_, _| Born(now));
    let seconds = now.saturating_duration_since(born.read(cx).0).as_secs_f32();
    if moving {
        crate::ui::frames::pace(window, cx);
    }
    let soon = div()
        .id("search-soon")
        .flex_none()
        .px(sp(12.))
        .py(sp(4.))
        .rounded_full()
        .border_1()
        .border_color(color_at(palette.accent, 0.55))
        .bg(color_at(palette.accent, 0.1))
        .text_size(sp(12.))
        .line_height(sp(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(palette.accent))
        .child(parts::said("search-soon-said", look.tr("search-soon")));
    let body = div()
        .absolute()
        .inset_0()
        .pr(px(2.0 * off_center))
        .flex()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .relative()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(sp(18.))
                .px(sp(32.))
                .py(sp(40.))
                .child(ripples(seconds, moving, phase.presence, &look))
                .child(
                    div()
                        .relative()
                        .top(px(phase.rise))
                        .opacity(phase.presence)
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(sp(18.))
                        .child(soon)
                        .child(parts::title(&shell.title, look.tr("search-title"), &look)),
                ),
        );
    div()
        .id("search-screen")
        .size_full()
        .relative()
        .overflow_hidden()
        .child(body)
        .into_any_element()
}
