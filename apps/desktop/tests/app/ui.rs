#![cfg(feature = "testing")]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use crate::common::{self, App, disabled, open, open_with};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Role, TestAppContext, Window, px, size};
use snob_desktop::backend::SignIn;
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::state::flow::{Method, Screen, Update, Updating};
use snob_desktop::state::profile::Side;
use snob_desktop::state::status::Status;
use snob_desktop::system::{Event, Settings};
use snob_desktop::theme::tokens::frame::{RAIL, SIDE};
use snob_desktop::theme::tokens::{Palette, Scheme};
use snob_desktop::ui::look::Look;
use snob_engine::accounts::login::Failure;

fn start() -> impl Fn(&Screen) -> bool {
    |screen| matches!(screen, Screen::Start { .. })
}

#[gpui_kit::test]
async fn the_splash_gives_way_to_the_start_screen_when_nobody_is_signed_in(
    cx: &mut TestAppContext,
) {
    let app = open(cx, Scripted::with(Vec::new()));
    assert_eq!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Splash
    );
    assert_eq!(app.label_of(cx, "splash-brand"), "snob.");

    app.until_screen(cx, start()).await;

    assert_eq!(app.title(cx), ("Sign in to use snob".to_string(), true));
    app.in_window(cx, |window, _| {
        for (id, label) in [
            ("start-browser", "Sign in to Instagram"),
            ("start-paste", "Use your session ID (advanced)"),
        ] {
            let button = window.find(id);
            assert_eq!(button.role(), Some(Role::Button));
            assert_eq!(button.label(), Some(label));
            assert!(button.visible());
        }
        assert!(
            window.try_find("back").is_none(),
            "there is nowhere to go back to"
        );
        assert!(window.try_find("account").is_none(), "nobody is signed in");
    });
    let asked: Vec<Asked> = app
        .backend
        .asked()
        .into_iter()
        .filter(|asked| *asked != Asked::RememberWindow)
        .collect();
    assert_eq!(
        asked,
        [
            Asked::Load,
            Asked::CheckForUpdate,
            Asked::NoticeDue,
            Asked::OfferDue
        ]
    );
}

#[cfg(windows)]
#[gpui_kit::test]
async fn a_hidden_window_is_never_minimized_or_maximized_by_its_buttons_however_pressed(
    cx: &mut TestAppContext,
) {
    use snob_desktop::system::simulated::Simulated;
    let system = Simulated::new(Settings::default()).hiding_windows();
    let app = common::open_on(cx, Scripted::with(Vec::new()), system);
    app.until_screen(cx, start()).await;

    app.click(cx, "window-minimize");
    app.click(cx, "window-zoom");

    assert_eq!(app.system.kept_hidden(), ["minimize", "zoom"]);
}

#[gpui_kit::test]
async fn an_account_signed_in_already_goes_straight_home_with_its_picture_in_the_band(
    cx: &mut TestAppContext,
) {
    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;

    assert_eq!(
        app.title(cx),
        ("Nice to see you, Invented".to_string(), true)
    );
    app.in_window(cx, |window, _| {
        let picture = window.find("account-photo");
        assert_eq!(picture.label(), Some("Profile picture of @me"));
        assert!(picture.visible());
    });
}

#[gpui_kit::test]
async fn the_frame_holds_the_panel_on_four_sides_on_the_way_in_and_says_it_is_a_test_build(
    cx: &mut TestAppContext,
) {
    let app = open(cx, Scripted::with(Vec::new()));
    let framed = |window: &mut Window| {
        let band = window.find("band");
        let panel = window.find("panel").bounds();
        assert_eq!(band.role(), Some(Role::Banner));
        assert_eq!(window.find("panel").role(), Some(Role::Main));
        assert_eq!(band.bounds().size.height, px(42.));
        assert_eq!(panel.origin.y, px(42.), "the panel starts under the band");
        let viewport = window.viewport_size();
        assert_eq!(panel.origin.x, px(SIDE));
        assert_eq!(panel.right(), viewport.width - px(SIDE));
        assert_eq!(panel.bottom(), viewport.height - px(SIDE));
        assert!(window.try_find("rail").is_none(), "no sections yet");
        assert_eq!(window.find("brand").label(), Some("snob."));
        assert_eq!(window.find("test-badge").label(), Some("TEST"));
    };
    app.in_window(cx, |window, _| framed(window));
    app.until_screen(cx, start()).await;
    app.in_window(cx, |window, _| framed(window));
}

#[gpui_kit::test]
async fn a_start_already_signed_in_draws_the_frame_open_from_its_first_home_frame(
    cx: &mut TestAppContext,
) {
    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.in_window(cx, |window, _| {
        let panel = window.find("panel").bounds();
        let viewport = window.viewport_size();
        assert_eq!(panel.origin.x, px(RAIL), "the rail at its left");
        assert_eq!(panel.right(), viewport.width, "against the window's right");
        assert_eq!(panel.bottom(), viewport.height, "and its bottom");
        let rail = window.find("rail");
        assert_eq!(rail.role(), Some(Role::Navigation));
        assert_eq!(rail.label(), Some("Sections"));
    });
}
fn panel_left(app: &App, cx: &mut TestAppContext) -> f32 {
    app.in_window(cx, |window, _| {
        f32::from(window.find("panel").bounds().origin.x)
    })
}

