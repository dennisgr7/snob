use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Window};
use snob_core::telemetry::OfferAfter;

use crate::ui::assets;
use crate::ui::look::Look;
use crate::ui::parts::dialog::{Dialog, paragraph};
use crate::ui::parts::{self, Kind};
use crate::ui::shell::Shell;

pub(crate) fn words_id(after: OfferAfter) -> &'static str {
    match after {
        OfferAfter::Failure => "offer-failure",
        OfferAfter::Crash => "offer-crash",
        OfferAfter::Unattended => "offer-unattended",
    }
}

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
    let title = look.tr("offer-title");
    let said = look.tr(words_id(after));
    let answers = [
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
        }))
        .into_any_element(),
        parts::button(
            "offer-export",
            look.tr("offer-export"),
            Kind::Primary,
            !shell.exporting_after_failure,
            look,
        )
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.export_after_failure(window, cx);
        }))
        .into_any_element(),
    ];
    Some(
        Dialog::new("offer", title, &trap)
            .named(said.clone())
            .asks_first()
            .drawing(assets::DOWNLOAD)
            .width(440.)
            .body([paragraph("offer-said", said, look).into_any_element()])
            .answers(answers)
            .render(look, window),
    )
}
