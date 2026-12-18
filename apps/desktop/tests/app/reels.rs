//! The Reels screen, driven in process on a scripted backend and simulated
//! system: navigation, playback, play/pause, mute persistence, keyboard table,
//! held-key suppression, focus precedence, wheel accumulator, pausing on
//! visibility/sleep/shutdown/leave, reduce-motion first-frame pause, no-ffmpeg,
//! error, push-back, and end-of-feed states. And what is recorded of it: how
//! each reel played, once, and never which reel. A press on a control over
//! the video never pauses it, and a reel stepped back to shows at once.

#![cfg(feature = "testing")]

use std::time::Duration;

use crate::common::{App, open, open_with};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    KeyDownEvent, Keystroke, Modifiers, PlatformInput, Role, ScrollDelta, ScrollEvent,
    TestAppContext, TouchPhase, point, px,
};
use snob_core::Epoch;
use snob_core::telemetry::{AppAction, Event as Recorded, ReelEnd, ReelEvent, StartKind};
use snob_desktop::backend::reels::ReelsError;
use snob_desktop::backend::scripted::reels::{ReelsAsked, invented};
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
async fn the_band_says_reels_are_loading_and_a_screen_reader_stops_hearing_it_once_they_are_in(
    cx: &mut TestAppContext,
) {
    let backend = with_reels(3);
    backend.reels_script().hold_enter(true);
    let app = open_reels(cx, backend, Settings::default()).await;

    app.until(cx, |_, cx| {
        app.shell.read(cx).status() == Some(&Status::LoadingReels)
    })
    .await;
    assert_eq!(app.label_of(cx, "status"), "Loading reels\u{2026}");
    assert_eq!(app.label_of(cx, "announcements"), "Loading reels\u{2026}");

    app.backend.reels_script().release();
    wait_for_reel_author(&app, cx, "@creator_0").await;
    assert_eq!(app.label_of(cx, "status"), "");
    assert_ne!(
        app.label_of(cx, "announcements"),
        "Loading reels\u{2026}",
        "the reel says itself, or nothing is said"
    );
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
    app.press(cx, snob_desktop::ui::keys::PALETTE.binding);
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

async fn play_pause_says(app: &App, cx: &mut TestAppContext, word: &'static str) {
    app.until(cx, move |window, _| {
        window
            .try_find("reels-play-pause")
            .and_then(|n| n.label().map(str::to_string))
            .as_deref()
            == Some(word)
    })
    .await;
}

#[gpui_kit::test]
async fn a_hidden_window_gives_its_reel_back_and_sleep_or_shutdown_do_not_and_leaving_cleans_up(
    cx: &mut TestAppContext,
) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;

    // Hidden -> paused; shown again -> it plays on, having played before.
    app.system.say(Event::Visible(false));
    play_pause_says(&app, cx, "Play").await;
    app.system.say(Event::Visible(true));
    play_pause_says(&app, cx, "Pause").await;

    // Paused by the person before the window went: shown again, still paused.
    app.press(cx, "space");
    play_pause_says(&app, cx, "Play").await;
    app.system.say(Event::Visible(false));
    app.system.say(Event::Visible(true));
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-play-pause").label(),
            Some("Play"),
            "what the person paused stays paused"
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
        let text = window.find("reels-no-ffmpeg-text");
        assert!(
            text.label()
                .is_some_and(|s| s.contains("winget install Gyan.FFmpeg")),
            "expected install command in {:?}",
            text.label()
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
async fn no_ffmpeg_uses_spec_wording_in_english_and_spanish_with_one_command(
    cx: &mut TestAppContext,
) {
    let command = "winget install Gyan.FFmpeg";

    let backend_en = with_reels(4);
    backend_en.reels_script().no_ffmpeg(command);
    let app_en = open_reels(cx, backend_en, Settings::default()).await;
    app_en.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-no-ffmpeg-text").label(),
            Some("Reels need ffmpeg to play. Install it with winget install Gyan.FFmpeg, then restart snob."),
        );
        assert_eq!(window.find("reels-look-again").label(), Some("Look again"));
    });

    let backend_es = with_reels(4);
    backend_es.reels_script().no_ffmpeg(command);
    let settings_es = Settings {
        locale: "es".into(),
        ..Settings::default()
    };
    let app_es = open_reels(cx, backend_es, settings_es).await;
    app_es.in_window(cx, |window, _| {
        let node = window.find("reels-no-ffmpeg-text");
        let text = node.label().unwrap_or("");
        assert_eq!(
            text,
            "Los reels necesitan ffmpeg para reproducirse. Instálalo con winget install Gyan.FFmpeg y reinicia snob.", // i18n-allow
        );
        assert!(!text.contains(" or "), "no English 'or' in Spanish: {text}");
        assert_eq!(
            window.find("reels-look-again").label(),
            Some("Buscar de nuevo"), // i18n-allow
        );
    });
}