#[gpui_kit::test]
async fn the_frame_opens_once_somebody_is_welcomed_and_closes_to_add_an_account(
    cx: &mut TestAppContext,
) {
    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;
    app.click(cx, "start-browser");
    app.until_screen(cx, |screen| matches!(screen, Screen::Welcome(_)))
        .await;
    assert_eq!(panel_left(&app, cx), SIDE, "closed for the welcome");

    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.find("panel").bounds().origin.x == px(RAIL)
    })
    .await;
    app.in_window(cx, |window, _| {
        assert!(window.find("rail-home").visible());
    });

    app.click(cx, "account");
    app.click(cx, "menu-add");
    app.until_screen(cx, start()).await;
    app.until(cx, |window, _| {
        window.find("panel").bounds().origin.x == px(SIDE) && window.try_find("rail").is_none()
    })
    .await;
}

#[gpui_kit::test]
async fn the_brand_stays_in_the_middle_whatever_the_band_says(cx: &mut TestAppContext) {
    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let middle_of_the_brand = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| {
            let brand = window.find("brand").bounds();
            let off = brand.center().x - window.viewport_size().width / 2.;
            (f32::from(off).abs(), brand)
        })
    };
    let (off, _) = middle_of_the_brand(&app, cx);
    assert!(off <= 1.0, "{off} px off the middle with nothing said");

    app.backend.script(|script| {
        script.paused_until(Some(snob_core::Epoch::new(
            snob_core::clock::now().get() + 3600,
        )));
    });
    app.system.say(Event::Woke {
        slept: Duration::from_secs(60),
    });
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        matches!(shell.read(cx).status(), Some(Status::Paused { .. }))
    })
    .await;
    cx.simulate_window_resize(app.window, size(px(800.), px(600.)));

    let (off, brand) = middle_of_the_brand(&app, cx);
    assert!(off <= 1.0, "{off} px off the middle under a long status");
    app.in_window(cx, |window, _| {
        let status = window.find("status").bounds();
        assert!(
            status.right() <= brand.left(),
            "the status ends before the brand begins"
        );
        assert!(status.left() >= px(0.), "and is cut short, not pushed out");
        match window.try_find("window-close") {
            Some(close) => {
                if close.visible() {
                    assert!(window.find("account").bounds().right() <= close.bounds().left());
                }
            }
            None if cfg!(target_os = "macos") => {}
            None => panic!("no close button"),
        }
    });
}

#[gpui_kit::test]
async fn the_status_starts_at_the_left_edge_of_the_band_away_from_the_brand(
    cx: &mut TestAppContext,
) {
    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;
    cx.simulate_window_resize(app.window, size(px(1100.), px(760.)));
    app.system.say(Event::Online(false));
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell.read(cx).status() == Some(&Status::Offline)
    })
    .await;

    app.in_window(cx, |window, _| {
        let band = window.find("band").bounds();
        let status = window.find("status").bounds();
        let brand = window.find("brand").bounds();
        let edge = if cfg!(target_os = "macos") {
            78.
        } else {
            snob_desktop::theme::tokens::frame::SIDE
        };
        let from_the_edge = f32::from(status.left() - band.left());
        assert!(
            (from_the_edge - edge).abs() <= 1.0,
            "the status starts {from_the_edge} px from the band's left edge"
        );
        assert!(
            status.right() + px(100.) < brand.left(),
            "a short status is not drawn against the brand"
        );
    });
}

#[gpui_kit::test]
async fn what_the_band_says_is_said_to_a_screen_reader_too(cx: &mut TestAppContext) {
    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;
    assert_eq!(app.label_of(cx, "status"), "");

    app.system.say(Event::Online(false));
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell.read(cx).status() == Some(&Status::Offline)
    })
    .await;
    assert_eq!(app.label_of(cx, "status"), "No internet connection");
    assert_eq!(app.label_of(cx, "announcements"), "No internet connection");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("status").role(), Some(Role::Status));
    });

    app.system.say(Event::Online(true));
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| shell.read(cx).status().is_none())
        .await;
    assert_eq!(app.label_of(cx, "status"), "");
}

#[gpui_kit::test]
async fn the_theme_and_the_language_are_the_system_s_and_follow_it_at_once(
    cx: &mut TestAppContext,
) {
    let app = open_with(
        cx,
        Scripted::with(Vec::new()),
        Settings {
            locale: "es-ES".into(),
            ..Settings::default()
        },
    );
    app.until_screen(cx, start()).await;
    assert_eq!(app.title(cx).0, "Inicia sesión para usar snob"); // i18n-allow
    assert_eq!(app.label_of(cx, "test-badge"), "PRUEBA"); // i18n-allow
    let palette = |cx: &mut TestAppContext| cx.update(|cx| Look::now(cx).palette);
    assert_eq!(palette(cx), Palette::of(Scheme::Light, false));

    app.system.change(|settings| settings.dark = true);
    app.until(cx, |_, cx| {
        Look::now(cx).palette == Palette::of(Scheme::Dark, false)
    })
    .await;

    app.system.change(|settings| {
        settings.more_contrast = true;
        settings.text_scale = 2.0;
    });
    app.until(cx, |window, cx| {
        Look::now(cx).palette == Palette::of(Scheme::Dark, true) && window.rem_size() == px(32.)
    })
    .await;
    assert_eq!(app.title(cx).0, "Inicia sesión para usar snob"); // i18n-allow
}

#[gpui_kit::test]
async fn the_tab_key_walks_the_screen_in_the_order_it_is_drawn(cx: &mut TestAppContext) {
    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;
    let focused = common::focused;

    app.press(cx, "tab");
    assert!(focused(&app, cx, "start-browser"));
    app.press(cx, "tab");
    assert!(focused(&app, cx, "start-paste"));
    app.press(cx, "shift-tab");
    assert!(focused(&app, cx, "start-browser"));

    app.press(cx, "tab");
    app.press(cx, "enter");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
    assert_eq!(app.title(cx), ("Use your session ID".to_string(), true));
}

