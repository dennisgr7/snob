//! The light the band takes from the pictures that go under it, driven in
//! process on the scripted backend: the reel left above lights it, a
//! profile's posts do as they scroll under it, nothing does where the
//! system asks for no transparency, and **a glow that has arrived asks for
//! no frame**.

#![cfg(feature = "testing")]

use crate::common::{App, open_with};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{PlatformInput, ScrollDelta, ScrollEvent, TestAppContext, point, px};
use snob_desktop::backend::scripted::{Scripted, account};
use snob_desktop::state::flow::Screen;
use snob_desktop::state::glow::REACH;
use snob_desktop::state::profile::Rect;
use snob_desktop::state::reels::PEEK;
use snob_desktop::system::Settings;
use snob_desktop::theme::tokens::frame;

fn me() -> Scripted {
    Scripted::with(vec![account(42, "me", true)])
}

/// Where each picture that glows through the band is, in a frame drawn now.
fn lit(app: &App, cx: &mut TestAppContext) -> Vec<Rect> {
    let shell = app.shell.clone();
    app.in_window(cx, move |_, cx| shell.read(cx).glow.lit())
}

/// Whether the frame just drawn asked for the next one.
fn asks_a_frame(app: &App, cx: &mut TestAppContext) -> bool {
    app.in_window(cx, |window, _| snob_desktop::ui::frames::asked(window))
}

/// Waits until a frame asks for no other, then holds that for a few more.
async fn rests(app: &App, cx: &mut TestAppContext) {
    app.until(cx, |window, _| !snob_desktop::ui::frames::asked(window))
        .await;
    for _ in 0..3 {
        assert!(!asks_a_frame(app, cx), "nothing moves, nothing is asked");
    }
}

/// The Reels section playing the first of twelve reels.
async fn on_the_first_reel(cx: &mut TestAppContext, settings: Settings) -> App {
    cx.executor().allow_parking();
    let backend = me();
    backend.reels_script().with_reels(12);
    let app = open_with(cx, backend, settings);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "rail-reels");
    app.until_screen(cx, |screen| *screen == Screen::Reels)
        .await;
    author(&app, cx, "@creator_0").await;
    let reels = app.backend.reels_script();
    app.until(cx, |_, _| !reels.played_reports().is_empty())
        .await;
    app
}

/// The second reel, the first left above it and the step to it over.
async fn on_the_second_reel(cx: &mut TestAppContext, settings: Settings) -> App {
    let app = on_the_first_reel(cx, settings).await;
    app.press(cx, "j");
    author(&app, cx, "@creator_1").await;
    app.until(cx, |window, _| above(window).is_some_and(at_rest))
        .await;
    app
}

async fn author(app: &App, cx: &mut TestAppContext, expected: &'static str) {
    app.until(cx, |window, _| {
        window
            .try_find("reels-author")
            .is_some_and(|found| found.label() == Some(expected))
    })
    .await;
}

/// The picture of the reel above the one shown, where it is drawn.
fn above(window: &mut gpui_kit::Window) -> Option<Rect> {
    let bounds = window.try_find("reels-peek-previous")?.bounds();
    Some(Rect {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    })
}

/// Whether the reel above shows what it does once a step is over.
fn at_rest(above: Rect) -> bool {
    (above.y + above.h - frame::BAND - PEEK).abs() < 2.0
}

#[gpui_kit::test]
async fn the_reel_left_above_glows_through_the_band(cx: &mut TestAppContext) {
    let app = on_the_first_reel(cx, Settings::default()).await;
    assert_eq!(lit(&app, cx), [], "nothing is above the first reel");

    app.press(cx, "j");
    author(&app, cx, "@creator_1").await;
    app.until(cx, |window, _| above(window).is_some_and(at_rest))
        .await;
    let shell = app.shell.clone();
    let (lit_now, above_now) = app.in_window(cx, move |window, cx| {
        (shell.read(cx).glow.lit(), above(window))
    });
    let above_now = above_now.expect("the reel left above shows");
    let [glows] = lit_now[..] else {
        panic!("one picture glows, the reel above: {lit_now:?}");
    };
    // Its card is a line wider on each side than its picture.
    assert!((glows.x - above_now.x).abs() <= 1.5, "{glows:?}");
    assert!((glows.w - above_now.w).abs() <= 3.0, "{glows:?}");
    assert!(
        glows.y < 0.0 && glows.y + glows.h > frame::BAND,
        "it goes on under the band, which the panel cuts it at: {glows:?}"
    );

    app.press(cx, "k");
    author(&app, cx, "@creator_0").await;
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| shell.read(cx).glow.lit().is_empty())
        .await;
}

