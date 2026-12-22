#![cfg(feature = "testing")]

use crate::common::{App, open};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{PlatformInput, ScrollDelta, ScrollEvent, TestAppContext, point, px, size};
use snob_core::{Epoch, Pk};
use snob_desktop::backend::feed::{FeedUnread, PostKept, SavedAll};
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
        moves: None,
        apart: false,
        missing: None,
        unfinished: false,
    }
}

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
        "@someone. Last scan today at 14:13. Not compared: lists are from different times."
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

fn posts_shown(app: &App, cx: &mut TestAppContext) -> usize {
    app.in_window(cx, |window, _| {
        (0..64usize)
            .filter(|n| window.try_find(("home-feed-post", *n)).is_some())
            .max()
            .map_or(0, |n| n + 1)
    })
}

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
async fn a_posts_picture_is_of_its_cards_shape_whatever_its_file_measures(cx: &mut TestAppContext) {
    the_day_of_the_scan(cx);
    let dir = tempfile::tempdir().unwrap();
    snob_desktop::backend::feed::invented::draw(dir.path()).unwrap();
    let backend = me();
    backend.script(|script| {
        script.feed(Some(dir.path().to_path_buf()));
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("home-post-picture", 0usize)).is_some()
    })
    .await;
    cx.run_until_parked();

    let (card, picture) = app.in_window(cx, |window, _| {
        (
            window.find(("home-post", 0usize)).bounds(),
            window.find(("home-post-picture", 0usize)).bounds(),
        )
    });
    assert_eq!(picture.size.width, card.size.width);
    let tall = picture.size.width * (1350. / 1080.);
    assert!(
        (picture.size.height - tall).abs() <= gpui_kit::px(1.),
        "{picture:?} is not four wide for five tall"
    );
}

#[gpui_kit::test]
async fn homes_pictures_leave_memory_two_screens_on_and_are_read_again_from_their_files(
    cx: &mut TestAppContext,
) {
    use snob_desktop::state::pictures::LET_GO_AFTER;

    the_day_of_the_scan(cx);
    let dir = tempfile::tempdir().unwrap();
    snob_desktop::backend::feed::invented::draw(dir.path()).unwrap();
    let backend = me();
    backend.script(|script| {
        script.feed(Some(dir.path().to_path_buf()));
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let picture = dir.path().join(format!(
        "post-{}.png",
        snob_desktop::backend::feed::invented::code(0)
    ));
    let decoded = |app: &App, cx: &mut TestAppContext| {
        let picture = picture.clone();
        app.in_window(cx, move |_, cx| {
            snob_desktop::ui::pictures::is_decoded(&picture, cx)
        })
    };
    let settle = |cx: &mut TestAppContext| {
        cx.executor().advance_clock(LET_GO_AFTER * 2);
        cx.run_until_parked();
    };
    app.until(cx, |window, _| {
        window.try_find(("home-post-picture", 0usize)).is_some()
    })
    .await;
    settle(cx);
    assert!(decoded(&app, cx));

    app.click(cx, "rail-automations");
    app.until_screen(cx, |screen| *screen == Screen::Automations)
        .await;
    settle(cx);
    assert!(decoded(&app, cx), "Home is the screen before");

    app.click(cx, "rail-reels");
    app.until_screen(cx, |screen| *screen == Screen::Reels)
        .await;
    settle(cx);
    assert!(!decoded(&app, cx), "two screens on");

    app.click(cx, "rail-home");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("home-post-picture", 0usize)).is_some()
    })
    .await;
    settle(cx);
    assert!(decoded(&app, cx), "read from its file again");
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
            action_word(window.find(("home-post-like", 0usize)).label()),
            Some("Like")
        );
        let like = window.find(("home-post-like", 0usize));
        let named = like.label();
        assert!(
            named.is_some_and(|said| said.ends_with("'s post")),
            "{named:?}"
        );
    });

    app.in_window(cx, |window, cx| {
        window.click(("home-post-like", 0usize), cx)
    });
    app.until(cx, |window, _| {
        action_word(window.find(("home-post-like", 0usize)).label()) == Some("Unlike")
    })
    .await;
    let likes: Vec<_> = backend
        .asked()
        .into_iter()
        .filter(|asked| matches!(asked, Asked::LikeFeedPost(..)))
        .collect();
    assert_eq!(likes, vec![Asked::LikeFeedPost("FeedPost00".into(), true)]);
}

