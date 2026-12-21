#![cfg(feature = "testing")]

use crate::common::{App, asks_a_frame, disabled, focused, open, open_with, rests};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use snob_core::{Epoch, Pk};
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::backend::{Cost, ScanEnd, ScanProgress, ScanSet, Tally};
use snob_desktop::state::flow::{Named, Screen};
use snob_desktop::state::profile::Side;
use snob_desktop::state::scan::READ_EVERY;
use snob_desktop::system::Settings;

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

async fn own_profile(cx: &mut TestAppContext, app: &App) {
    the_day_of_the_scan(cx);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
            && window.try_find("profile-scan").is_some()
            || window.try_find("profile-scan-stop").is_some()
    })
    .await;
    cx.run_until_parked();
}

async fn their_profile(cx: &mut TestAppContext, app: &App) {
    own_profile(cx, app).await;
    app.click(cx, "profile-following");
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(("person", 0usize), cx));
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
            && window
                .try_find("title")
                .and_then(|title| title.label().map(|said| said.contains("@user0")))
                .unwrap_or(false)
    })
    .await;
    cx.run_until_parked();
}

fn said(app: &App, cx: &mut TestAppContext) -> String {
    app.in_window(cx, |window, _| {
        window
            .try_find("profile-scan-details")
            .and_then(|button| button.label().map(str::to_string))
            .and_then(|name| {
                name.strip_prefix("The scan's details: its counts and their lists.")
                    .map(|said| said.trim_start().to_string())
            })
            .unwrap_or_default()
    })
}

async fn open_details(app: &App, cx: &mut TestAppContext) {
    app.click(cx, "profile-scan-details");
    app.until(cx, |window, _| window.try_find("scan-details").is_some())
        .await;
}

fn close_details(app: &App, cx: &mut TestAppContext) {
    app.press(cx, "escape");
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert!(window.try_find("scan-details").is_none());
    });
    assert!(focused(app, cx, "profile-scan-details"));
}

async fn until_said(app: &App, cx: &mut TestAppContext, wanted: impl Fn(&str) -> bool) {
    for _ in 0..20 {
        cx.run_until_parked();
        if wanted(&said(app, cx)) {
            return;
        }
        cx.executor().advance_clock(READ_EVERY);
    }
    panic!("the line never said it: {:?}", said(app, cx));
}

fn asked_to_start(backend: &Scripted) -> bool {
    backend
        .asked()
        .iter()
        .any(|asked| matches!(asked, Asked::StartScan(_)))
}

fn lists_read(backend: &Scripted, pk: u64) -> usize {
    backend
        .asked()
        .iter()
        .filter(|asked| matches!(asked, Asked::List(owner, _) if *owner == Pk::new(pk)))
        .count()
}

fn step(side: Side, read: u64, of: u64) -> ScanProgress {
    ScanProgress {
        reading: Some(side),
        read,
        of: Some(of),
        left: Some((60, 180)),
        ..ScanProgress::default()
    }
}

fn tally(friends: u64, fans: u64, unfollowers: u64, followed_by: Option<u64>) -> Tally {
    Tally {
        followers: friends + fans,
        following: friends + unfollowers,
        friends,
        fans,
        unfollowers,
        followed_by,
    }
}

#[gpui_kit::test]
async fn the_scan_button_reads_its_cost_alone_and_a_no_sends_nothing(cx: &mut TestAppContext) {
    let app = open(cx, me());
    own_profile(cx, &app).await;
    assert_eq!(
        app.label_of(cx, "profile-scan"),
        "Scan your followers and following"
    );
    assert!(!disabled(&app, cx, "profile-scan"));

    app.click(cx, "profile-scan");
    app.until(cx, |window, _| window.try_find("scan-question").is_some())
        .await;
    assert!(app.backend.asked().contains(&Asked::ScanCost(Pk::new(42))));
    assert!(!asked_to_start(&app.backend), "nothing starts before a yes");
    app.in_window(cx, |window, _| {
        let question = window.find("scan-question");
        assert_eq!(question.label(), Some("Scan your account?"));
        let description = question.description().unwrap_or_default().to_string();
        assert!(
            description.contains("Up to 1,592 accounts"),
            "{description}"
        );
        assert!(
            description.contains("About 15 min to 30 min of reading"),
            "{description}"
        );
        assert!(
            description.contains("It goes on if you leave this page or close the app."),
            "{description}"
        );
        assert!(window.try_find("scan-question-confirm").is_some());
    });
    assert!(focused(&app, cx, "scan-question-cancel"), "focus is on no");

    app.press(cx, "escape");
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert!(window.try_find("scan-question").is_none());
    });
    assert!(!asked_to_start(&app.backend), "a no sends nothing");
}

