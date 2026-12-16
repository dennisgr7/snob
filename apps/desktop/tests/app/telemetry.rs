//! What the app records of its own use, driven in process on the scripted
//! backend, which keeps what it is handed: the screens entered, the steps of
//! the flow, the controls pressed and how, the window and what it is shown
//! on. **Never a name**: an account's username is nowhere in it. And what
//! the person is offered and does with it: the usage record's section, the
//! notice and the way in's steps up to it, the export offered after a failure
//! or a crash.

#![cfg(feature = "testing")]

use crate::common::{App, focused, open};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Role, TestAppContext};
use snob_core::doc::telemetry::OffSource;
use snob_core::telemetry::{
    AppAction, Depth, Event, FlowEvent, How, OfferAfter, Screen as Recorded, WindowEvent,
};
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::state::flow::Screen;
use snob_desktop::ui::look::Look;

async fn at_home(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app
}

async fn at_the_diagnostic_data(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = at_home(cx, backend).await;
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    app.click(cx, "settings-search");
    app.in_window(cx, |window, cx| window.input("diagnostic data", cx));
    app.until(cx, |window, _| {
        window.try_find("settings-diagnostics-level").is_some()
    })
    .await;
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
    app.until_settings(cx).await;
    assert_eq!(
        actions(&app.backend).last(),
        Some(&(AppAction::OpenSettings, How::Menu)),
        "an item of the menu is the menu's"
    );
    assert_eq!(screens(&app.backend).last(), Some(&Recorded::Settings));

    app.press(cx, snob_desktop::ui::keys::BACK.binding);
    assert!(!cx.read(|cx| app.shell.read(cx).settings_open()));
    assert_eq!(
        actions(&app.backend).last(),
        Some(&(AppAction::CloseSettings, How::Key)),
        "back over the settings closes them"
    );
    let said = format!("{:?}", app.backend.recorded());
    assert!(!said.contains("\"me\""), "{said}");
}

/// The section has no switch to stop recording: the level is its first
/// control, the counts by default, remembered when changed, and the section
/// says that none of it leaves the computer.
#[gpui_kit::test]
async fn the_level_comes_first_and_nothing_turns_it_off(cx: &mut TestAppContext) {
    let app = at_the_diagnostic_data(cx, me()).await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("settings-diagnostics").role(),
            Some(Role::Heading)
        );
        assert!(window.try_find("settings-telemetry-on").is_none());
        assert_eq!(
            window.find("diagnostics-level-stats").checked(),
            Some(true),
            "the counts until more is chosen"
        );
        let private = window
            .find("settings-diagnostics-private")
            .label()
            .unwrap_or_default()
            .to_string();
        assert!(private.contains("stays on this computer"), "{private}");
    });
    assert_eq!(
        screens(&app.backend).last(),
        Some(&Recorded::SettingsTelemetry),
        "a search that leaves the section alone is going to it"
    );

    app.click(cx, "diagnostics-level-failures");
    assert!(
        app.backend
            .asked()
            .contains(&Asked::RememberDiagnosticsLevel(Depth::Failures))
    );
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("diagnostics-level-failures").checked(),
            Some(true)
        );
    });

    app.click(cx, "settings-diagnostics-see");
    assert!(app.backend.recorded().contains(&Event::Action {
        action: AppAction::SeeRecorded,
        how: How::Click,
    }));
}

/// Left off from the command line, the section says so and turns it on
/// again; it is never turned off from here.
#[gpui_kit::test]
async fn left_off_from_the_command_line_it_is_turned_on_here(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.telemetry_off_by_the_setting();
    });
    let app = at_the_diagnostic_data(cx, backend).await;
    app.until(cx, |window, _| {
        window.try_find("settings-diagnostics-turn-on").is_some()
    })
    .await;
    app.click(cx, "settings-diagnostics-turn-on");
    app.until(cx, |window, _| {
        window.try_find("settings-diagnostics-turn-on").is_none()
    })
    .await;
    assert!(app.backend.asked().contains(&Asked::TurnTelemetry(true)));
    assert!(!app.backend.asked().contains(&Asked::TurnTelemetry(false)));
}

