//! The settings as a window over the screen shown, driven in process: how
//! they open and close and where focus goes, their sections and their
//! search, the row of updates, and what About and its acknowledgments hand
//! to the person's browser.

#![cfg(feature = "testing")]

use crate::common::{App, disabled, focused, open};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, Role,
    ScrollDelta, TestAppContext, point, px, size,
};
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::state::flow::{Screen, Update};
use snob_desktop::state::updates::Looked;

async fn at_home(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app
}

async fn at_the_settings(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = at_home(cx, backend).await;
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    app
}

fn me() -> Scripted {
    Scripted::with(vec![account(42, "me", true)])
}

fn shown(app: &App, cx: &mut TestAppContext, id: &'static str) -> bool {
    app.in_window(cx, |window, _| {
        window.try_find(id).is_some_and(|found| found.visible())
    })
}

/// The acknowledgments, a page of About's.
fn to_the_thanks(app: &App, cx: &mut TestAppContext) {
    app.click(cx, "settings-category-about");
    app.click(cx, "settings-thanks-open");
}

fn open_now(app: &App, cx: &mut TestAppContext) -> bool {
    cx.read(|cx| app.shell.read(cx).settings_open())
}

/// The category marked, by its id.
fn marked(app: &App, cx: &mut TestAppContext) -> Vec<&'static str> {
    app.in_window(cx, |window, _| {
        [
            "settings-category-app",
            "settings-category-mcp",
            "settings-category-diagnostics",
            "settings-category-storage",
            "settings-category-about",
        ]
        .into_iter()
        .filter(|id| window.try_find(*id).and_then(|found| found.selected()) == Some(true))
        .collect()
    })
}

#[gpui_kit::test]
async fn the_settings_open_over_the_screen_and_close_back_to_what_opened_them(
    cx: &mut TestAppContext,
) {
    let app = at_home(cx, me()).await;
    app.click(cx, "account");
    app.click(cx, "menu-settings");
    app.until_settings(cx).await;
    assert_eq!(
        cx.read(|cx| app.shell.read(cx).shown().clone()),
        Screen::Home,
        "the screen under them is not left"
    );
    app.in_window(cx, |window, _| {
        let dialog = window.find("settings");
        assert_eq!(dialog.role(), Some(Role::Dialog));
        assert_eq!(dialog.label(), Some("Settings"));
        let title = window.find("settings-app");
        assert_eq!(title.role(), Some(Role::Heading));
        assert_eq!(title.label(), Some("General"));
        assert_eq!(title.focused(), Some(true), "focus starts on the title");
        assert!(window.try_find("menu").is_none(), "the menu is gone");
    });

    app.press(cx, "escape");
    assert!(!open_now(&app, cx));
    assert!(focused(&app, cx, "account"), "back on what opened them");

    // The X closes them, and focus is back where it was.
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    assert_eq!(app.label_of(cx, "settings-close"), "Close settings");
    app.click(cx, "settings-close");
    assert!(!open_now(&app, cx));

    // And a press outside them.
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    app.in_window(cx, |window, cx| {
        let card = window.find("settings").bounds();
        let at = point(card.origin.x / 2.0, card.origin.y + card.size.height / 2.0);
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        );
    });
    assert!(!open_now(&app, cx));
    assert_eq!(
        cx.read(|cx| app.shell.read(cx).shown().clone()),
        Screen::Home
    );
}

/// The screen that comes in drops the settings over the one that goes:
/// they do not open while it goes, to vanish a moment later.
#[gpui_kit::test]
async fn the_settings_do_not_open_over_a_screen_on_its_way_out(cx: &mut TestAppContext) {
    let app = at_home(cx, me()).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    assert_eq!(
        cx.read(|cx| app.shell.read(cx).shown().clone()),
        Screen::Home,
        "on its way out"
    );
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    assert!(!open_now(&app, cx));
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
}

#[gpui_kit::test]
async fn tab_stays_inside_the_settings_and_nothing_opens_over_them(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, me()).await;
    for _ in 0..60 {
        app.press(cx, "tab");
        app.in_window(cx, |window, _| {
            for outside in ["rail-home", "account", "band-back"] {
                assert_ne!(
                    window.try_find(outside).and_then(|found| found.focused()),
                    Some(true),
                    "focus left the settings for {outside}"
                );
            }
        });
    }
    // Neither the palette nor the settings a second time.
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    assert!(!shown(&app, cx, "palette"));
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    assert!(open_now(&app, cx));
    assert_eq!(
        app.backend
            .asked()
            .iter()
            .filter(|asked| **asked == Asked::Storage)
            .count(),
        1,
        "opened once"
    );
}

