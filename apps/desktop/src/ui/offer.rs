//! The export offered after a failure or a crash (docs/engine.md,
//! "Telemetry"): a question over the screen, whatever screen it is, that
//! says what happened and asks "Export…" or "Not now", **and is answered
//! before anything else**: a press outside it does nothing, focus stays in
//! it, and Escape is "Not now". It waits while a menu, a question or a
//! sheet is over the screen, and **is asked once a run**: an offer raised
//! after the person answered one is taken as shown. **It is the
//! person's to answer**: nothing is written until a folder is chosen, and
//! nothing is ever sent. The shell keeps which offer is asked
//! (`Shell::export_offer`) and answers it.

use gpui_kit::base::{FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, Role, Window, div, px};
use snob_core::telemetry::OfferAfter;

use crate::theme::tokens::{frame, shape};
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::{self, Kind};
use crate::ui::shell::Shell;

/// What happened, as the message that says it.
pub(crate) fn words_id(after: OfferAfter) -> &'static str {
    match after {
        OfferAfter::Failure => "offer-failure",
        OfferAfter::Crash => "offer-crash",
        OfferAfter::Unattended => "offer-unattended",
    }
}

/// The question, over everything, while an export is offered and nothing
/// else is over the screen. Focus is brought into it whenever it is not.
pub fn render(
    shell: &Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let after = shell.export_offer?;
    if !shell.offer_is_asked(cx) {
        return None;
    }
    let (trap, not_now) = (shell.offer_trap.clone(), shell.offer_not_now.clone());
    if !trap.contains_focused(window, cx) {
        let not_now = not_now.clone();
        window.defer(cx, move |window, cx| window.focus(&not_now, cx));
    }
    let palette = look.palette;
    let title = look.tr("offer-title");
    let said = look.tr(words_id(after));

    let asked = div()
        .flex()
        .flex_col()
        .gap(sp(14.))
        .child(
            div()
                .id("offer-title")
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
                .child(parts::said("offer-said", said.clone())),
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
                        "offer-not-now",
                        look.tr("offer-not-now"),
                        Kind::Secondary,
                        true,
                        look,
                    )
                    .track_focus(&not_now)
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.dismiss_export_offer(window, cx);
                    })),
                )
                .child(
                    parts::button(
                        "offer-export",
                        look.tr("offer-export"),
                        Kind::Primary,
                        !shell.exporting_after_failure,
                        look,
                    )
                    .on_click(cx.listener(|shell, _, window, cx| {
                        shell.export_after_failure(window, cx);
                    })),
                ),
        )
        .focus_trap("offer-answers", &trap);

    let dialog = div()
        .id("offer")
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

    let arrival = super::arrive::dialog("offer", look, window);
    Some(
        div()
            .id("offer-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(frame::SIDE * 2.))
            .bg(arrival.veil("offer", &palette, window))
            .child(arrival.lands(dialog))
            .into_any_element(),
    )
}