/// When the environment turns recording off the section says which variable
/// did, and offers nothing to turn on.
#[gpui_kit::test]
async fn the_environment_wins(cx: &mut TestAppContext) {
    for (source, variable) in [
        (OffSource::DoNotTrack, "DO_NOT_TRACK"),
        (OffSource::SnobTelemetry, "SNOB_TELEMETRY"),
        (OffSource::Ci, "Off by CI"),
    ] {
        let backend = me();
        backend.script(|script| {
            script.telemetry_off_by_the_environment(source);
        });
        let app = at_the_diagnostic_data(cx, backend).await;
        app.until(cx, |window, _| {
            window
                .find("settings-diagnostics-level-label-note")
                .label()
                .is_some_and(|note| note.contains(variable))
        })
        .await;
        app.in_window(cx, |window, _| {
            assert!(window.try_find("settings-diagnostics-turn-on").is_none());
        });
    }
}

/// The notice's "Settings" pressed by the keys: the notice is gone when the
/// settings close, and focus goes to the title.
#[gpui_kit::test]
async fn the_settings_the_notice_opened_close_to_the_title(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.notice_due();
    });
    let app = at_home(cx, backend.clone()).await;
    app.until(cx, |window, _| window.try_find("notice-title").is_some())
        .await;
    for _ in 0..20 {
        if focused(&app, cx, "notice-settings") {
            break;
        }
        app.press(cx, "tab");
    }
    assert!(focused(&app, cx, "notice-settings"));
    app.press(cx, "enter");
    app.until_settings(cx).await;
    app.press(cx, "escape");
    assert!(!cx.read(|cx| app.shell.read(cx).settings_open()));
    assert!(app.title(cx).1, "focus on the title");
}

/// The notice is a card on Home until it is read, then never again; its
/// "Settings" opens the usage record's section.
#[gpui_kit::test]
async fn the_notice_is_shown_once(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.notice_due();
    });
    let app = at_home(cx, backend.clone()).await;
    app.until(cx, |window, _| window.try_find("notice-title").is_some())
        .await;
    let said = app.in_window(cx, |_, cx| Look::now(cx).tr("notice-body"));
    assert_eq!(
        said,
        snob_engine::telemetry::notice::TEXT,
        "the engine's words, one home for them"
    );
    app.click(cx, "notice-settings");
    app.until_settings(cx).await;
    assert!(backend.asked().contains(&Asked::NoticeShown));
    assert_eq!(
        actions(&backend).last(),
        Some(&(AppAction::OpenTelemetrySettings, How::Click))
    );
    assert_eq!(screens(&backend).last(), Some(&Recorded::SettingsTelemetry));
    app.until(cx, |window, _| {
        window.try_find("settings-diagnostics-level").is_some()
    })
    .await;

    app.press(cx, snob_desktop::ui::keys::BACK.binding);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("notice-title").is_none());
    });

    // Opened again, the app finds it read.
    let again = open(cx, backend.clone());
    again
        .until_screen(cx, |screen| *screen == Screen::Home)
        .await;
    again
        .until(cx, |_, _| {
            backend
                .asked()
                .iter()
                .filter(|asked| **asked == Asked::NoticeDue)
                .count()
                >= 2
        })
        .await;
    again.in_window(cx, |window, _| {
        assert!(window.try_find("notice-title").is_none());
    });
}

/// "Got it" puts the notice away.
#[gpui_kit::test]
async fn the_notice_is_put_away_when_read(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.notice_due();
    });
    let app = at_home(cx, backend.clone()).await;
    app.until(cx, |window, _| window.try_find("notice-ok").is_some())
        .await;
    app.click(cx, "notice-ok");
    app.until(cx, |window, _| window.try_find("notice-ok").is_none())
        .await;
    assert!(backend.asked().contains(&Asked::NoticeShown));
    assert_eq!(
        actions(&backend).last(),
        Some(&(AppAction::DismissTelemetryNotice, How::Click))
    );
}

