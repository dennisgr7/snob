//! The story viewer, driven in process on the scripted backend and a
//! simulated system: what opens it and what it asks then (one read, and
//! what it shows of the item it is at), going on by itself or staying, each
//! key of its table, a press held, the sound it shares with Reels, its
//! options, the way out and where focus goes back, and every cause that
//! pauses it or lets go of it. **Nothing it asks marks a story as seen**:
//! the backend it asks has no such call.

#![cfg(feature = "testing")]

use std::time::Duration;

use crate::common::{App, focused, open_with};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    KeyDownEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, Role, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase, point, px,
};
use snob_core::telemetry::{AppAction, Event as Recorded};
use snob_core::{Epoch, Pk};
use snob_desktop::backend::scripted::stories::{Kind, NEWEST, StoriesAsked};
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::backend::stories::{Open, StoriesError, StoryId, Whole};
use snob_desktop::state::flow::Screen;
use snob_desktop::state::status::Status;
use snob_desktop::state::stories::{KEYS, KeyAction};
use snob_desktop::system::{Event, Settings};

/// `someone` (9001), who has a story up and three highlights, signed in.
/// Stories stay until the person goes on, so no wait of a test moves one.
fn someone() -> Scripted {
    let backend = Scripted::with(vec![account(9001, "someone", true)]);
    backend.stories_advance(false);
    backend
}

/// The profile of the account in use, an hour after its newest story.
async fn profile(cx: &mut TestAppContext, backend: Scripted, settings: Settings) -> App {
    cx.executor().allow_parking();
    let app = open_with(cx, backend, settings);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.update(|cx| snob_desktop::ui::now::fix_now(Epoch::new(NEWEST + 3_600), cx));
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    app
}

/// Waits until the card shown is named `label`.
async fn card_says(app: &App, cx: &mut TestAppContext, label: &str) {
    let want = label.to_string();
    app.until(cx, |window, _| {
        window
            .try_find("stories-card")
            .and_then(|card| card.label().map(str::to_string))
            .is_some_and(|label| label == want)
    })
    .await;
}

/// Waits until the viewer has come in: its controls are there to press.
async fn arrived(app: &App, cx: &mut TestAppContext) {
    app.until(cx, |window, _| {
        window.try_find("stories-play-pause").is_some()
    })
    .await;
}

async fn until_shown(app: &App, cx: &mut TestAppContext, id: &'static str) {
    app.until(cx, |window, _| window.try_find(id).is_some())
        .await;
}

async fn until_gone(app: &App, cx: &mut TestAppContext, id: &'static str) {
    app.until(cx, |window, _| window.try_find(id).is_none())
        .await;
}

async fn until_said(app: &App, cx: &mut TestAppContext, said: &str) {
    let want = said.to_string();
    app.until(cx, |_, cx| {
        app.shell.read(cx).announced.to_string().contains(&want)
    })
    .await;
}

/// The story of the account in use, opened from its picture.
async fn story(cx: &mut TestAppContext, backend: Scripted, settings: Settings) -> App {
    let app = profile(cx, backend, settings).await;
    app.click(cx, "profile-picture");
    app.click(cx, "profile-open-story");
    until_shown(&app, cx, "stories-viewer").await;
    app
}

/// The highlight `at` of the account in use, opened from its cover.
async fn highlight(cx: &mut TestAppContext, backend: Scripted, at: usize) -> App {
    let app = profile(cx, backend, Settings::default()).await;
    app.in_window(cx, |window, cx| window.click(("profile-highlight", at), cx));
    until_shown(&app, cx, "stories-viewer").await;
    app
}

fn label_of(app: &App, cx: &mut TestAppContext, id: &'static str) -> String {
    app.label_of(cx, id)
}

fn tray() -> Vec<String> {
    (0..3).map(|at| format!("1790000000000000{at}")).collect()
}