fn presses_asked(backend: &Scripted) -> (Vec<bool>, Vec<bool>) {
    let (mut likes, mut saves) = (Vec::new(), Vec::new());
    for asked in backend.asked() {
        match asked {
            Asked::LikeFeedPost(_, wanted) => likes.push(wanted),
            Asked::SaveFeedPost(_, wanted) => saves.push(wanted),
            _ => {}
        }
    }
    (likes, saves)
}

fn label_of(app: &App, cx: &mut TestAppContext, id: &'static str) -> String {
    let in_menu = MENU_ITEMS.contains(&id);
    if in_menu {
        in_the_menu(app, cx);
    }
    let said = app.in_window(cx, |window, _| {
        action_word(window.find((id, 0usize)).label())
            .unwrap_or_default()
            .to_string()
    });
    if in_menu {
        app.press(cx, "escape");
        cx.run_until_parked();
    }
    said
}

fn action_word(label: Option<&str>) -> Option<&str> {
    label.map(|said| said.split_once(": ").map_or(said, |(word, _)| word))
}

fn press_on(app: &App, cx: &mut TestAppContext, id: &'static str) {
    if MENU_ITEMS.contains(&id) {
        in_the_menu(app, cx);
    }
    app.in_window(cx, |window, cx| window.click((id, 0usize), cx));
}

const MENU_ITEMS: [&str; 3] = [
    "home-post-save",
    "home-post-copy-link",
    "home-post-open-on-instagram",
];