#[gpui_kit::test]
async fn share_menu_opens_beside_share_without_covering_video_or_actions(cx: &mut TestAppContext) {
    let backend = with_reels(4);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;

    app.press(cx, "s");
    app.until(cx, |window, _| {
        window.try_find("reels-share-menu").is_some()
    })
    .await;

    let overlaps = |a: gpui_kit::Bounds<gpui_kit::Pixels>,
                    b: gpui_kit::Bounds<gpui_kit::Pixels>| {
        a.left() < b.right() && a.right() > b.left() && a.top() < b.bottom() && a.bottom() > b.top()
    };

    app.in_window(cx, |window, _| {
        let menu = window.find("reels-share-menu").bounds();
        let share = window.find("reels-share").bounds();
        assert!(
            menu.left() >= share.right(),
            "share menu should open to the right of Share: menu={menu:?}, share={share:?}"
        );
        for id in [
            "reels-video",
            "reels-play-pause",
            "reels-like",
            "reels-comments",
            "reels-share",
        ] {
            let other = window.find(id).bounds();
            assert!(
                !overlaps(menu, other),
                "share menu {menu:?} must not cover {id} {other:?}"
            );
        }
    });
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

#[gpui_kit::test]
async fn a_held_key_moves_one_reel_and_likes_once(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;

    // One normal press of "j" advances to reel 1; auto-repeated held presses move nothing.
    app.press(cx, "j");
    wait_for_reel_author(&app, cx, "@creator_1").await;
    for _ in 0..4 {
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
    }
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-author").label(), Some("@creator_1"));
    });

    // One normal press of "l" likes once; auto-repeated held presses send nothing more.
    app.press(cx, "l");
    app.until(cx, |window, _| {
        window.find("reels-like").checked() == Some(true)
    })
    .await;
    for _ in 0..4 {
        app.in_window(cx, |window, cx| {
            window.dispatch_event(
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke: Keystroke::parse("l").unwrap(),
                    is_held: true,
                    prefer_character_input: false,
                }),
                cx,
            );
        });
    }
    assert_eq!(app.backend.reels_script().likes_asked().len(), 1);
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-like").checked(), Some(true));
        // Named as what a press does now, as Home's heart and a story's are.
        assert_eq!(window.find("reels-like").label(), Some("Unlike"));
    });
}