#[gpui_kit::test]
async fn a_yes_starts_the_job_and_the_page_and_the_band_say_how_far_until_it_ends(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(
            42,
            vec![step(Side::Followers, 12, 25), step(Side::Following, 5, 11)],
        );
        script.scan_ends(42, ScanEnd::Whole);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    app.click(cx, "scan-question-confirm");
    until_said(&app, cx, |said| {
        said.starts_with("Reading the followers: 12 of 25")
    })
    .await;
    assert!(backend.asked().contains(&Asked::StartScan(Pk::new(42))));
    assert!(said(&app, cx).contains("About 3 min left"));
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan-stop").is_some());
        assert!(window.try_find("profile-scan").is_none());
        assert!(
            window.try_find("profile-scan-bar").is_none(),
            "the page's line keeps its height: the bar is in the details"
        );
    });
    open_details(&app, cx).await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan-bar").is_some());
        assert!(window.try_find("scan-details-stop").is_some());
        assert!(window.try_find("scan-details-scan").is_none());
        assert_eq!(window.find("profile-friends").disabled(), Some(true));
    });
    assert!(
        app.label_of(cx, "profile-scan-said")
            .starts_with("Reading the followers: 12 of 25"),
        "{}",
        app.label_of(cx, "profile-scan-said")
    );
    close_details(&app, cx);
    assert_eq!(app.label_of(cx, "status"), "Reading followers, 48 %");
    assert_eq!(lists_read(&backend, 42), 0, "the job reads, not the app");

    backend.release();
    until_said(&app, cx, |said| {
        said.starts_with("Reading the following: 5 of 11")
    })
    .await;
    backend.release();
    until_said(&app, cx, |said| said.contains("followers and")).await;
    assert_eq!(app.label_of(cx, "announcements"), "The scan of @me is done");
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan-stop").is_none());
        assert_eq!(
            window.find("profile-scan").label(),
            Some("Scan your followers and following")
        );
    });
    assert_eq!(app.label_of(cx, "status"), "");
    open_details(&app, cx).await;
    app.in_window(cx, |window, _| {
        assert_ne!(window.find("profile-friends").disabled(), Some(true));
        assert!(window.try_find("profile-scan-bar").is_none());
        assert_eq!(window.find("scan-details-scan").label(), Some("Scan again"));
        assert_eq!(
            window.find("scan-details-followers").label(),
            Some("Followers: 1,234, open the list")
        );
        assert!(window.try_find("scan-details-stop").is_none());
    });
}

fn places(app: &App, cx: &mut TestAppContext) -> Vec<gpui_kit::Bounds<gpui_kit::Pixels>> {
    app.in_window(cx, |window, _| {
        let action = window
            .try_find("profile-scan")
            .or_else(|| window.try_find("profile-scan-stop"))
            .expect("the scan's button or its Stop");
        vec![
            window.find("profile-followers").bounds(),
            window.find("profile-following").bounds(),
            action.bounds(),
            window.find("profile-scan-details").bounds(),
            window.find(("profile-tile", 0usize)).bounds(),
        ]
    })
}

#[gpui_kit::test]
async fn nothing_of_the_page_moves_as_a_scan_starts_goes_and_ends(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
        script.scan_ends(42, ScanEnd::Whole);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    settle(&app, cx);
    let before = places(&app, cx);

    app.click(cx, "profile-scan");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    app.click(cx, "scan-question-confirm");
    until_said(&app, cx, |said| said.starts_with("Reading the followers")).await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan-stop").is_some());
    });
    settle(&app, cx);
    assert_eq!(places(&app, cx), before, "while the scan goes");

    backend.release();
    until_said(&app, cx, |said| said.contains("followers and")).await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan").is_some());
    });
    settle(&app, cx);
    assert_eq!(places(&app, cx), before, "once the scan has ended");
}