fn in_the_menu(app: &App, cx: &mut TestAppContext) {
    let open = app.in_window(cx, |window, _| {
        window.try_find(("home-post-save", 0usize)).is_some()
    });
    if !open {
        app.in_window(cx, |window, cx| {
            window.click(("home-post-more", 0usize), cx)
        });
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
async fn one_like_is_in_flight_at_a_time_and_presses_meanwhile_come_to_one(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;

    backend.hold();
    press_on(&app, cx, "home-post-like");
    press_on(&app, cx, "home-post-like");
    press_on(&app, cx, "home-post-like");
    assert_eq!(label_of(&app, cx, "home-post-like"), "Unlike");
    assert_eq!(presses_asked(&backend).0, [true], "one in flight");
    backend.release();
    cx.run_until_parked();
    assert_eq!(
        presses_asked(&backend).0,
        [true],
        "what was pressed for last is what was sent"
    );

    backend.hold();
    press_on(&app, cx, "home-post-like");
    press_on(&app, cx, "home-post-like");
    assert_eq!(presses_asked(&backend).0, [true, false]);
    backend.release();
    cx.run_until_parked();
    app.until(cx, |_, _| presses_asked(&backend).0.len() == 3)
        .await;
    assert_eq!(
        presses_asked(&backend).0,
        [true, false, true],
        "a press meanwhile for another state goes once the one in flight answered"
    );
    assert_eq!(label_of(&app, cx, "home-post-like"), "Unlike");
}

#[gpui_kit::test]
async fn a_bookmark_saves_and_unsaves_only_when_pressed(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;
    assert_eq!(label_of(&app, cx, "home-post-bookmark"), "Save");
    assert!(
        presses_asked(&backend).1.is_empty(),
        "nothing is saved unasked"
    );

    press_on(&app, cx, "home-post-bookmark");
    app.until(cx, |window, _| {
        action_word(window.find(("home-post-bookmark", 0usize)).label())
            == Some("Remove from saved")
    })
    .await;
    cx.run_until_parked();
    press_on(&app, cx, "home-post-bookmark");
    app.until(cx, |window, _| {
        action_word(window.find(("home-post-bookmark", 0usize)).label()) == Some("Save")
    })
    .await;
    let asked: Vec<_> = backend
        .asked()
        .into_iter()
        .filter(|asked| matches!(asked, Asked::SaveFeedPost(..)))
        .collect();
    assert_eq!(
        asked,
        [
            Asked::SaveFeedPost("FeedPost00".into(), true),
            Asked::SaveFeedPost("FeedPost00".into(), false),
        ]
    );
    assert!(presses_asked(&backend).0.is_empty(), "a save likes nothing");
}

#[gpui_kit::test]
async fn a_refused_like_or_save_goes_back(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script
            .feed(None)
            .feed_likes_refused(FeedUnread::Failed("7K2Q-LIKE".into()))
            .feed_saves_refused(FeedUnread::Failed("7K2Q-SAVE".into()));
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;

    backend.hold();
    press_on(&app, cx, "home-post-like");
    press_on(&app, cx, "home-post-bookmark");
    assert_eq!(label_of(&app, cx, "home-post-like"), "Unlike");
    assert_eq!(
        label_of(&app, cx, "home-post-bookmark"),
        "Remove from saved"
    );
    backend.release();
    app.until(cx, |window, _| {
        action_word(window.find(("home-post-like", 0usize)).label()) == Some("Like")
            && action_word(window.find(("home-post-bookmark", 0usize)).label()) == Some("Save")
    })
    .await;
    cx.run_until_parked();
    assert_eq!(
        presses_asked(&backend),
        (vec![true], vec![true]),
        "nothing again"
    );
}

fn keeps_asked(backend: &Scripted) -> Vec<String> {
    backend
        .asked()
        .into_iter()
        .filter_map(|asked| match asked {
            Asked::KeepFeedPost(code) => Some(code),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
async fn a_posts_download_keeps_its_files_only_when_pressed(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;
    assert_eq!(label_of(&app, cx, "home-post-save"), "Download");
    assert!(keeps_asked(&backend).is_empty(), "nothing is kept unasked");

    backend.hold();
    press_on(&app, cx, "home-post-save");
    app.until(cx, |_, cx| {
        app.shell.read(cx).announced == "Saving the post…"
    })
    .await;
    in_the_menu(&app, cx);
    assert_eq!(
        app.in_window(cx, |window, _| window
            .find(("home-post-save", 0usize))
            .disabled()),
        Some(true),
        "held back while its files come"
    );
    press_on(&app, cx, "home-post-save");
    backend.release();
    app.until(cx, |_, cx| {
        app.shell.read(cx).announced == "Saved as FeedPost00.jpg"
    })
    .await;
    cx.run_until_parked();
    assert_eq!(keeps_asked(&backend), ["FeedPost00"]);
    in_the_menu(&app, cx);
    assert_ne!(
        app.in_window(cx, |window, _| window
            .find(("home-post-save", 0usize))
            .disabled()),
        Some(true),
        "offered again once they came"
    );
    assert_eq!(presses_asked(&backend), (vec![], vec![]), "nothing else");
}

#[gpui_kit::test]
async fn a_download_that_failed_is_said_and_not_asked_again(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script
            .feed(None)
            .feed_posts_kept(Err(FeedUnread::Failed("7K2Q-KEEP".into())));
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;

    press_on(&app, cx, "home-post-save");
    app.until(cx, |_, cx| {
        app.shell.read(cx).announced == "Couldn't save it."
    })
    .await;
    cx.run_until_parked();
    assert_eq!(keeps_asked(&backend), ["FeedPost00"], "asked once");

    backend.script(|script| {
        script.feed_posts_kept(Ok(PostKept::Several(SavedAll {
            saved: 2,
            already: 0,
            failed: 1,
        })));
    });
    press_on(&app, cx, "home-post-save");
    app.until(cx, |_, cx| {
        app.shell.read(cx).announced == "2 saved, 1 couldn't be saved"
    })
    .await;
    cx.run_until_parked();
    assert_eq!(
        keeps_asked(&backend),
        ["FeedPost00", "FeedPost00"],
        "a press asks once, and nothing is retried"
    );
}

fn reposts_asked(backend: &Scripted) -> Vec<bool> {
    backend
        .asked()
        .into_iter()
        .filter_map(|asked| match asked {
            Asked::RepostFeedPost(_, wanted) => Some(wanted),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
async fn a_repost_goes_on_the_press(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;
    assert_eq!(label_of(&app, cx, "home-post-repost"), "Repost");

    press_on(&app, cx, "home-post-repost");
    app.until(cx, |window, _| {
        action_word(window.find(("home-post-repost", 0usize)).label()) == Some("Remove repost")
    })
    .await;
    app.until(cx, |_, cx| app.shell.read(cx).announced == "Reposted")
        .await;
    assert_eq!(reposts_asked(&backend), [true]);

    press_on(&app, cx, "home-post-repost");
    app.until(cx, |window, _| {
        action_word(window.find(("home-post-repost", 0usize)).label()) == Some("Repost")
    })
    .await;
    assert_eq!(reposts_asked(&backend), [true, false]);
    assert_eq!(presses_asked(&backend), (vec![], vec![]), "nothing else");
}

#[gpui_kit::test]
async fn a_repost_instagram_would_hold_goes_back_saying_when(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script
            .feed(None)
            .feed_reposts_refused(FeedUnread::Later(Epoch::new(1_790_010_600)));
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;

    press_on(&app, cx, "home-post-repost");
    app.until(cx, |_, cx| {
        app.shell
            .read(cx)
            .announced
            .starts_with("Instagram's pace allows the next repost after")
    })
    .await;
    assert_eq!(label_of(&app, cx, "home-post-repost"), "Repost");
    assert_eq!(reposts_asked(&backend), [true], "asked once, never again");
    assert_eq!(label_of(&app, cx, "home-post-like"), "Like");
}

#[gpui_kit::test]
async fn a_pause_leaves_the_heart_and_the_bookmark_unavailable(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script
            .feed(None)
            .feed_likes_refused(FeedUnread::Paused(Some(Epoch::new(4_000_000_000))));
    });
    let app = feed_at(cx, backend.clone(), 1400., 1600.).await;

    press_on(&app, cx, "home-post-like");
    app.until(cx, |window, _| {
        action_word(window.find(("home-post-like", 0usize)).label())
            == Some("Like unavailable while paused")
    })
    .await;
    assert_eq!(
        label_of(&app, cx, "home-post-bookmark"),
        "Save unavailable while paused"
    );
    assert_eq!(
        label_of(&app, cx, "home-post-save"),
        "Download unavailable while paused"
    );
    press_on(&app, cx, "home-post-like");
    press_on(&app, cx, "home-post-bookmark");
    press_on(&app, cx, "home-post-save");
    cx.run_until_parked();
    assert_eq!(
        presses_asked(&backend),
        (vec![true], vec![]),
        "nothing is sent while paused"
    );
    assert!(keeps_asked(&backend).is_empty(), "nothing is read either");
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

    app.in_window(cx, |window, cx| window.click("post-like", cx));
    app.until(cx, |window, _| {
        window.find("post-like").checked() == Some(true)
    })
    .await;
    assert_eq!(
        presses_asked(&backend),
        (vec![true], vec![]),
        "as in the feed"
    );
    assert!(
        app.in_window(cx, |window, _| window.try_find("post-after").is_some()),
        "a post of the feed steps to the next one"
    );
}

#[gpui_kit::test]
async fn a_story_of_the_tray_shown_is_told_once_and_its_ring_greys_once_marked(
    cx: &mut TestAppContext,
) {
    use snob_desktop::backend::scripted::stories::{Kind, StoriesAsked};

    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let stories = backend.stories_script();
    stories.with_stories(&[Kind::Photo]).seen_sent(true);
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("home-story", 0usize)).is_some()
    })
    .await;
    let before = app
        .in_window(cx, |window, _| {
            window
                .find(("home-story", 0usize))
                .label()
                .map(str::to_string)
        })
        .unwrap_or_default();
    let name = before
        .strip_prefix("Story of ")
        .and_then(|rest| rest.strip_suffix(", not seen yet"))
        .unwrap_or_else(|| panic!("{before}"))
        .to_string();

    app.in_window(cx, |window, cx| window.click(("home-story", 0usize), cx));
    app.until(cx, |window, _| window.try_find("stories-options").is_some())
        .await;
    cx.run_until_parked();
    app.in_window(cx, |window, cx| window.click("stories-options", cx));
    app.until(cx, |window, _| {
        window.try_find("stories-incognito").is_some()
    })
    .await;
    cx.run_until_parked();
    let told = stories
        .asked()
        .into_iter()
        .filter(|asked| matches!(asked, StoriesAsked::LookedAt(_, None)))
        .count();
    assert_eq!(told, 1, "{:?}", stories.asked());
    assert_eq!(
        app.in_window(cx, |window, _| {
            window.find("stories-incognito").label().map(str::to_string)
        })
        .as_deref(),
        Some("Incognito: nobody is told you saw their story")
    );

    app.in_window(cx, |window, cx| window.click("stories-incognito", cx));
    app.until(cx, |window, _| {
        window.try_find("settings-incognito").is_some()
    })
    .await;
    app.press(cx, "escape");
    app.until(cx, |window, _| {
        window.try_find("settings-incognito").is_none()
    })
    .await;
    if app.in_window(cx, |window, _| window.try_find("stories-viewer").is_some()) {
        app.press(cx, "escape");
    }
    app.until(cx, |window, _| window.try_find("stories-viewer").is_none())
        .await;
    let seen = format!("Story of {name}");
    app.in_window(cx, |window, _| {
        assert!(
            (0..12usize).any(|at| window
                .try_find(("home-story", at))
                .is_some_and(|ring| ring.label() == Some(seen.as_str()))),
            "{seen}"
        );
    });
}

#[gpui_kit::test]
async fn a_story_of_the_tray_is_liked_on_a_press_and_taken_back(cx: &mut TestAppContext) {
    use snob_desktop::backend::scripted::stories::StoriesAsked;

    let backend = me();
    backend.script(|script| {
        script.feed(None);
    });
    let stories = backend.stories_script();
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("home-story", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(("home-story", 0usize), cx));
    app.until(cx, |window, _| window.try_find("stories-like").is_some())
        .await;
    let likes = || {
        stories
            .asked()
            .into_iter()
            .filter_map(|asked| match asked {
                StoriesAsked::Like(_, wanted) => Some(wanted),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let heart = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| {
            window.find("stories-like").label().map(str::to_string)
        })
    };
    assert!(likes().is_empty(), "nothing is liked by opening it");
    assert_eq!(heart(&app, cx).as_deref(), Some("Like"));

    app.click(cx, "stories-like");
    app.until(cx, |window, _| {
        window.find("stories-like").label() == Some("Unlike")
    })
    .await;
    cx.run_until_parked();
    assert_eq!(likes(), [true]);
    app.press(cx, "l");
    app.until(cx, |window, _| {
        window.find("stories-like").label() == Some("Like")
    })
    .await;
    cx.run_until_parked();
    assert_eq!(likes(), [true, false]);

    stories.like_refused(Some(FeedUnread::Failed(String::new())));
    app.click(cx, "stories-like");
    cx.run_until_parked();
    assert_eq!(likes(), [true, false, true]);
    assert_eq!(heart(&app, cx).as_deref(), Some("Like"), "as it was");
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

fn stranger(pk: u64) -> snob_desktop::backend::Person {
    snob_desktop::backend::Person {
        named: named(pk, &format!("user{pk}")),
        full_name: Some(format!("Invented user{pk}")),
        is_private: false,
        is_verified: false,
        picture: None,
        picture_from: Some(format!(
            "https://scontent.cdninstagram.com/v/invented/{pk}.jpg"
        )),
        you_follow: None,
        you_requested: None,
    }
}

fn changes_of(gained: u64, lost: u64) -> [snob_desktop::backend::Moves; 2] {
    [
        snob_desktop::backend::Moves {
            gained: (1000..1000 + gained).map(stranger).collect(),
            lost: (2000..2000 + lost).map(stranger).collect(),
        },
        snob_desktop::backend::Moves::default(),
    ]
}

#[gpui_kit::test]
async fn home_folds_the_people_who_moved_into_a_stack_of_pictures_that_opens_into_a_list(
    cx: &mut TestAppContext,
) {
    the_day_of_the_scan(cx);
    let backend = me();
    backend.script(|script| {
        script.scans(vec![ScanRow {
            changes: Some(vec![(Side::Followers, 6, 2), (Side::Following, 0, 0)]),
            moves: Some(changes_of(6, 2)),
            ..row(named(42, "me"), true)
        }]);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("changes-toggle", 0usize)).is_some()
    })
    .await;

    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("changes-toggle", 0usize)).label(),
            Some("+6 followers")
        );
        assert_eq!(
            window.find(("changes-toggle", 1usize)).label(),
            Some("\u{2212}2 followers")
        );
        assert!(window.try_find(("changes-toggle", 2usize)).is_none());
        assert!(window.try_find(("changes-list", 0usize)).is_none());
    });

    app.in_window(cx, |window, cx| {
        window.click(("changes-toggle", 0usize), cx)
    });
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert!(window.try_find(("changes-list", 0usize)).is_some());
        assert!(window.try_find(("changes-list", 1usize)).is_none());
        assert_eq!(
            window.find(("changes-person", 0usize)).label(),
            Some("@user1000")
        );
    });

    app.in_window(cx, |window, cx| {
        window.click(("changes-toggle", 0usize), cx)
    });
    app.until(cx, |window, _| {
        window.try_find(("changes-list", 0usize)).is_none()
    })
    .await;
}

