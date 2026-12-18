//! Starting with the system, offered once after the first automation with
//! a schedule is saved (`Shell::offer_start_with_system`): automations run
//! only while snob runs, which a person who just made one may not know. A
//! question over the screen, answered before anything else, as the export
//! offered after a failure is (`offer.rs`): a press outside it does
//! nothing, focus stays in it, and Escape is "Not now". **Nothing changes
//! until the person says yes**, and it is never asked again.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Window, div};

use crate::ui::assets;
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::dialog::{Dialog, paragraph};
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
    // No X: answered before anything else, as the export offered is.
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
