use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, SharedString, Window, div, px};

use super::look::{Look, color, color_at, sp};
use super::parts::{self, glass};
use super::shell::Shell;
use crate::theme::motion;
use crate::theme::tokens::shape;

pub const STAYS: Duration = Duration::from_millis(3200);

pub const STAYS_WITH_AN_ACTION: Duration = Duration::from_millis(6000);

const FROM_THE_BOTTOM: f32 = 24.0;

pub(crate) type Does = Rc<dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>)>;

#[derive(Clone)]
pub(crate) struct Action {
    pub label: SharedString,
    pub does: Does,
}

pub(crate) struct Toast {
    pub text: SharedString,
    pub action: Option<Action>,
    pub since: Instant,
    pub leaving: Option<Instant>,
}

impl Toast {
    pub fn new(text: SharedString, action: Option<Action>) -> Self {
        Self {
            text,
            action,
            since: Instant::now(),
            leaving: None,
        }
    }

    pub fn stays(&self) -> Duration {
        if self.action.is_some() {
            STAYS_WITH_AN_ACTION
        } else {
            STAYS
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

pub(crate) fn render(
    shell: &Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let toast = shell.toast.as_ref()?;
    let action = toast.action.clone().map(|action| {
        let does = Rc::clone(&action.does);
        parts::small_button("toast-action", action.label, true, look).on_click(cx.listener(
            move |shell, _, window, cx| {
                shell.toast_acted(cx);
                does(shell, window, cx);
            },
        ))
    });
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
                    .occlude()
                    .bg(color_at(g.fill, g.alpha))
                    .max_w(sp(420.))
                    .px(sp(16.))
                    .py(sp(10.))
                    .rounded(px(shape::CARD_RADIUS))
                    .text_size(sp(14.))
                    .line_height(sp(20.))
                    .text_color(color(look.palette.text))
                    .flex()
                    .items_center()
                    .gap(sp(12.))
                    .child(
                        div()
                            .min_w_0()
                            .child(parts::said("toast-said", toast.text.clone())),
                    )
                    .children(action),
            )
            .into_any_element(),
    )
}