#[gpui_kit::test]
async fn a_scan_that_read_nothing_because_the_lists_had_not_moved_says_so_on_the_page(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
        script.scan_ends(42, ScanEnd::Unchanged);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    app.click(cx, "scan-question-confirm");
    until_said(&app, cx, |said| said.starts_with("Reading the followers")).await;

    backend.release();
    until_said(&app, cx, |said| {
        said.contains("Nothing has changed since the last scan, so nothing was read.")
    })
    .await;
    assert_eq!(
        app.label_of(cx, "announcements"),
        "Nothing has changed since the last scan, so nothing was read."
    );
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan-stop").is_none());
        assert!(window.try_find("profile-scan").is_some());
    });
}

#[gpui_kit::test]
async fn a_scan_whose_job_cannot_be_read_for_a_moment_is_never_said_to_have_ended(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    backend.script(|script| {
        script.scan_reads_fail(3);
    });
    app.click(cx, "scan-question-confirm");
    let reads = || {
        backend
            .asked()
            .iter()
            .filter(|asked| matches!(asked, Asked::ScanProgress(_)))
            .count()
    };
    for _ in 0..20 {
        cx.run_until_parked();
        if reads() > 3 {
            break;
        }
        assert!(
            !said(&app, cx).contains("did not finish"),
            "{}",
            said(&app, cx)
        );
        cx.executor().advance_clock(READ_EVERY);
    }
    until_said(&app, cx, |said| {
        said.starts_with("Reading the followers: 12 of 25")
    })
    .await;
    let announced = app.label_of(cx, "announcements");
    assert!(!announced.contains("did not finish"), "{announced}");
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan-stop").is_some());
    });
}

#[gpui_kit::test]
async fn a_scan_going_is_found_again_at_a_start_and_its_stop_keeps_what_was_read(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Following, 3, 11)]);
        script.scan_going(named(42, "me"));
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    until_said(&app, cx, |said| {
        said.starts_with("Reading the following: 3 of 11")
    })
    .await;
    assert!(!asked_to_start(&backend), "it was going already");

    app.click(cx, "profile-scan-stop");
    until_said(&app, cx, |said| said.starts_with("Stopped.")).await;
    assert!(
        backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::StopScan(_)))
    );
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan-stop").is_none());
    });
}

#[gpui_kit::test]
async fn a_list_a_scan_reads_is_not_read_here_and_its_counter_says_so(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.scan_going(named(42, "me"));
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.until(cx, |window, _| {
        window
            .try_find("profile-followers")
            .is_some_and(|counter| counter.disabled() == Some(true))
    })
    .await;
    assert!(
        app.label_of(cx, "profile-followers")
            .ends_with("A scan is reading this list"),
        "{}",
        app.label_of(cx, "profile-followers")
    );
    app.click(cx, "profile-followers");
    cx.run_until_parked();
    assert_eq!(lists_read(&backend, 42), 0, "nothing is read");
}

#[gpui_kit::test]
async fn a_scan_of_another_account_leaves_the_own_lists_readable(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.scan_going(named(1000, "user0"));
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.in_window(cx, |window, _| {
        assert_ne!(window.find("profile-followers").disabled(), Some(true));
    });
    app.click(cx, "profile-followers");
    app.until_screen(cx, |screen| matches!(screen, Screen::People { .. }))
        .await;
    cx.run_until_parked();
    assert!(lists_read(&backend, 42) > 0, "the own list is read");
}

#[gpui_kit::test]
async fn a_list_a_job_started_elsewhere_since_reads_is_not_read_when_it_opens(
    cx: &mut TestAppContext,
) {
    let backend = me();
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    backend.script(|script| {
        script.scan_going(named(42, "me"));
    });
    app.click(cx, "profile-following");
    app.until_screen(cx, |screen| matches!(screen, Screen::People { .. }))
        .await;
    cx.run_until_parked();
    assert_eq!(lists_read(&backend, 42), 0, "the job reads it, not the app");
}

