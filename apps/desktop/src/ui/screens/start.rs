use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, Role, div};

use super::{column, handle};
use crate::backend::Account;
use crate::state::flow::{Event, Method, Named};
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::{self, Kind};
use crate::ui::shell::{Phase, Shell};

pub fn render(
    shell: &mut Shell,
    expired: Option<Named>,
    back: bool,
    phase: Phase,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look::now(cx).clone();
    let palette = look.palette;
    let others: Vec<Named> = match &expired {
        Some(gone) => shell
            .accounts()
            .iter()
            .filter(|account| account.named.pk != gone.pk)
            .map(|account| account.named.clone())
            .collect(),
        None => Vec::new(),
    };

    let asked_back = expired.map(|named| {
        let account = shell
            .accounts()
            .iter()
            .find(|account| account.named.pk == named.pk)
            .cloned()
            .unwrap_or(Account {
                named: named.clone(),
                full_name: None,
                biography: None,
                picture: None,
                picture_kept_at: None,
                active: false,
            });
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(sp(10.))
            .child(
                div()
                    .id("expired-photo")
                    .test_support()
                    .role(Role::Image)
                    .aria_label(parts::photo_label(&account, &look))
                    .child(parts::avatar(
                        &account,
                        72.,
                        &look,
                        parts::shown_of(shell.pictures_shown(), &account),
                    )),
            )
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(sp(16.))
                    .text_color(color(palette.text))
                    .child(parts::said("expired-account", handle(&named))),
            )
            .child(parts::paragraph(
                "expired-why",
                look.tr("start-expired"),
                &look,
            ))
    });

    let choice = |id: &'static str, kind: Kind| {
        parts::button(id, look.tr(id), kind, true, &look).min_w(sp(320.))
    };

    column(phase)
        .children(asked_back)
        .child(parts::title(&shell.title, look.tr("start-title"), &look))
        .children(
            shell
                .notice
                .clone()
                .map(|notice| parts::paragraph("notice", notice, &look)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(sp(12.))
                .pt(sp(8.))
                .child(choice("start-browser", Kind::Primary).on_click(cx.listener(
                    |shell, _, window, cx| {
                        shell.chose(Method::Browser, window, cx);
                    },
                )))
                .child(choice("start-paste", Kind::Secondary).on_click(cx.listener(
                    |shell, _, window, cx| {
                        shell.chose(Method::Paste, window, cx);
                    },
                )))
                .when(back, |buttons| {
                    buttons.child(choice("back", Kind::Secondary).on_click(cx.listener(
                        |shell, _, window, cx| {
                            shell.happened(Event::Back, window, cx);
                        },
                    )))
                })
                .children(others.into_iter().enumerate().map(|(at, other)| {
                    let pk = other.pk;
                    let label = look.tr_with("start-use-account", &[("account", &handle(&other))]);
                    parts::button(
                        ("start-use-account", at),
                        label,
                        Kind::Secondary,
                        true,
                        &look,
                    )
                    .min_w(sp(320.))
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.switch_to(pk, window, cx);
                    }))
                })),
        )
        .into_any_element()
}