#[gpui_kit::test]
async fn home_shows_no_stack_when_nobody_moved(cx: &mut TestAppContext) {
    the_day_of_the_scan(cx);
    let backend = me();
    backend.script(|script| {
        script.scans(vec![ScanRow {
            changes: Some(vec![(Side::Followers, 0, 0), (Side::Following, 0, 0)]),
            moves: Some(changes_of(0, 0)),
            ..row(named(42, "me"), true)
        }]);
    });
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| {
        window.try_find(("home-scan", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find(("changes-toggle", 0usize)).is_none());
        assert!(window.try_find(("changes-toggle", 1usize)).is_none());
    });
}

#[gpui_kit::test]
async fn the_scan_button_on_the_last_scan_card_asks_the_cost_of_the_own_scan(
    cx: &mut TestAppContext,
) {
    the_day_of_the_scan(cx);
    let backend = me();
    backend.script(|script| {
        script.scans(vec![row(named(42, "me"), true)]);
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.until(cx, |window, _| window.try_find("home-scan-own").is_some())
        .await;
    assert_eq!(
        app.label_of(cx, "home-scan-own"),
        "Scan your followers and following"
    );

    app.click(cx, "home-scan-own");
    app.until(cx, |window, _| window.try_find("scan-question").is_some())
        .await;
    assert!(backend.asked().contains(&Asked::ScanCost(Pk::new(42))));
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("scan-question").label(),
            Some("Scan your account?")
        );
    });
    assert!(
        !backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::StartScan(_))),
        "nothing starts before a yes"
    );
}