#[gpui_kit::test]
async fn another_account_s_scan_asks_its_consent_and_its_counts_open_its_sets_sending_nothing(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.scanned(1000, tally(4, 20, 7, Some(3)));
    });
    let app = open(cx, backend.clone());
    their_profile(cx, &app).await;
    assert_eq!(
        app.label_of(cx, "profile-scan"),
        "Scan the followers and following of @user0"
    );

    app.click(cx, "profile-scan");
    app.until(cx, |window, _| window.try_find("scan-question").is_some())
        .await;
    app.in_window(cx, |window, _| {
        let question = window.find("scan-question");
        assert_eq!(question.label(), Some("Scan @user0?"));
        assert!(
            question
                .description()
                .unwrap_or_default()
                .starts_with("Their followers and following are other people's lists.")
        );
    });
    app.press(cx, "escape");
    cx.run_until_parked();

    app.in_window(cx, |window, _| {
        assert!(
            window.try_find("profile-followed-by").is_none(),
            "what a scan crossed is in its details, not on the page"
        );
    });
    open_details(&app, cx).await;
    app.until(cx, |window, _| {
        window.try_find("profile-followed-by").is_some()
    })
    .await;
    assert_eq!(app.label_of(cx, "scan-details"), "Scan of @user0");
    for (id, label) in [
        ("profile-friends", "4 mutual, open the list"),
        ("profile-fans", "20 fans, open the list"),
        (
            "profile-unfollowers",
            "7 not following @user0 back, open the list",
        ),
        (
            "profile-followed-by",
            "Followed by 3 you follow, open the list",
        ),
    ] {
        assert_eq!(app.label_of(cx, id), label);
    }

    let before = lists_read(&backend, 1000);
    app.click(cx, "profile-followed-by");
    app.until_screen(cx, |screen| {
        matches!(screen, Screen::Scan { owner, set: ScanSet::FollowedBy } if owner.pk == Pk::new(1000))
    })
    .await;
    assert_eq!(
        lists_read(&backend, 1000),
        before,
        "a set is read from what is stored"
    );
    assert!(!asked_to_start(&backend));
}

#[gpui_kit::test]
async fn a_count_of_one_is_said_by_its_own_message_in_both_languages(cx: &mut TestAppContext) {
    for (locale, friend) in [
        ("en", "1 friend, open the list"),
        ("es", "1 amigo, abrir la lista"), // i18n-allow
    ] {
        let backend = me();
        backend.script(|script| {
            script.scanned(42, tally(1, 1, 1, None));
        });
        let app = open_with(
            cx,
            backend,
            Settings {
                locale: locale.to_string(),
                ..Settings::default()
            },
        );
        own_profile(cx, &app).await;
        app.click(cx, "profile-scan-details");
        app.until(cx, |window, _| {
            window
                .try_find("profile-friends")
                .is_some_and(|row| row.disabled() != Some(true))
        })
        .await;
        assert_eq!(app.label_of(cx, "profile-friends"), friend);
    }
}

#[gpui_kit::test]
async fn a_scan_that_cannot_start_has_no_yes_and_its_one_answer_closes_it(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        let held = Cost {
            held_until: Some(Epoch::new(1_790_020_000)),
            ..default_cost()
        };
        script.scan_cost(42, held);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| window.try_find("scan-question").is_some())
        .await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("scan-question-confirm").is_none());
        assert_eq!(window.find("scan-question-cancel").label(), Some("Close"));
    });
    app.click(cx, "scan-question-cancel");
    cx.run_until_parked();
    assert!(!asked_to_start(&backend));
}

#[gpui_kit::test]
async fn without_snob_beside_the_app_the_button_says_why_it_does_nothing(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.no_snob();
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    assert!(disabled(&app, cx, "profile-scan"));
    let why = "A part of snob is missing. Reinstall snob";
    assert_eq!(app.label_of(cx, "profile-scan"), why);
    assert!(said(&app, cx).contains(why));
    app.click(cx, "profile-scan");
    cx.run_until_parked();
    assert!(!backend.asked().contains(&Asked::ScanCost(Pk::new(42))));
}

fn default_cost() -> Cost {
    let backend = me();
    let cost =
        snob_desktop::backend::ScansBackend::scan_cost(&backend, named(42, "me"), Pk::new(42));
    cost.blocking_recv()
        .expect("the script answers")
        .expect("it has a cost")
}

#[gpui_kit::test]
async fn leaving_the_page_leaves_the_scan_going_and_the_band_says_how_far(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    app.click(cx, "scan-question-confirm");
    until_said(&app, cx, |said| said.starts_with("Reading the followers")).await;

    app.click(cx, "band-back");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    cx.executor().advance_clock(READ_EVERY);
    cx.run_until_parked();
    assert_eq!(app.label_of(cx, "status"), "Reading followers, 48 %");
    assert!(
        !backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::StopScan(_))),
        "leaving stops nothing"
    );
}