#[gpui_kit::test]
async fn the_story_opens_from_the_picture_in_one_read_and_shows_each_item_as_it_comes(
    cx: &mut TestAppContext,
) {
    let backend = someone();
    let app = profile(cx, backend.clone(), Settings::default()).await;
    assert_eq!(
        label_of(&app, cx, "profile-picture"),
        "Profile picture of @someone, with a story"
    );
    app.click(cx, "profile-picture");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("profile-menu").role(), Some(Role::Menu));
        assert_eq!(
            window.find("profile-open-story").role(),
            Some(Role::MenuItem)
        );
    });
    let before = backend.asked().len();
    app.click(cx, "profile-open-story");
    card_says(&app, cx, "Story 1 of 3").await;
    arrived(&app, cx).await;

    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-menu").is_none());
        let viewer = window.find("stories-viewer");
        assert_eq!(viewer.role(), Some(Role::Dialog));
        assert_eq!(viewer.label(), Some("Stories of @someone"));
        assert_eq!(window.find("stories-account").label(), Some("@someone"));
        assert_eq!(window.find("stories-name").label(), Some("someone"));
        assert_eq!(window.find("stories-age").label(), Some("3 h"));
        assert_eq!(
            window.find("stories-song").label(),
            Some("Song: Night Drive · The Invented")
        );
        assert_eq!(
            window.find("stories-segments").label(),
            Some("Story 1 of 3")
        );
        assert_eq!(window.find("stories-close").role(), Some(Role::Button));
        assert_eq!(window.find("stories-next").label(), Some("Next story"));
        assert!(
            window.try_find("stories-previous").is_none(),
            "nothing is before the first"
        );
        assert!(
            window.try_find(("stories-beside", 0usize)).is_none(),
            "what is up now is one card"
        );
        assert!(
            window.try_find("stories-mute").is_none(),
            "a photo has no sound"
        );
    });
    let stories = backend.stories_script();
    assert_eq!(
        stories.asked(),
        vec![
            StoriesAsked::Open {
                who: Pk::new(9001),
                viewer: Pk::new(9001),
                on: Open::Stories,
                tray: tray(),
            },
            StoriesAsked::Prepare(StoryId(1)),
        ],
        "one read, and the item shown"
    );
    assert_eq!(
        backend.asked().len(),
        before,
        "nothing else was asked of the backend"
    );

    app.click(cx, "stories-next");
    card_says(&app, cx, "Story 2 of 3").await;
    until_shown(&app, cx, "stories-mute").await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("stories-reshared").label(),
            Some("Reshared from @another_account")
        );
        assert_eq!(
            window.find(("stories-mention", 0usize)).label(),
            Some("Mentions @a_friend")
        );
        assert_eq!(window.find("stories-mute").checked(), Some(true));
        assert_eq!(
            window.find("stories-previous").label(),
            Some("Previous story")
        );
    });

    app.press(cx, "right");
    card_says(&app, cx, "Story 3 of 3").await;
    until_shown(&app, cx, "stories-made-with").await;
    assert_eq!(
        label_of(&app, cx, "stories-made-with"),
        "Made with Ray-Ban Meta glasses"
    );
    assert_eq!(
        stories.asked()[1..],
        [
            StoriesAsked::Prepare(StoryId(1)),
            StoriesAsked::Prepare(StoryId(2)),
            StoriesAsked::Prepare(StoryId(3)),
        ],
        "each item is fetched when it is the one shown"
    );
}

#[gpui_kit::test]
async fn a_highlight_opens_the_carousel_at_its_card_and_a_card_beside_it_goes_to_it(
    cx: &mut TestAppContext,
) {
    let backend = someone();
    let app = highlight(cx, backend.clone(), 1).await;
    card_says(&app, cx, "Food, story 1 of 3").await;
    arrived(&app, cx).await;
    until_shown(&app, cx, "stories-next").await;
    app.until(cx, |window, _| {
        window.try_find(("stories-beside", 2usize)).is_some()
    })
    .await;

    app.in_window(cx, |window, _| {
        assert_eq!(window.find("stories-name").label(), Some("Food"));
        let before = window.find(("stories-beside", 0usize));
        assert_eq!(before.role(), Some(Role::Button));
        assert_eq!(before.label(), Some("Highlight: Trips, 2 w"));
        assert_eq!(
            window.find(("stories-beside", 2usize)).label(),
            Some("Highlight: 35mm, 1 h")
        );
        let card = window.find("stories-card").bounds();
        assert!(
            before.bounds().right() < card.left(),
            "before it, at its left"
        );
        assert!(
            before.bounds().size.height < card.size.height,
            "and smaller"
        );
    });
    let stories = backend.stories_script();
    assert_eq!(
        stories.asked(),
        vec![
            StoriesAsked::Open {
                who: Pk::new(9001),
                viewer: Pk::new(9001),
                on: Open::Highlight(tray()[1].clone()),
                tray: tray(),
            },
            StoriesAsked::Prepare(StoryId(4)),
        ]
    );

    app.in_window(cx, |window, cx| {
        window.click(("stories-beside", 2usize), cx)
    });
    card_says(&app, cx, "35mm, story 1 of 3").await;
    assert!(
        !stories
            .asked()
            .iter()
            .any(|asked| matches!(asked, StoriesAsked::More(_))),
        "the read that opened it brought the cards beside it"
    );

    app.press(cx, "escape");
    until_gone(&app, cx, "stories-viewer").await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("profile-highlight", 2usize)).focused(),
            Some(true),
            "focus is on the highlight it went to, where it goes back"
        );
    });
    assert_eq!(stories.asked().last(), Some(&StoriesAsked::Close));
}