#[gpui_kit::test]
async fn a_method_chosen_can_be_backed_out_of(cx: &mut TestAppContext) {
    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;

    app.click(cx, "start-paste");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
    app.click(cx, "back");
    app.until_screen(cx, start()).await;
    assert_eq!(app.title(cx), ("Sign in to use snob".to_string(), true));
}

#[gpui_kit::test]
async fn signing_in_in_the_browser_window_is_welcomed_and_then_home(cx: &mut TestAppContext) {
    let backend = Scripted::with(Vec::new());
    let app = open(cx, backend.clone());
    app.until_screen(cx, start()).await;

    backend.hold();
    app.click(cx, "start-browser");
    app.until_screen(cx, |screen| *screen == Screen::Browser)
        .await;
    assert_eq!(app.title(cx), ("Sign in to Instagram".to_string(), true));
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("cancel").label(), Some("Cancel"));
    });
    assert_eq!(
        backend.asked().last(),
        Some(&Asked::SignInInAWindow { renewing: None })
    );

    backend.release();
    app.until_screen(cx, |screen| matches!(screen, Screen::Welcome(_)))
        .await;
    assert_eq!(app.title(cx), ("Welcome, @me.".to_string(), true));
    assert_eq!(app.label_of(cx, "announcements"), "Welcome, @me.");
    assert_eq!(app.label_of(cx, "welcome-photo"), "Profile picture of @me");

    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert_eq!(app.label_of(cx, "account-photo"), "Profile picture of @me");
}

#[gpui_kit::test]
async fn the_welcome_gives_way_to_enter_escape_or_a_click(cx: &mut TestAppContext) {
    for key in ["escape", "click", "enter"] {
        let app = open(cx, Scripted::with(Vec::new()));
        app.until_screen(cx, start()).await;
        app.click(cx, "start-browser");
        app.until_screen(cx, |screen| matches!(screen, Screen::Welcome(_)))
            .await;
        if key == "click" {
            app.click(cx, "welcome");
        } else {
            app.press(cx, key);
        }
        let shell = app.shell.clone();
        gpui_kit::test::TestAppContextExt::wait_for(
            cx,
            app.window,
            Duration::from_millis(1500),
            move |_, cx| *shell.read(cx).shown() == Screen::Home,
        )
        .await;
    }
}

#[gpui_kit::test]
async fn adding_an_account_goes_home_without_a_welcome(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "account");
    app.click(cx, "menu-add");
    app.until_screen(cx, |screen| {
        matches!(screen, Screen::Start { back: true, .. })
    })
    .await;
    app.click(cx, "start-browser");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
}

#[gpui_kit::test]
async fn canceling_the_browser_login_closes_its_window_and_is_no_error(cx: &mut TestAppContext) {
    let backend = Scripted::with(Vec::new());
    let app = open(cx, backend.clone());
    app.until_screen(cx, start()).await;
    backend.hold();
    app.click(cx, "start-browser");
    app.until_screen(cx, |screen| *screen == Screen::Browser)
        .await;

    app.click(cx, "cancel");
    app.until_screen(cx, start()).await;
    assert!(backend.window_was_stopped());

    backend.release();
    cx.run_until_parked();
    assert_eq!(app.title(cx).0, "Sign in to use snob");
}

#[gpui_kit::test]
async fn a_failure_says_why_in_words_and_keeps_its_code_folded_away(cx: &mut TestAppContext) {
    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.sign_in(SignIn::Failed {
            why: Failure::Challenge,
            id: "7K2Q-9FMX".into(),
            until: None,
        });
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, start()).await;
    app.click(cx, "start-browser");
    app.until_screen(cx, |screen| matches!(screen, Screen::Failed { .. }))
        .await;

    assert_eq!(app.title(cx), ("Couldn't sign in".to_string(), true));
    let why = "Instagram wants to confirm it is you. Sign in with the browser to complete it.";
    app.in_window(cx, |window, _| {
        let said = window.find("error-why");
        assert_eq!(said.role(), Some(Role::Alert));
        assert_eq!(said.label(), Some(why));
        assert_eq!(window.find("error-details").expanded(), Some(false));
        assert!(window.find_all_by_label("Code 7K2Q-9FMX").is_empty());
    });
    assert_eq!(app.label_of(cx, "announcements"), why);

    app.click(cx, "error-details");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("error-details").expanded(), Some(true));
    });

    backend.script(|script| {
        script.sign_in(SignIn::Done(account(42, "me", true)));
    });
    app.click(cx, "error-retry");
    app.until_screen(cx, |screen| matches!(screen, Screen::Welcome(_)))
        .await;
}

#[gpui_kit::test]
async fn an_expired_session_asks_that_account_back_by_name(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.expired(account(42, "me", true).named);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, start()).await;

    assert_eq!(app.label_of(cx, "expired-photo"), "Profile picture of @me");
    backend.hold();
    app.click(cx, "start-browser");
    app.until_screen(cx, |screen| *screen == Screen::Browser)
        .await;
    assert_eq!(
        backend.asked().last(),
        Some(&Asked::SignInInAWindow {
            renewing: Some(42.into())
        })
    );
}

