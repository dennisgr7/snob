//! The Reels screen, driven in process on a scripted backend and simulated
//! system: navigation, playback, play/pause, mute persistence, keyboard table,
//! held-key suppression, focus precedence, wheel accumulator, pausing on
//! visibility/sleep/shutdown/leave, reduce-motion first-frame pause, no-ffmpeg,
//! error, push-back, and end-of-feed states.

#![cfg(feature = "testing")]

mod common;

use std::time::Duration;

use common::{App, open, open_with};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    KeyDownEvent, Keystroke, Modifiers, PlatformInput, Role, ScrollDelta, ScrollEvent,
    TestAppContext, TouchPhase, point, px,
};
use snob_core::Epoch;
use snob_desktop::backend::reels::ReelsError;
use snob_desktop::backend::scripted::reels::ReelsAsked;
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::state::flow::Screen;
use snob_desktop::state::reels::KEYS;
use snob_desktop::state::status::Status;
use snob_desktop::system::{Event, Settings};

fn with_reels(count: usize) -> Scripted {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.reels_script().with_reels(count);
    backend
}

async fn open_reels(cx: &mut TestAppContext, backend: Scripted, settings: Settings) -> App {
    cx.executor().allow_parking();
    let app = open_with(cx, backend, settings);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "rail-reels");
    app.until_screen(cx, |screen| *screen == Screen::Reels)
        .await;
    app
}

async fn wait_for_reel_author(app: &App, cx: &mut TestAppContext, expected_author: &str) {
    let want = expected_author.to_string();
    app.until(cx, |window, _| {
        window
            .try_find("reels-author")
            .and_then(|n| n.label().map(str::to_string))
            .is_some_and(|label| label == want)
    })
    .await;
}

async fn wait_for_play_reports(app: &App, cx: &mut TestAppContext, at_least: usize) {
    let reels = app.backend.reels_script();
    app.until(cx, |_, _| reels.played_reports().len() >= at_least)
        .await;
}

#[gpui_kit::test]
async fn entering_reels_starts_muted_shows_first_reel_and_reports_play_start_once(
    cx: &mut TestAppContext,
) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;

    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;

    app.in_window(cx, |window, _| {
        let title = window.find("title");
        assert_eq!(title.role(), Some(Role::Heading));
        assert_eq!(title.label(), Some("Reels"));

        let viewer = window.find("reels-viewer");
        assert_eq!(viewer.role(), Some(Role::Group));
        let label = viewer.label().unwrap_or_default();
        assert!(
            label.contains("@creator_0") && label.contains("1 of"),
            "unexpected viewer label: {label}"
        );

        let mute = window.find("reels-mute");
        assert_eq!(mute.role(), Some(Role::Button));
        assert_eq!(mute.label(), Some("Mute"));
        assert_eq!(mute.checked(), Some(true), "starts muted");

        let play_pause = window.find("reels-play-pause");
        assert_eq!(play_pause.label(), Some("Pause"));
    });

    let reports = app.backend.reels_script().played_reports();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].1.muted);
    assert_eq!(reports[0].1.start_ms, 0);
    assert_eq!(reports[0].1.played_ms, 0);
}

#[gpui_kit::test]
async fn every_key_in_the_table_acts_and_held_keys_ignore_repeat(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;

    // Exercise every key in KEYS table.
    assert!(KEYS.iter().any(|(k, _)| *k == "j"));
    app.press(cx, "j");
    wait_for_reel_author(&app, cx, "@creator_1").await;

    app.press(cx, "down");
    wait_for_reel_author(&app, cx, "@creator_2").await;

    app.press(cx, "pagedown");
    wait_for_reel_author(&app, cx, "@creator_3").await;

    app.press(cx, "k");
    wait_for_reel_author(&app, cx, "@creator_2").await;

    app.press(cx, "up");
    wait_for_reel_author(&app, cx, "@creator_1").await;

    app.press(cx, "pageup");
    wait_for_reel_author(&app, cx, "@creator_0").await;

    // Space toggles pause -> Play, then back -> Pause.
    app.press(cx, "space");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-play-pause").label(), Some("Play"));
    });
    app.press(cx, "space");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-play-pause").label(), Some("Pause"));
    });

    // m toggles mute and persists across reels.
    app.press(cx, "m");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-mute").checked(), Some(false));
    });
    assert!(
        app.backend
            .asked()
            .contains(&Asked::RememberReelsMuted(false))
    );
    app.press(cx, "j");
    wait_for_reel_author(&app, cx, "@creator_1").await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-mute").checked(),
            Some(false),
            "mute choice holds across reels"
        );
    });

    // Held repeat key ("j" with is_held = true) moves nothing.
    app.in_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: Keystroke::parse("j").unwrap(),
                is_held: true,
                prefer_character_input: false,
            }),
            cx,
        );
    });
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-author").label(),
            Some("@creator_1"),
            "held key did not advance"
        );
    });
}

