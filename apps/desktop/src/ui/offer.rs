//! The export offered after a failure or a crash (docs/engine.md,
//! "Telemetry"): a strip across the top of the panel on every screen, what
//! happened in a sentence with "Export" and "Not now", waiting while a
//! menu, a question or a sheet is over the screen. **It is the person's
//! to answer**: nothing is written until a folder is chosen, and nothing is
//! ever sent. The shell keeps which offer is shown (`Shell::export_offer`)
//! and answers it.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Role, div};
use snob_core::telemetry::OfferAfter;

use crate::ui::look::{Look, color, sp};
use crate::ui::parts;
use crate::ui::shell::Shell;

/// What happened, as the message that says it.
pub(crate) fn words_id(after: OfferAfter) -> &'static str {
    match after {
        OfferAfter::Failure => "offer-failure",
        OfferAfter::Crash => "offer-crash",
        OfferAfter::Unattended => "offer-unattended",
    }
}

/// The strip, while an export is offered and nothing is over the screen:
/// a bar across the top of the panel, above the screen, which takes its
/// room and covers nothing of it.
pub fn render(shell: &Shell, look: &Look, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let after = shell.export_offer?;
    if shell.something_covers_the_screen(cx) {
        return None;
    }
    let palette = look.palette;
    let said = look.tr(words_id(after));
    Some(
        div()
            .id("offer")
            .test_support()
            .role(Role::Region)
            .aria_label(said.clone())
            .flex_none()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(sp(12.))
            .px(sp(24.))
            .py(sp(10.))
            .bg(color(palette.frame))
            .border_b_1()
            .border_color(color(palette.line))
            .child(
                div()
                    .flex_1()
                    .min_w(sp(160.))
                    .text_size(sp(13.5))
                    .line_height(sp(20.))
                    .text_color(color(palette.text))
                    .child(parts::said("offer-said", said)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(sp(10.))
                    .child(
                        parts::small_button(
                            "offer-export",
                            look.tr("offer-export"),
                            !shell.exporting_after_failure,
                            look,
                        )
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.export_after_failure(window, cx);
                        })),
                    )
                    .child(
                        parts::small_button("offer-not-now", look.tr("offer-not-now"), true, look)
                            .on_click(cx.listener(|shell, _, window, cx| {
                                shell.dismiss_export_offer(window, cx);
                            })),
                    ),
            )
            .into_any_element(),
    )
}
