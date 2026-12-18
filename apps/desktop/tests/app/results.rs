//! A scan's results, driven in process on the scripted backend: the list
//! screen showing a set of a scan stored, its filters at the right with the
//! chosen set's subfilters beneath it, and **what was asked of the backend**:
//! the scan stored and its sets, which send nothing, and never a list read.

#![cfg(feature = "testing")]

use crate::common::{App, focused, open, open_with};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Role, TestAppContext, px, size};
use snob_core::{Epoch, Pk};
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::backend::{Mutuals, Narrow, ScanSet, Short, Tally};
use snob_desktop::state::flow::Screen;
use snob_desktop::state::profile::Side;
use snob_desktop::system::Settings;

/// The account in use, `me` (42), with a scan of its own stored: 6 friends,
/// 9 fans and 4 it follows that do not follow back.
fn scanned() -> Scripted {
    let backend = Scripted::with(vec![account(42, "me", true)]);
    backend.script(|script| {
        script.scanned(42, tally(6, 9, 4));
    });
    backend
}

fn tally(friends: u64, fans: u64, unfollowers: u64) -> Tally {
    Tally {
        followers: friends + fans,
        following: friends + unfollowers,
        friends,
        fans,
        unfollowers,
        followed_by: None,
    }
}

/// Every scripted list was read at 14:13 on its day: from now on every
/// screen's words are said later that day.
fn the_day_of_the_scan(cx: &mut TestAppContext) {
    cx.update(|cx| snob_desktop::ui::now::fix_now(Epoch::new(1_790_010_000), cx));
}

/// The profile of the account in use, opened from its menu, its scan
/// stored read.
async fn own_profile(cx: &mut TestAppContext, app: &App) {
    the_day_of_the_scan(cx);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    until_read(app, cx, "@me").await;
}

/// Waits until the profile of `who` is read, its scan stored with it.
async fn until_read(app: &App, cx: &mut TestAppContext, who: &'static str) {
    app.until(cx, move |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
            && window
                .try_find("title")
                .and_then(|title| title.label().map(|said| said.contains(who)))
                .unwrap_or(false)
    })
    .await;
    cx.run_until_parked();
}

/// The followers of the account in use's scan, opened from its counter.
async fn own_results(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    results_of(cx, &app).await;
    app
}

async fn results_of(cx: &mut TestAppContext, app: &App) {
    own_profile(cx, app).await;
    open_the_followers(app, cx).await;
}

/// The followers counter of the profile shown, opening its scan's set.
async fn open_the_followers(app: &App, cx: &mut TestAppContext) {
    app.click(cx, "profile-followers");
    app.until_screen(cx, |screen| matches!(screen, Screen::Scan { .. }))
        .await;
    until_rows(app, cx).await;
}

async fn until_rows(app: &App, cx: &mut TestAppContext) {
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
}

/// Waits until the line under the title says something `wanted` takes.
async fn until_said(app: &App, cx: &mut TestAppContext, wanted: impl Fn(&str) -> bool) {
    app.until(cx, |window, _| {
        window
            .try_find("people-progress")
            .is_some_and(|line| line.label().is_some_and(&wanted))
    })
    .await;
}

async fn until_titled(app: &App, cx: &mut TestAppContext, wanted: &'static str) {
    app.until(cx, move |window, _| {
        window
            .try_find("title")
            .is_some_and(|title| title.label() == Some(wanted))
    })
    .await;
}

fn shown(app: &App, cx: &mut TestAppContext) -> Screen {
    app.shell.read_with(cx, |shell, _| shell.shown().clone())
}

/// How many rows the list shows.
fn rows(app: &App, cx: &mut TestAppContext) -> usize {
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        (0..200usize)
            .take_while(|at| window.try_find(("person", *at)).is_some())
            .count()
    })
}