#[gpui_kit::test]
async fn nothing_glows_where_the_system_asks_for_no_transparency(cx: &mut TestAppContext) {
    for settings in [
        Settings {
            reduce_transparency: true,
            ..Settings::default()
        },
        Settings {
            more_contrast: true,
            ..Settings::default()
        },
        Settings {
            dark: true,
            more_contrast: true,
            ..Settings::default()
        },
    ] {
        let app = on_the_second_reel(cx, settings.clone()).await;
        for _ in 0..3 {
            assert_eq!(lit(&app, cx), [], "{settings:?}");
        }
    }

    // And it goes out, and comes back, as the system changes its mind: the
    // battery saver coming on is what asks for no transparency.
    let app = on_the_second_reel(cx, Settings::default()).await;
    assert_eq!(lit(&app, cx).len(), 1);
    app.system
        .change(|settings| settings.reduce_transparency = true);
    cx.run_until_parked();
    assert_eq!(lit(&app, cx), []);
    app.system
        .change(|settings| settings.reduce_transparency = false);
    cx.run_until_parked();
    assert_eq!(lit(&app, cx).len(), 1);
}

/// The account's own profile, every post's small picture a file of one
/// color.
async fn profile_with_pictures(cx: &mut TestAppContext, dir: &std::path::Path) -> App {
    let file = dir.join("post.png");
    image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 60, 40, 255]))
        .save(&file)
        .unwrap();
    let backend = me();
    backend.script(|script| {
        script.thumbnail(file.clone());
    });
    let app = open_with(cx, backend, Settings::default());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.until(cx, |window, _| {
        window.try_find(("profile-thumb-picture", 0usize)).is_some()
    })
    .await;
    app
}

/// Turns the wheel `by` pixels over the posts: down when negative.
fn wheel(app: &App, cx: &mut TestAppContext, by: f32) {
    app.in_window(cx, |window, cx| {
        let seen = window.viewport_size();
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(seen.width * 0.5, seen.height * 0.9),
                delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                ..ScrollEvent::default()
            }),
            cx,
        );
    });
}

/// Where each post's small picture is drawn.
fn posts(window: &mut gpui_kit::Window) -> Vec<Rect> {
    (0usize..)
        .map_while(|at| window.try_find(("profile-thumb", at)))
        .map(|found| {
            let bounds = found.bounds();
            Rect {
                x: f32::from(bounds.origin.x),
                y: f32::from(bounds.origin.y),
                w: f32::from(bounds.size.width),
                h: f32::from(bounds.size.height),
            }
        })
        .collect()
}

/// Whether a picture at `place` is within the band's reach.
fn in_reach(place: &Rect) -> bool {
    place.y < frame::BAND + 3.0 * REACH && place.y + place.h > -3.0 * REACH
}

/// Scrolls the profile until its first row of posts is under the band, and
/// waits for the posts in the band's reach to glow.
async fn posts_under_the_band(app: &App, cx: &mut TestAppContext) -> Vec<Rect> {
    let first = app.in_window(cx, |window, _| posts(window)[0]);
    wheel(app, cx, -(first.y - 10.0));
    let shell = app.shell.clone();
    app.until(cx, move |window, cx| {
        let reached = posts(window).iter().filter(|post| in_reach(post)).count();
        let lit = shell.read(cx).glow.lit();
        reached > 0 && lit.len() == reached
    })
    .await;
    lit(app, cx)
}

#[gpui_kit::test]
async fn posts_glow_as_they_pass_under_the_band(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let app = profile_with_pictures(cx, dir.path()).await;
    assert_eq!(lit(&app, cx), [], "at its top no post is near the band");

    posts_under_the_band(&app, cx).await;
    let shell = app.shell.clone();
    let (lit_now, drawn) = app.in_window(cx, move |window, cx| {
        (shell.read(cx).glow.lit(), posts(window))
    });
    assert!(drawn[0].y < frame::BAND, "the first row is under the band");
    for glows in &lit_now {
        assert!(
            drawn.contains(glows),
            "a post's own place: {glows:?} of {drawn:?}"
        );
        assert!(in_reach(glows));
    }

    wheel(&app, cx, 100_000.0);
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| shell.read(cx).glow.lit().is_empty())
        .await;
}

#[gpui_kit::test]
async fn a_glow_arrived_asks_for_no_frame(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let app = profile_with_pictures(cx, dir.path()).await;
    rests(&app, cx).await;

    let lit_now = posts_under_the_band(&app, cx).await;
    rests(&app, cx).await;
    assert_eq!(lit(&app, cx), lit_now, "and it still glows");

    // Another theme: every glow comes in again from the band's new color,
    // which is the only thing that asks for frames, and then rests.
    app.system.change(|settings| settings.dark = true);
    cx.run_until_parked();
    assert!(asks_a_frame(&app, cx), "a glow coming in is drawn moving");
    rests(&app, cx).await;
    assert_eq!(lit(&app, cx), lit_now);
}
