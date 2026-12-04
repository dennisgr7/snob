//! Home, driven in process on the scripted backend: the scans stored, the
//! account in use's own first with its counts and what moved, then the
//! others'; the row of a scan going with how far it is and its Stop; and
//! how to make the first scan. **What was asked of the backend**: the scans
//! and the job going, read from files, and no list.

#![cfg(feature = "testing")]

use crate::common::{App, open};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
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
        assert_eq!(window.find("home-yours").label(), Some("Your account"));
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
        assert!(window.try_find("home-yours").is_none());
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
    assert_eq!(app.title(cx).0, "Your followers say hi");
}
