//! The clients allowed over OAuth and those asking, in the agents' section:
//! each request with the agent it says it is, **the host its code goes
//! to**, and its Allow and Deny; each grant with its Revoke; and the
//! question that allows one, which asks for the code its page shows.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, FocusHandle, SharedString, Window, div};
use snob_core::doc::mcp::{McpGrant, McpGrantAsked};

use super::{line, mcp_unread, sub_line};
use crate::ui::assets;
use crate::ui::look::{Look, sp};
use crate::ui::parts::dialog::{Dialog, paragraph};
use crate::ui::parts::{self, Kind as ButtonKind};
use crate::ui::shell::{ClientsSaid, SettingsPage, Shell};

/// The words a search finds the allowed clients by.
pub(super) const WORDS: [&str; 6] = [
    "settings-mcp-grants",
    "settings-mcp-grants-note",
    "settings-mcp-allow",
    "settings-mcp-deny",
    "settings-mcp-revoke-all",
    "settings-mcp-keywords",
];

/// What the allowed clients' part did, in words.
pub(crate) fn clients_said_words(said: &ClientsSaid, look: &Look) -> String {
    match said {
        ClientsSaid::Allowed(agent) => {
            look.tr_with("settings-mcp-client-allowed", &[("agent", agent.as_str())])
        }
        ClientsSaid::Denied => look.tr("settings-mcp-client-denied"),
        ClientsSaid::Revoked => look.tr("settings-mcp-grant-revoked"),
        ClientsSaid::NotChanged => look.tr("settings-mcp-grants-not-changed"),
    }
}

/// The allowed clients' row.
pub(super) fn row(
    page_entity: &Entity<SettingsPage>,
    first: bool,
    look: &Look,
    cx: &App,
) -> AnyElement {
    let page = page_entity.read(cx);
    let Some(grants) = page.grants.clone() else {
        return mcp_unread(true, first, look);
    };
    let Some(grants) = grants else {
        return mcp_unread(false, first, look);
    };
    let note = match &page.clients_said {
        Some(said) => clients_said_words(said, look),
        None => look.tr("settings-mcp-grants-note"),
    };
    let revoke_all = page_entity.clone();
    let mut group = div().flex().flex_col().child(
        line(
            "settings-mcp-grants-label",
            look.tr("settings-mcp-grants"),
            Some(note),
            first,
            look,
        )
        .child(
            parts::small_danger_button(
                "settings-mcp-revoke-all",
                look.tr("settings-mcp-revoke-all"),
                !grants.grants.is_empty(),
                look,
            )
            .on_click(move |_, _, cx| {
                revoke_all.update(cx, |page, cx| page.revoke_grants(None, cx));
            }),
        ),
    );
    for (at, asked) in grants.asking.iter().enumerate() {
        group = group.child(asking(at, asked, page_entity, look));
    }
    for (at, grant) in grants.grants.iter().enumerate() {
        group = group.child(granted(at, grant, page_entity, look));
    }
    if grants.asking.is_empty() && grants.grants.is_empty() {
        group = group.child(sub_line(
            "settings-mcp-grants-none",
            look.tr("settings-mcp-grants-none"),
            None,
            look,
        ));
    }
    group.into_any_element()
}

/// Where a request's code goes, in words: a host on this computer said to
/// be one any program on it may be listening at.
fn sends_to_words(asked: &McpGrantAsked, look: &Look) -> String {
    let host = [("host", asked.sends_to.as_str())];
    if asked.loopback {
        look.tr_with("settings-mcp-asking-loopback", &host)
    } else {
        look.tr_with("settings-mcp-asking-sends-to", &host)
    }
}