#[gpui_kit::test]
async fn one_section_is_shown_and_its_category_is_the_one_marked(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, me()).await;
    app.in_window(cx, |window, _| {
        let column = window.find("settings-categories");
        assert_eq!(column.role(), Some(Role::Navigation));
        assert_eq!(column.label(), Some("Settings sections"));
        let names: Vec<_> = [
            "settings-category-app",
            "settings-category-mcp",
            "settings-category-diagnostics",
            "settings-category-storage",
            "settings-category-about",
        ]
        .into_iter()
        .map(|id| {
            let found = window.find(id);
            assert_eq!(found.role(), Some(Role::Button), "{id}");
            assert!(found.bounds().size.height >= px(24.), "{id}");
            found.label().unwrap_or_default().to_string()
        })
        .collect();
        assert_eq!(
            names,
            [
                "General",
                "Agents (MCP)",
                "Diagnostic data",
                "Storage",
                "About",
            ]
        );
        for group in [
            "settings-group-appearance",
            "settings-group-background",
            "settings-group-updates",
        ] {
            assert_eq!(window.find(group).role(), Some(Role::Heading), "{group}");
        }
        for elsewhere in ["settings-mcp", "settings-storage", "settings-about"] {
            assert!(window.try_find(elsewhere).is_none(), "{elsewhere}");
        }
        // The search over the sections, at the left of the rows.
        let search = window.find("settings-search").bounds();
        let first = window.find("settings-category-app").bounds();
        let rows = window.find("settings-list").bounds();
        assert!(
            search.bottom() <= first.top(),
            "the search over the sections"
        );
        assert!(search.right() <= rows.left(), "and beside the rows");
    });
    assert_eq!(marked(&app, cx), ["settings-category-app"]);

    app.click(cx, "settings-category-about");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-about").label(), Some("About"));
        assert!(window.try_find("settings-app").is_none());
        assert_eq!(window.find("settings-about-name").label(), Some("snob"));
        assert_eq!(
            window.find("settings-about-version-value").label(),
            Some("1.4.2")
        );
        assert_eq!(
            window.find("settings-about-license-value").label(),
            Some("MIT License")
        );
        assert_eq!(
            window.find("settings-developer").label(),
            Some("Developed by Dennis")
        );
        let picture = window.find("settings-developer-picture");
        assert_eq!(picture.role(), Some(Role::Image));
        assert_eq!(picture.label(), Some("Picture of Dennis"));
    });
    assert_eq!(marked(&app, cx), ["settings-category-about"]);
}

#[gpui_kit::test]
async fn about_and_thanks_hand_their_addresses_to_the_browser(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, me()).await;
    app.click(cx, "settings-category-about");
    assert_eq!(app.label_of(cx, "settings-about-repo"), "snob on GitHub");
    assert_eq!(
        app.label_of(cx, "settings-developer-profile"),
        "Dennis on GitHub"
    );
    app.click(cx, "settings-about-repo");
    app.click(cx, "settings-developer-profile");

    // The acknowledgments are a page of About's, with the way back.
    app.click(cx, "settings-thanks-open");
    assert_eq!(app.label_of(cx, "settings-back"), "Back to About");
    assert_eq!(marked(&app, cx), ["settings-category-about"]);
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("settings-thanks").label(),
            Some("Acknowledgments")
        );
        assert_eq!(
            window.find("settings-credit-ffmpeg").label(),
            Some("FFmpeg")
        );
        assert_eq!(
            window.find("settings-credit-ffmpeg-license").label(),
            Some("GNU LGPL 2.1")
        );
        assert_eq!(
            window.find("settings-credit-ffmpeg-open").label(),
            Some("Open the page of FFmpeg")
        );
        assert_eq!(
            window.find("settings-credit-sqlite-license").label(),
            Some("Public domain")
        );
        assert_eq!(
            window.find("settings-credits").label(),
            Some("Every credit and license")
        );
    });
    app.click(cx, "settings-credit-ffmpeg-open");
    app.in_window(cx, |window, cx| {
        window.scroll(
            "settings-list",
            ScrollDelta::Pixels(point(px(0.), px(-4000.))),
            cx,
        );
    });
    app.click(cx, "settings-credits-open");
    assert_eq!(
        app.system.links(),
        [
            "https://github.com/dennisgr7/snob",
            "https://github.com/dennisgr7",
            "https://ffmpeg.org/",
            "https://github.com/dennisgr7/snob/blob/main/CREDITS.md",
        ]
    );

    // Back, by its button or by Escape, to About: the settings stay open.
    app.click(cx, "settings-back");
    assert!(shown(&app, cx, "settings-about"));
    app.click(cx, "settings-thanks-open");
    app.press(cx, "escape");
    assert!(shown(&app, cx, "settings-about"));
    assert!(open_now(&app, cx));
}