/// What was asked of the backend that could reach Instagram: a list, a
/// profile, a tab, a page, a scan's cost or its start.
fn sent(backend: &Scripted) -> Vec<Asked> {
    backend
        .asked()
        .into_iter()
        .filter(|asked| {
            matches!(
                asked,
                Asked::List(..)
                    | Asked::Profile(_)
                    | Asked::Tiles(..)
                    | Asked::MoreTiles(..)
                    | Asked::ScanCost(_)
                    | Asked::StartScan(_)
            )
        })
        .collect()
}

/// `user0` (1000), the first row of the own scan, its profile opened from
/// that row and its followers from their counter.
async fn their_results(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = own_results(cx, backend).await;
    app.in_window(cx, |window, cx| window.click(("person", 0usize), cx));
    until_read(&app, cx, "@user0").await;
    open_the_followers(&app, cx).await;
    app
}

#[gpui_kit::test]
async fn after_a_scan_of_one_moment_the_counters_open_its_sets_and_send_nothing(
    cx: &mut TestAppContext,
) {
    let backend = scanned();
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    let before = sent(&backend);

    open_the_followers(&app, cx).await;
    assert_eq!(
        shown(&app, cx),
        Screen::Scan {
            owner: account(42, "me", true).named,
            set: ScanSet::Followers
        }
    );
    assert_eq!(app.title(cx).0, "Followers of @me");
    assert_eq!(
        app.label_of(cx, "people-progress"),
        "15 accounts. Last scan at 14:13."
    );
    app.click(cx, "band-back");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.click(cx, "profile-following");
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Scan { set, .. } if *set == ScanSet::Following),
    )
    .await;
    until_said(&app, cx, |said| said.starts_with("10 accounts.")).await;

    assert_eq!(sent(&backend), before, "nothing that sends was asked");
    assert!(
        backend
            .asked()
            .contains(&Asked::ScanSet(Pk::new(42), ScanSet::Following, None))
    );
}

#[gpui_kit::test]
async fn without_a_scan_of_one_moment_a_counter_opens_its_list_as_before(cx: &mut TestAppContext) {
    let backend = scanned();
    backend.script(|script| {
        script.apart(42);
    });
    let app = open(cx, backend.clone());
    own_profile(cx, &app).await;
    app.click(cx, "profile-followers");
    app.until_screen(cx, |screen| matches!(screen, Screen::People { .. }))
        .await;
    until_rows(&app, cx).await;
    assert!(
        backend
            .asked()
            .contains(&Asked::List(Pk::new(42), Side::Followers)),
        "the list is read as it was"
    );
}

#[gpui_kit::test]
async fn the_filters_button_opens_the_panel_on_the_right_and_focus_goes_to_the_chosen_set(
    cx: &mut TestAppContext,
) {
    let app = own_results(cx, scanned()).await;
    app.in_window(cx, |window, _| {
        let button = window.find("people-filters");
        assert_eq!(button.role(), Some(Role::Button));
        assert_eq!(button.label(), Some("Filters"));
        assert_eq!(button.expanded(), Some(false));
        assert!(window.try_find("people-filters-panel").is_none());
    });
    app.click(cx, "people-filters");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("people-filters").expanded(), Some(true));
        let panel = window.find("people-filters-panel");
        assert_eq!(panel.role(), Some(Role::Complementary));
        assert_eq!(panel.label(), Some("Filters"));
        let list = window.find("people-list").bounds();
        let at = panel.bounds();
        assert!(
            at.origin.x >= list.origin.x + list.size.width - px(0.5),
            "at the list's right: {at:?} beside {list:?}"
        );
        // A row is never under it.
        let row = window.find(("person", 0usize)).bounds();
        assert!(row.origin.x + row.size.width <= at.origin.x, "{row:?}");
        // A plain group, so that the subfilters' radio group beside its
        // radios is never one radio group inside another.
        assert_eq!(window.find("people-sets").role(), Some(Role::Group));
        let followers = window.find(("people-set", 0usize));
        assert_eq!(followers.role(), Some(Role::RadioButton));
        assert_eq!(followers.label(), Some("Followers, 15"));
        assert_eq!(followers.checked(), Some(true));
        assert_eq!(followers.focused(), Some(true), "focus on the set chosen");
        assert_eq!(
            window.find(("people-set", 2usize)).label(),
            Some("Friends, 6")
        );
        assert_eq!(window.find(("people-set", 3usize)).label(), Some("Fans, 9"));
        assert_eq!(
            window.find(("people-set", 4usize)).label(),
            Some("Not following you back, 4")
        );
        assert!(
            window.try_find(("people-set", 5usize)).is_none(),
            "five sets of the own account"
        );
    });
    app.click(cx, "people-filters-close");
    assert!(app.in_window(cx, |window, _| {
        window.try_find("people-filters-panel").is_none()
    }));
    assert!(focused(&app, cx, "people-filters"), "focus back on Filters");
}