/// Turns the wheel one notch at `at`: down the page with `down`, else up.
fn turn_the_wheel(app: &App, cx: &mut TestAppContext, at: Point<Pixels>, down: bool) {
    let by = if down { -60. } else { 60. };
    app.in_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                modifiers: Modifiers::default(),
                touch_phase: TouchPhase::Moved,
                ..ScrollEvent::default()
            }),
            cx,
        );
    });
}

#[gpui_kit::test]
async fn the_wheel_goes_one_highlight_a_gesture_over_the_card_and_over_the_stage(
    cx: &mut TestAppContext,
) {
    let app = highlight(cx, someone(), 0).await;
    card_says(&app, cx, "Trips, story 1 of 3").await;
    arrived(&app, cx).await;
    let (card, stage) = app.in_window(cx, |window, _| {
        let card = window.find("stories-card").bounds();
        let stage = window.find("stories-viewer").bounds();
        // Left of every card, on the stage itself.
        let beside = point(stage.left() + px(4.), stage.center().y);
        (card.center(), beside)
    });

    // One gesture's burst is one card, as in Reels.
    for _ in 0..3 {
        turn_the_wheel(&app, cx, card, true);
    }
    card_says(&app, cx, "Food, story 1 of 3").await;
    cx.executor().advance_clock(Duration::from_millis(250));
    turn_the_wheel(&app, cx, stage, true);
    card_says(&app, cx, "35mm, story 1 of 3").await;
    cx.executor().advance_clock(Duration::from_millis(250));
    turn_the_wheel(&app, cx, card, false);
    card_says(&app, cx, "Food, story 1 of 3").await;

    // And over a card beside the one shown.
    cx.executor().advance_clock(Duration::from_millis(250));
    let beside = app.in_window(cx, |window, _| {
        window.find(("stories-beside", 0usize)).bounds().center()
    });
    turn_the_wheel(&app, cx, beside, false);
    card_says(&app, cx, "Trips, story 1 of 3").await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("stories-viewer").is_some(), "still open");
    });
}

#[gpui_kit::test]
async fn stories_go_on_by_themselves_and_the_viewer_closes_after_the_last(cx: &mut TestAppContext) {
    let backend = someone();
    backend.stories_advance(true);
    backend
        .stories_script()
        .with_stories(&[Kind::Photo, Kind::Photo]);
    let app = story(cx, backend.clone(), Settings::default()).await;
    card_says(&app, cx, "Story 1 of 2").await;

    cx.executor().advance_clock(Duration::from_secs(5));
    card_says(&app, cx, "Story 2 of 2").await;

    cx.executor().advance_clock(Duration::from_secs(5));
    until_gone(&app, cx, "stories-viewer").await;
    assert!(focused(&app, cx, "profile-picture"), "focus is back");
    assert_eq!(
        backend.stories_script().asked().last(),
        Some(&StoriesAsked::Close)
    );
}

#[gpui_kit::test]
async fn a_video_plays_to_its_end_and_the_viewer_goes_on(cx: &mut TestAppContext) {
    let backend = someone();
    backend.stories_advance(true);
    backend
        .stories_script()
        .with_stories(&[Kind::Video(1), Kind::Photo]);
    let app = story(cx, backend, Settings::default()).await;
    card_says(&app, cx, "Story 1 of 2").await;
    card_says(&app, cx, "Story 2 of 2").await;
}