#[gpui_kit::test]
async fn focus_goes_into_the_acknowledgments_and_back_to_the_row_that_opened_them(
    cx: &mut TestAppContext,
) {
    let app = at_the_settings(cx, me()).await;
    to_the_thanks(&app, cx);
    assert!(focused(&app, cx, "settings-back"), "on the way back");
    app.click(cx, "settings-back");
    assert!(
        focused(&app, cx, "settings-thanks-open"),
        "on what opened them"
    );
    app.click(cx, "settings-thanks-open");
    app.press(cx, "escape");
    assert!(focused(&app, cx, "settings-thanks-open"), "by Escape too");
}

#[gpui_kit::test]
async fn a_search_lists_what_it_found_in_every_section_and_a_category_shows_one_whole(
    cx: &mut TestAppContext,
) {
    let app = at_the_settings(cx, me()).await;
    to_the_thanks(&app, cx);
    app.click(cx, "settings-search");
    app.in_window(cx, |window, cx| window.input("version", cx));
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-results").label(), Some("Results"));
        // The row of updates and the app's own, whatever section was shown.
        assert_eq!(window.find("settings-app").label(), Some("General"));
        assert_eq!(window.find("settings-about").label(), Some("About"));
        assert!(window.try_find("settings-update").is_some());
        assert!(window.try_find("settings-about-version").is_some());
        assert!(window.try_find("settings-theme").is_none());
        assert!(window.try_find("settings-category-storage").is_none());
    });
    assert!(marked(&app, cx).is_empty(), "no one section is shown");

    // A category shows its section whole, and the search is cleared.
    app.click(cx, "settings-category-app");
    app.in_window(cx, |window, _| {
        assert!(window.try_find("settings-results").is_none());
        assert!(window.try_find("settings-theme").is_some());
        assert!(window.try_find("settings-category-storage").is_some());
    });
    assert_eq!(marked(&app, cx), ["settings-category-app"]);

    // What is found in one section alone marks that section.
    app.click(cx, "settings-search");
    app.in_window(cx, |window, cx| window.input("dark", cx));
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("settings-app").label(), Some("General"));
        assert_eq!(window.find("settings-results").label(), Some("Results"));
        assert!(window.try_find("settings-theme").is_some());
        assert!(window.try_find("settings-language").is_none());
        assert!(window.try_find("settings-category-mcp").is_none());
    });
    assert_eq!(marked(&app, cx), ["settings-category-app"]);
}

#[gpui_kit::test]
async fn the_sections_are_a_row_of_drawings_where_two_panes_do_not_fit(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, me()).await;
    cx.simulate_window_resize(app.window, size(px(1100.), px(760.)));
    app.in_window(cx, |window, _| {
        let category = window.find("settings-category-app").bounds();
        assert!(category.size.width > px(100.), "named: {category:?}");
        let card = window.find("settings").bounds();
        assert_eq!(card.size, size(px(880.), px(640.)));
    });

    // The smallest window still holds both panes.
    cx.simulate_window_resize(app.window, size(px(800.), px(600.)));
    app.in_window(cx, |window, _| {
        let search = window.find("settings-search").bounds();
        let rows = window.find("settings-list").bounds();
        assert!(search.right() <= rows.left(), "two panes at 800 by 600");
        let card = window.find("settings").bounds();
        let window = window.viewport_size();
        assert!(card.right() <= window.width && card.bottom() <= window.height);
    });

    cx.simulate_window_resize(app.window, size(px(640.), px(480.)));
    app.in_window(cx, |window, _| {
        let search = window.find("settings-search").bounds();
        let first = window.find("settings-category-app").bounds();
        let second = window.find("settings-category-mcp").bounds();
        let rows = window.find("settings-list").bounds();
        assert!(
            search.bottom() <= first.top(),
            "the search over the sections"
        );
        assert_eq!(first.top(), second.top(), "side by side");
        assert!(first.bottom() <= rows.top(), "over the rows");
        assert!(first.size.width >= px(24.) && first.size.height >= px(24.));
        assert_eq!(
            window.find("settings-category-app").label(),
            Some("General")
        );
        assert!(window.try_find("settings-close").is_some());
    });
}