/// What the way in's bar says, when it is shown.
fn progress_said(app: &App, cx: &mut TestAppContext) -> Option<String> {
    app.in_window(cx, |window, _| {
        window.try_find("onboarding-progress").map(|bar| {
            assert_eq!(bar.role(), Some(Role::ProgressIndicator));
            assert_eq!(bar.label(), Some("Getting started"));
            bar.value().unwrap_or_default().to_string()
        })
    })
}

/// A first way in says how far it has come, from the start to the notice,
/// and the bar goes with the notice.
#[gpui_kit::test]
async fn a_first_way_in_says_how_far_it_has_come(cx: &mut TestAppContext) {
    let backend = Scripted::with(Vec::new());
    backend.script(|script| {
        script.notice_due();
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    app.until(cx, |window, _| {
        window
            .try_find("onboarding-progress")
            .is_some_and(|bar| bar.value() == Some("Step 1 of 3: Choose how to sign in"))
    })
    .await;
    assert_eq!(app.title(cx).0, "Let's get started.");

    backend.hold();
    app.click(cx, "start-browser");
    app.until_screen(cx, |screen| *screen == Screen::Browser)
        .await;
    assert_eq!(
        progress_said(&app, cx).as_deref(),
        Some("Step 2 of 3: Sign in")
    );

    backend.release();
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| window.try_find("notice-ok").is_some())
        .await;
    assert_eq!(
        progress_said(&app, cx).as_deref(),
        Some("Step 3 of 3: Read the notice")
    );

    app.click(cx, "notice-ok");
    app.until(cx, |window, _| window.try_find("notice-ok").is_none())
        .await;
    assert_eq!(progress_said(&app, cx), None);
}

/// Adding an account beside another is no first way in: no bar, on Home
/// with the notice or on the way to the second account.
#[gpui_kit::test]
async fn adding_an_account_shows_no_progress(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.notice_due();
    });
    let app = at_home(cx, backend).await;
    app.until(cx, |window, _| window.try_find("notice-ok").is_some())
        .await;
    assert_eq!(progress_said(&app, cx), None);

    app.click(cx, "account");
    app.click(cx, "menu-add");
    app.until_screen(cx, |screen| {
        matches!(screen, Screen::Start { back: true, .. })
    })
    .await;
    assert_eq!(progress_said(&app, cx), None);
    app.click(cx, "start-paste");
    app.until_screen(cx, |screen| *screen == Screen::Paste)
        .await;
    assert_eq!(progress_said(&app, cx), None);
}

/// Signing in again after a session stopped working is no first way in.
#[gpui_kit::test]
async fn a_session_that_expired_shows_no_progress(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.notice_due();
        script.expired(account(42, "me", true).named);
    });
    let app = open(cx, backend);
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    assert_eq!(app.label_of(cx, "expired-photo"), "Profile picture of @me");
    assert_eq!(progress_said(&app, cx), None);
}

/// The export asks for a folder, writes the file there at the depth chosen,
/// and says where.
#[gpui_kit::test]
async fn an_export_writes_the_file_where_chosen(cx: &mut TestAppContext) {
    let app = at_the_diagnostic_data(cx, me()).await;
    let chosen = tempfile::tempdir().expect("a folder");
    app.system
        .set_chosen_folder(Some(chosen.path().to_path_buf()));
    app.click(cx, "diagnostics-level-full");
    assert_eq!(
        actions(&app.backend).last(),
        Some(&(AppAction::ChooseExportDepth, How::Click))
    );
    app.click(cx, "settings-diagnostics-export");
    let file = chosen.path().join("snob-telemetry-full.json");
    app.until(cx, |window, _| {
        window
            .find("settings-diagnostics-export-label-note")
            .label()
            .is_some_and(|said| said.contains("snob-telemetry-full.json"))
    })
    .await;
    assert!(file.is_file());
    assert!(app.backend.asked().contains(&Asked::ExportRecorded(
        Depth::Full,
        chosen.path().to_path_buf()
    )));

    // No folder chosen: nothing is asked of the engine.
    app.system.set_chosen_folder(None);
    let asked = app.backend.asked().len();
    app.click(cx, "settings-diagnostics-export");
    app.in_window(cx, |_, _| {});
    assert!(
        !app.backend.asked()[asked..]
            .iter()
            .any(|asked| matches!(asked, Asked::ExportRecorded(..)))
    );
}

