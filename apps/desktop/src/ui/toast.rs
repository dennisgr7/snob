use std::time::{Duration, Instant};

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, SharedString, Window, div, px};

use super::look::{Look, color, color_at, sp};
use super::parts::{self, glass};
use super::shell::Shell;
use crate::theme::motion;
use crate::theme::tokens::shape;

pub const STAYS: Duration = Duration::from_millis(3200);

const FROM_THE_BOTTOM: f32 = 24.0;

pub(crate) struct Toast {
    pub text: SharedString,
    pub since: Instant,
    pub leaving: Option<Instant>,
}

impl Toast {
    pub fn new(text: SharedString) -> Self {
        Self {
            text,
            since: Instant::now(),
            leaving: None,
        }
    }
}

fn eased(since: Instant, lasts: Duration, window: &Window) -> f32 {
    let at = motion::progress(since.elapsed(), lasts);
    if at < 1.0 {
        super::frames::ask(window);
    }
    motion::STANDARD.at(at)
}

pub(crate) fn render(shell: &Shell, look: &Look, window: &mut Window) -> Option<AnyElement> {
    let toast = shell.toast.as_ref()?;
    let moved = look.moved(motion::ENTER, 10.0, 1.0);
    let came = eased(toast.since, moved.lasts, window);
    let left = toast.leaving.map_or(0.0, |since| {
        eased(since, look.moved(motion::EXIT, 0.0, 1.0).lasts, window)
    });
    let g = glass::of(look);
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(sp(FROM_THE_BOTTOM - moved.travels * (1.0 - came)))
            .flex()
            .justify_center()
            .opacity(came * (1.0 - left))
            .child(
                glass::surface(div(), look)
                    .id("toast")
                    .test_support()
                    .bg(color_at(g.fill, g.alpha))
                    .max_w(sp(420.))
                    .px(sp(16.))
                    .py(sp(10.))
                    .rounded(px(shape::CARD_RADIUS))
                    .text_size(sp(14.))
                    .line_height(sp(20.))
                    .text_color(color(look.palette.text))
                    .child(parts::said("toast-said", toast.text.clone())),
            )
            .into_any_element(),
    )
}
