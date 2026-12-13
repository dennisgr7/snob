//! What opens over the automations' list and an automation's page: the
//! menu of a card ("Run now" first, then "Rename", "Open editor",
//! "Notifications" with a switch that is on while its runs are told, and
//! "Delete"), the question deleting asks, and the dialog that renames.
//! What they do is `ui::automations_menu`.

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, MouseButton, Window, div, px};

use super::automation_dialogs::{item, item_said, labeled, modal};
use super::words::automation_name;
use crate::ui::automations::AutomationsPage;
use crate::ui::automations_menu::is_the_persons_own;
use crate::ui::look::{Look, color};
use crate::ui::parts::dialog::{Dialog, paragraph};
use crate::ui::parts::{self, Kind};
use crate::ui::shell::Shell;
use crate::ui::turns::{Shift, Thumb};
use crate::ui::{MenuDown, MenuUp, assets};

/// Everything of the list and the page that is open over the window.
pub fn render(
    shell: &mut Shell,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let Some(page_entity) = shell.automations.clone() else {
        return Vec::new();
    };
    page_entity.update(cx, |page, cx| {
        let mut over = Vec::new();
        over.extend(menu(page, look, cx));
        over.extend(question(page, look, window, cx));
        over.extend(rename(page, look, window, cx));
        over
    })
}

/// The menu of a card, where it was opened, with a backdrop a press on
/// which closes it.
fn menu(page: &AutomationsPage, look: &Look, cx: &mut Context<AutomationsPage>) -> Vec<AnyElement> {
    let palette = look.palette;
    let Some(menu) = &page.card_menu else {
        return Vec::new();
    };
    let Some(automation) = page.automations.iter().find(|one| one.id == menu.id) else {
        return Vec::new();
    };
    let own = is_the_persons_own(&automation.id);
    let mut items = vec![
        item(
            "automation-menu-run",
            look.tr("automation-menu-run"),
            assets::RUN,
            look,
        )
        .track_focus(&menu.first)
        .on_click(cx.listener(|page, _, window, cx| page.run_from_the_menu(window, cx)))
        .into_any_element(),
    ];
    if own {
        items.push(
            item(
                "automation-menu-rename",
                look.tr("automation-menu-rename"),
                assets::RENAME,
                look,
            )
            .on_click(cx.listener(|page, _, window, cx| page.rename_from_the_menu(window, cx)))
            .into_any_element(),
        );
    }
    items.push(
        item(
            "automation-menu-edit",
            look.tr("automation-menu-edit"),
            assets::EDIT,
            look,
        )
        .on_click(cx.listener(|page, _, window, cx| page.edit_from_the_menu(window, cx)))
        .into_any_element(),
    );
    let told = !page.quiet.contains(&automation.id);
    items.push(
        // What it says to a screen reader holds its state, which the switch
        // alone shows. The row is what is pressed; the switch is its drawing.
        item_said(
            "automation-menu-notify",
            look.tr(if told {
                "automation-menu-notify-on"
            } else {
                "automation-menu-notify-off"
            }),
            look.tr("automation-menu-notify"),
            assets::NOTIFY,
            look,
        )
        .child(
            div()
                .flex()
                .flex_none()
                .w(px(46.))
                .h(px(26.))
                .p(px(2.))
                .rounded_full()
                .border_1()
                .border_color(color(palette.control_line))
                .bg(color(if told { palette.accent } else { palette.panel }))
                .child(Shift::new(
                    told,
                    color(palette.panel),
                    color(palette.accent),
                ))
                .child(Thumb::new(told, &palette)),
        )
        .on_click(cx.listener(move |page, _, _, cx| page.tell_or_not_from_the_menu(told, cx)))
        .into_any_element(),
    );
    if own {
        items.push(parts::menu_separator(look).into_any_element());
        items.push(
            item(
                "automation-menu-delete",
                look.tr("automation-menu-delete"),
                assets::TRASH,
                look,
            )
            .text_color(color(palette.error))
            .on_click(cx.listener(|page, _, window, cx| page.delete_from_the_menu(window, cx)))
            .into_any_element(),
        );
    }

    let backdrop = parts::menu_backdrop("automation-menu-backdrop")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|page, _, window, cx| {
                page.close_the_card_menu(window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|page, _, window, cx| {
                page.close_the_card_menu(window, cx);
            }),
        )
        .into_any_element();
    let named = automation_name(automation, look);
    let shown = parts::menu(
        "automation-menu",
        look.tr_with("automation-menu", &[("name", &named)]),
        240.,
        look,
    );
    let shown = parts::menu_arrows(
        shown,
        cx.listener(|page, _: &MenuUp, window, cx| {
            page.move_in_the_card_menu(false, window, cx);
        }),
        cx.listener(|page, _: &MenuDown, window, cx| {
            page.move_in_the_card_menu(true, window, cx);
        }),
    )
    .child(parts::menu_items(
        "automation-menu-items",
        items,
        &menu.focus,
    ));
    let placed = parts::menu_at(menu.at, shown);
    vec![backdrop, placed]
}