/// What is recorded is read as lines in a view over the settings, which
/// Escape closes; none of it names the account.
#[gpui_kit::test]
async fn what_is_recorded_is_seen_and_closed(cx: &mut TestAppContext) {
    let app = at_the_diagnostic_data(cx, me()).await;
    app.click(cx, "settings-diagnostics-see");
    app.until(cx, |window, _| window.try_find("recorded-lines").is_some())
        .await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("recorded-title").role(), Some(Role::Heading));
    });
    assert!(focused_close(&app, cx));
    let said = app.in_window(cx, |window, _| {
        (0..)
            .map_while(|at: usize| window.try_find(("recorded-line", at)))
            .filter_map(|line| line.label().map(str::to_string))
            .collect::<Vec<_>>()
    });
    assert!(said.iter().any(|line| line.contains("screen")), "{said:?}");
    assert!(!said.iter().any(|line| line.contains("\"me\"")), "{said:?}");
    app.press(cx, "escape");
    app.until(cx, |window, _| window.try_find("recorded-title").is_none())
        .await;
    app.until_settings(cx).await;
}

fn focused_close(app: &App, cx: &mut TestAppContext) -> bool {
    crate::common::focused(app, cx, "recorded-close")
}

/// A failure worth it raised while the app runs is asked about at once,
/// over the screen shown, with focus on "Not now"; the export writes the
/// failures' file where chosen and puts the question away.
#[gpui_kit::test]
async fn a_failure_offers_an_export_at_once(cx: &mut TestAppContext) {
    let app = at_home(cx, me()).await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("offer").is_none(), "nothing failed yet");
    });
    app.backend.raise_an_offer(OfferAfter::Failure);
    app.until(cx, |window, _| window.try_find("offer").is_some())
        .await;
    app.in_window(cx, |window, _| {
        let question = window.find("offer");
        assert_eq!(question.role(), Some(Role::AlertDialog));
        assert_eq!(
            question.label(),
            Some("Something failed. snob recorded what led to it, on this computer only.")
        );
    });
    assert!(app.backend.asked().contains(&Asked::OfferShown));
    app.until(cx, |window, _| {
        window.find("offer-not-now").focused() == Some(true)
    })
    .await;

    let chosen = tempfile::tempdir().expect("a folder");
    app.system
        .set_chosen_folder(Some(chosen.path().to_path_buf()));
    app.click(cx, "offer-export");
    app.until(cx, |window, _| window.try_find("offer").is_none())
        .await;
    assert!(app.backend.asked().contains(&Asked::ExportRecorded(
        Depth::Failures,
        chosen.path().to_path_buf()
    )));
    assert!(chosen.path().join("snob-telemetry-failures.json").is_file());
    assert_eq!(
        actions(&app.backend).last(),
        Some(&(AppAction::ExportAfterFailure, How::Click))
    );
    assert!(
        app.shell
            .read_with(cx, |shell, _| shell.announced.starts_with("Written to "))
    );
}

/// Choosing no folder writes nothing, and the question can be answered
/// again: the export is busy only while a folder is chosen or written to.
#[gpui_kit::test]
async fn an_export_with_no_folder_chosen_leaves_the_question_asked(cx: &mut TestAppContext) {
    let app = at_home(cx, me()).await;
    app.backend.raise_an_offer(OfferAfter::Failure);
    app.until(cx, |window, _| window.try_find("offer").is_some())
        .await;
    app.system.set_chosen_folder(None);
    app.click(cx, "offer-export");
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert!(window.try_find("offer").is_some(), "still asked");
        assert_ne!(window.find("offer-export").disabled(), Some(true));
    });
    assert!(
        !app.backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::ExportRecorded(..)))
    );
}