#[gpui_kit::test]
async fn choosing_a_set_shows_its_subfilters_after_it_and_its_rows_sending_nothing(
    cx: &mut TestAppContext,
) {
    let backend = scanned();
    // Where the subfilters end up: they come in from above over a time
    // the wall clock measures, which a fast machine is still inside of.
    let app = open_with(
        cx,
        backend.clone(),
        Settings {
            reduce_motion: true,
            ..Settings::default()
        },
    );
    results_of(cx, &app).await;
    let before = sent(&backend);
    app.click(cx, "people-filters");
    app.in_window(cx, |window, cx| window.click(("people-set", 3usize), cx));
    until_titled(&app, cx, "Your fans").await;
    assert_eq!(rows(&app, cx), 9);
    app.in_window(cx, |window, _| {
        assert_eq!(window.find(("people-set", 3usize)).checked(), Some(true));
        assert_eq!(window.find(("people-set", 0usize)).checked(), Some(false));
        let narrows = window.find("people-narrows");
        assert_eq!(narrows.role(), Some(Role::RadioGroup));
        assert_eq!(narrows.label(), Some("Fans subfilters"));
        // Drawn right after the chosen set, before the next one.
        let fans = window.find(("people-set", 3usize)).bounds();
        let next = window.find(("people-set", 4usize)).bounds();
        let branch = narrows.bounds();
        assert!(branch.origin.y >= fans.origin.y + fans.size.height - px(0.5));
        assert!(branch.origin.y + branch.size.height <= next.origin.y + px(0.5));
        let all = window.find(("people-narrow", 0usize));
        assert_eq!(all.label(), Some("All, 9"));
        assert_eq!(all.checked(), Some(true), "all of it, none chosen");
    });
    assert_eq!(
        shown(&app, cx),
        Screen::Scan {
            owner: account(42, "me", true).named,
            set: ScanSet::Fans
        },
        "the screen shows the set chosen"
    );
    assert_eq!(sent(&backend), before, "nothing that sends was asked");
}

#[gpui_kit::test]
async fn only_the_chosen_set_has_subfilters_and_their_names_are_unique(cx: &mut TestAppContext) {
    let app = own_results(cx, scanned()).await;
    app.click(cx, "people-filters");
    for chosen in [0usize, 2, 4] {
        app.in_window(cx, |window, cx| window.click(("people-set", chosen), cx));
        cx.run_until_parked();
        app.in_window(cx, |window, _| {
            let mut names = Vec::new();
            for at in 0..5usize {
                names.push(window.find(("people-set", at)).label().unwrap().to_string());
            }
            for at in 0..6usize {
                let narrow = window.find(("people-narrow", at));
                names.push(narrow.label().unwrap().to_string());
            }
            let mut unique = names.clone();
            unique.sort();
            unique.dedup();
            assert_eq!(unique.len(), names.len(), "{names:?}");
            assert_eq!(window.find_all("people-narrows").len(), 1);
            let narrows = window.find("people-narrows").bounds();
            // Beneath it, though they still come in from just above.
            let set = window.find(("people-set", chosen)).bounds();
            assert!(narrows.origin.y > set.origin.y);
            if chosen < 4 {
                let next = window.find(("people-set", chosen + 1)).bounds();
                assert!(narrows.origin.y < next.origin.y);
            }
        });
    }
}