#[gpui_kit::test]
async fn a_scan_follows_the_account_in_use_and_is_found_again_when_it_is_back(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![
        account(42, "me", true),
        account(9001, "someone", false),
    ]);
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
        script.scan_going(named(42, "me"));
    });
    let app = open(cx, backend.clone());
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    let status = |app: &App, cx: &mut TestAppContext| {
        for _ in 0..10 {
            cx.executor().advance_clock(READ_EVERY);
            cx.run_until_parked();
        }
        app.label_of(cx, "status")
    };
    assert_eq!(status(&app, cx), "Reading followers, 48 %");

    let switch = |app: &App, cx: &mut TestAppContext| {
        app.click(cx, "account");
        app.click(cx, "menu-switch");
        app.in_window(cx, |window, cx| window.click(("menu-account", 0usize), cx));
    };
    switch(&app, cx);
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell
            .read(cx)
            .active()
            .is_some_and(|active| active.named.pk == 9001.into())
    })
    .await;
    assert_eq!(status(&app, cx), "", "another account's scan is not said");

    switch(&app, cx);
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell
            .read(cx)
            .active()
            .is_some_and(|active| active.named.pk == 42.into())
    })
    .await;
    assert_eq!(status(&app, cx), "Reading followers, 48 %");
    assert!(!asked_to_start(&backend));
}

#[gpui_kit::test]
async fn offline_the_scan_button_says_why_and_starts_nothing(cx: &mut TestAppContext) {
    let app = open(cx, me());
    own_profile(cx, &app).await;
    app.system.say(snob_desktop::system::Event::Online(false));
    app.until(cx, |window, _| {
        window
            .try_find("profile-scan")
            .is_some_and(|button| button.disabled() == Some(true))
    })
    .await;
    assert_eq!(
        app.label_of(cx, "profile-scan"),
        "No internet connection: the scan can start once there is one"
    );
    app.click(cx, "profile-scan");
    cx.run_until_parked();
    assert!(!app.backend.asked().contains(&Asked::ScanCost(Pk::new(42))));

    app.system.say(snob_desktop::system::Event::Online(true));
    app.until(cx, |window, _| {
        window
            .try_find("profile-scan")
            .is_some_and(|button| button.disabled() != Some(true))
    })
    .await;
}

#[gpui_kit::test]
async fn signing_out_while_scanning_lets_go_of_the_scan_and_its_band(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
        script.scan_going(named(42, "me"));
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    until_said(&app, cx, |said| said.starts_with("Reading the followers")).await;
    assert_eq!(app.label_of(cx, "status"), "Reading followers, 48 %");

    app.click(cx, "account");
    app.click(cx, "menu-sign-out");
    app.click(cx, "sign-out-confirm");
    app.until_screen(cx, |screen| matches!(screen, Screen::Start { .. }))
        .await;
    for _ in 0..3 {
        cx.executor().advance_clock(READ_EVERY);
        cx.run_until_parked();
    }
    assert_eq!(app.label_of(cx, "status"), "");
    let reads = backend
        .asked()
        .iter()
        .filter(|asked| matches!(asked, Asked::ScanProgress(_)))
        .count();
    cx.executor().advance_clock(READ_EVERY * 3);
    cx.run_until_parked();
    let after = backend
        .asked()
        .iter()
        .filter(|asked| matches!(asked, Asked::ScanProgress(_)))
        .count();
    assert_eq!(after, reads, "nothing of it is read any more");
}

fn settle(app: &App, cx: &mut TestAppContext) {
    for _ in 0..40 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
        app.in_window(cx, |_, _| ());
    }
}

#[gpui_kit::test]
async fn a_scan_resting_or_waiting_for_the_day_is_drawn_still_and_asks_for_no_frame(
    cx: &mut TestAppContext,
) {
    let backend = me();
    let resting = ScanProgress {
        resting_until: Some(Epoch::new(1_790_010_600)),
        ..step(Side::Followers, 12, 25)
    };
    let waiting = ScanProgress {
        day_until: Some(Epoch::new(1_790_050_000)),
        ..step(Side::Following, 3, 11)
    };
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25), resting, waiting]);
        script.scan_going(named(42, "me"));
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    until_said(&app, cx, |said| said.starts_with("Reading the followers")).await;
    settle(&app, cx);
    assert!(asks_a_frame(&app, cx), "the ring turns while it reads");

    backend.release();
    until_said(&app, cx, |said| {
        said.starts_with("Resting as a person would")
    })
    .await;
    rests(&app, cx).await;

    backend.release();
    until_said(&app, cx, |said| {
        said.starts_with("Waiting for the day's accounts")
    })
    .await;
    rests(&app, cx).await;
    app.in_window(cx, |window, _| {
        assert!(
            window.try_find("profile-scan-stop").is_some(),
            "it still goes"
        );
    });
}