#[gpui_kit::test]
async fn an_update_is_fetched_with_its_progress_and_the_app_restarts_into_the_method(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.update(Update::Ready).fetch(vec![Some(63)], true);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, start()).await;

    backend.hold();
    app.click(cx, "start-paste");
    app.until_screen(cx, |screen| {
        matches!(
            screen,
            Screen::Updating {
                at: Updating::Downloading(_),
                ..
            }
        )
    })
    .await;
    assert_eq!(app.title(cx), ("Downloading update".to_string(), true));
    assert_eq!(app.label_of(cx, "status"), "Downloading update");
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("update-progress").role(),
            Some(Role::ProgressIndicator)
        );
    });
    assert!(
        backend
            .asked()
            .contains(&Asked::RememberMethod(Some(Method::Paste))),
        "the method is remembered for after the restart"
    );

    backend.release();
    let system = app.system.clone();
    app.until(cx, move |_, _| system.restarts() == 1).await;
    assert_eq!(app.title(cx).0, "Restarting…");
}

#[gpui_kit::test]
async fn a_check_that_does_not_answer_is_waited_for_and_then_given_up_on(cx: &mut TestAppContext) {
    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.check_never_answers();
    });
    let app = open(cx, backend);
    app.until_screen(cx, start()).await;

    app.click(cx, "start-paste");
    app.until_screen(cx, |screen| {
        matches!(
            screen,
            Screen::Updating {
                at: Updating::Checking,
                ..
            }
        )
    })
    .await;
    assert_eq!(app.title(cx), ("Checking for updates…".to_string(), true));

    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
}

const SESSION_ID: &str = "42%3AAbCdEfGhIjKl%3A20";

async fn on_the_paste_screen(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, start()).await;
    app.click(cx, "start-paste");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
    app
}

#[gpui_kit::test]
async fn what_is_typed_is_judged_once_the_typing_stops_and_says_what_to_copy(
    cx: &mut TestAppContext,
) {
    let app = on_the_paste_screen(cx, Scripted::with(Vec::new())).await;
    assert!(
        disabled(&app, cx, "paste-submit"),
        "nothing is in the field"
    );

    app.click(cx, "session-id");
    app.in_window(cx, |window, cx| window.input("sessionid", cx));
    assert_eq!(app.label_of(cx, "announcements"), "");

    app.until(cx, |window, _| {
        window.find("announcements").label() != Some("")
    })
    .await;
    assert!(disabled(&app, cx, "paste-submit"));
    assert_eq!(
        app.label_of(cx, "announcements"),
        "Copy only the value of the sessionid cookie."
    );
}

#[gpui_kit::test]
async fn a_pasted_id_is_judged_at_once_stays_hidden_and_signs_in(cx: &mut TestAppContext) {
    let backend = Scripted::with(Vec::new());
    let app = on_the_paste_screen(cx, backend.clone()).await;

    app.system.put_on_clipboard(&format!("  {SESSION_ID}\n"));
    app.click(cx, "paste-paste");
    assert!(!disabled(&app, cx, "paste-submit"), "judged with no wait");

    let told = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| {
            window.elements().iter().any(|element| {
                [element.label(), element.value(), element.description()]
                    .into_iter()
                    .flatten()
                    .any(|said| said.contains("AbCdEfGhIjKl"))
            })
        })
    };
    assert!(!told(&app, cx));
    assert_eq!(app.label_of(cx, "paste-reveal"), "Show the session ID");
    app.click(cx, "paste-reveal");
    assert_eq!(app.label_of(cx, "paste-reveal"), "Hide the session ID");
    assert!(!told(&app, cx), "shown to the eye, still not read out");

    backend.hold();
    app.click(cx, "paste-submit");
    assert_eq!(app.label_of(cx, "paste-submit"), "Checking with Instagram");
    assert!(disabled(&app, cx, "paste-submit"));
    assert_eq!(
        backend.asked().last(),
        Some(&Asked::SignInWith { expected: true })
    );

    backend.release();
    app.until_screen(cx, |screen| matches!(screen, Screen::Welcome(_)))
        .await;
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
}

#[gpui_kit::test]
async fn an_id_instagram_refuses_is_an_error_and_the_field_is_empty_on_the_way_back(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.sign_in(SignIn::Failed {
            why: Failure::Rejected,
            id: "7K2Q-9FMX".into(),
            until: None,
        });
    });
    let app = on_the_paste_screen(cx, backend.clone()).await;
    app.system.put_on_clipboard(SESSION_ID);
    app.click(cx, "paste-paste");
    app.click(cx, "paste-submit");
    app.until_screen(cx, |screen| matches!(screen, Screen::Failed { .. }))
        .await;
    assert_eq!(
        app.label_of(cx, "error-why"),
        "That session ID no longer works. Get a new one, or sign in with the browser."
    );

    app.click(cx, "error-retry");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
    assert!(disabled(&app, cx, "paste-submit"), "nothing was kept");
}

#[gpui_kit::test]
async fn the_paste_screen_says_where_to_find_an_id_in_four_steps(cx: &mut TestAppContext) {
    let app = on_the_paste_screen(cx, Scripted::with(Vec::new())).await;
    app.in_window(cx, |window, _| {
        let steps = window.find_all_by_role(Role::ListItem);
        assert_eq!(steps.len(), 4);
        assert!(steps.iter().all(|step| step.visible()));
        assert_eq!(steps[3].label(), Some("Copy the value of sessionid."));
    });
}