#[gpui_kit::test]
async fn a_subfilter_narrows_the_rows_and_the_line_says_how_many_of_how_many(
    cx: &mut TestAppContext,
) {
    let backend = scanned();
    let app = own_results(cx, backend.clone()).await;
    app.click(cx, "people-filters");
    // The invented accounts private are every seventh from the fourth.
    app.in_window(cx, |window, cx| {
        assert_eq!(
            window.find(("people-narrow", 4usize)).label(),
            Some("Private, 2")
        );
        window.click(("people-narrow", 4usize), cx);
    });
    until_said(&app, cx, |said| said.starts_with("2 of 15 shown")).await;
    assert_eq!(rows(&app, cx), 2);
    assert_eq!(
        app.label_of(cx, "people-progress"),
        "2 of 15 shown: Private. Last scan at 14:13."
    );
    assert!(backend.asked().contains(&Asked::ScanSet(
        Pk::new(42),
        ScanSet::Followers,
        Some(Narrow::Private)
    )));
    app.in_window(cx, |window, _| {
        assert_eq!(window.find(("people-narrow", 4usize)).checked(), Some(true));
        assert_eq!(
            window.find(("people-narrow", 0usize)).checked(),
            Some(false)
        );
    });

    // Another set keeps it.
    app.in_window(cx, |window, cx| window.click(("people-set", 3usize), cx));
    until_said(&app, cx, |said| said.contains("of 9 shown: Private")).await;

    // All of it again.
    app.in_window(cx, |window, cx| window.click(("people-narrow", 0usize), cx));
    until_said(&app, cx, |said| said.starts_with("9 accounts.")).await;
    assert_eq!(rows(&app, cx), 9);
}

#[gpui_kit::test]
async fn escape_closes_the_menu_then_the_filters_then_the_choosing(cx: &mut TestAppContext) {
    let app = own_results(cx, scanned()).await;
    app.click(cx, "people-options");
    app.click(cx, "people-select");
    app.click(cx, "people-filters");
    app.click(cx, "people-options");
    let open = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| {
            (
                window.try_find("people-menu").is_some(),
                window.try_find("people-filters-panel").is_some(),
                window.try_find("people-selection").is_some(),
            )
        })
    };
    assert_eq!(open(&app, cx), (true, true, true));
    app.press(cx, "escape");
    assert_eq!(open(&app, cx), (false, true, true), "the menu first");
    app.press(cx, "escape");
    assert_eq!(open(&app, cx), (false, false, true), "then the filters");
    assert!(focused(&app, cx, "people-filters"), "focus back on Filters");
    app.press(cx, "escape");
    assert_eq!(open(&app, cx), (false, false, false), "then the choosing");
    assert!(matches!(shown(&app, cx), Screen::Scan { .. }));
}

#[gpui_kit::test]
async fn a_set_chosen_in_the_filters_adds_no_step_and_a_step_back_to_the_results_shows_it(
    cx: &mut TestAppContext,
) {
    let app = own_results(cx, scanned()).await;
    app.click(cx, "people-filters");
    app.in_window(cx, |window, cx| window.click(("people-set", 2usize), cx));
    until_titled(&app, cx, "Your friends").await;
    // A row opens its profile; back is the friends again.
    app.in_window(cx, |window, cx| window.click(("person", 0usize), cx));
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.click(cx, "band-back");
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Scan { set, .. } if *set == ScanSet::Friends),
    )
    .await;
    until_titled(&app, cx, "Your friends").await;
    // One step more back is the profile, not the followers shown before.
    app.click(cx, "band-back");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
}