async fn followers_read_beside(cx: &mut TestAppContext, app: &App) {
    own_profile(cx, app).await;
    app.backend.hold_the_lists();
    app.click(cx, "profile-followers");
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    app.click(cx, "people-options");
    app.click(cx, "people-detach");
    app.until(cx, |window, _| window.try_find("profile-scan").is_some())
        .await;
    cx.run_until_parked();
}

async fn say_yes(app: &App, cx: &mut TestAppContext) {
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        let description = window
            .find("scan-question")
            .description()
            .unwrap_or_default()
            .to_string();
        assert!(
            description.contains("This app is reading the followers now"),
            "{description}"
        );
    });
    app.click(cx, "scan-question-confirm");
    cx.run_until_parked();
}

#[gpui_kit::test]
async fn a_yes_stops_the_app_s_own_walk_of_a_list_and_starts_the_scan_once_it_has_ended(
    cx: &mut TestAppContext,
) {
    let backend = me();
    let app = open(cx, backend.clone());
    followers_read_beside(cx, &app).await;
    assert!(!backend.list_stopped());
    say_yes(&app, cx).await;
    assert!(backend.list_stopped(), "the walk was told to stop");
    assert!(!asked_to_start(&backend), "nothing starts beside it");

    backend.release();
    for _ in 0..10 {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(100));
        cx.run_until_parked();
    }
    let asked = backend.asked();
    let list = asked
        .iter()
        .position(|asked| matches!(asked, Asked::List(..)))
        .expect("the walk");
    let start = asked
        .iter()
        .position(|asked| matches!(asked, Asked::StartScan(_)))
        .expect("the scan started once the walk ended");
    assert!(list < start);
}

#[gpui_kit::test]
async fn a_walk_of_the_app_s_that_does_not_end_when_told_starts_no_scan_and_says_why(
    cx: &mut TestAppContext,
) {
    let backend = me();
    let app = open(cx, backend.clone());
    followers_read_beside(cx, &app).await;
    say_yes(&app, cx).await;
    for _ in 0..12 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert!(!asked_to_start(&backend), "never beside the app's own walk");
    assert!(
        said(&app, cx).contains("this app is still reading one of the lists"),
        "{}",
        said(&app, cx)
    );
    app.in_window(cx, |window, _| {
        assert!(window.try_find("profile-scan").is_some());
    });
    assert!(
        app.label_of(cx, "profile-scan-said")
            .contains("this app is still reading one of the lists"),
        "{}",
        app.label_of(cx, "profile-scan-said")
    );
}

#[gpui_kit::test]
async fn a_scan_refused_under_the_settings_leaves_its_details_to_the_profile_s_line(
    cx: &mut TestAppContext,
) {
    let backend = me();
    let app = open(cx, backend.clone());
    followers_read_beside(cx, &app).await;
    say_yes(&app, cx).await;
    app.press(cx, snob_desktop::ui::keys::SETTINGS.binding);
    app.until_settings(cx).await;
    for _ in 0..12 {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
    }
    assert!(!asked_to_start(&backend));
    app.in_window(cx, |window, _| {
        assert!(window.try_find("scan-details").is_none());
    });
    assert!(focused(&app, cx, "settings-app"), "focus stays in them");

    app.press(cx, "escape");
    open_details(&app, cx).await;
    assert!(
        app.label_of(cx, "profile-scan-said")
            .contains("this app is still reading one of the lists")
    );
}