#[gpui_kit::test]
async fn one_browser_found_is_said_under_the_field_and_is_what_the_session_is_sent_as(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(Vec::new());
    let app = on_the_paste_screen(cx, backend.clone()).await;
    cx.run_until_parked();

    app.in_window(cx, |window, _| {
        let browser = window.find("paste-browser");
        assert_eq!(browser.role(), Some(Role::Label));
        assert_eq!(browser.label(), Some("Chrome detected"));
        assert!(window.try_find("paste-browsers").is_none());
    });

    app.system.put_on_clipboard(SESSION_ID);
    app.click(cx, "paste-paste");
    app.click(cx, "paste-submit");
    app.until_screen(cx, |screen| matches!(screen, Screen::Welcome(_)))
        .await;
    assert_eq!(backend.sent_as().as_deref(), Some("Chrome"));
}

#[gpui_kit::test]
async fn several_browsers_are_chosen_among_starting_from_the_one_chosen_last(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.browsers(&["Chrome", "Edge", "Brave"], Some("Edge"));
    });
    let app = on_the_paste_screen(cx, backend.clone()).await;
    cx.run_until_parked();

    app.in_window(cx, |window, _| {
        let browser = window.find("paste-browser");
        assert_eq!(browser.role(), Some(Role::ComboBox));
        assert_eq!(
            browser.label(),
            Some("Browser this session comes from: Edge")
        );
        assert_eq!(browser.expanded(), Some(false));
        assert!(window.try_find("paste-browsers").is_none());
    });

    app.click(cx, "paste-browser");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("paste-browser").expanded(), Some(true));
        assert_eq!(window.find("paste-browsers").role(), Some(Role::ListBox));
        for (at, name) in ["Chrome", "Edge", "Brave"].into_iter().enumerate() {
            let option = window.find(("paste-browser-option", at));
            assert_eq!(option.role(), Some(Role::ListBoxOption));
            assert_eq!(option.label(), Some(name));
            assert_eq!(option.selected(), Some(name == "Edge"));
        }
    });
    app.press(cx, "escape");
    app.in_window(cx, |window, _| {
        assert!(window.try_find("paste-browsers").is_none());
        assert_eq!(window.find("paste-browser").focused(), Some(true));
    });
    assert_eq!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Paste
    );

    app.click(cx, "paste-browser");
    app.in_window(cx, |window, cx| {
        window.click(("paste-browser-option", 2usize), cx);
    });
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("paste-browser").label(),
            Some("Browser this session comes from: Brave")
        );
        assert!(
            window.try_find("paste-browsers").is_none(),
            "chosen and closed"
        );
        assert_eq!(
            window.find("paste-browser").focused(),
            Some(true),
            "focus back on the field"
        );
    });

    app.system.put_on_clipboard(SESSION_ID);
    app.click(cx, "paste-paste");
    app.click(cx, "paste-submit");
    app.until_screen(cx, |screen| matches!(screen, Screen::Welcome(_)))
        .await;
    assert_eq!(backend.sent_as().as_deref(), Some("Brave"));
}

#[gpui_kit::test]
async fn no_browser_found_is_said_under_the_field(cx: &mut TestAppContext) {
    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.browsers(&[], None);
    });
    let app = on_the_paste_screen(cx, backend).await;
    cx.run_until_parked();

    assert_eq!(
        app.label_of(cx, "paste-browser"),
        "No browser snob can use was found"
    );
}

#[gpui_kit::test]
async fn the_band_goes_back_over_the_steps_taken_by_its_arrow_and_its_keys(
    cx: &mut TestAppContext,
) {
    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert!(disabled(&app, cx, "band-back"), "nothing before home");
    app.in_window(cx, |window, _| {
        let band = window.find("band").bounds();
        let back = window.find("band-back").bounds();
        let status = window.find("status").bounds();
        if !cfg!(target_os = "macos") {
            let from_the_edge = f32::from(back.left() - band.left());
            assert!(
                (from_the_edge - snob_desktop::ui::frame::BACK_FROM_THE_EDGE).abs() <= 1.0,
                "the way back is {from_the_edge} px from the band's edge"
            );
        }
        assert!(status.left() >= back.right(), "the status after it");
    });

    app.click(cx, "rail-reels");
    app.until_screen(cx, |screen| *screen == Screen::Reels)
        .await;
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    assert!(!disabled(&app, cx, "band-back"));

    app.click(cx, "band-back");
    app.until_screen(cx, |screen| *screen == Screen::Reels)
        .await;
    app.until(cx, |_, cx| !app.shell.read(cx).settings_open())
        .await;
    assert!(disabled(&app, cx, "band-back"), "a section is a root");

    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    app.press(cx, snob_desktop::ui::keys::BACK.binding);
    app.until(cx, |_, cx| !app.shell.read(cx).settings_open())
        .await;
    app.until_screen(cx, |screen| *screen == Screen::Reels)
        .await;
    assert!(disabled(&app, cx, "band-back"));
}

async fn a_tip_is_drawn_in_the_look_s_colors(cx: &mut TestAppContext, more_contrast: bool) {
    use gpui_kit::component::Theme;
    use snob_desktop::ui::look::color;

    let app = open_with(
        cx,
        Scripted::with(Vec::new()),
        Settings {
            dark: true,
            more_contrast,
            ..Settings::default()
        },
    );
    app.until_screen(cx, start()).await;
    let palette = Palette::of(Scheme::Dark, more_contrast);
    cx.update(|cx| {
        let theme = Theme::global(cx);
        assert_eq!(theme.tokens.popover.color, color(palette.panel));
        assert_eq!(theme.popover_foreground, color(palette.text));
    });
}

#[gpui_kit::test]
async fn a_tip_is_drawn_in_the_dark_theme_s_colors(cx: &mut TestAppContext) {
    a_tip_is_drawn_in_the_look_s_colors(cx, false).await;
}