#[gpui_kit::test]
async fn whether_the_filters_are_open_is_remembered_and_the_subfilter_is_not(
    cx: &mut TestAppContext,
) {
    let backend = scanned();
    let app = own_results(cx, backend.clone()).await;
    app.click(cx, "people-filters");
    app.in_window(cx, |window, cx| window.click(("people-narrow", 4usize), cx));
    assert!(backend.asked().contains(&Asked::RememberFiltersOpen(true)));
    drop(app);

    // The next run opens them as they were left, all of the set shown.
    let next = scanned();
    next.script(|script| {
        script.filters_open(true);
    });
    let app = own_results(cx, next).await;
    app.in_window(cx, |window, _| {
        assert!(window.try_find("people-filters-panel").is_some());
        assert_eq!(window.find(("people-narrow", 0usize)).checked(), Some(true));
    });
    assert!(
        app.label_of(cx, "people-progress")
            .starts_with("15 accounts.")
    );
}

#[gpui_kit::test]
async fn at_twice_the_text_the_filters_are_a_sheet_that_keeps_focus_and_closes_on_a_choice(
    cx: &mut TestAppContext,
) {
    let app = open_with(
        cx,
        scanned(),
        Settings {
            text_scale: 2.0,
            ..Settings::default()
        },
    );
    cx.simulate_window_resize(app.window, size(px(1100.), px(760.)));
    results_of(cx, &app).await;
    app.click(cx, "people-filters");
    app.in_window(cx, |window, _| {
        let panel = window.find("people-filters-panel");
        assert_eq!(panel.role(), Some(Role::Dialog), "a sheet");
        assert_eq!(
            window.find(("people-set", 0usize)).focused(),
            Some(true),
            "focus on the set chosen"
        );
    });
    // Tab stays inside it.
    for _ in 0..20 {
        app.press(cx, "tab");
        let inside = app.in_window(cx, |window, _| {
            window.find("people-filters-close").focused() == Some(true)
                || (0..5usize).any(|at| window.find(("people-set", at)).focused() == Some(true))
                || (0..6usize).any(|at| window.find(("people-narrow", at)).focused() == Some(true))
        });
        assert!(inside, "Tab left the sheet");
    }
    // Escape closes it; opened again, from its top.
    app.press(cx, "escape");
    assert!(focused(&app, cx, "people-filters"));
    app.click(cx, "people-filters");
    // Under the set chosen at twice the text, its subfilters in sight.
    app.in_window(cx, |window, cx| window.click(("people-narrow", 4usize), cx));
    app.in_window(cx, |window, _| {
        assert!(window.try_find("people-filters-panel").is_none(), "closed");
    });
    assert!(focused(&app, cx, "people-filters"));
    until_said(&app, cx, |said| said.starts_with("2 of 15 shown")).await;
}

/// Whether focus is on a control of the filters' sheet.
fn inside_the_sheet(app: &App, cx: &mut TestAppContext) -> bool {
    app.in_window(cx, |window, _| {
        window.find("people-filters-close").focused() == Some(true)
            || (0..5usize).any(|at| {
                window
                    .try_find(("people-set", at))
                    .is_some_and(|set| set.focused() == Some(true))
            })
            || (0..6usize).any(|at| {
                window
                    .try_find(("people-narrow", at))
                    .is_some_and(|narrow| narrow.focused() == Some(true))
            })
    })
}

#[gpui_kit::test]
async fn a_sheet_of_the_filters_remembered_open_takes_focus_and_tab_stays_inside_it(
    cx: &mut TestAppContext,
) {
    let backend = scanned();
    backend.script(|script| {
        script.filters_open(true);
    });
    let app = open_with(
        cx,
        backend,
        Settings {
            text_scale: 2.0,
            ..Settings::default()
        },
    );
    cx.simulate_window_resize(app.window, size(px(1100.), px(760.)));
    results_of(cx, &app).await;
    cx.run_until_parked();
    app.in_window(cx, |_, _| ());
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("people-filters-panel").role(),
            Some(Role::Dialog),
            "a sheet, opened without its button"
        );
        assert_eq!(
            window.find(("people-set", 0usize)).focused(),
            Some(true),
            "focus on the set chosen, not under the sheet"
        );
    });
    for _ in 0..20 {
        app.press(cx, "tab");
        assert!(inside_the_sheet(&app, cx), "Tab left the sheet");
    }
}