#[gpui_kit::test]
async fn a_push_back_in_a_scan_puts_the_band_in_its_pause_and_the_button_says_when_it_lifts(
    cx: &mut TestAppContext,
) {
    let backend = me();
    let until = Epoch::new(snob_core::clock::now().get() + 7_200);
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
        script.scan_ends(
            42,
            ScanEnd::Short {
                side: Side::Followers,
                why: snob_desktop::backend::Short::PushBack { until: Some(until) },
            },
        );
        script.scan_going(named(42, "me"));
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    until_said(&app, cx, |said| said.starts_with("Reading the followers")).await;

    backend.script(|script| {
        script.paused_until(Some(until));
    });
    backend.release();
    until_said(&app, cx, |said| said.starts_with("Instagram pushed back")).await;
    app.until(cx, |window, _| {
        window
            .try_find("status")
            .and_then(|status| {
                status
                    .label()
                    .map(|said| said.starts_with("Instagram asked for a pause"))
            })
            .unwrap_or(false)
    })
    .await;
    assert!(disabled(&app, cx, "profile-scan"));
    assert!(
        app.label_of(cx, "profile-scan")
            .starts_with("Instagram asked snob to wait: nothing is read until "),
        "{}",
        app.label_of(cx, "profile-scan")
    );
    app.click(cx, "profile-scan");
    cx.run_until_parked();
    assert!(!backend.asked().contains(&Asked::ScanCost(Pk::new(42))));
}

#[gpui_kit::test]
async fn a_private_profile_s_scan_is_disabled_with_its_reason_and_reads_no_cost(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.private(1000);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-following");
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(("person", 0usize), cx));
    app.until(cx, |window, _| {
        window.try_find("profile-hidden").is_some() && window.try_find("profile-scan").is_some()
    })
    .await;
    cx.run_until_parked();
    assert!(disabled(&app, cx, "profile-scan"));
    assert_eq!(
        app.label_of(cx, "profile-scan"),
        "This account's lists are private"
    );
    app.click(cx, "profile-scan");
    cx.run_until_parked();
    assert!(!backend.asked().contains(&Asked::ScanCost(Pk::new(1000))));
}

#[gpui_kit::test]
async fn at_twice_the_text_the_question_scrolls_with_the_keys_and_its_going_on_stays_in_sight(
    cx: &mut TestAppContext,
) {
    let mut long = Cost {
        day_waits: 3,
        unknown: true,
        ..default_cost()
    };
    for list in &mut long.lists {
        list.fate = snob_desktop::backend::Fate::ReadIfMoved;
    }
    let backend = me();
    backend.script(|script| {
        script.scan_cost(1000, long);
    });
    let app = open_with(
        cx,
        backend,
        Settings {
            text_scale: 2.0,
            ..Settings::default()
        },
    );
    cx.simulate_window_resize(
        app.window,
        gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)),
    );
    their_profile(cx, &app).await;
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    cx.simulate_window_resize(
        app.window,
        gpui_kit::size(gpui_kit::px(800.), gpui_kit::px(600.)),
    );
    cx.run_until_parked();
    let last_below = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| {
            let seen = window.find("scan-question-lines").bounds();
            let last = (0..20usize)
                .rev()
                .find_map(|at| window.try_find(("scan-question-line", at)))
                .expect("a line");
            f32::from(last.bounds().bottom() - seen.bottom())
        })
    };
    app.in_window(cx, |window, _| {
        let dialog = window.find("scan-question").bounds();
        let goes_on = window.find("scan-question-goes-on-line").bounds();
        assert!(
            goes_on.bottom() <= dialog.bottom() && goes_on.top() >= dialog.top(),
            "that it goes on is in sight before a yes"
        );
    });
    assert!(
        last_below(&app, cx) > 1.0,
        "the lines are more than the room"
    );
    for _ in 0..6 {
        if focused(&app, cx, "scan-question-lines") {
            break;
        }
        app.press(cx, "tab");
    }
    assert!(focused(&app, cx, "scan-question-lines"), "Tab reaches them");
    app.press(cx, "end");
    cx.run_until_parked();
    assert!(
        last_below(&app, cx) <= 1.0,
        "the keys scroll to the last line: {}",
        last_below(&app, cx)
    );
    app.press(cx, "home");
    cx.run_until_parked();
    assert!(last_below(&app, cx) > 1.0, "and back to the top");
}

#[gpui_kit::test]
async fn by_the_keys_alone_focus_goes_from_scan_to_its_stop_and_back_when_it_ends(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
        script.scan_ends(42, ScanEnd::Whole);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    for _ in 0..60 {
        if focused(&app, cx, "profile-scan") {
            break;
        }
        app.press(cx, "tab");
    }
    assert!(focused(&app, cx, "profile-scan"), "Tab reaches Scan");
    app.press(cx, "enter");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    assert!(focused(&app, cx, "scan-question-cancel"));
    app.press(cx, "tab");
    assert!(focused(&app, cx, "scan-question-confirm"));
    app.press(cx, "enter");
    until_said(&app, cx, |said| said.starts_with("Reading the followers")).await;
    assert!(
        focused(&app, cx, "profile-scan-stop"),
        "the Scan pressed is gone: focus is on its Stop"
    );

    backend.release();
    until_said(&app, cx, |said| said.contains("followers and")).await;
    assert!(
        focused(&app, cx, "profile-scan"),
        "the Stop is gone: focus is back on Scan"
    );
}

