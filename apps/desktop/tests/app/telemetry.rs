//! What the app records of its own use, driven in process on the scripted
//! backend, which keeps what it is handed: the screens entered, the steps of
//! the flow, the controls pressed and how, the window and what it is shown
//! on. **Never a name**: an account's username is nowhere in it.

#![cfg(feature = "testing")]

use crate::common::{App, open};
use gpui_kit::TestAppContext;
use snob_core::telemetry::{AppAction, Event, FlowEvent, How, Screen as Recorded, WindowEvent};
use snob_desktop::backend::scripted::{Scripted, account};
use snob_desktop::state::flow::Screen;

async fn at_home(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app
}

fn me() -> Scripted {
    Scripted::with(vec![account(42, "me", true)])
}

/// The controls recorded so far, with how each was reached.
fn actions(backend: &Scripted) -> Vec<(AppAction, How)> {
    backend
        .recorded()
        .into_iter()
        .filter_map(|event| match event {
            Event::Action { action, how } => Some((action, how)),
            _ => None,
        })
        .collect()
}

fn screens(backend: &Scripted) -> Vec<Recorded> {
    backend
        .recorded()
        .into_iter()
        .filter_map(|event| match event {
            Event::Screen { screen } => Some(screen),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
async fn entering_a_screen_and_pressing_a_control_are_recorded(cx: &mut TestAppContext) {
    let app = at_home(cx, me()).await;
    let recorded = app.backend.recorded();
    assert!(
        recorded.contains(&Event::Window {
            what: WindowEvent::Opened
        }),
        "{recorded:?}"
    );
    assert!(
        recorded
            .iter()
            .any(|event| matches!(event, Event::Display { count, .. } if *count >= 1)),
        "{recorded:?}"
    );
    assert!(recorded.contains(&Event::Flow {
        event: FlowEvent::Loaded
    }));
    assert_eq!(screens(&app.backend).last(), Some(&Recorded::Home));

    app.click(cx, "account");
    assert_eq!(
        actions(&app.backend).last(),
        Some(&(AppAction::OpenAccountMenu, How::Click))
    );
    assert_eq!(screens(&app.backend).last(), Some(&Recorded::AccountMenu));
    app.click(cx, "menu-settings");
    app.until_screen(cx, |screen| *screen == Screen::Settings)
        .await;
    assert_eq!(
        actions(&app.backend).last(),
        Some(&(AppAction::OpenSettings, How::Menu)),
        "an item of the menu is the menu's"
    );
    assert_eq!(screens(&app.backend).last(), Some(&Recorded::Settings));

    app.press(cx, "alt-left");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert_eq!(
        actions(&app.backend).last(),
        Some(&(AppAction::Back, How::Key))
    );
    let said = format!("{:?}", app.backend.recorded());
    assert!(!said.contains("\"me\""), "{said}");
}