#[gpui_kit::test]
async fn with_going_on_off_a_story_stays_until_the_person_goes_on_and_that_is_remembered(
    cx: &mut TestAppContext,
) {
    let backend = someone();
    backend.stories_advance(true);
    backend
        .stories_script()
        .with_stories(&[Kind::Photo, Kind::Photo]);
    let app = story(cx, backend.clone(), Settings::default()).await;
    card_says(&app, cx, "Story 1 of 2").await;
    arrived(&app, cx).await;
    assert_eq!(
        app.in_window(cx, |window, _| window.find("stories-advance").checked()),
        Some(true)
    );

    app.press(cx, "a");
    assert_eq!(
        app.in_window(cx, |window, _| window.find("stories-advance").checked()),
        Some(false)
    );
    assert!(
        backend
            .asked()
            .contains(&Asked::RememberStoriesAdvance(false))
    );
    until_said(&app, cx, "Each story stays until you go on").await;
    cx.executor().advance_clock(Duration::from_secs(30));
    card_says(&app, cx, "Story 1 of 2").await;

    app.press(cx, "right");
    card_says(&app, cx, "Story 2 of 2").await;
    app.press(cx, "left");
    card_says(&app, cx, "Story 1 of 2").await;

    // On again, it goes on from where the story was.
    app.click(cx, "stories-advance");
    assert!(
        backend
            .asked()
            .contains(&Asked::RememberStoriesAdvance(true))
    );
    cx.executor().advance_clock(Duration::from_secs(5));
    card_says(&app, cx, "Story 2 of 2").await;
}

#[gpui_kit::test]
async fn every_key_of_the_table_acts_and_a_key_held_moves_nothing(cx: &mut TestAppContext) {
    let backend = someone();
    let app = highlight(cx, backend.clone(), 1).await;
    card_says(&app, cx, "Food, story 1 of 3").await;
    arrived(&app, cx).await;

    // Where each key leaves the carousel: the card and the story of it.
    let titles = ["Trips", "Food", "35mm"];
    let (mut card, mut item) = (1usize, 1usize);
    for (key, action) in KEYS {
        match action {
            KeyAction::NextStory => {
                app.press(cx, key);
                item += 1;
                card_says(&app, cx, &format!("{}, story {item} of 3", titles[card])).await;
            }
            KeyAction::PreviousStory => {
                app.press(cx, key);
                item -= 1;
                card_says(&app, cx, &format!("{}, story {item} of 3", titles[card])).await;
            }
            KeyAction::NextCard => {
                app.press(cx, key);
                card = (card + 1).min(titles.len() - 1);
                card_says(&app, cx, &format!("{}, story 1 of 3", titles[card])).await;
            }
            KeyAction::PreviousCard => {
                app.press(cx, key);
                card = card.saturating_sub(1);
                card_says(&app, cx, &format!("{}, story 1 of 3", titles[card])).await;
            }
            KeyAction::TogglePause => {
                // The card before may still be loading its story.
                arrived(&app, cx).await;
                app.press(cx, key);
                assert_eq!(label_of(&app, cx, "stories-play-pause"), "Play");
                app.press(cx, key);
                assert_eq!(label_of(&app, cx, "stories-play-pause"), "Pause");
            }
            KeyAction::ToggleMute => {
                app.press(cx, key);
                assert!(backend.asked().contains(&Asked::RememberReelsMuted(false)));
                app.press(cx, key);
                assert!(backend.asked().contains(&Asked::RememberReelsMuted(true)));
            }
            KeyAction::ToggleAdvance => {
                app.press(cx, key);
                assert!(
                    backend
                        .asked()
                        .contains(&Asked::RememberStoriesAdvance(true))
                );
                app.press(cx, key);
                assert_eq!(
                    backend.asked().last(),
                    Some(&Asked::RememberStoriesAdvance(false))
                );
            }
            KeyAction::ToggleLike => {
                // Opened from a profile: no heart, and nothing is liked.
                app.press(cx, key);
                cx.run_until_parked();
                assert!(app.in_window(cx, |window, _| window.try_find("stories-like").is_none()));
                assert!(
                    !backend
                        .stories_script()
                        .asked()
                        .iter()
                        .any(|asked| matches!(asked, StoriesAsked::Like(..)))
                );
            }
            KeyAction::OpenMenu => {
                app.press(cx, key);
                until_shown(&app, cx, "stories-menu").await;
                app.press(cx, key);
                until_gone(&app, cx, "stories-menu").await;
            }
        }
    }

    app.in_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: Keystroke::parse("right").unwrap(),
                is_held: true,
                prefer_character_input: false,
            }),
            cx,
        );
    });
    assert_eq!(
        label_of(&app, cx, "stories-card"),
        format!("{}, story 1 of 3", titles[card])
    );
    assert_eq!((card, item), (0, 1), "every way of the table was taken");
    // Opened from a profile: nothing it showed is told, whatever Incognito
    // says.
    assert!(
        !backend
            .stories_script()
            .asked()
            .iter()
            .any(|asked| matches!(asked, StoriesAsked::LookedAt(..)))
    );
}