#[gpui_kit::test]
async fn the_details_fold_what_changed_since_the_last_scan_until_they_are_opened(
    cx: &mut TestAppContext,
) {
    use snob_desktop::backend::{Moves, Person, ScanRow};
    let person = |pk: u64| Person {
        named: named(pk, &format!("user{pk}")),
        full_name: None,
        is_private: false,
        is_verified: false,
        picture: None,
        picture_from: None,
        you_follow: None,
        you_requested: None,
    };
    let backend = me();
    backend.script(|script| {
        script.scanned(
            42,
            Tally {
                followers: 9,
                following: 6,
                friends: 3,
                fans: 6,
                unfollowers: 3,
                followed_by: None,
            },
        );
        script.scans(vec![ScanRow {
            owner: named(42, "me"),
            own: true,
            taken_at: Some(Epoch::new(1_790_000_000)),
            counts: None,
            changes: Some(vec![(Side::Followers, 2, 0), (Side::Following, 0, 1)]),
            moves: Some([
                Moves {
                    gained: vec![person(1), person(2)],
                    lost: Vec::new(),
                },
                Moves {
                    gained: Vec::new(),
                    lost: vec![person(3)],
                },
            ]),
            apart: false,
            missing: None,
            unfinished: false,
        }]);
    });
    let app = open(cx, backend);
    own_profile(cx, &app).await;
    open_details(&app, cx).await;
    app.until(cx, |window, _| {
        window.try_find("scan-details-changes").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("scan-details-changes").label(),
            Some("Changes since the last scan")
        );
        assert_eq!(
            window.find(("changes-toggle", 4usize)).label(),
            Some("+2 followers")
        );
        assert_eq!(
            window.find(("changes-toggle", 7usize)).label(),
            Some("\u{2212}1 following")
        );
        assert!(window.try_find(("changes-list", 4usize)).is_none());
    });
    app.in_window(cx, |window, cx| {
        window.click(("changes-toggle", 4usize), cx)
    });
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert!(window.try_find(("changes-list", 4usize)).is_some());
    });
}

#[gpui_kit::test]
async fn the_scan_button_in_the_details_asks_the_cost_alone(cx: &mut TestAppContext) {
    let app = open(cx, me());
    own_profile(cx, &app).await;
    open_details(&app, cx).await;

    app.click(cx, "scan-details-scan");
    app.until(cx, |window, _| window.try_find("scan-question").is_some())
        .await;
    assert!(app.backend.asked().contains(&Asked::ScanCost(Pk::new(42))));
    app.in_window(cx, |window, _| {
        assert!(window.try_find("scan-details").is_none());
        assert_eq!(
            window.find("scan-question").label(),
            Some("Scan your account?")
        );
    });
    assert!(!asked_to_start(&app.backend), "nothing starts before a yes");
}

#[gpui_kit::test]
async fn the_own_scan_offers_not_to_ask_again(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| {
        window.try_find("scan-question-confirm").is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        let stop = window.find("scan-question-stop-asking");
        assert_eq!(stop.label(), Some("Don't ask again for my account"));
    });
    app.click(cx, "scan-question-stop-asking");
    app.click(cx, "scan-question-confirm");
    app.until(cx, |window, _| window.try_find("profile-scan-stop").is_some())
        .await;
    let asked = backend.asked();
    assert!(asked.contains(&Asked::RememberAsksBeforeOwnScan(false)));
    assert!(asked.contains(&Asked::StartScan(42.into())));
}

#[gpui_kit::test]
async fn told_not_to_ask_the_own_scan_starts_at_the_press(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.asks_before_own_scan(false);
        script.scan_goes(42, vec![step(Side::Followers, 12, 25)]);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-scan");
    app.until(cx, |window, _| window.try_find("profile-scan-stop").is_some())
        .await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("scan-question").is_none(), "nothing asked");
    });
    assert!(backend.asked().contains(&Asked::StartScan(42.into())));
}