#[gpui_kit::test]
async fn a_focused_button_takes_space_and_palette_takes_shortcuts(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;

    // Focusing a button inside reels-viewer by Tab and pressing Space
    // activates that button (Mute) rather than pausing the reel.
    app.in_window(cx, |window, cx| {
        for _ in 0..30 {
            window.press("tab", cx);
            window.render_frame(cx);
            if window.find("reels-mute").focused() == Some(true) {
                break;
            }
        }
        assert_eq!(
            window.find("reels-mute").focused(),
            Some(true),
            "reels-mute is reachable by Tab"
        );
        window.press("space", cx);
    });
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-mute").checked(), Some(false));
        assert_eq!(
            window.find("reels-play-pause").label(),
            Some("Pause"),
            "focused button took Space instead of pausing"
        );
    });

    // Open command palette and type "j", "m" — must NOT affect the reel.
    let palette_key = if cfg!(target_os = "macos") {
        "cmd-k"
    } else {
        "ctrl-k"
    };
    app.press(cx, palette_key);
    app.in_window(cx, |window, cx| {
        assert!(window.try_find("palette").is_some());
        window.input("jm", cx);
    });
    app.press(cx, "escape");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-author").label(), Some("@creator_0"));
        assert_eq!(window.find("reels-mute").checked(), Some(false));
    });
}

#[gpui_kit::test]
async fn wheel_moves_one_reel_per_gesture_and_ignores_burst(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;

    // A burst of three downward wheel events within 200 ms moves only one reel.
    app.in_window(cx, |window, cx| {
        let bounds = window.find("reels-viewer").bounds();
        let center = bounds.center();
        for _ in 0..3 {
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: center,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
                    modifiers: Modifiers::default(),
                    touch_phase: TouchPhase::Moved,
                    ..ScrollEvent::default()
                }),
                cx,
            );
        }
    });
    wait_for_reel_author(&app, cx, "@creator_1").await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-author").label(),
            Some("@creator_1"),
            "burst moved exactly one reel"
        );
    });

    // After 250 ms quiet, the next notch moves to reel 2.
    cx.executor().advance_clock(Duration::from_millis(250));
    app.in_window(cx, |window, cx| {
        let bounds = window.find("reels-viewer").bounds();
        let center = bounds.center();
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: center,
                delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                ..ScrollEvent::default()
            }),
            cx,
        );
    });
    wait_for_reel_author(&app, cx, "@creator_2").await;
}

#[gpui_kit::test]
async fn pausing_on_visibility_sleep_shutdown_never_auto_resumes_and_leaving_cleans_up(
    cx: &mut TestAppContext,
) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;

    // Hidden -> paused; visible again -> stays paused (no auto-resume).
    app.system.say(Event::Visible(false));
    app.until(cx, |window, _| {
        window
            .try_find("reels-play-pause")
            .and_then(|n| n.label().map(str::to_string))
            .as_deref()
            == Some("Play")
    })
    .await;
    app.system.say(Event::Visible(true));
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-play-pause").label(),
            Some("Play"),
            "becoming visible never auto-resumes"
        );
    });

    // Resume manually, then sleep pauses.
    app.press(cx, "space");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-play-pause").label(), Some("Pause"));
    });
    app.system.say(Event::Sleeping);
    app.until(cx, |window, _| {
        window
            .try_find("reels-play-pause")
            .and_then(|n| n.label().map(str::to_string))
            .as_deref()
            == Some("Play")
    })
    .await;

    // Resume manually, then shutdown pauses.
    app.press(cx, "space");
    app.system.say(Event::ShuttingDown);
    app.until(cx, |window, _| {
        window
            .try_find("reels-play-pause")
            .and_then(|n| n.label().map(str::to_string))
            .as_deref()
            == Some("Play")
    })
    .await;

    // Leaving Reels calls leave() on the backend.
    app.click(cx, "rail-home");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert!(
        app.backend
            .reels_script()
            .asked()
            .contains(&ReelsAsked::Leave),
        "leaving Reels notifies backend to clean up"
    );
}