#[gpui_kit::test]
async fn a_choice_in_the_sheet_leaves_the_filters_remembered_open(cx: &mut TestAppContext) {
    let backend = scanned();
    let app = open_with(
        cx,
        backend.clone(),
        Settings {
            text_scale: 2.0,
            ..Settings::default()
        },
    );
    cx.simulate_window_resize(app.window, size(px(1100.), px(760.)));
    results_of(cx, &app).await;
    app.click(cx, "people-filters");
    app.in_window(cx, |window, cx| window.click(("people-narrow", 4usize), cx));
    app.in_window(cx, |window, _| {
        assert!(window.try_find("people-filters-panel").is_none(), "closed");
    });
    assert!(focused(&app, cx, "people-filters"));
    assert!(backend.asked().contains(&Asked::RememberFiltersOpen(true)));
    assert!(
        !backend.asked().contains(&Asked::RememberFiltersOpen(false)),
        "a choice is no closing of the filters"
    );
    // Escape on the sheet does close them.
    app.click(cx, "people-filters");
    app.press(cx, "escape");
    assert!(backend.asked().contains(&Asked::RememberFiltersOpen(false)));
}

#[gpui_kit::test]
async fn another_account_s_scan_offers_six_sets_and_who_of_the_own_following_follow_it(
    cx: &mut TestAppContext,
) {
    let backend = scanned();
    backend.script(|script| {
        script.scanned(1000, tally(5, 20, 3));
        script.followed_by(1000, Mutuals::Shown, 4);
    });
    let app = their_results(cx, backend.clone()).await;
    assert_eq!(app.title(cx).0, "Followers of @user0");
    assert!(
        !backend
            .asked()
            .iter()
            .any(|asked| matches!(asked, Asked::List(..))),
        "no list asked about or read: the scan stored is shown"
    );
    app.click(cx, "people-filters");
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("people-set", 2usize)).label(),
            Some("Mutual, 5")
        );
        assert_eq!(
            window.find(("people-set", 4usize)).label(),
            Some("Not following back, 3")
        );
        assert_eq!(
            window.find(("people-set", 5usize)).label(),
            Some("Followed by you, 4")
        );
    });
    app.in_window(cx, |window, cx| window.click(("people-set", 5usize), cx));
    until_titled(&app, cx, "People you follow who follow @user0").await;
    assert_eq!(rows(&app, cx), 4);
}

#[gpui_kit::test]
async fn a_set_not_offered_is_disabled_and_says_why(cx: &mut TestAppContext) {
    let backend = scanned();
    backend.script(|script| {
        script.scanned(1000, tally(5, 20, 3));
        script.followed_by(1000, Mutuals::Stale, 0);
    });
    let app = their_results(cx, backend).await;
    app.click(cx, "people-filters");
    app.in_window(cx, |window, cx| {
        let set = window.find(("people-set", 5usize));
        assert_eq!(set.disabled(), Some(true));
        assert_eq!(
            set.label(),
            Some("Followed by you, Your following is older than a day")
        );
        window.click(("people-set", 5usize), cx);
    });
    assert_eq!(
        shown(&app, cx),
        Screen::Scan {
            owner: snob_desktop::state::flow::Named {
                pk: Pk::new(1000),
                username: Some("user0".into())
            },
            set: ScanSet::Followers
        },
        "not chosen"
    );
}

#[gpui_kit::test]
async fn an_earlier_whole_scan_is_shown_dated_beside_why_a_later_read_did_not_finish(
    cx: &mut TestAppContext,
) {
    for (locale, said) in [
        (
            "en",
            concat!(
                "15 accounts. Last whole scan today at 14:13. ",
                "A later read did not finish: ",
                "Instagram shows only part of the following, so it was not crossed.",
            ),
        ),
        (
            "es",
            concat!(
                "15 cuentas. Último escaneo completo hoy a las 14:13. ", // i18n-allow
                "Una lectura posterior no terminó: ",                    // i18n-allow
                "Instagram muestra solo parte de los seguidos, ",        // i18n-allow
                "así que no se cruzaron.",                               // i18n-allow
            ),
        ),
    ] {
        let backend = scanned();
        backend.script(|script| {
            script.unfinished(42, Side::Following, Short::Limited);
        });
        let app = open_with(
            cx,
            backend,
            Settings {
                locale: locale.to_string(),
                ..Settings::default()
            },
        );
        results_of(cx, &app).await;
        cx.run_until_parked();
        assert_eq!(app.label_of(cx, "people-progress"), said, "{locale}");
    }
}