#[gpui_kit::test]
async fn a_tip_is_drawn_in_the_dark_theme_s_colors_with_more_contrast(cx: &mut TestAppContext) {
    a_tip_is_drawn_in_the_look_s_colors(cx, true).await;
}

#[gpui_kit::test]
async fn the_keys_shown_are_the_keys_bound(cx: &mut TestAppContext) {
    use gpui_kit::{Action, KeyBinding, KeyContext};
    use snob_desktop::ui::keys::{self, Keys};
    use snob_desktop::ui::{GoBack, GoForward, OpenPalette, OpenSettings};

    fn bound_as_shown<A: Action + Clone>(window: &Window, keys: Keys, action: A) {
        let context = KeyContext::parse("Snob").expect("a context");
        let bound = window
            .highest_precedence_binding_for_action_in_context(&action, context)
            .unwrap_or_else(|| panic!("{} is not bound", keys.binding));
        let shown = KeyBinding::new(keys.binding, action, Some("Snob"));
        assert_eq!(
            format!("{:?}", bound.keystrokes()),
            format!("{:?}", shown.keystrokes()),
            "{}",
            keys.binding
        );
    }

    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;
    app.in_window(cx, |window, _| {
        bound_as_shown(window, keys::SETTINGS, OpenSettings);
        bound_as_shown(window, keys::PALETTE, OpenPalette);
        bound_as_shown(window, keys::BACK, GoBack);
        bound_as_shown(window, keys::FORWARD, GoForward);
    });
}

#[gpui_kit::test]
async fn a_frame_on_the_material_is_drawn_and_turns_opaque_with_contrast(cx: &mut TestAppContext) {
    use snob_desktop::theme::tokens::frame::BAND;
    use snob_desktop::ui::look::Backdrop;

    let offered = Settings {
        material: true,
        text_scale: 2.0,
        ..Settings::default()
    };
    let app = open_with(
        cx,
        Scripted::with(vec![account(42, "me", true)]),
        offered.clone(),
    );
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.simulate_window_resize(app.window, size(px(800.), px(240.)));
    let laid = |app: &App, cx: &mut TestAppContext| {
        let shell = app.shell.clone();
        app.in_window(cx, move |window, cx| {
            for id in ["band", "panel", "title"] {
                assert!(window.try_find(id).is_some(), "{id} is drawn");
            }
            let asked = shell.read(cx).backdrop();
            assert_eq!(asked, Look::now(cx).backdrop(), "the window is told");
            asked
        })
    };
    assert_eq!(laid(&app, cx), Backdrop::Mica);

    app.in_window(cx, |window, cx| {
        window.scroll(
            "title",
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-200.))),
            cx,
        );
    });
    app.in_window(cx, |window, _| {
        let title = window.find("title").bounds();
        assert!(title.top() < px(BAND), "the title went under the band");
    });
    assert_eq!(laid(&app, cx), Backdrop::Mica);

    for (asks, change) in [
        (
            "more contrast",
            (|settings: &mut Settings| settings.more_contrast = true) as fn(&mut Settings),
        ),
        ("less transparency", |settings| {
            settings.reduce_transparency = true;
        }),
    ] {
        app.system.change(change);
        cx.run_until_parked();
        assert_eq!(laid(&app, cx), Backdrop::Opaque, "{asks}");
        app.system.say(Event::Settings(offered.clone()));
        cx.run_until_parked();
        assert_eq!(laid(&app, cx), Backdrop::Mica, "after {asks}");
    }
}

#[gpui_kit::test]
async fn a_system_without_the_material_keeps_the_window_opaque(cx: &mut TestAppContext) {
    use snob_desktop::ui::look::Backdrop;

    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;
    let shell = app.shell.clone();
    let asked = app.in_window(cx, move |_, cx| shell.read(cx).backdrop());
    assert_eq!(asked, Backdrop::Opaque);
}

#[gpui_kit::test]
async fn shutting_down_acquires_a_shutdown_hold_saves_and_releases_it(cx: &mut TestAppContext) {
    use snob_desktop::backend::scripted::Asked;

    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;

    app.backend.hold();
    app.system.say(Event::ShuttingDown);
    let system = app.system.clone();
    app.until(cx, move |_, _| system.holds().1 == 1).await;

    let (reasons, active) = app.system.holds();
    assert_eq!(reasons, vec!["Saving snob state".to_string()]);
    assert_eq!(active, 1);
    let asked = app.backend.asked();
    assert!(asked.contains(&Asked::SaveBeforeShutdown { window: true }));
    assert!(
        app.backend.window().is_some(),
        "where the window is was kept"
    );

    app.backend.release();
    let system = app.system.clone();
    app.until(cx, move |_, _| system.holds().1 == 0).await;
    assert_eq!(app.system.holds().1, 0);

    app.system.say(Event::ShuttingDown);
    let backend = app.backend.clone();
    app.until(cx, move |_, _| {
        backend
            .asked()
            .iter()
            .filter(|asked| matches!(asked, Asked::SaveBeforeShutdown { .. }))
            .count()
            == 2
    })
    .await;
    let system = app.system.clone();
    app.until(cx, move |_, _| system.holds().1 == 0).await;
    assert!(!app.backend.asked().contains(&Asked::PrepareShutdown));
    let shell = app.shell.clone();
    let home = app.in_window(cx, move |_, cx| *shell.read(cx).shown() == Screen::Home);
    assert!(home, "the app goes on as it was");
}