#[gpui_kit::test]
async fn reduce_motion_starts_paused_until_first_play_then_plays_on(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let settings = Settings {
        reduce_motion: true,
        ..Settings::default()
    };
    let app = open_reels(cx, backend, settings).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;

    // Wait until frame 0 is shown while paused under reduce_motion.
    app.until(cx, |window, _| {
        window.try_find("reels-paused-glyph").is_some()
    })
    .await;
    assert!(
        app.backend.reels_script().played_reports().is_empty(),
        "no play report while paused on frame 0"
    );

    // One press plays and sends the play report.
    app.press(cx, "space");
    wait_for_play_reports(&app, cx, 1).await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-play-pause").label(), Some("Pause"));
    });

    // Moving to the next reel stays playing for the rest of the visit.
    app.press(cx, "j");
    wait_for_reel_author(&app, cx, "@creator_1").await;
    wait_for_play_reports(&app, cx, 2).await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-play-pause").label(), Some("Pause"));
    });
}

#[gpui_kit::test]
async fn no_ffmpeg_shows_install_command_and_sends_nothing(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    backend
        .reels_script()
        .no_ffmpeg("winget install Gyan.FFmpeg");
    let app = open_reels(cx, backend, Settings::default()).await;

    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-ffmpeg-command").label(),
            Some("winget install Gyan.FFmpeg")
        );
        assert_eq!(window.find("reels-look-again").label(), Some("Look again"));
    });
    assert!(
        !app.backend
            .reels_script()
            .asked()
            .contains(&ReelsAsked::Enter),
        "nothing sent when ffmpeg is missing"
    );

    // Once ffmpeg is available, clicking "Look again" enters the feed.
    app.backend.reels_script().with_ffmpeg();
    app.click(cx, "reels-look-again");
    wait_for_reel_author(&app, cx, "@creator_0").await;
}

#[gpui_kit::test]
async fn reel_error_end_of_feed_and_push_back_states(cx: &mut TestAppContext) {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.reels_script().with_reels(2);
    backend
        .reels_script()
        .prepare_fails(0, ReelsError::Failed("E1".into()));
    let app = open_reels(cx, backend, Settings::default()).await;

    app.until(cx, |window, _| {
        window.try_find("reels-failed-text").is_some()
            && window.try_find("reels-retry").is_some()
            && window.try_find("reels-next").is_some()
    })
    .await;

    // Move to reel 1 (succeeds), then past the end to End state.
    app.click(cx, "reels-next");
    wait_for_reel_author(&app, cx, "@creator_1").await;
    app.press(cx, "j");
    app.until(cx, |window, _| {
        window.try_find("reels-end-text").is_some()
            && window.try_find("reels-back-to-first").is_some()
    })
    .await;

    // Push-back on enter sets paused-until screen and band status.
    let backend2 = Scripted::with(vec![account(42, "me", true)]);
    let until = Epoch::new(1_800_000_000);
    backend2.reels_script().paused_until(Some(until));
    let app2 = open(cx, backend2);
    app2.until_screen(cx, |screen| *screen == Screen::Home)
        .await;
    app2.click(cx, "rail-reels");
    app2.until_screen(cx, |screen| *screen == Screen::Reels)
        .await;
    app2.until(cx, |window, _| {
        window.try_find("reels-paused-text").is_some()
    })
    .await;
    let status = cx.update(|cx| app2.shell.read(cx).status().cloned());
    assert_eq!(status, Some(Status::Paused { until }));
}
