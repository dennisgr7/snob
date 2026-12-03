//! Starting with the system, offered once after the first automation with
//! a schedule is saved (`Shell::offer_start_with_system`): automations run
//! only while snob runs, which a person who just made one may not know. A
//! question over the screen, answered before anything else, as the export
//! offered after a failure is (`offer.rs`): a press outside it does
//! nothing, focus stays in it, and Escape is "Not now". **Nothing changes
//! until the person says yes**, and it is never asked again.

use gpui_kit::base::{FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, Role, Window, div, px};

use crate::theme::tokens::{frame, shape};
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::{self, Kind};
use crate::ui::shell::Shell;

/// The question, over everything, while it is offered and nothing else is
/// over the screen. Focus is brought into it whenever it is not.
pub fn render(
    shell: &Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    if !shell.start_offer_is_asked(cx) {
        return None;
    }
    let (trap, not_now) = (
        shell.start_offer_trap.clone(),
        shell.start_offer_later.clone(),
    );
    if !trap.contains_focused(window, cx) {
        let not_now = not_now.clone();
        window.defer(cx, move |window, cx| window.focus(&not_now, cx));
    }
    let palette = look.palette;
    let title = look.tr("start-offer-title");
    let said = look.tr("start-offer-body");

    let asked = div()
        .flex()
        .flex_col()
        .gap(sp(14.))
        .child(
            div()
                .id("start-offer-title")
                .test_support()
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(title.clone())
                .font_weight(FontWeight::BOLD)
                .text_size(sp(18.))
                .line_height(sp(26.))
                .text_color(color(palette.text))
                .child(title),
        )
        .child(
            div()
                .text_size(sp(14.))
                .line_height(sp(21.))
                .text_color(color(palette.secondary))
                .child(parts::said("start-offer-said", said.clone())),
        )
        .child(
            div()
                .text_size(sp(12.5))
                .line_height(sp(18.))
                .text_color(color(palette.secondary))
                .child(parts::said("start-offer-note", look.tr("start-offer-note"))),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(sp(10.))
                .pt(sp(6.))
                .child(
                    parts::button(
                        "start-offer-later",
                        look.tr("start-offer-later"),
                        Kind::Secondary,
                        true,
                        look,
                    )
                    .track_focus(&not_now)
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.dismiss_start_offer(window, cx);
                    })),
                )
                .child(
                    parts::button(
                        "start-offer-accept",
                        look.tr("start-offer-accept"),
                        Kind::Primary,
                        true,
                        look,
                    )
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.accept_start_offer(window, cx);
                    })),
                ),
        )
        .focus_trap("start-offer-answers", &trap);

    let arrival = super::arrive::dialog("start-offer", look, window);
    let dialog = div()
        .id("start-offer")
        .test_support()
        .role(Role::AlertDialog)
        .aria_label(said)
        .occlude()
        .w(sp(440.))
        .max_w_full()
        .p(sp(24.))
        .bg(color(palette.panel))
        .border_1()
        .border_color(color(palette.control_line))
        .rounded(px(shape::CARD_RADIUS))
        .shadow_lg()
        .child(asked);

    Some(
        div()
            .id("start-offer-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(frame::SIDE * 2.))
            .bg(arrival.veil("start-offer", &palette, window))
            .child(arrival.lands(dialog))
            .into_any_element(),
    )
}