/// The middle of the card shown.
fn middle_of_the_card(app: &App, cx: &mut TestAppContext) -> gpui_kit::Point<gpui_kit::Pixels> {
    app.in_window(cx, |window, _| {
        window.find("stories-card").bounds().center()
    })
}

fn press_down(app: &App, cx: &mut TestAppContext, position: gpui_kit::Point<gpui_kit::Pixels>) {
    app.in_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
    });
}

fn press_up(app: &App, cx: &mut TestAppContext, position: gpui_kit::Point<gpui_kit::Pixels>) {
    app.in_window(cx, |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
            cx,
        );
    });
}

#[gpui_kit::test]
async fn a_press_held_holds_the_story_and_a_click_pauses_it(cx: &mut TestAppContext) {
    let backend = someone();
    backend.stories_advance(true);
    backend
        .stories_script()
        .with_stories(&[Kind::Photo, Kind::Photo]);
    let app = story(cx, backend, Settings::default()).await;
    card_says(&app, cx, "Story 1 of 2").await;
    arrived(&app, cx).await;
    let at = middle_of_the_card(&app, cx);

    // Held, its time stops for as long as the press lasts.
    press_down(&app, cx, at);
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.executor().advance_clock(Duration::from_secs(30));
    card_says(&app, cx, "Story 1 of 2").await;
    press_up(&app, cx, at);
    until_shown(&app, cx, "stories-play-pause").await;
    assert_eq!(
        label_of(&app, cx, "stories-play-pause"),
        "Pause",
        "a hold let go is no click"
    );

    // A click pauses, and another plays.
    press_down(&app, cx, at);
    press_up(&app, cx, at);
    assert_eq!(label_of(&app, cx, "stories-play-pause"), "Play");
    assert!(
        app.in_window(cx, |window, _| window.try_find("stories-waits").is_some()),
        "the play drawing says it waits"
    );
    cx.executor().advance_clock(Duration::from_secs(30));
    card_says(&app, cx, "Story 1 of 2").await;
    press_down(&app, cx, at);
    press_up(&app, cx, at);
    assert_eq!(label_of(&app, cx, "stories-play-pause"), "Pause");

    cx.executor().advance_clock(Duration::from_secs(5));
    card_says(&app, cx, "Story 2 of 2").await;
}

#[gpui_kit::test]
async fn the_sound_is_the_one_reels_has_and_is_remembered(cx: &mut TestAppContext) {
    let backend = someone();
    backend.stories_script().with_stories(&[Kind::Video(30)]);
    let app = story(cx, backend.clone(), Settings::default()).await;
    card_says(&app, cx, "Story 1 of 1").await;
    until_shown(&app, cx, "stories-mute").await;
    app.in_window(cx, |window, _| {
        let mute = window.find("stories-mute");
        assert_eq!(mute.label(), Some("Mute"));
        assert_eq!(mute.checked(), Some(true), "muted, as Reels starts");
    });

    app.click(cx, "stories-mute");
    assert_eq!(
        app.in_window(cx, |window, _| window.find("stories-mute").checked()),
        Some(false)
    );
    assert!(backend.asked().contains(&Asked::RememberReelsMuted(false)));
    until_said(&app, cx, "Sound on").await;

    app.click(cx, "stories-close");
    until_gone(&app, cx, "stories-viewer").await;
    app.click(cx, "profile-picture");
    app.click(cx, "profile-open-story");
    until_shown(&app, cx, "stories-mute").await;
    assert_eq!(
        app.in_window(cx, |window, _| window.find("stories-mute").checked()),
        Some(false),
        "the choice holds"
    );
}

