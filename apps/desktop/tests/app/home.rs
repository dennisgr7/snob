//! Home, driven in process on the scripted backend: the scans stored, the
//! account in use's last as the summary's card with its counts and what
//! moved, then the others'; the card of a scan going with how far it is and
//! its Stop; how to make the first scan; and the stories tray and the feed
//! beside the summary, or the summary alone while they cannot be read.
//! **What was asked of the backend**: the scans and the job going, read
//! from files, the tray and the feed's pages, no list, and a like only from
//! a press of its heart.

#![cfg(feature = "testing")]

use crate::common::{App, open};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{PlatformInput, ScrollDelta, ScrollEvent, TestAppContext, point, px, size};
use snob_core::{Epoch, Pk};
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::backend::{Account, ScanProgress, ScanRow, Tally};
use snob_desktop::state::flow::{Named, Screen};
use snob_desktop::state::profile::Side;
use snob_desktop::state::scan::READ_EVERY;

fn me() -> Scripted {
    Scripted::with(vec![account(42, "me", true)])
}

fn named(pk: u64, username: &str) -> Named {
    Named {
        pk: pk.into(),
        username: Some(username.to_string()),
    }
}

/// Every scripted list was read at 14:13 on its day: the screen speaks
/// later that day.
fn the_day_of_the_scan(cx: &mut TestAppContext) {
    cx.update(|cx| snob_desktop::ui::now::fix_now(Epoch::new(1_790_010_000), cx));
}

fn row(owner: Named, own: bool) -> ScanRow {
    ScanRow {
        owner,
        own,
        taken_at: Some(Epoch::new(1_790_000_000)),
        counts: Some(Tally {
            followers: 1_204,
            following: 380,
            friends: 120,
            fans: 1_084,
            unfollowers: 260,
            followed_by: None,
        }),
        changes: None,
        apart: false,
        missing: None,
        unfinished: false,
    }
}

/// What the `n`th row of Home is named, or nothing.
fn row_label(app: &App, cx: &mut TestAppContext, n: usize) -> String {
    app.in_window(cx, |window, _| {
        window
            .try_find(("home-scan", n))
            .and_then(|row| row.label().map(str::to_string))
            .unwrap_or_default()
    })
}

fn lists_read(backend: &Scripted) -> usize {
    backend
        .asked()
        .iter()
        .filter(|asked| matches!(asked, Asked::List(..)))
        .count()
}

#[gpui_kit::test]
async fn home_lists_the_own_scan_first_with_its_counts_and_what_moved_then_the_others(
    cx: &mut TestAppContext,
) {
    the_day_of_the_scan(cx);
    let backend = me();
    backend.script(|script| {
        script.scans(vec![
            ScanRow {
                changes: Some(vec![(Side::Followers, 12, 3), (Side::Following, 0, 0)]),
                ..row(named(42, "me"), true)
            },
            ScanRow {
                counts: None,
                apart: true,
                ..row(named(9001, "someone"), false)
            },
        ]);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("home-scan", 1usize)).is_some()
    })
    .await;

    assert_eq!(
        row_label(&app, cx, 0),
        "@me. Last scan today at 14:13. 1,204 followers, 380 following, 120 friends, 1,084 fans, \
         260 not following you back. Since the scan before: +12 followers, \u{2212}3 \
         followers."
    );
    assert_eq!(
        row_label(&app, cx, 1),
        "@someone. Last scan today at 14:13. Lists of different moments."
    );
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("home-last-scan").label(), Some("Last scan"));
        assert_eq!(
            window.find(("home-count", 2usize)).label(),
            Some("260 not following you back, open the list")
        );
        assert_eq!(window.find("home-others").label(), Some("Other accounts"));
        assert!(window.try_find("home-empty").is_none());
        assert!(window.try_find(("home-scan-stop", 0usize)).is_none());
    });
    assert!(backend.asked().contains(&Asked::Scans));
    assert_eq!(lists_read(&backend), 0, "nothing is read for Home");

    app.in_window(cx, |window, cx| window.click(("home-scan", 1usize), cx));
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Profile(who) if who.pk == Pk::new(9001)),
    )
    .await;
}