/// What a run before left (a crash) is offered at the next start, beside
/// whatever screen it opens on; "Not now" puts it away for good.
#[gpui_kit::test]
async fn a_crash_is_offered_at_the_next_start(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.offer_waiting(OfferAfter::Crash);
    });
    let app = at_home(cx, backend.clone()).await;
    app.until(cx, |window, _| window.try_find("offer").is_some())
        .await;
    assert_eq!(
        app.label_of(cx, "offer"),
        "snob closed unexpectedly last time. It recorded what led to it, on this computer only."
    );
    app.click(cx, "offer-not-now");
    app.until(cx, |window, _| window.try_find("offer").is_none())
        .await;
    assert!(backend.asked().contains(&Asked::OfferDismissed));
    assert_eq!(
        actions(&backend).last(),
        Some(&(AppAction::DismissExportOffer, How::Click))
    );

    // Opened again, nothing is offered.
    let again = open(cx, backend.clone());
    again
        .until_screen(cx, |screen| *screen == Screen::Home)
        .await;
    again
        .until(cx, |_, _| {
            backend
                .asked()
                .iter()
                .filter(|asked| **asked == Asked::OfferDue)
                .count()
                >= 2
        })
        .await;
    again.in_window(cx, |window, _| {
        assert!(window.try_find("offer").is_none());
    });
}

/// The question is answered before anything else: Escape is "Not now", and
/// the palette does not open over it.
#[gpui_kit::test]
async fn escape_answers_the_offer_not_now(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.offer_waiting(OfferAfter::Failure);
    });
    let app = at_home(cx, backend.clone()).await;
    app.until(cx, |window, _| window.try_find("offer").is_some())
        .await;
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
    app.in_window(cx, |window, _| {
        assert!(
            window.try_find("palette").is_none(),
            "nothing opens over it"
        );
    });
    app.press(cx, "escape");
    app.until(cx, |window, _| window.try_find("offer").is_none())
        .await;
    assert!(backend.asked().contains(&Asked::OfferDismissed));
}

/// Once the person answered, an offer raised later in the same run asks
/// nothing and is taken as shown.
#[gpui_kit::test]
async fn an_answered_run_is_not_asked_again(cx: &mut TestAppContext) {
    let app = at_home(cx, me()).await;
    app.backend.raise_an_offer(OfferAfter::Failure);
    app.until(cx, |window, _| window.try_find("offer").is_some())
        .await;
    app.click(cx, "offer-not-now");
    app.until(cx, |window, _| window.try_find("offer").is_none())
        .await;
    let shown = |app: &App| {
        app.backend
            .asked()
            .iter()
            .filter(|asked| **asked == Asked::OfferShown)
            .count()
    };
    assert_eq!(shown(&app), 1);
    app.backend.raise_an_offer(OfferAfter::Failure);
    app.until(cx, |_, _| shown(&app) == 2).await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("offer").is_none(), "asked once a run");
    });
}

/// An offer the app showed is not shown by the app again, answered or not.
#[gpui_kit::test]
async fn an_offer_is_shown_once_by_the_app(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.offer_waiting(OfferAfter::Unattended);
    });
    let app = at_home(cx, backend.clone()).await;
    app.until(cx, |window, _| window.try_find("offer").is_some())
        .await;
    drop(app);
    let again = open(cx, backend.clone());
    again
        .until_screen(cx, |screen| *screen == Screen::Home)
        .await;
    again
        .until(cx, |_, _| {
            backend
                .asked()
                .iter()
                .filter(|asked| **asked == Asked::OfferDue)
                .count()
                >= 2
        })
        .await;
    again.in_window(cx, |window, _| {
        assert!(window.try_find("offer").is_none());
    });
}