fn asking(
    at: usize,
    asked: &McpGrantAsked,
    page_entity: &Entity<SettingsPage>,
    look: &Look,
) -> impl IntoElement {
    let agent = [("agent", asked.agent.as_str())];
    let note = if asked.approved {
        look.tr("settings-mcp-asking-approved")
    } else {
        sends_to_words(asked, look)
    };
    let line = sub_line(
        &format!("settings-mcp-asking-{at}"),
        look.tr_with("settings-mcp-asking", &agent),
        Some(note),
        look,
    );
    if asked.approved {
        return line;
    }
    let (allow, deny) = (page_entity.clone(), page_entity.clone());
    let (allow_id, deny_id) = (asked.id.clone(), asked.id.clone());
    line.child(
        div()
            .flex()
            .gap(sp(8.))
            .child(
                parts::small_button(
                    SharedString::from(format!("settings-mcp-allow-{at}")),
                    look.tr("settings-mcp-allow"),
                    true,
                    look,
                )
                .accessibility_label(look.tr_with("settings-mcp-allow-named", &agent))
                .on_click(move |_, window, cx| {
                    allow.update(cx, |page, cx| page.ask_to_allow(&allow_id, window, cx));
                }),
            )
            .child(
                parts::small_danger_button(
                    SharedString::from(format!("settings-mcp-deny-{at}")),
                    look.tr("settings-mcp-deny"),
                    true,
                    look,
                )
                .accessibility_label(look.tr_with("settings-mcp-deny-named", &agent))
                .on_click(move |_, _, cx| {
                    let id = deny_id.clone();
                    deny.update(cx, |page, cx| page.deny_client(id, cx));
                }),
            ),
    )
}

fn granted(
    at: usize,
    grant: &McpGrant,
    page_entity: &Entity<SettingsPage>,
    look: &Look,
) -> impl IntoElement {
    let agent = [("agent", grant.agent.as_str())];
    let revoke = page_entity.clone();
    let id = grant.id.clone();
    sub_line(
        &format!("settings-mcp-grant-{at}"),
        look.tr_with("settings-mcp-grant", &agent),
        Some(look.tr_with(
            "settings-mcp-grant-note",
            &[("host", grant.sends_to.as_str())],
        )),
        look,
    )
    .child(
        parts::small_danger_button(
            SharedString::from(format!("settings-mcp-revoke-{at}")),
            look.tr("settings-mcp-revoke"),
            true,
            look,
        )
        .accessibility_label(look.tr_with("settings-mcp-revoke-named", &agent))
        .on_click(move |_, _, cx| {
            let id = id.clone();
            revoke.update(cx, |page, cx| page.revoke_grants(Some(id), cx));
        }),
    )
}

/// The question that allows a client: who asks, where its code goes, and
/// the code its page shows, typed.
pub fn allow_question(shell: &Shell, look: &Look, window: &Window, cx: &App) -> Option<AnyElement> {
    let page_entity = shell.settings.as_ref()?;
    let question = page_entity.read(cx).allow_question.as_ref()?;
    let asked = &question.asked;
    let agent = [("agent", asked.agent.as_str())];
    let title = look.tr_with("mcp-allow-title", &agent);
    let body = look.tr("mcp-allow-body");
    let trap: FocusHandle = question.focus.clone();
    let (page_cancel, page_confirm, page_close) = (
        page_entity.clone(),
        page_entity.clone(),
        page_entity.clone(),
    );
    let field = look.tr("mcp-allow-code");
    let mut parts_of = vec![
        paragraph("mcp-allow-body", body.clone(), look).into_any_element(),
        paragraph("mcp-allow-sends-to", sends_to_words(asked, look), look).into_any_element(),
    ];
    parts_of.push(
        div()
            .flex()
            .flex_col()
            .gap(sp(6.))
            .child(paragraph("mcp-allow-code-label", field.clone(), look))
            .child(
                Input::new(&question.code)
                    .id("mcp-allow-code")
                    .aria_label(field),
            )
            .into_any_element(),
    );
    if question.wrong {
        parts_of.push(
            paragraph("mcp-allow-wrong", look.tr("mcp-allow-wrong"), look).into_any_element(),
        );
    }
    let answers = [
        parts::button(
            "mcp-allow-cancel",
            look.tr("cancel"),
            ButtonKind::Secondary,
            true,
            look,
        )
        .on_click(move |_, window, cx| {
            page_cancel.update(cx, |page, cx| page.keep_asking(window, cx));
        })
        .into_any_element(),
        parts::button(
            "mcp-allow-confirm",
            look.tr("mcp-allow-confirm"),
            ButtonKind::Primary,
            true,
            look,
        )
        .on_click(move |_, window, cx| {
            page_confirm.update(cx, |page, cx| page.allow_the_client(window, cx));
        })
        .into_any_element(),
    ];
    Some(
        Dialog::new("mcp-allow-question", title, &trap)
            .alert(body)
            .drawing(assets::SETTINGS)
            .body(parts_of)
            .answers(answers)
            .close(None, move |_, window, cx| {
                page_close.update(cx, |page, cx| page.keep_asking(window, cx));
            })
            .render(look, window),
    )
}