#[gpui_kit::test]
async fn the_sets_and_subfilters_are_said_in_both_languages(cx: &mut TestAppContext) {
    let app = open_with(
        cx,
        scanned(),
        Settings {
            locale: "es".to_string(),
            ..Settings::default()
        },
    );
    results_of(cx, &app).await;
    app.click(cx, "people-filters");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("people-filters").label(), Some("Filtros"));
        assert_eq!(
            window.find(("people-set", 3usize)).label(),
            Some("No les sigues, 9") // i18n-allow
        );
        assert_eq!(
            window.find(("people-set", 4usize)).label(),
            Some("No te siguen de vuelta, 4")
        );
        assert_eq!(
            window.find(("people-narrow", 5usize)).label(),
            Some("Sin foto de perfil, 0")
        );
        assert_eq!(
            window.find("people-narrows").label(),
            Some("Subfiltros de Seguidores") // i18n-allow
        );
    });
}

#[gpui_kit::test]
async fn a_list_in_its_own_window_has_no_filters_and_its_title_names_the_subfilter(
    cx: &mut TestAppContext,
) {
    let app = own_results(cx, scanned()).await;
    app.click(cx, "people-filters");
    app.in_window(cx, |window, cx| window.click(("people-set", 3usize), cx));
    app.in_window(cx, |window, cx| window.click(("people-narrow", 3usize), cx));
    cx.run_until_parked();
    app.click(cx, "people-options");
    app.click(cx, "people-detach");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    let main = app.window;
    let alone = cx
        .update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != main)
        .expect("the list's own window");
    cx.update_window(alone, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("people-filters").is_none());
        assert!(window.try_find("people-filters-panel").is_none());
        assert_eq!(window.find("title").label(), Some("Your fans · Public"));
        assert!(window.try_find(("person", 0usize)).is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
async fn no_follow_or_unfollow_is_offered_on_a_set(cx: &mut TestAppContext) {
    let app = own_results(cx, scanned()).await;
    app.click(cx, "people-filters");
    app.click(cx, "people-options");
    app.in_window(cx, |window, _| {
        // Its options are choosing rows and a window of its own; a row
        // opens its profile.
        assert!(window.try_find("people-select").is_some());
        assert!(window.try_find("people-detach").is_some());
        for id in ["people-follow", "people-unfollow", "profile-follow"] {
            assert!(window.try_find(id).is_none(), "{id}");
        }
        assert_eq!(
            window.find(("person", 0usize)).label(),
            Some("Open the profile of @user0")
        );
    });
}

#[gpui_kit::test]
async fn every_control_of_the_panel_is_named_and_at_least_24_square(cx: &mut TestAppContext) {
    let app = own_results(cx, scanned()).await;
    app.click(cx, "people-filters");
    app.in_window(cx, |window, _| {
        let mut ids: Vec<gpui_kit::ElementId> =
            vec!["people-filters".into(), "people-filters-close".into()];
        ids.extend((0..5usize).map(|at| ("people-set", at).into()));
        ids.extend((0..6usize).map(|at| ("people-narrow", at).into()));
        for id in ids {
            let control = window.find(id.clone());
            assert!(control.role().is_some(), "{id:?} has no role");
            assert!(
                !control.label().unwrap_or_default().is_empty(),
                "{id:?} has no name"
            );
            let size = control.bounds().size;
            assert!(
                size.width >= px(24.) && size.height >= px(24.),
                "{id:?} is {size:?}"
            );
        }
    });
}