#[gpui_kit::test]
async fn the_options_copy_the_link_open_the_browser_and_keep_copies(cx: &mut TestAppContext) {
    let backend = someone();
    let app = story(cx, backend.clone(), Settings::default()).await;
    card_says(&app, cx, "Story 1 of 3").await;
    arrived(&app, cx).await;
    let stories = backend.stories_script();
    let address = "https://www.instagram.com/stories/someone/3800000000000000001/";

    app.click(cx, "stories-options");
    until_shown(&app, cx, "stories-menu").await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("stories-menu").role(), Some(Role::Menu));
        assert_eq!(window.find("stories-options").expanded(), Some(true));
        assert_eq!(
            window.find("stories-save").label(),
            Some("Save this story to Downloads")
        );
        assert_eq!(
            window.find("stories-save-all").label(),
            Some("Save every story to Downloads")
        );
        assert!(
            window.try_find("stories-save-tray").is_none(),
            "what is up now has no highlights to save"
        );
        assert_eq!(
            window.find("stories-open-browser").label(),
            Some("Open on Instagram. In your browser, where Instagram counts it as seen.")
        );
    });
    app.click(cx, "stories-copy-link");
    until_gone(&app, cx, "stories-menu").await;
    assert_eq!(app.system.clipboard().as_deref(), Some(address));
    assert!(focused(&app, cx, "stories-options"), "focus is back");
    until_said(&app, cx, "Link copied").await;

    app.press(cx, "s");
    until_shown(&app, cx, "stories-menu").await;
    app.click(cx, "stories-open-browser");
    until_gone(&app, cx, "stories-menu").await;
    assert_eq!(app.system.links().last().map(String::as_str), Some(address));

    app.press(cx, "s");
    until_shown(&app, cx, "stories-menu").await;
    app.click(cx, "stories-save");
    until_said(&app, cx, "Saved as story-3800000000000000001.jpg").await;
    app.press(cx, "s");
    until_shown(&app, cx, "stories-menu").await;
    app.click(cx, "stories-save");
    until_said(&app, cx, "Already saved there").await;

    app.press(cx, "s");
    until_shown(&app, cx, "stories-menu").await;
    app.click(cx, "stories-save-all");
    until_said(&app, cx, "3 saved").await;
    assert!(stories.asked().iter().any(|asked| matches!(
        asked,
        StoriesAsked::SaveAll(Whole::Reel(id), _) if id == "9001"
    )));

    // With no Downloads folder, a copy asks where.
    let chosen = std::env::temp_dir().join("snob-chosen-stories-folder");
    app.system.set_downloads(None);
    app.system.set_chosen_folder(Some(chosen.clone()));
    app.press(cx, "s");
    until_shown(&app, cx, "stories-menu").await;
    app.click(cx, "stories-save");
    until_shown(&app, cx, "stories-no-downloads").await;
    app.click(cx, "stories-save");
    app.until(cx, |_, _| {
        stories
            .asked()
            .contains(&StoriesAsked::Save(StoryId(1), chosen.clone()))
    })
    .await;
}

#[gpui_kit::test]
async fn saving_every_highlight_says_it_takes_a_while_and_can_be_stopped(cx: &mut TestAppContext) {
    let backend = someone();
    let stories = backend.stories_script();
    stories
        .hold_save_all(true)
        .save_all_outcome(Some(Err(StoriesError::Failed("stopped".into()))));
    let app = highlight(cx, backend.clone(), 0).await;
    card_says(&app, cx, "Trips, story 1 of 3").await;
    arrived(&app, cx).await;

    app.press(cx, "s");
    until_shown(&app, cx, "stories-menu").await;
    assert_eq!(
        label_of(&app, cx, "stories-save-all"),
        "Save this highlight to Downloads"
    );
    app.click(cx, "stories-save-tray");
    until_shown(&app, cx, "stories-stop-saving").await;
    assert_eq!(
        label_of(&app, cx, "stories-notice"),
        "Saving every highlight. This takes a while."
    );
    assert!(
        stories
            .asked()
            .iter()
            .any(|asked| matches!(asked, StoriesAsked::SaveAll(Whole::Tray, _)))
    );

    app.click(cx, "stories-stop-saving");
    assert!(stories.save_all_stopped());
    stories.release();
    until_said(&app, cx, "Saving stopped.").await;
}