/// The question deleting asks first: what goes with the automation, and
/// that it cannot be undone. Focus starts on "Cancel".
fn question(
    page: &AutomationsPage,
    look: &Look,
    window: &Window,
    cx: &mut Context<AutomationsPage>,
) -> Option<AnyElement> {
    let asking = page.deleting.as_ref()?;
    let automation = page.automations.iter().find(|one| one.id == asking.id)?;
    let named = automation_name(automation, look);
    let question = look.tr_with("automation-delete-title", &[("name", &named)]);
    let body = look.tr("automation-delete-body");
    let answers = [
        parts::button(
            "automation-delete-cancel",
            look.tr("cancel"),
            Kind::Secondary,
            true,
            look,
        )
        .track_focus(&asking.cancel)
        .on_click(cx.listener(|page, _, window, cx| {
            page.keep_the_automation(window, cx);
        }))
        .into_any_element(),
        parts::button(
            "automation-delete-confirm",
            look.tr("automation-delete-confirm"),
            Kind::Danger,
            true,
            look,
        )
        .on_click(cx.listener(|page, _, window, cx| {
            page.delete_the_automation(window, cx);
        }))
        .into_any_element(),
    ];
    Some(
        Dialog::new("automation-delete-question", question, &asking.focus)
            .alert(body.clone())
            .drawing(assets::TRASH)
            .width(440.)
            .body([paragraph("automation-delete-body", body, look).into_any_element()])
            .answers(answers)
            .close(
                None,
                cx.listener(|page, _, window, cx| page.keep_the_automation(window, cx)),
            )
            .title_id("automation-delete-title")
            .backdrop_id("automation-delete-backdrop")
            .trap_id("automation-delete-answers")
            .render(look, window),
    )
}

/// The dialog that renames: the name's field, and "Rename" while it holds
/// a name.
fn rename(
    page: &AutomationsPage,
    look: &Look,
    window: &Window,
    cx: &mut Context<AutomationsPage>,
) -> Option<AnyElement> {
    let renaming = page.renaming.as_ref()?;
    let can = page.name_typed(cx).is_some();
    let body = vec![labeled(
        "automation-rename-name",
        look.tr("automation-rename-name"),
        &renaming.input,
        look,
    )];
    let actions = vec![
        parts::button(
            "automation-rename-cancel",
            look.tr("cancel"),
            Kind::Secondary,
            true,
            look,
        )
        .on_click(cx.listener(|page, _, window, cx| page.keep_the_name(window, cx)))
        .into_any_element(),
        parts::button(
            "automation-rename-save",
            look.tr("automation-rename-save"),
            Kind::Primary,
            can,
            look,
        )
        .on_click(cx.listener(|page, _, window, cx| page.keep_the_name_typed(window, cx)))
        .into_any_element(),
    ];
    Some(modal(
        "automation-rename",
        look.tr("automation-rename-title"),
        Some(assets::RENAME),
        false,
        body,
        actions,
        &renaming.focus,
        &renaming.scroll,
        cx.listener(|page, _, window, cx| page.keep_the_name(window, cx)),
        look,
        window,
    ))
}