#[gpui_kit::test]
async fn a_section_scrolled_keeps_its_title_over_what_scrolls(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, me()).await;
    cx.simulate_window_resize(app.window, size(px(800.), px(600.)));
    to_the_thanks(&app, cx);
    assert!(!shown(&app, cx, "settings-title-small"));
    app.in_window(cx, |window, cx| {
        window.scroll(
            "settings-list",
            ScrollDelta::Pixels(point(px(0.), px(-200.))),
            cx,
        );
    });
    app.until(cx, |window, _| {
        window.try_find("settings-title-small").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        let small = window.find("settings-title-small").bounds();
        let rows = window.find("settings-list").bounds();
        let middle = small.origin.x + small.size.width / 2.0;
        let x = window.find("settings-close").bounds();
        assert!(small.top() >= rows.top() && small.bottom() <= x.bottom() + px(12.));
        assert!(middle > rows.left() && middle < rows.right());
    });

    // Another section starts at its top.
    app.click(cx, "settings-category-app");
    assert!(!shown(&app, cx, "settings-title-small"));
}

#[gpui_kit::test]
async fn a_section_all_in_sight_shows_no_title_when_the_wheel_turns(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, me()).await;
    cx.simulate_window_resize(app.window, size(px(1200.), px(1000.)));
    app.click(cx, "settings-category-app");
    // Looked at in the frame the turn is drawn in: nothing may draw the
    // next, and the strip would stay.
    let small = app.in_window(cx, |window, cx| {
        window.scroll(
            "settings-list",
            ScrollDelta::Pixels(point(px(0.), px(-200.))),
            cx,
        );
        window.try_find("settings-title-small").is_some()
    });
    assert!(!small);
}

#[gpui_kit::test]
async fn the_bar_beside_a_long_section_is_dragged_to_its_end(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, me()).await;
    cx.simulate_window_resize(app.window, size(px(800.), px(600.)));
    to_the_thanks(&app, cx);
    assert!(!shown(&app, cx, "settings-credits-open"), "under the fold");
    let (x, top, bottom) = app.in_window(cx, |window, _| {
        // The bar is at the rows' right edge, from under the strip the X
        // is in down to their end.
        let rows = window.find("settings-list").bounds();
        (
            rows.right() - px(9.),
            rows.top() + px(52. + 12.),
            rows.bottom() - px(12.),
        )
    });
    let send = |cx: &mut TestAppContext, event: PlatformInput| {
        app.in_window(cx, |window, cx| {
            window.dispatch_event(event, cx);
        });
    };
    send(
        cx,
        PlatformInput::MouseMove(MouseMoveEvent {
            position: point(x, top),
            pressed_button: None,
            modifiers: Modifiers::default(),
        }),
    );
    send(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Left,
            position: point(x, top),
            modifiers: Modifiers::default(),
            click_count: 1,
            first_mouse: false,
        }),
    );
    send(
        cx,
        PlatformInput::MouseMove(MouseMoveEvent {
            position: point(x, bottom),
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        }),
    );
    send(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Left,
            position: point(x, bottom),
            modifiers: Modifiers::default(),
            click_count: 1,
        }),
    );
    app.until(cx, |window, _| {
        window
            .try_find("settings-credits-open")
            .is_some_and(|found| found.visible())
    })
    .await;
    assert!(shown(&app, cx, "settings-title-small"));
}

#[gpui_kit::test]
async fn the_row_of_updates_says_what_a_check_answered(cx: &mut TestAppContext) {
    let backend = me();
    let app = at_the_settings(cx, backend.clone()).await;
    assert_eq!(app.label_of(cx, "settings-update-label"), "Version 1.4.2");
    assert_eq!(app.label_of(cx, "settings-update"), "Check for updates");
    assert!(
        !shown(&app, cx, "settings-update-label-note"),
        "nobody asked"
    );

    app.click(cx, "settings-update");
    app.until(cx, |window, _| {
        window
            .try_find("settings-update-label-note")
            .is_some_and(|note| note.label() == Some("You're up to date."))
    })
    .await;
    assert!(backend.asked().contains(&Asked::LookForUpdate));
    assert_eq!(app.label_of(cx, "announcements"), "You're up to date.");
    assert!(!disabled(&app, cx, "settings-update"));

    backend.script(|script| {
        script.looked(Looked::Unreached);
    });
    app.click(cx, "settings-update");
    app.until(cx, |window, _| {
        window
            .find("settings-update-label-note")
            .label()
            .is_some_and(|note| note.starts_with("Could not check."))
    })
    .await;

    // A copy that asks for no update offers nothing to press.
    backend.script(|script| {
        script.looked(Looked::Off);
    });
    app.click(cx, "settings-update");
    app.until(cx, |window, _| {
        window.find("settings-update-label-note").label()
            == Some("This copy does not update itself.")
    })
    .await;
    assert!(disabled(&app, cx, "settings-update"));
}

