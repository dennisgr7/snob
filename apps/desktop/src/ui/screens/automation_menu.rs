use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, MouseButton, Role, Toggled, Window, div};

use super::automation_dialogs::{item, item_said, labeled, modal};
use super::words::automation_name;
use crate::state::automations::{Runs, card_runs};
use crate::ui::automations::AutomationsPage;
use crate::ui::automations_menu::is_the_persons_own;
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::dialog::{Dialog, paragraph};
use crate::ui::parts::{self, Kind};
use crate::ui::shell::Shell;
use crate::ui::{MenuDown, MenuUp, assets};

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
        over.extend(menu(page, look, window, cx));
        over.extend(question(page, look, window, cx));
        over.extend(rename(page, look, window, cx));
        over
    })
}

fn menu(
    page: &AutomationsPage,
    look: &Look,
    window: &Window,
    cx: &mut Context<AutomationsPage>,
) -> Vec<AnyElement> {
    let palette = look.palette;
    let Some(menu) = &page.card_menu else {
        return Vec::new();
    };
    let Some(automation) = page.automations.iter().find(|one| one.id == menu.id) else {
        return Vec::new();
    };
    let own = is_the_persons_own(&automation.id);
    let runs = !page.running.contains(&automation.id) && automation.problems().is_empty();
    let run_label = look.tr("automation-menu-run");
    let mut items = vec![
        parts::menu_row_of(
            "automation-menu-run",
            run_label.clone(),
            assets::RUN,
            runs,
            look,
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_left()
                .line_height(sp(20.))
                .truncate()
                .child(run_label),
        )
        .track_focus(&menu.first)
        .on_click(cx.listener(|page, _, window, cx| page.run_from_the_menu(window, cx)))
        .into_any_element(),
    ];
    if own && matches!(card_runs(automation), Runs::On(_)) {
        let paused = automation.paused;
        items.push(
            item(
                "automation-menu-pause",
                look.tr(if paused {
                    "automation-menu-resume"
                } else {
                    "automation-menu-pause"
                }),
                if paused { assets::PLAY } else { assets::PAUSE },
                look,
            )
            .on_click(cx.listener(|page, _, window, cx| {
                page.pause_or_resume_from_the_menu(window, cx);
            }))
            .into_any_element(),
        );
    }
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
        .role(Role::MenuItemCheckBox)
        .aria_toggled(if told { Toggled::True } else { Toggled::False })
        .child(parts::switch_track(told, look))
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
    let opening = crate::ui::arrive::menu_since("automation-menu", Some(menu.since), look, window);
    let shown = parts::menu(
        "automation-menu",
        look.tr_with("automation-menu", &[("name", &named)]),
        crate::ui::automations_menu::MENU_WIDTH,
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
    ))
    .relative()
    .top(gpui_kit::px(opening.off()))
    .when(opening.shown() < 1.0, |shown| {
        shown.opacity(opening.shown())
    });
    let placed = parts::menu_at(menu.at, shown);
    vec![backdrop, placed]
}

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
