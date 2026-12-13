//! The clients allowed over OAuth in the agents' section, and the
//! notification of one asking: a request is allowed only with the code its
//! page shows, typed; a click on the notification shows it and allows
//! nothing.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use crate::common::{App, SELECT_ALL, open};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use snob_core::doc::mcp::AgentKind;
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::state::flow::Screen;
use snob_desktop::system::{Event, Notice};

const ASKING: &str = "9b1d3e5f7a2c";

fn asking_and_allowed() -> Scripted {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script
            .mcp_client_asking(ASKING, AgentKind::Grok, "grok.com", "ABCD-EFGH")
            .mcp_grant("g1", AgentKind::Claude, "claude.ai");
    });
    backend
}

async fn at_the_clients(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_screen(cx, |screen| *screen == Screen::Settings)
        .await;
    app.click(cx, "settings-search");
    app.in_window(cx, |window, cx| window.input("oauth", cx));
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-asking-0").is_some()
    })
    .await;
    app
}

fn label(app: &App, cx: &mut TestAppContext, id: &'static str) -> String {
    app.label_of(cx, id)
}

#[gpui_kit::test]
async fn a_client_asking_is_allowed_only_with_the_code_its_page_shows(cx: &mut TestAppContext) {
    let backend = asking_and_allowed();
    let app = at_the_clients(cx, backend.clone()).await;
    assert_eq!(
        label(&app, cx, "settings-mcp-asking-0"),
        "Grok asks for access"
    );
    assert_eq!(
        label(&app, cx, "settings-mcp-asking-0-note"),
        "Its code goes to grok.com."
    );
    assert_eq!(label(&app, cx, "settings-mcp-grant-0"), "Claude");

    app.click(cx, "settings-mcp-allow-0");
    app.until(cx, |window, _| {
        window.try_find("mcp-allow-question").is_some()
    })
    .await;
    // Another request's code, or a guess, allows nothing.
    app.in_window(cx, |window, cx| window.input("WXYZ-WXYZ", cx));
    app.click(cx, "mcp-allow-confirm");
    app.until(cx, |window, _| window.try_find("mcp-allow-wrong").is_some())
        .await;
    assert!(
        backend
            .asked()
            .contains(&Asked::AllowMcpClient(ASKING.into()))
    );
    assert_eq!(
        label(&app, cx, "settings-mcp-asking-0"),
        "Grok asks for access"
    );

    // Its own code, typed as the page shows it or not, allows it.
    app.click(cx, "mcp-allow-code");
    app.press(cx, SELECT_ALL);
    app.in_window(cx, |window, cx| window.input("abcdefgh", cx));
    app.click(cx, "mcp-allow-confirm");
    app.until(cx, |window, _| {
        window.try_find("mcp-allow-question").is_none()
    })
    .await;
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-asking-0").is_none()
    })
    .await;
    assert_eq!(
        label(&app, cx, "settings-mcp-grants-label-note"),
        "Grok is allowed."
    );
    assert_eq!(label(&app, cx, "settings-mcp-grant-1"), "Grok");
}

#[gpui_kit::test]
async fn a_request_is_refused_and_grants_revoked_one_or_all(cx: &mut TestAppContext) {
    let backend = asking_and_allowed();
    let app = at_the_clients(cx, backend.clone()).await;
    app.click(cx, "settings-mcp-deny-0");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-asking-0").is_none()
    })
    .await;
    assert!(
        backend
            .asked()
            .contains(&Asked::DenyMcpClient(ASKING.into()))
    );

    app.click(cx, "settings-mcp-revoke-0");
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-grants-none").is_some()
    })
    .await;
    assert!(
        backend
            .asked()
            .contains(&Asked::RevokeMcpGrants(Some("g1".into())))
    );
    assert_eq!(
        label(&app, cx, "settings-mcp-grants-label-note"),
        "Access revoked."
    );
}

#[gpui_kit::test]
async fn a_client_asking_is_a_notification_whose_click_shows_it(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let shown = Rc::new(RefCell::new(Some((app.window, app.shell.downgrade()))));
    let (system, following) = (app.system.clone(), backend.clone());
    cx.update(|cx| {
        snob_desktop::background::follow_clients_asking(
            Rc::new(system),
            Arc::new(following),
            shown,
            cx,
        );
    });
    let read = backend.clone();
    app.until(cx, move |_, _| read.asked().contains(&Asked::McpGrants))
        .await;
    backend.script(|script| {
        script.mcp_client_asking(ASKING, AgentKind::Grok, "grok.com", "ABCD-EFGH");
    });
    let told = app.system.clone();
    app.until(cx, move |_, _| !told.notified().is_empty()).await;
    let notified = app.system.notified();
    assert_eq!(notified.len(), 1);
    assert_eq!(notified[0].about, Notice::ClientAsking);
    assert_eq!(notified[0].title, "Grok wants access to snob");
    // The request read when the file changed, and only then.
    let reads = backend
        .asked()
        .iter()
        .filter(|asked| **asked == Asked::McpGrants)
        .count();
    assert_eq!(reads, 2, "once at the start, once when it asked");

    app.system.say(Event::Opened {
        about: Notice::ClientAsking,
        act: snob_desktop::system::Act::Open,
    });
    app.until_screen(cx, |screen| *screen == Screen::Settings)
        .await;
    app.until(cx, |window, _| {
        window.try_find("settings-mcp-asking-0").is_some()
    })
    .await;
    // Shown, never allowed by the click.
    assert!(
        !backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::AllowMcpClient(_)))
    );
}