#[gpui_kit::test]
async fn a_version_found_is_fetched_and_the_button_starts_the_app_again(cx: &mut TestAppContext) {
    let backend = me();
    let app = at_the_settings(cx, backend.clone()).await;
    backend.script(|script| {
        script
            .looked(Looked::Ready)
            .fetch(vec![Some(40), Some(100)], true);
    });
    app.click(cx, "settings-update");
    app.until(cx, |window, _| {
        window.find("settings-update").label() == Some("Restart to update")
    })
    .await;
    assert!(backend.asked().contains(&Asked::FetchUpdate));
    assert!(
        app.label_of(cx, "settings-update-label-note")
            .starts_with("The new version is ready.")
    );
    assert_eq!(app.system.restarts(), 0);
    app.click(cx, "settings-update");
    assert_eq!(app.system.restarts(), 1);
}

#[gpui_kit::test]
async fn a_version_that_could_not_be_fetched_offers_to_download_it_again(cx: &mut TestAppContext) {
    let backend = me();
    let app = at_the_settings(cx, backend.clone()).await;
    backend.script(|script| {
        script.looked(Looked::Ready).fetch(Vec::new(), false);
    });
    app.click(cx, "settings-update");
    app.until(cx, |window, _| {
        window.find("settings-update").label() == Some("Download and install")
    })
    .await;
    assert_eq!(
        app.label_of(cx, "settings-update-label-note"),
        "The new version could not be downloaded."
    );

    backend.script(|script| {
        script.fetch(Vec::new(), true);
    });
    app.click(cx, "settings-update");
    app.until(cx, |window, _| {
        window.find("settings-update").label() == Some("Restart to update")
    })
    .await;
}

#[gpui_kit::test]
async fn a_copy_a_package_manager_owns_is_never_offered_an_install(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.update(Update::ByItsManager);
    });
    let app = at_the_settings(cx, backend.clone()).await;
    cx.run_until_parked();
    assert_eq!(
        app.label_of(cx, "settings-update-label-note"),
        "A newer version is out."
    );
    assert_eq!(app.label_of(cx, "settings-update"), "Check for updates");
    app.click(cx, "settings-update");
    cx.run_until_parked();
    assert_eq!(app.label_of(cx, "settings-update"), "Check for updates");
    assert!(!backend.asked().contains(&Asked::FetchUpdate));
    assert_eq!(app.system.restarts(), 0);
}

#[gpui_kit::test]
async fn a_version_found_at_the_start_that_waits_for_a_press_is_offered_for_download(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.update(Update::OnAsk).fetch(vec![Some(100)], true);
    });
    let app = at_the_settings(cx, backend.clone()).await;
    cx.run_until_parked();
    assert_eq!(
        app.label_of(cx, "settings-update-label-note"),
        "A newer version is out."
    );
    assert_eq!(app.label_of(cx, "settings-update"), "Download and install");
    assert!(
        !backend.asked().contains(&Asked::FetchUpdate),
        "nothing fetched before the press"
    );
    app.click(cx, "settings-update");
    app.until(cx, |window, _| {
        window.find("settings-update").label() == Some("Restart to update")
    })
    .await;
    assert!(backend.asked().contains(&Asked::FetchUpdate));
    assert_eq!(app.system.restarts(), 0);
}

#[gpui_kit::test]
async fn what_the_settings_ask_opens_over_them_and_escape_closes_it_first(cx: &mut TestAppContext) {
    let app = at_the_settings(cx, me()).await;
    app.click(cx, "settings-category-diagnostics");
    cx.run_until_parked();
    app.click(cx, "settings-diagnostics-see");
    app.until(cx, |window, _| window.try_find("recorded").is_some())
        .await;
    assert!(open_now(&app, cx), "still open under their dialog");

    app.press(cx, "escape");
    assert!(!shown(&app, cx, "recorded"));
    assert!(open_now(&app, cx), "the dialog first");
    assert!(
        focused(&app, cx, "settings-diagnostics-see"),
        "focus back inside the settings"
    );
    app.press(cx, "escape");
    assert!(!open_now(&app, cx));
}