#[gpui_kit::test]
async fn like_toggles_by_tab_coalesces_reverts_on_failure_and_disables_on_push_back(
    cx: &mut TestAppContext,
) {
    let backend = with_reels(6);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;

    // Tab to Like and press Space -> likes without pausing the reel.
    app.in_window(cx, |window, cx| {
        for _ in 0..30 {
            window.press("tab", cx);
            window.render_frame(cx);
            if window.find("reels-like").focused() == Some(true) {
                break;
            }
        }
        assert_eq!(
            window.find("reels-like").focused(),
            Some(true),
            "reels-like is reachable by Tab"
        );
        window.press("space", cx);
    });
    app.until(cx, |window, _| {
        window.find("reels-like").checked() == Some(true)
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-play-pause").label(),
            Some("Pause"),
            "Space on focused Like button does not pause the reel"
        );
    });
    assert_eq!(app.backend.reels_script().likes_asked().len(), 1);
    assert!(app.backend.reels_script().likes_asked()[0].1);

    // Wait for the first like to finish settling before testing coalescing.
    app.until(cx, |_, cx| app.shell.read(cx).announced == "Liked")
        .await;

    // Coalescing while a like is in flight: press unlike (in flight), then like again.
    // Only the initial unlike is sent until it answers, then one follow-up like goes.
    app.backend.reels_script().hold_like(true);
    app.press(cx, "l"); // wants false (sent)
    app.press(cx, "l"); // wants true (coalesced while false is in flight)
    assert_eq!(
        app.backend.reels_script().likes_asked().len(),
        2,
        "at most one like in flight"
    );
    app.backend.reels_script().hold_like(false);
    app.backend.reels_script().release();
    app.until(cx, |_, _| {
        app.backend.reels_script().likes_asked().len() == 3
    })
    .await;
    app.until(cx, |_, cx| app.shell.read(cx).announced == "Liked")
        .await;
    assert_eq!(
        app.backend
            .reels_script()
            .likes_asked()
            .into_iter()
            .map(|(_, w)| w)
            .collect::<Vec<_>>(),
        vec![true, false, true]
    );

    // Failure reverts the heart and announces failure.
    app.backend
        .reels_script()
        .like_fails(Some(ReelsError::Failed("E1".into())));
    app.press(cx, "l");
    app.until(cx, |window, cx| {
        window.find("reels-like").checked() == Some(true)
            && app.shell.read(cx).announced == "The like did not go through."
    })
    .await;

    // Push-back reverts and disables the Like button and updates the band.
    let until = Epoch::new(1_800_000_000);
    app.backend
        .reels_script()
        .like_fails(Some(ReelsError::Paused(Some(until))));
    app.press(cx, "l");
    app.until(cx, |window, _| {
        window.find("reels-like").disabled() == Some(true)
    })
    .await;
    let status = cx.update(|cx| app.shell.read(cx).status().cloned());
    assert_eq!(status, Some(Status::Paused { until }));
}

#[gpui_kit::test]
async fn comments_panel_opens_expands_replies_isolates_input_and_returns_focus(
    cx: &mut TestAppContext,
) {
    let backend = with_reels(6);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;

    // Press "c" to open comments.
    app.press(cx, "c");
    app.until(cx, |window, _| {
        window.try_find("reels-comments-panel").is_some()
            && window.try_find(("reels-comment", 0usize)).is_some()
    })
    .await;

    // No text field inside comments (snob never comments).
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-comments-panel").role(),
            Some(Role::Dialog)
        );
        assert!(
            !gpui_kit::base::test_support::snapshots(window)
                .iter()
                .any(|n| n.role() == Some(Role::TextInput)),
            "comments panel has no text field"
        );
    });

    // Pressing Down and End inside comments scrolls them (never moves to reel 1)
    // and triggers loading the next page of comments.
    app.press(cx, "down");
    app.press(cx, "end");
    app.until(cx, |window, _| {
        window.try_find(("reels-comment", 10usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-author").label(),
            Some("@creator_0"),
            "Down/End inside comments did not advance the reel"
        );
    });

    // Wheel over the comments panel does not advance the reel either.
    app.in_window(cx, |window, cx| {
        let bounds = window.find("reels-comments-panel").bounds();
        let center = bounds.center();
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: center,
                delta: ScrollDelta::Pixels(point(px(0.), px(-80.))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                ..ScrollEvent::default()
            }),
            cx,
        );
    });
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-author").label(), Some("@creator_0"));
    });

    // Expand replies on comment 0.
    app.press(cx, "home");
    app.in_window(cx, |window, cx| {
        window.click(("reels-comment-replies", 0usize), cx);
    });
    app.until(cx, |window, _| {
        window.try_find(("reels-reply", 0usize)).is_some()
    })
    .await;

    // Escape closes comments and returns focus to the Comments button.
    app.press(cx, "escape");
    app.until(cx, |window, _| {
        window.try_find("reels-comments-panel").is_none()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-comments").focused(),
            Some(true),
            "focus returns to Comments button on close"
        );
    });

    // Comments off state renders cleanly on next reel.
    app.backend.reels_script().comments_disabled(true);
    app.press(cx, "j");
    wait_for_reel_author(&app, cx, "@creator_1").await;
    app.press(cx, "c");
    app.until(cx, |window, _| {
        window
            .try_find("reels-comments-off")
            .and_then(|n| n.label().map(str::to_string))
            .as_deref()
            == Some("Comments are off for this reel.")
    })
    .await;
}