#[gpui_kit::test]
async fn escape_closes_the_options_then_the_viewer_and_focus_goes_back(cx: &mut TestAppContext) {
    let backend = someone();
    let app = story(cx, backend.clone(), Settings::default()).await;
    card_says(&app, cx, "Story 1 of 3").await;
    arrived(&app, cx).await;

    app.click(cx, "stories-options");
    until_shown(&app, cx, "stories-menu").await;
    app.press(cx, "escape");
    until_gone(&app, cx, "stories-menu").await;
    assert!(
        app.in_window(cx, |window, _| window.try_find("stories-viewer").is_some()),
        "the options alone closed"
    );
    assert!(focused(&app, cx, "stories-options"));

    app.press(cx, "escape");
    until_gone(&app, cx, "stories-viewer").await;
    assert!(focused(&app, cx, "profile-picture"), "focus is back");
    assert_eq!(
        backend.stories_script().asked().last(),
        Some(&StoriesAsked::Close)
    );
    let recorded = backend.recorded();
    for action in [
        AppAction::OpenStory,
        AppAction::StoriesOpenMenu,
        AppAction::StoriesCloseMenu,
        AppAction::StoriesClose,
    ] {
        assert!(
            recorded.iter().any(
                |event| matches!(event, Recorded::Action { action: done, .. } if *done == action)
            ),
            "{action:?} is recorded"
        );
    }
    let written = serde_json::to_string(&recorded).unwrap();
    for never in ["someone", "9001", "3800000000000000001"] {
        assert!(!written.contains(never), "{never} is never recorded");
    }
}

#[gpui_kit::test]
async fn under_reduce_motion_it_opens_paused_until_the_first_play(cx: &mut TestAppContext) {
    let backend = someone();
    backend.stories_advance(true);
    backend
        .stories_script()
        .with_stories(&[Kind::Photo, Kind::Photo]);
    let settings = Settings {
        reduce_motion: true,
        ..Settings::default()
    };
    let app = story(cx, backend, settings).await;
    card_says(&app, cx, "Story 1 of 2").await;
    arrived(&app, cx).await;
    assert_eq!(label_of(&app, cx, "stories-play-pause"), "Play");
    cx.executor().advance_clock(Duration::from_secs(30));
    card_says(&app, cx, "Story 1 of 2").await;

    app.press(cx, "space");
    assert_eq!(label_of(&app, cx, "stories-play-pause"), "Pause");
    cx.executor().advance_clock(Duration::from_secs(5));
    card_says(&app, cx, "Story 2 of 2").await;
}

#[gpui_kit::test]
async fn it_pauses_when_the_window_is_hidden_and_plays_on_when_it_is_back(cx: &mut TestAppContext) {
    let backend = someone();
    backend.stories_advance(true);
    backend
        .stories_script()
        .with_stories(&[Kind::Photo, Kind::Photo]);
    let app = story(cx, backend, Settings::default()).await;
    card_says(&app, cx, "Story 1 of 2").await;
    arrived(&app, cx).await;

    app.system.say(Event::Visible(false));
    app.until(cx, |window, _| {
        window
            .try_find("stories-play-pause")
            .and_then(|found| found.label().map(str::to_string))
            .as_deref()
            == Some("Play")
    })
    .await;
    app.system.say(Event::Visible(true));
    app.until(cx, |window, _| {
        window
            .try_find("stories-play-pause")
            .and_then(|found| found.label().map(str::to_string))
            .as_deref()
            == Some("Pause")
    })
    .await;

    // Paused by the person before the window went, it stays paused.
    app.press(cx, "space");
    app.system.say(Event::Visible(false));
    app.system.say(Event::Visible(true));
    cx.executor().advance_clock(Duration::from_secs(30));
    card_says(&app, cx, "Story 1 of 2").await;
    assert_eq!(label_of(&app, cx, "stories-play-pause"), "Play");

    app.press(cx, "space");
    app.system.say(Event::Sleeping);
    app.until(cx, |window, _| {
        window
            .try_find("stories-play-pause")
            .and_then(|found| found.label().map(str::to_string))
            .as_deref()
            == Some("Play")
    })
    .await;
}