#[gpui_kit::test]
async fn home_says_how_far_the_scan_going_is_and_stops_it(cx: &mut TestAppContext) {
    the_day_of_the_scan(cx);
    let backend = me();
    backend.script(|script| {
        script.scan_goes(
            42,
            vec![ScanProgress {
                reading: Some(Side::Followers),
                read: 12,
                of: Some(25),
                ..ScanProgress::default()
            }],
        );
        script.scan_going(named(42, "me"));
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    for _ in 0..20 {
        cx.run_until_parked();
        if row_label(&app, cx, 0).ends_with("Reading the followers: 12 of 25.") {
            break;
        }
        cx.executor().advance_clock(READ_EVERY);
    }
    assert_eq!(
        row_label(&app, cx, 0),
        "@me. Scanning\u{2026} Reading the followers: 12 of 25.",
        "its first scan, a row of its own"
    );
    assert_eq!(
        app.in_window(cx, |window, _| {
            window
                .find(("home-scan-stop", 0usize))
                .label()
                .map(str::to_string)
        }),
        Some("Stop the scan of @me".to_string())
    );

    app.in_window(cx, |window, cx| {
        window.click(("home-scan-stop", 0usize), cx)
    });
    for _ in 0..20 {
        cx.run_until_parked();
        if app.in_window(cx, |window, _| {
            window.try_find(("home-scan-stop", 0usize)).is_none()
        }) {
            break;
        }
        cx.executor().advance_clock(READ_EVERY);
    }
    assert!(
        backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::StopScan(_)))
    );
    app.in_window(cx, |window, _| {
        assert!(window.try_find(("home-scan-stop", 0usize)).is_none());
    });
    assert_eq!(lists_read(&backend), 0);
}

#[gpui_kit::test]
async fn home_with_no_scan_says_how_to_make_one(cx: &mut TestAppContext) {
    let backend = me();
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find("home-open-profile").is_some()
    })
    .await;
    assert_eq!(app.label_of(cx, "home-open-profile"), "Open your profile");
    app.in_window(cx, |window, _| {
        assert!(window.try_find(("home-scan", 0usize)).is_none());
        assert_eq!(window.find("home-last-scan").label(), Some("Last scan"));
    });
    app.click(cx, "home-open-profile");
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Profile(who) if who.pk == Pk::new(42)),
    )
    .await;
}

#[gpui_kit::test]
async fn home_greets_by_the_first_name_or_without_one_and_keeps_its_greeting(
    cx: &mut TestAppContext,
) {
    let app = open(cx, me());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let named = app.title(cx).0;
    assert!(named.contains("Invented"), "{named}");
    assert!(!named.contains("Invented me"), "{named}");
    app.click(cx, "rail-automations");
    app.click(cx, "rail-home");
    assert_eq!(app.title(cx).0, named);

    let nameless = Account {
        full_name: None,
        ..account(42, "me", true)
    };
    let app = open(cx, Scripted::with(vec![nameless]));
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert_eq!(app.title(cx).0, "Hello there");
}

/// The feed's posts, as Home shows them.
fn posts_shown(app: &App, cx: &mut TestAppContext) -> usize {
    app.in_window(cx, |window, _| {
        (0..64usize)
            .take_while(|n| window.try_find(("home-feed-post", *n)).is_some())
            .count()
    })
}

/// Home in a window `width` by `height`, its feed read.
async fn feed_at(cx: &mut TestAppContext, backend: Scripted, width: f32, height: f32) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.simulate_window_resize(app.window, size(px(width), px(height)));
    app.until(cx, |window, _| {
        window.try_find(("home-feed-post", 0usize)).is_some()
    })
    .await;
    app
}

/// Turns the wheel far down over the window.
fn scroll_to_the_end(app: &App, cx: &mut TestAppContext) {
    app.in_window(cx, |window, cx| {
        let seen = window.viewport_size();
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(seen.width * 0.4, seen.height * 0.9),
                delta: ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
                ..ScrollEvent::default()
            }),
            cx,
        );
    });
}

fn feed_pages_asked(backend: &Scripted) -> Vec<u32> {
    backend
        .asked()
        .iter()
        .filter_map(|asked| match asked {
            Asked::HomeFeed(page) => Some(*page),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
async fn home_shows_the_stories_not_seen_first_and_the_feed_beside_its_summary(
    cx: &mut TestAppContext,
) {
    the_day_of_the_scan(cx);
    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("home-feed-post", 0usize)).is_some()
    })
    .await;

    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("home-story", 0usize)).label(),
            Some("Story of @user1, not seen yet")
        );
        assert_eq!(
            window.find(("home-story", 6usize)).label(),
            Some("Story of @user7")
        );
        assert_eq!(
            window.find(("home-post-author", 0usize)).label(),
            Some("Open the profile of @user3")
        );
        assert!(window.try_find("home-summary").is_some());
        assert!(window.try_find("home-last-scan").is_some());
    });
    let asked = backend.asked();
    assert!(asked.contains(&Asked::StoriesTray));
    assert_eq!(feed_pages_asked(&backend)[0], 1);
    assert!(
        !asked
            .iter()
            .any(|asked| matches!(asked, Asked::LikeFeedPost(..))),
        "nothing is liked unless a heart is pressed"
    );
    assert_eq!(lists_read(&backend), 0);

    // Home shown again reads neither again.
    app.click(cx, "rail-automations");
    app.click(cx, "rail-home");
    app.until(cx, |window, _| {
        window.try_find(("home-feed-post", 0usize)).is_some()
    })
    .await;
    let trays = backend
        .asked()
        .iter()
        .filter(|asked| **asked == Asked::StoriesTray)
        .count();
    assert_eq!(trays, 1);
    assert_eq!(
        feed_pages_asked(&backend)
            .iter()
            .filter(|page| **page == 1)
            .count(),
        1
    );
}