#[gpui_kit::test]
async fn shutting_down_with_the_window_closed_still_holds_and_saves(cx: &mut TestAppContext) {
    use snob_desktop::backend::scripted::Asked;

    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.in_window(cx, |window, _| window.remove_window());
    cx.run_until_parked();

    app.system.say(Event::ShuttingDown);
    cx.run_until_parked();

    assert_eq!(
        app.system.holds(),
        (vec!["Saving snob state".to_string()], 0),
        "held, and let go once saved"
    );
    assert!(
        app.backend
            .asked()
            .contains(&Asked::SaveBeforeShutdown { window: false })
    );
    assert!(!app.backend.asked().contains(&Asked::PrepareShutdown));
}

#[gpui_kit::test]
async fn with_its_window_closed_the_app_rests_and_keeps_nothing_of_it(cx: &mut TestAppContext) {
    use snob_desktop::background::{self, Shown};

    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let App { window, shell, .. } = app;
    let shown: Shown = Rc::new(RefCell::new(Some((window, shell.downgrade()))));
    drop(shell);
    assert!(
        !cx.update(|cx| background::rests(&shown, cx)),
        "looked at, it does not rest"
    );

    cx.update(|cx| window.update(cx, |_, window, _| window.remove_window()))
        .unwrap();
    cx.run_until_parked();

    assert!(cx.update(|cx| background::rests(&shown, cx)));
    assert!(!cx.update(|cx| background::looks_at_automations(&shown, cx)));
    let kept = shown
        .borrow()
        .as_ref()
        .and_then(|(_, shell)| shell.upgrade());
    assert!(kept.is_none(), "the closed window's shell is still held");
}

#[gpui_kit::test]
async fn reconnecting_after_an_offline_start_runs_the_deferred_update_check_once(
    cx: &mut TestAppContext,
) {
    use snob_desktop::backend::scripted::Asked;
    use snob_desktop::state::flow::Update;
    use snob_desktop::system::simulated::Simulated;

    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.update(Update::ByItsManager);
    });
    let system = Simulated::new(Settings::default());
    system.say(Event::Online(false));

    let app = common::open_on(cx, backend, system);
    app.until_screen(cx, start()).await;
    assert!(
        !app.backend.asked().contains(&Asked::CheckForUpdate),
        "update check is skipped while offline"
    );

    app.system.say(Event::Online(true));
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell.read(cx).status() == Some(&Status::UpdateAvailable)
    })
    .await;
    assert_eq!(
        app.backend
            .asked()
            .iter()
            .filter(|a| **a == Asked::CheckForUpdate)
            .count(),
        1
    );

    app.system.say(Event::Online(false));
    app.system.say(Event::Online(true));
    cx.run_until_parked();
    assert_eq!(
        app.backend
            .asked()
            .iter()
            .filter(|a| **a == Asked::CheckForUpdate)
            .count(),
        1,
        "deferred update check runs once"
    );
}

#[gpui_kit::test]
async fn escape_and_the_keys_that_go_back_leave_a_method_chosen(cx: &mut TestAppContext) {
    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;

    app.click(cx, "start-paste");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
    app.press(cx, "escape");
    app.until_screen(cx, start()).await;

    app.click(cx, "start-paste");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
    app.press(cx, snob_desktop::ui::keys::BACK.binding);
    app.until_screen(cx, start()).await;
}

#[gpui_kit::test]
async fn the_settings_open_before_anyone_signs_in(cx: &mut TestAppContext) {
    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;
    assert_eq!(app.label_of(cx, "band-settings"), "Settings");
    app.click(cx, "band-settings");
    app.until(cx, |window, _| window.try_find("settings").is_some())
        .await;
    app.press(cx, "escape");
    app.until(cx, |window, _| window.try_find("settings").is_none())
        .await;
    assert!(matches!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Start { .. }
    ));
}

#[gpui_kit::test]
async fn no_browser_holds_try_again_and_offers_the_session_id(cx: &mut TestAppContext) {
    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.sign_in(SignIn::Failed {
            why: Failure::NoBrowser,
            id: String::new(),
            until: None,
        });
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, start()).await;
    app.click(cx, "start-browser");
    app.until_screen(cx, |screen| matches!(screen, Screen::Failed { .. }))
        .await;
    assert!(disabled(&app, cx, "error-retry"));
    assert_eq!(
        app.label_of(cx, "error-other-method"),
        "Use your session ID (advanced)"
    );
    app.click(cx, "error-other-method");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
}

fn opened_again(app: App, cx: &mut TestAppContext) -> App {
    let App {
        window,
        shell,
        backend,
        system,
    } = app;
    drop(shell);
    cx.update(|cx| window.update(cx, |_, window, _| window.remove_window()))
        .expect("the window is open");
    cx.run_until_parked();

    let (window, shell) = cx.update(|cx| {
        let opened = snob_desktop::ui::window::open(
            std::sync::Arc::new(backend.clone()),
            Rc::new(system.clone()),
            None,
            cx,
        )
        .expect("the window opens again");
        snob_desktop::ui::window::come_back_to_what_was_left(&opened.1, cx);
        opened
    });
    App {
        window,
        shell,
        backend,
        system,
    }
}

