use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Window, div};

use crate::ui::assets;
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::dialog::{Dialog, paragraph};
use crate::ui::parts::{self, Kind};
use crate::ui::shell::Shell;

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
    let answers = [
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
        }))
        .into_any_element(),
        parts::button(
            "start-offer-accept",
            look.tr("start-offer-accept"),
            Kind::Primary,
            true,
            look,
        )
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.accept_start_offer(window, cx);
        }))
        .into_any_element(),
    ];
    let note = div()
        .text_size(sp(12.5))
        .line_height(sp(18.))
        .text_color(color(palette.secondary))
        .child(parts::said("start-offer-note", look.tr("start-offer-note")))
        .into_any_element();
    Some(
        Dialog::new("start-offer", title, &trap)
            .named(said.clone())
            .asks_first()
            .drawing(assets::RUN)
            .width(440.)
            .body([
                paragraph("start-offer-said", said, look).into_any_element(),
                note,
            ])
            .answers(answers)
            .render(look, window),
    )
}