#[gpui_kit::test]
async fn a_heart_sends_its_like_only_when_pressed(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("home-post-like", 0usize)).label(),
            Some("Like")
        );
    });

    app.in_window(cx, |window, cx| {
        window.click(("home-post-like", 0usize), cx)
    });
    app.until(cx, |window, _| {
        window.find(("home-post-like", 0usize)).label() == Some("Unlike")
    })
    .await;
    let likes: Vec<_> = backend
        .asked()
        .into_iter()
        .filter(|asked| matches!(asked, Asked::LikeFeedPost(..)))
        .collect();
    assert_eq!(likes, vec![Asked::LikeFeedPost("FeedPost00".into(), true)]);
}

#[gpui_kit::test]
async fn a_story_of_the_tray_opens_the_story_viewer_and_a_post_its_viewer(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("home-story", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(("home-story", 0usize), cx));
    app.until(cx, |window, _| window.try_find("stories-viewer").is_some())
        .await;
    app.press(cx, "escape");
    app.until(cx, |window, _| window.try_find("stories-viewer").is_none())
        .await;

    app.in_window(cx, |window, cx| window.click(("home-post", 0usize), cx));
    app.until(cx, |window, _| window.try_find("post-viewer").is_some())
        .await;
    assert!(
        !backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::LikeFeedPost(..)))
    );
}

#[gpui_kit::test]
async fn the_feed_reads_its_next_page_near_its_end_says_when_one_failed_and_where_it_ends(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.feed(None).feed_pages_fail(1);
    });
    let app = feed_at(cx, backend.clone(), 1400., 1000.).await;
    assert_eq!(
        feed_pages_asked(&backend),
        vec![1],
        "nothing more while far from the end"
    );
    scroll_to_the_end(&app, cx);
    app.until(cx, |window, _| {
        window.try_find("home-feed-more-again").is_some()
    })
    .await;
    assert_eq!(posts_shown(&app, cx), 4);

    app.click(cx, "home-feed-more-again");
    app.until(cx, |window, _| {
        window.try_find(("home-feed-post", 7usize)).is_some()
    })
    .await;
    for _ in 0..40 {
        scroll_to_the_end(&app, cx);
        cx.run_until_parked();
        if posts_shown(&app, cx) == 12 {
            break;
        }
    }
    assert_eq!(posts_shown(&app, cx), 12);
    assert_eq!(feed_pages_asked(&backend), vec![1, 2, 2, 3]);
    scroll_to_the_end(&app, cx);
    app.until(cx, |window, _| window.try_find("home-feed-end").is_some())
        .await;
    assert_eq!(app.label_of(cx, "home-feed-end"), "That's all for now.");
}

#[gpui_kit::test]
async fn home_left_before_its_stories_came_reads_them_again_when_shown(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    backend.hold_the_tray();
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find("home-feed-reading").is_some()
    })
    .await;
    app.click(cx, "rail-automations");
    app.until_screen(cx, |screen| *screen == Screen::Automations)
        .await;
    // What came for the Home left is not shown, nor is its page read.
    backend.release();
    app.click(cx, "rail-home");
    app.until(cx, |window, _| {
        window.try_find(("home-feed-post", 0usize)).is_some()
    })
    .await;
    let trays = backend
        .asked()
        .iter()
        .filter(|asked| matches!(asked, Asked::StoriesTray))
        .count();
    assert_eq!(trays, 2);
    assert_eq!(feed_pages_asked(&backend), vec![1]);
}

#[gpui_kit::test]
async fn home_shows_its_summary_alone_while_the_feed_cannot_be_read(cx: &mut TestAppContext) {
    let backend = me();
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| window.try_find("home-last-scan").is_some())
        .await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("home-summary").is_some());
        assert!(window.try_find("home-feed-column").is_none());
        assert!(window.try_find(("home-story", 0usize)).is_none());
    });
    assert!(backend.asked().contains(&Asked::StoriesTray));
}
