//! What opens over the automations' list and an automation's page: the
//! menu of a card ("Run now" first, then "Rename", "Open editor" and
//! "Delete"), the question deleting asks, and the dialog that renames.
//! What they do is `ui::automations_menu`.

use gpui_kit::base::{FocusTrapElement as _, POPUP_PRIORITY, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, AnyElement, Context, FontWeight, MouseButton, Role, Window, anchored, deferred, div, px,
};

use super::automation_dialogs::{item, labeled, modal};
use super::words::automation_name;
use crate::theme::tokens::{frame, shape};
use crate::ui::automations::AutomationsPage;
use crate::ui::automations_menu::is_the_persons_own;
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::{self, Kind};
use crate::ui::shell::Shell;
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

    let backdrop = div()
        .id("automation-menu-backdrop")
        .absolute()
        .inset_0()
        .occlude()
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
    let shown = div()
        .id("automation-menu")
        .test_support()
        .role(Role::Menu)
        .aria_label(look.tr_with("automation-menu", &[("name", &named)]))
        .key_context("SnobMenu")
        .on_action(cx.listener(|page, _: &MenuUp, window, cx| {
            page.move_in_the_card_menu(false, window, cx);
        }))
        .on_action(cx.listener(|page, _: &MenuDown, window, cx| {
            page.move_in_the_card_menu(true, window, cx);
        }))
        .occlude()
        .w(sp(240.))
        .p(sp(6.))
        .bg(color(palette.panel))
        .border_1()
        .border_color(color(palette.control_line))
        .rounded(px(shape::CARD_RADIUS))
        .shadow_lg()
        .child(
            div()
                .flex()
                .flex_col()
                .children(items)
                .focus_trap("automation-menu-items", &menu.focus),
        );
    let placed = deferred(
        anchored()
            .position(menu.at)
            .anchor(Anchor::TopLeft)
            .snap_to_window_with_margin(px(8.))
            .child(shown),
    )
    .with_priority(POPUP_PRIORITY)
    .into_any_element();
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
    let palette = look.palette;
    let asking = page.deleting.as_ref()?;
    let automation = page.automations.iter().find(|one| one.id == asking.id)?;
    let named = automation_name(automation, look);
    let question = look.tr_with("automation-delete-title", &[("name", &named)]);
    let body = look.tr("automation-delete-body");
    let arrival = crate::ui::arrive::dialog("automation-delete-question", look, window);
    let dialog = div()
        .id("automation-delete-question")
        .test_support()
        .role(Role::AlertDialog)
        .aria_label(question.clone())
        .aria_description(body.clone())
        .occlude()
        .w(sp(440.))
        .max_w_full()
        .p(sp(24.))
        .bg(color(palette.panel))
        .border_1()
        .border_color(color(palette.control_line))
        .rounded(px(shape::CARD_RADIUS))
        .shadow_lg()
        .child(
            div()
                .flex()
                .flex_col()
                .gap(sp(14.))
                .child(
                    div()
                        .id("automation-delete-title")
                        .test_support()
                        .role(Role::Heading)
                        .aria_level(2)
                        .aria_label(question.clone())
                        .font_weight(FontWeight::BOLD)
                        .text_size(sp(18.))
                        .line_height(sp(26.))
                        .text_color(color(palette.text))
                        .child(question),
                )
                .child(
                    div()
                        .text_size(sp(14.))
                        .line_height(sp(21.))
                        .text_color(color(palette.secondary))
                        .child(parts::said("automation-delete-body", body)),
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
                                "automation-delete-cancel",
                                look.tr("cancel"),
                                Kind::Secondary,
                                true,
                                look,
                            )
                            .track_focus(&asking.cancel)
                            .on_click(cx.listener(
                                |page, _, window, cx| {
                                    page.keep_the_automation(window, cx);
                                },
                            )),
                        )
                        .child(
                            parts::button(
                                "automation-delete-confirm",
                                look.tr("automation-delete-confirm"),
                                Kind::Danger,
                                true,
                                look,
                            )
                            .on_click(cx.listener(
                                |page, _, window, cx| {
                                    page.delete_the_automation(window, cx);
                                },
                            )),
                        ),
                )
                .focus_trap("automation-delete-answers", &asking.focus),
        );
    Some(
        div()
            .id("automation-delete-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(frame::SIDE * 2.))
            .bg(arrival.veil("automation-delete-question", &palette, window))
            .child(arrival.lands(dialog))
            .into_any_element(),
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
        look,
        window,
    ))
}