#[gpui_kit::test]
async fn share_menu_copies_clean_link_saves_and_handles_missing_downloads(cx: &mut TestAppContext) {
    let backend = with_reels(4);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;

    // Open share menu with "s" and click Copy link.
    app.press(cx, "s");
    app.until(cx, |window, _| {
        window.try_find("reels-share-menu").is_some()
    })
    .await;
    app.click(cx, "reels-copy-link");
    app.until(cx, |window, _| {
        window.try_find("reels-share-menu").is_none()
    })
    .await;
    let copied = app.system.clipboard().expect("link on clipboard");
    assert!(
        copied.starts_with("https://www.instagram.com/reel/") && copied.ends_with('/'),
        "unexpected link: {copied}"
    );
    assert!(!copied.contains('?'), "no query params in copied link");
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("reels-share").focused(),
            Some(true),
            "focus returns to Share button on close"
        );
    });

    // Save to Downloads -> Saved, then second save -> Already in Downloads.
    app.press(cx, "s");
    app.until(cx, |window, _| window.try_find("reels-download").is_some())
        .await;
    app.click(cx, "reels-download");
    app.until(cx, |_, cx| {
        app.shell
            .read(cx)
            .announced
            .starts_with("Saved to Downloads as ")
    })
    .await;
    assert_eq!(app.backend.reels_script().saves_asked().len(), 1);

    app.press(cx, "s");
    app.until(cx, |window, _| window.try_find("reels-download").is_some())
        .await;
    app.click(cx, "reels-download");
    app.until(cx, |_, cx| {
        app.shell.read(cx).announced == "Already in Downloads"
    })
    .await;

    // When System::downloads() is None, shows reels-no-downloads and offers Choose folder.
    let chosen = std::env::temp_dir().join("snob-chosen-reels-folder");
    app.system.set_downloads(None);
    app.system.set_chosen_folder(Some(chosen.clone()));
    app.press(cx, "s");
    app.until(cx, |window, _| window.try_find("reels-download").is_some())
        .await;
    app.click(cx, "reels-download");
    app.until(cx, |window, _| {
        window.try_find("reels-no-downloads-text").is_some()
            && window.try_find("reels-choose-folder").is_some()
    })
    .await;
    app.click(cx, "reels-choose-folder");
    app.until(cx, |_, _| {
        app.backend
            .reels_script()
            .saves_asked()
            .iter()
            .any(|(_, dir)| dir == &chosen)
    })
    .await;
}

/// The reels played recorded so far: how each ended and started, its frames
/// and whether it was muted.
fn reels_played(backend: &Scripted) -> Vec<(ReelEnd, StartKind, u32, bool)> {
    backend
        .recorded()
        .into_iter()
        .filter_map(|event| match event {
            Recorded::ReelPlayed {
                ended,
                start,
                frames,
                muted,
                ..
            } => Some((ended, start, frames, muted)),
            _ => None,
        })
        .collect()
}

fn reels_seen(backend: &Scripted, what: ReelEvent) -> usize {
    backend
        .recorded()
        .iter()
        .filter(|event| **event == Recorded::Reel { what })
        .count()
}

#[gpui_kit::test]
async fn a_reel_played_is_recorded_once_with_how_it_started_and_ended(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;
    assert!(
        reels_played(&app.backend).is_empty(),
        "nothing while it plays"
    );

    app.press(cx, "j");
    wait_for_reel_author(&app, cx, "@creator_1").await;
    wait_for_play_reports(&app, cx, 2).await;
    app.until(cx, |_, _| !reels_played(&app.backend).is_empty())
        .await;
    let played = reels_played(&app.backend);
    assert_eq!(played.len(), 1, "{played:?}");
    let (ended, start, frames, muted) = played[0];
    assert_eq!(ended, ReelEnd::Next);
    assert_eq!(
        start,
        StartKind::Cold,
        "the first reel is started on demand"
    );
    assert!(frames >= 1);
    assert!(muted, "every reel starts muted");

    app.click(cx, "rail-home");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |_, _| reels_played(&app.backend).len() >= 2)
        .await;
    let played = reels_played(&app.backend);
    assert_eq!(played.len(), 2, "{played:?}");
    assert_eq!(played[1].0, ReelEnd::Left);
    assert_eq!(reels_seen(&app.backend, ReelEvent::Shown), 2);
}