#[gpui_kit::test]
async fn a_window_closed_on_a_list_opens_on_it_as_it_is_kept_and_reads_nothing(
    cx: &mut TestAppContext,
) {
    let followers = |screen: &Screen| {
        matches!(
            screen,
            Screen::People {
                side: Side::Followers,
                ..
            }
        )
    };
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.kept_list(42, Side::Followers, 30).list_size(30);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    app.click(cx, "profile-followers");
    app.until_screen(cx, followers).await;
    let read = || {
        backend
            .asked()
            .into_iter()
            .filter(|asked| matches!(asked, Asked::List(..)))
            .count()
    };
    cx.run_until_parked();
    assert_eq!(read(), 1);

    let app = opened_again(app, cx);
    app.until_screen(cx, followers).await;
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    cx.run_until_parked();
    assert_eq!(read(), 1, "opening the window again reads no list");

    app.click(cx, "band-back");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    app.click(cx, "profile-followers");
    app.until_screen(cx, followers).await;
    cx.run_until_parked();
    assert_eq!(read(), 2, "asked for by the person, it is read again");
}

#[gpui_kit::test]
async fn a_window_closed_on_a_list_never_kept_opens_on_the_page_it_came_from(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    backend.hold_the_work();
    app.click(cx, "profile-followers");
    app.until_screen(cx, |screen| matches!(screen, Screen::People { .. }))
        .await;
    cx.run_until_parked();

    let app = opened_again(app, cx);
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    cx.run_until_parked();
    let read = backend
        .asked()
        .into_iter()
        .filter(|asked| matches!(asked, Asked::List(..)))
        .count();
    assert_eq!(read, 1, "only the one that was cut short");
}

#[gpui_kit::test]
async fn the_icon_next_to_the_clock_follows_the_language_chosen(cx: &mut TestAppContext) {
    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let said = Rc::new(RefCell::new(Vec::new()));
    let heard = Rc::clone(&said);
    cx.update(|cx| {
        snob_desktop::ui::follow_the_tray_words(
            move |words| heard.borrow_mut().push(words.clone()),
            cx,
        );
    });
    let speak = |cx: &mut TestAppContext, language: &str| {
        cx.update(|cx| {
            let mut chosen = Look::now(cx).chosen.clone();
            chosen.language = Some(language.to_string());
            let look = Look::chosen(Look::now(cx).settings.clone(), chosen, true);
            snob_desktop::ui::look::wear(look, cx);
        });
        cx.run_until_parked();
    };
    speak(cx, "en");
    assert!(
        said.borrow().is_empty(),
        "the same words are not said again"
    );
    speak(cx, "es");
    speak(cx, "es");
    let said = said.borrow();
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].open, "Abrir snob");
    assert_eq!(said[0].quit, "Salir de snob");
}

#[gpui_kit::test]
async fn a_window_opened_again_shows_the_screen_it_was_closed_on(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "rail-automations");
    app.until_screen(cx, |screen| *screen == Screen::Automations)
        .await;
    let app = opened_again(app, cx);
    app.until_screen(cx, |screen| *screen != Screen::Splash)
        .await;
    assert_eq!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Automations
    );
}

#[gpui_kit::test]
async fn the_forward_keys_take_a_step_back_again(cx: &mut TestAppContext) {
    use snob_desktop::ui::keys;
    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.press(cx, keys::BACK.binding);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.press(cx, keys::FORWARD.binding);
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
}

fn act(app: &App, cx: &mut TestAppContext, action: impl gpui_kit::Action) {
    app.in_window(cx, |window, cx| {
        window.dispatch_action(Box::new(action), cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn find_opens_the_palette_or_goes_to_the_search_of_what_is_shown(cx: &mut TestAppContext) {
    use snob_desktop::ui::{Find, OpenSettings};
    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    act(&app, cx, Find);
    app.until(cx, |window, _| window.try_find("palette").is_some())
        .await;
    act(&app, cx, Find);
    app.in_window(cx, |window, _| {
        assert!(window.try_find("palette").is_some(), "it stays open");
    });
    app.press(cx, "escape");
    app.until(cx, |window, _| window.try_find("palette").is_none())
        .await;

    act(&app, cx, OpenSettings);
    app.until_settings(cx).await;
    act(&app, cx, Find);
    app.in_window(cx, |window, _| {
        assert!(window.try_find("palette").is_none());
        assert_eq!(window.find("settings-search").focused(), Some(true));
    });
}

#[gpui_kit::test]
async fn reloading_home_reads_it_again_and_a_pause_holds_it(cx: &mut TestAppContext) {
    use snob_desktop::ui::Reload;
    let app = open(cx, Scripted::with(vec![account(42, "me", true)]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.run_until_parked();
    let read = |app: &App| {
        app.backend
            .asked()
            .iter()
            .filter(|asked| matches!(asked, Asked::StoriesTray))
            .count()
    };
    let before = read(&app);
    act(&app, cx, Reload);
    assert_eq!(read(&app), before + 1);

    app.system.say(Event::Online(false));
    cx.run_until_parked();
    act(&app, cx, Reload);
    assert_eq!(read(&app), before + 1, "nothing is asked for offline");
}

#[gpui_kit::test]
async fn the_mac_s_menus_are_named_in_every_language(cx: &mut TestAppContext) {
    use gpui_kit::MenuItem;
    let app = open(cx, Scripted::with(Vec::new()));
    app.until_screen(cx, start()).await;
    let menus = cx.update(|cx| snob_desktop::ui::menus(Look::now(cx)));
    let named: Vec<String> = menus.iter().map(|menu| menu.name.to_string()).collect();
    assert_eq!(named, ["snob", "Edit", "View", "Window"]);
    for menu in &menus {
        for item in &menu.items {
            if let MenuItem::Action { name, .. } = item {
                assert!(
                    !name.is_empty() && !name.starts_with("menu-"),
                    "{name} has no words"
                );
            }
        }
    }
}