#[gpui_kit::test]
async fn a_read_that_fails_offers_to_ask_again_and_a_push_back_says_until_when(
    cx: &mut TestAppContext,
) {
    let backend = someone();
    let stories = backend.stories_script();
    stories.open_fails(Some(StoriesError::Failed("no".into())));
    let app = story(cx, backend.clone(), Settings::default()).await;
    until_shown(&app, cx, "stories-failed").await;
    assert_eq!(
        label_of(&app, cx, "stories-failed"),
        "These stories could not be loaded."
    );

    let until = Epoch::new(NEWEST + 7_200);
    stories.open_fails(Some(StoriesError::Paused(Some(until))));
    app.click(cx, "stories-retry");
    until_shown(&app, cx, "stories-paused").await;
    assert!(label_of(&app, cx, "stories-paused").contains("Nothing is sent until"));
    let status = cx.update(|cx| app.shell.read(cx).status().cloned());
    assert_eq!(
        status,
        Some(Status::Paused { until }),
        "the band says it too"
    );

    stories.open_fails(None);
    app.click(cx, "stories-retry");
    card_says(&app, cx, "Story 1 of 3").await;
    assert_eq!(
        stories
            .asked()
            .iter()
            .filter(|asked| matches!(asked, StoriesAsked::Open { .. }))
            .count(),
        3,
        "each asked again by the person, never by itself"
    );
}

#[gpui_kit::test]
async fn nothing_up_an_item_that_fails_and_no_ffmpeg_each_say_so(cx: &mut TestAppContext) {
    let backend = someone();
    let stories = backend.stories_script();
    stories.with_stories(&[]);
    let app = story(cx, backend.clone(), Settings::default()).await;
    until_shown(&app, cx, "stories-empty").await;
    assert_eq!(
        label_of(&app, cx, "stories-empty"),
        "There is nothing to show here now."
    );
    app.press(cx, "escape");
    until_gone(&app, cx, "stories-viewer").await;

    stories
        .with_stories(&[Kind::Photo, Kind::Video(5)])
        .no_ffmpeg("winget install ffmpeg");
    let next = stories.asked().len();
    app.click(cx, "profile-picture");
    app.click(cx, "profile-open-story");
    card_says(&app, cx, "Story 1 of 2").await;
    let first = stories.asked()[next..]
        .iter()
        .find_map(|asked| match asked {
            StoriesAsked::Prepare(id) => Some(*id),
            _ => None,
        });
    app.press(cx, "right");
    until_shown(&app, cx, "stories-no-ffmpeg").await;
    assert!(label_of(&app, cx, "stories-no-ffmpeg").contains("winget install ffmpeg"));
    assert!(first.is_some(), "the photo was shown all the same");
    app.press(cx, "escape");
    until_gone(&app, cx, "stories-viewer").await;

    stories.with_stories(&[Kind::Photo]);
    let made = stories.asked().iter().fold(0, |most, asked| match asked {
        StoriesAsked::Prepare(id) => most.max(id.get()),
        _ => most,
    });
    stories.prepare_fails(made as usize + 1, StoriesError::Failed("no".into()));
    app.click(cx, "profile-picture");
    app.click(cx, "profile-open-story");
    until_shown(&app, cx, "stories-item-failed").await;
    app.click(cx, "stories-retry");
    until_gone(&app, cx, "stories-item-failed").await;
    card_says(&app, cx, "Story 1 of 1").await;
}

#[gpui_kit::test]
async fn it_is_let_go_of_when_the_session_ends(cx: &mut TestAppContext) {
    let backend = someone();
    let app = story(cx, backend.clone(), Settings::default()).await;
    card_says(&app, cx, "Story 1 of 3").await;

    backend.script(|script| {
        script.session_dies(account(9001, "someone", true).named);
    });
    app.system.say(Event::Woke {
        slept: Duration::from_secs(3600),
    });
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    assert!(
        app.in_window(cx, |window, _| window.try_find("stories-viewer").is_none()),
        "gone with the session"
    );
    assert_eq!(
        backend.stories_script().asked().last(),
        Some(&StoriesAsked::Close)
    );
}