#[gpui_kit::test]
async fn moving_through_reels_records_no_id_of_them(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;
    for (n, author) in ["@creator_1", "@creator_2", "@creator_3"]
        .iter()
        .enumerate()
    {
        app.press(cx, "j");
        wait_for_reel_author(&app, cx, author).await;
        wait_for_play_reports(&app, cx, n + 2).await;
    }
    app.press(cx, "k");
    wait_for_reel_author(&app, cx, "@creator_2").await;
    wait_for_play_reports(&app, cx, 5).await;
    app.press(cx, "c");
    app.until(cx, |_, _| {
        reels_seen(&app.backend, ReelEvent::CommentsOpened) == 1
    })
    .await;
    app.click(cx, "rail-home");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |_, _| reels_played(&app.backend).len() >= 5)
        .await;

    let ended: Vec<ReelEnd> = reels_played(&app.backend)
        .into_iter()
        .map(|(ended, ..)| ended)
        .collect();
    assert_eq!(
        ended,
        [
            ReelEnd::Next,
            ReelEnd::Next,
            ReelEnd::Next,
            ReelEnd::Previous,
            ReelEnd::Left
        ]
    );
    let recorded = serde_json::to_string(&app.backend.recorded()).unwrap();
    for item in invented(12) {
        for told in [
            item.id.get().to_string(),
            item.code.clone(),
            item.author.clone(),
            item.caption.clone().unwrap_or_default(),
        ] {
            assert!(
                !recorded.contains(&told),
                "{told} is in what was recorded: {recorded}"
            );
        }
    }
    assert!(!recorded.contains("creator"), "{recorded}");
}

/// The controls recorded so far.
fn actions(backend: &Scripted) -> Vec<AppAction> {
    backend
        .recorded()
        .into_iter()
        .filter_map(|event| match event {
            Recorded::Action { action, .. } => Some(action),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
async fn a_press_on_the_mute_button_over_the_video_never_pauses_it(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;

    app.click(cx, "reels-mute");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-mute").checked(), Some(false));
        assert_eq!(window.find("reels-play-pause").label(), Some("Pause"));
        assert!(window.try_find("reels-paused-glyph").is_none());
    });
    let actions = actions(&app.backend);
    assert!(actions.contains(&AppAction::ReelsToggleMute), "{actions:?}");
    assert!(
        !actions.contains(&AppAction::ReelsTogglePause),
        "{actions:?}"
    );

    // A press on the video itself still pauses it.
    app.click(cx, "reels-video");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-play-pause").label(), Some("Play"));
    });
}

#[gpui_kit::test]
async fn a_reel_stepped_back_to_shows_at_once_and_starts_warm(cx: &mut TestAppContext) {
    let backend = with_reels(12);
    let app = open_reels(cx, backend, Settings::default()).await;
    wait_for_reel_author(&app, cx, "@creator_0").await;
    wait_for_play_reports(&app, cx, 1).await;
    app.press(cx, "j");
    wait_for_reel_author(&app, cx, "@creator_1").await;
    wait_for_play_reports(&app, cx, 2).await;
    // The reels beside one are started once it has settled.
    let settled = std::time::Instant::now() + snob_desktop::player::pace::NEIGHBORS_AFTER * 3;
    app.until(cx, |_, _| std::time::Instant::now() >= settled)
        .await;

    // Its streams not opened yet, the reel before is still drawn at once,
    // with no loading state.
    let reels = app.backend.reels_script();
    reels.hold_prepare(true);
    app.press(cx, "k");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("reels-author").label(), Some("@creator_0"));
        assert!(
            window.try_find("reels-kept").is_some(),
            "the last frame shown of it is drawn"
        );
        assert!(window.try_find("reels-loading-label").is_none());
    });
    reels.hold_prepare(false);
    reels.release();
    wait_for_play_reports(&app, cx, 3).await;

    app.click(cx, "rail-home");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |_, _| reels_played(&app.backend).len() >= 3)
        .await;
    let played = reels_played(&app.backend);
    assert_eq!(played[1].0, ReelEnd::Previous, "{played:?}");
    assert_eq!(played[2].0, ReelEnd::Left, "{played:?}");
    assert_ne!(
        played[2].1,
        StartKind::Cold,
        "the reel before was started ahead: {played:?}"
    );
}
