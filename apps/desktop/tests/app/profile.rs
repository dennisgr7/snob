#![cfg(feature = "testing")]

use std::time::{Duration, Instant};

use crate::common::{self, App, disabled, focused, open};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, PlatformInput, Role, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, point, px, size,
};
use snob_core::{Epoch, Pk};
use snob_desktop::backend::feed::FeedUnread;
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::state::flow::Screen;
use snob_desktop::state::profile::{self, Side, Tab};
use snob_desktop::state::rest::QUIET_FOR;
use snob_desktop::system::{Event, Settings};
use snob_desktop::theme::motion;
use snob_desktop::theme::tokens::frame;

async fn at_home(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app
}

async fn own_profile(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = at_home(cx, backend).await;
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

fn shown(app: &App, cx: &mut TestAppContext, id: &'static str) -> bool {
    app.in_window(cx, |window, _| {
        window.try_find(id).is_some_and(|found| found.visible())
    })
}

fn me() -> Scripted {
    Scripted::with(vec![account(42, "me", true)])
}

fn tab_button(tab: Tab) -> (&'static str, usize) {
    let at = Tab::ALL.iter().position(|each| *each == tab).unwrap();
    ("profile-tab", at)
}

#[gpui_kit::test]
async fn the_account_s_own_profile_opens_from_its_menu_with_its_names_counters_and_posts(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;

    assert_eq!(app.title(cx), ("Invented me (@me)".to_string(), true));
    app.in_window(cx, |window, _| {
        let picture = window.find("profile-picture");
        assert_eq!(picture.role(), Some(Role::Button));
        assert_eq!(picture.label(), Some("Open the profile picture of @me"));
        assert_eq!(
            window.find("profile-followers").label(),
            Some("1,234 followers, open the list")
        );
        assert_eq!(
            window.find("profile-following").label(),
            Some("567 following, open the list")
        );
        let posts = window.find(tab_button(Tab::Posts));
        assert_eq!(posts.role(), Some(Role::Tab));
        assert_eq!(posts.label(), Some("Posts · 48"));
        assert_eq!(posts.selected(), Some(true));
        assert_eq!(window.find(tab_button(Tab::Tagged)).label(), Some("Tagged"));
        assert_eq!(
            window.find(("profile-highlight", 0usize)).role(),
            Some(Role::Button)
        );
        assert_eq!(
            window.find(("profile-tile", 0usize)).label(),
            Some("Photo, pinned, 100 likes, 0 comments: an invented caption, number 0")
        );
        assert_eq!(window.find("profile-options").label(), Some("More options"));
        assert_eq!(window.find("band-back").label(), Some("Back"));
    });
    let asked: Vec<Asked> = app
        .backend
        .asked()
        .into_iter()
        .filter(|asked| matches!(asked, Asked::Profile(_) | Asked::Tiles(..)))
        .collect();
    assert_eq!(
        asked,
        [
            Asked::Profile(Pk::new(42)),
            Asked::Tiles(Pk::new(42), Tab::Posts)
        ]
    );

    app.click(cx, "band-back");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
}

#[gpui_kit::test]
async fn a_tab_is_read_once_when_it_is_first_shown(cx: &mut TestAppContext) {
    let app = own_profile(cx, me()).await;
    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Reposts), cx));
    app.until(cx, |window, _| {
        window
            .try_find(("profile-tile", 0usize))
            .and_then(|tile| tile.label().map(|label| label.contains("@user0")))
            .unwrap_or(false)
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find(tab_button(Tab::Reposts)).selected(), Some(true));
        assert_eq!(window.find(tab_button(Tab::Posts)).selected(), Some(false));
    });
    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Tagged), cx));
    app.until(cx, |window, _| window.try_find("profile-empty").is_some())
        .await;
    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Reposts), cx));
    let reposts = app
        .backend
        .asked()
        .into_iter()
        .filter(|asked| *asked == Asked::Tiles(Pk::new(42), Tab::Reposts))
        .count();
    assert_eq!(reposts, 1, "a tab shown again is not read again");
}

#[gpui_kit::test]
async fn a_profile_seen_before_shows_what_was_kept_at_once_while_the_band_says_it_loads(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    assert_eq!(app.label_of(cx, "status"), "", "read: nothing loads");
    app.click(cx, "band-back");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;

    app.backend.hold();
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("profile-tile", 0usize)).label(),
            Some("Photo, pinned, 100 likes, 0 comments: an invented caption, number 0")
        );
        assert!(window.try_find(("profile-highlight", 0usize)).is_some());
        assert!(window.try_find("profile-reading").is_none(), "no ring");
    });
    assert_eq!(app.label_of(cx, "status"), "Loading the profile\u{2026}");

    app.backend.release();
    app.until(cx, |window, _| {
        window
            .try_find("status")
            .is_some_and(|status| status.label().unwrap_or_default().is_empty())
    })
    .await;
    assert_eq!(
        app.label_of(cx, "announcements"),
        "",
        "what the band said is over, and a screen reader is not left with it"
    );
    let tiles = app
        .backend
        .asked()
        .into_iter()
        .filter(|asked| *asked == Asked::Tiles(Pk::new(42), Tab::Posts))
        .count();
    assert_eq!(tiles, 2, "read again on the second visit");
}

#[gpui_kit::test]
async fn the_width_lays_the_page_out_and_the_buttons_change_how_posts_are_shown(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    assert!(!found(&app, cx, "profile-layout"), "no button lays it out");
    assert!(!shown(&app, cx, "profile-posts"), "the page scrolls whole");
    laid_out(&app, cx, "split");
    assert!(shown(&app, cx, "profile-posts"), "the posts scroll alone");
    laid_out(&app, cx, "stacked");
    assert!(
        !shown(&app, cx, "profile-posts"),
        "the page scrolls whole again"
    );
    laid_out(&app, cx, "split");

    app.in_window(cx, |window, _| {
        assert_eq!(window.find("profile-grid").checked(), Some(true));
        assert!(window.try_find("profile-grid-posts").is_some());
    });
    app.click(cx, "profile-list");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("profile-list").checked(), Some(true));
        assert!(window.try_find("profile-list-posts").is_some());
        assert!(window.try_find("profile-grid-posts").is_none());
    });
}

#[gpui_kit::test]
async fn the_own_list_opens_at_once_and_its_rows_come_as_they_are_read(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.list_size(40);
    });
    let app = own_profile(cx, backend.clone()).await;
    told_it_is(SAME_DAY_AS_THE_SCAN, cx);
    backend.hold_the_work();
    app.click(cx, "profile-followers");
    app.until_screen(cx, |screen| matches!(screen, Screen::People { .. }))
        .await;
    assert!(
        !shown(&app, cx, "list-question"),
        "the own list asks nothing"
    );
    assert_eq!(app.title(cx), ("Followers of @me".to_string(), true));

    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    assert_eq!(app.label_of(cx, "people-progress"), "Reading… 12 of 40");
    app.in_window(cx, |window, _| {
        let row = window.find(("person", 0usize));
        assert_eq!(row.role(), Some(Role::Button));
        assert_eq!(row.label(), Some("Open the profile of @user0"));
        let options = window.find("people-options");
        assert_eq!(options.label(), Some("Options"));
        assert_eq!(options.expanded(), Some(false));
    });
    assert!(
        backend
            .asked()
            .contains(&Asked::List(Pk::new(42), Side::Followers))
    );

    backend.release();
    app.until(cx, |window, _| {
        window.try_find("people-progress").is_some_and(|progress| {
            progress
                .label()
                .is_some_and(|said| said.starts_with("40 accounts."))
        })
    })
    .await;
    assert_eq!(
        app.label_of(cx, "people-progress"),
        "40 accounts. Last scan at 14:13."
    );

    person_shown(&app, cx, 3).await;
    app.in_window(cx, |window, cx| window.click(("person", 3usize), cx));
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Profile(who) if who.pk == Pk::new(1003)),
    )
    .await;
}

fn standing(app: &App, cx: &mut TestAppContext, at: usize) -> Option<String> {
    app.in_window(cx, |window, _| {
        window.try_find(("person-standing", at)).map(|mark| {
            assert_eq!(mark.role(), Some(Role::Label));
            mark.label().unwrap_or_default().to_string()
        })
    })
}

async fn rows_shown(app: &App, cx: &mut TestAppContext) {
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
}

async fn person_shown(app: &App, cx: &mut TestAppContext, at: usize) {
    app.until(cx, |window, _| {
        window
            .try_find(("person", at))
            .is_some_and(|row| row.visible())
    })
    .await;
}

#[gpui_kit::test]
async fn a_friend_is_marked_on_the_own_followers_alone_and_another_list_says_you_follow_them(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;

    app.click(cx, "profile-followers");
    rows_shown(&app, cx).await;
    assert_eq!(standing(&app, cx, 0).as_deref(), Some("Friend"));
    assert_eq!(standing(&app, cx, 1), None, "not followed: no mark");
    assert_eq!(standing(&app, cx, 4).as_deref(), Some("Friend"));
    assert_eq!(standing(&app, cx, 5).as_deref(), Some("Requested"));

    app.click(cx, "band-back");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.click(cx, "profile-following");
    app.until_screen(cx, |screen| {
        matches!(
            screen,
            Screen::People {
                side: Side::Following,
                ..
            }
        )
    })
    .await;
    rows_shown(&app, cx).await;
    for at in 0..6 {
        assert_eq!(standing(&app, cx, at), None, "every row is followed");
    }

    person_shown(&app, cx, 1).await;
    app.in_window(cx, |window, cx| window.click(("person", 1usize), cx));
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Profile(who) if who.pk == Pk::new(1001)),
    )
    .await;
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    app.click(cx, "profile-followers");
    app.click(cx, "list-question-confirm");
    app.until_screen(cx, |screen| {
        matches!(screen, Screen::People { owner, side: Side::Followers } if owner.pk == Pk::new(1001))
    })
    .await;
    rows_shown(&app, cx).await;
    assert_eq!(standing(&app, cx, 0).as_deref(), Some("You follow them"));
    assert_eq!(standing(&app, cx, 5).as_deref(), Some("Requested"));
    assert_eq!(standing(&app, cx, 1), None);
}

#[gpui_kit::test]
async fn another_account_s_list_is_asked_about_first_and_a_no_reads_nothing(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    app.click(cx, "profile-following");
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(("person", 0usize), cx));
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Profile(who) if who.pk == Pk::new(1000)),
    )
    .await;
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    let theirs = |app: &App| {
        app.backend
            .asked()
            .into_iter()
            .any(|asked| matches!(asked, Asked::List(pk, _) if pk == Pk::new(1000)))
    };

    app.click(cx, "profile-followers");
    app.in_window(cx, |window, _| {
        let question = window.find("list-question");
        assert_eq!(question.role(), Some(Role::AlertDialog));
        assert_eq!(question.label(), Some("Read the followers of @user0?"));
        assert!(question.description().is_some());
    });
    assert!(focused(&app, cx, "list-question-cancel"), "focus is on no");
    assert!(!theirs(&app), "nothing is read before the answer");

    app.press(cx, "escape");
    assert!(!shown(&app, cx, "list-question"));
    assert!(!theirs(&app), "a no reads nothing");
    assert!(matches!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Profile(_)
    ));

    app.click(cx, "profile-followers");
    assert_eq!(
        app.label_of(cx, "list-question-dismiss"),
        "Close Read the followers of @user0?"
    );
    app.click(cx, "list-question-dismiss");
    assert!(!shown(&app, cx, "list-question"));
    assert!(!theirs(&app), "nor does its X");

    app.click(cx, "profile-followers");
    app.click(cx, "list-question-confirm");
    app.until_screen(cx, |screen| {
        matches!(screen, Screen::People { owner, side: Side::Followers } if owner.pk == Pk::new(1000))
    })
    .await;
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    assert!(theirs(&app), "a yes reads it");

    app.click(cx, "band-back");
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Profile(who) if who.pk == Pk::new(1000)),
    )
    .await;
}

#[gpui_kit::test]
async fn the_picture_opens_large_is_copied_and_closes_on_escape(cx: &mut TestAppContext) {
    let app = own_profile(cx, me()).await;
    app.click(cx, "profile-picture");
    app.until(cx, |window, _| window.try_find("viewer-close").is_some())
        .await;
    app.in_window(cx, |window, _| {
        let viewer = window.find("photo-viewer");
        assert_eq!(viewer.role(), Some(Role::Dialog));
        assert_eq!(viewer.label(), Some("Profile picture of @me, large"));
        for (id, label) in [
            ("viewer-download", "Download"),
            ("viewer-copy", "Copy picture"),
            ("viewer-close", "Close the picture"),
        ] {
            assert_eq!(window.find(id).label(), Some(label));
        }
    });
    assert!(
        app.backend
            .asked()
            .contains(&Asked::FullPicture(Pk::new(42)))
    );

    app.click(cx, "viewer-copy");
    let system = app.system.clone();
    app.until(cx, move |_, _| system.copied_image().is_some())
        .await;

    app.press(cx, "escape");
    assert!(!shown(&app, cx, "photo-viewer"));
    assert!(focused(&app, cx, "profile-picture"), "focus is back");
}

fn fit_in(window: &gpui_kit::Window) -> (f32, f32, f32, f32) {
    let size = window.viewport_size();
    let place = profile::viewer_place(f32::from(size.width), f32::from(size.height), frame::BAND);
    (place.x, place.y, place.w, place.h)
}

fn edges(bounds: gpui_kit::Bounds<gpui_kit::Pixels>) -> (f32, f32, f32, f32) {
    (
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
    )
}

#[gpui_kit::test]
async fn the_picture_grows_from_the_page_into_its_viewer_and_goes_back_with_focus_where_it_was(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    let me = Pk::new(42);
    let page = app.in_window(cx, |window, _| {
        edges(window.find("profile-picture").bounds())
    });
    let clicked = Instant::now();
    app.click(cx, "profile-picture");
    let (first, fit, buttons, away) = app.in_window(cx, |window, cx| {
        (
            edges(window.find("viewer-picture").bounds()),
            fit_in(window),
            window.try_find("viewer-close").is_some(),
            app.shell.read(cx).picture_is_away(me),
        )
    });
    let ends = [
        (first.0, page.0, fit.0),
        (first.1, page.1, fit.1),
        (first.2, page.2 - 12.0, fit.2),
        (first.3, page.3 - 12.0, fit.3),
    ];
    for (now, from, to) in ends {
        assert!(
            from.min(to) - 1.0 <= now && now <= from.max(to) + 1.0,
            "{first:?} between {page:?} and {fit:?}"
        );
    }
    assert!(away, "the page's own picture is not drawn twice");
    if clicked.elapsed() < Duration::from_millis(150) {
        assert!(first.2 < fit.2 - 1.0, "{first:?} has not arrived");
        assert!(!buttons, "no button before it has arrived");
    }
    assert!(
        !focused(&app, cx, "profile-picture"),
        "focus is in the viewer"
    );

    app.until(cx, |window, _| {
        let now = edges(window.find("viewer-picture").bounds());
        let fit = fit_in(window);
        [now.0 - fit.0, now.1 - fit.1, now.2 - fit.2, now.3 - fit.3]
            .iter()
            .all(|off| off.abs() < 0.5)
    })
    .await;
    app.until(cx, |window, _| window.try_find("viewer-close").is_some())
        .await;

    let pressed = Instant::now();
    app.press(cx, "escape");
    let (viewer, leaving, away) = app.in_window(cx, |window, cx| {
        (
            window
                .try_find("photo-viewer")
                .is_some_and(|found| found.visible()),
            window
                .try_find("viewer-leaving")
                .is_some_and(|found| found.visible()),
            app.shell.read(cx).picture_is_away(me),
        )
    });
    assert!(!viewer, "the viewer is gone at once");
    assert!(leaving, "on its way back");
    if pressed.elapsed() < Duration::from_millis(150) {
        assert!(away, "the page's own picture is not drawn twice");
    }
    assert!(focused(&app, cx, "profile-picture"), "focus is back");
    app.until(cx, |window, _| {
        window
            .try_find("viewer-leaving")
            .is_none_or(|found| !found.visible())
    })
    .await;
    assert!(
        !app.shell
            .read_with(cx, |shell, _| shell.picture_is_away(me)),
        "the page draws its own picture again"
    );
    assert!(focused(&app, cx, "profile-picture"));
}

#[gpui_kit::test]
async fn under_less_motion_the_picture_does_not_move_and_fades_in_where_it_fits(
    cx: &mut TestAppContext,
) {
    let settings = Settings {
        reduce_motion: true,
        ..Settings::default()
    };
    let app = common::open_with(cx, me(), settings);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    app.click(cx, "profile-picture");
    app.in_window(cx, |window, _| {
        let now = edges(window.find("viewer-picture").bounds());
        let fit = fit_in(window);
        assert!(
            [now.0 - fit.0, now.1 - fit.1, now.2 - fit.2, now.3 - fit.3]
                .iter()
                .all(|off| off.abs() < 0.5),
            "{now:?} where it fits, {fit:?}, from the first frame"
        );
    });
    app.press(cx, "escape");
    assert!(!shown(&app, cx, "photo-viewer"));
    assert!(focused(&app, cx, "profile-picture"), "focus is back");
}

#[gpui_kit::test]
async fn a_story_up_offers_the_story_or_the_picture_and_the_picture_reads_nothing_of_the_story(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![account(9001, "someone", true)]);
    let app = own_profile(cx, backend.clone()).await;
    assert_eq!(
        app.label_of(cx, "profile-picture"),
        "Profile picture of @someone, with a story"
    );
    app.click(cx, "profile-picture");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("profile-menu").role(), Some(Role::Menu));
        assert_eq!(window.find("profile-picture").expanded(), Some(true));
        assert_eq!(
            window.find("profile-open-story").role(),
            Some(Role::MenuItem)
        );
    });
    app.click(cx, "profile-open-picture");
    assert!(shown(&app, cx, "photo-viewer"));
    assert!(
        backend.stories_script().asked().is_empty(),
        "nothing of the story is read until it is opened (`stories`)"
    );
}

#[gpui_kit::test]
async fn each_menu_opens_under_what_opened_it_in_both_layouts(cx: &mut TestAppContext) {
    let app = own_profile(cx, Scripted::with(vec![account(9001, "someone", true)])).await;
    for layout in ["stacked", "split"] {
        laid_out(&app, cx, layout);
        app.click(cx, "profile-options");
        app.in_window(cx, |window, _| {
            let button = window.find("profile-options").bounds();
            let menu = window.find("profile-menu").bounds();
            assert!(
                (menu.right() - button.right()).abs() <= px(1.),
                "{menu:?} ends where {button:?} does"
            );
            assert!(menu.top() >= button.bottom(), "{menu:?} under {button:?}");
        });
        app.press(cx, "escape");

        app.click(cx, "profile-picture");
        app.in_window(cx, |window, _| {
            let picture = window.find("profile-picture").bounds();
            let menu = window.find("profile-menu").bounds();
            assert!(
                (menu.left() - picture.left()).abs() <= px(1.),
                "{menu:?} starts where {picture:?} does"
            );
            assert!(menu.top() >= picture.bottom(), "{menu:?} under {picture:?}");
        });
        app.press(cx, "escape");
    }
}

const SAME_DAY_AS_THE_SCAN: i64 = 1_790_010_000;
const TEN_DAYS_AFTER_THE_SCAN: i64 = 1_790_864_000;

fn told_it_is(at: i64, cx: &mut TestAppContext) {
    cx.update(|cx| snob_desktop::ui::now::fix_now(Epoch::new(at), cx));
}

const OPTIONS: [&str; 5] = [
    "profile-open-browser",
    "profile-about-open",
    "profile-copy-username",
    "profile-copy-link",
    "profile-copy-id",
];

#[gpui_kit::test]
async fn the_options_are_the_browser_about_and_three_copies_in_that_order_in_both_languages(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    for (locale, words, unread) in [
        (
            "en",
            [
                "Open in the browser",
                "About this account",
                "Copy username",
                "Copy profile link",
                "Copy account ID",
            ],
            "Not read yet",
        ),
        (
            "es",
            [
                "Abrir en el navegador",
                "Informaci\u{f3}n sobre esta cuenta", // i18n-allow
                "Copiar nombre de usuario",           // i18n-allow
                "Copiar enlace del perfil",
                "Copiar ID de la cuenta", // i18n-allow
            ],
            "A\u{fa}n no se lee",
        ),
    ] {
        app.system.say(Event::Settings(Settings {
            locale: locale.to_string(),
            ..Settings::default()
        }));
        cx.run_until_parked();
        app.click(cx, "profile-options");
        app.in_window(cx, |window, _| {
            let mut above = None;
            for (id, said) in OPTIONS.into_iter().zip(words) {
                let item = window.find(id);
                assert_eq!(item.role(), Some(Role::MenuItem), "{locale}: {id}");
                assert_eq!(item.label(), Some(said), "{locale}: {id}");
                let top = item.bounds().top();
                if let Some(above) = above {
                    assert!(top > above, "{locale}: {id} under the item before it");
                }
                above = Some(top);
            }
        });

        for id in OPTIONS {
            app.press(cx, "down");
            assert!(focused(&app, cx, id), "{locale}: down to {id}");
        }
        app.press(cx, "down");
        assert!(focused(&app, cx, OPTIONS[0]), "{locale}: around the end");
        app.press(cx, "up");
        assert!(
            focused(&app, cx, OPTIONS[4]),
            "{locale}: and back around it"
        );
        app.press(cx, "tab");
        assert!(
            focused(&app, cx, OPTIONS[0]),
            "{locale}: Tab around the end"
        );
        app.press(cx, "shift-tab");
        assert!(
            focused(&app, cx, OPTIONS[4]),
            "{locale}: Shift+Tab back around it"
        );

        app.click(cx, "profile-about-open");
        for at in 0..3usize {
            assert_eq!(
                app.in_window(cx, |window, _| {
                    window
                        .find(("profile-about-value", at))
                        .label()
                        .unwrap_or_default()
                        .to_string()
                }),
                unread,
                "{locale}: row {at}"
            );
        }
        app.press(cx, "escape");
        assert!(!shown(&app, cx, "profile-about"), "{locale}");
    }
}

#[gpui_kit::test]
async fn the_options_open_the_profile_in_the_person_s_browser_asking_nothing(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    let before = app.backend.asked().len();
    app.click(cx, "profile-options");
    app.click(cx, "profile-open-browser");
    assert_eq!(app.system.links(), ["https://www.instagram.com/me/"]);
    assert!(
        app.label_of(cx, "announcements")
            .contains("Opened in your browser")
    );
    assert!(!shown(&app, cx, "profile-menu"));
    assert!(focused(&app, cx, "profile-options"), "focus is back");
    assert_eq!(app.backend.asked().len(), before, "nothing was asked");
}

#[gpui_kit::test]
async fn a_name_that_cannot_be_a_username_is_neither_opened_nor_copied_as_a_link(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, Scripted::with(vec![account(42, "not a name", true)])).await;
    app.click(cx, "profile-options");
    assert!(disabled(&app, cx, "profile-open-browser"));
    assert!(disabled(&app, cx, "profile-copy-link"));
    app.click(cx, "profile-open-browser");
    app.click(cx, "profile-copy-link");
    assert_eq!(app.system.clipboard(), None);
    let said = app.label_of(cx, "announcements");
    assert!(!said.contains("Opened in your browser"), "{said}");
    assert!(!said.contains("Profile link copied"), "{said}");
}

#[gpui_kit::test]
async fn the_options_copy_the_username_the_link_and_the_id_and_say_so(cx: &mut TestAppContext) {
    let app = own_profile(cx, me()).await;
    app.click(cx, "profile-options");
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("profile-menu").label(), Some("Options"));
        assert_eq!(window.find("profile-options").expanded(), Some(true));
    });
    app.press(cx, "escape");
    let before = app.backend.asked().len();
    for (id, copied, said) in [
        ("profile-copy-username", "me", "Username copied"),
        (
            "profile-copy-link",
            "https://www.instagram.com/me/",
            "Profile link copied",
        ),
        ("profile-copy-id", "42", "Account ID copied"),
    ] {
        app.click(cx, "profile-options");
        app.click(cx, id);
        assert_eq!(app.system.clipboard().as_deref(), Some(copied), "{id}");
        assert!(app.label_of(cx, "announcements").contains(said), "{id}");
        assert_eq!(
            app.shell
                .read_with(cx, |shell, _| shell.toasted().map(str::to_string)),
            Some(said.to_string()),
            "{id}: shown too"
        );
        assert!(shown(&app, cx, "toast"), "{id}");
        assert!(!shown(&app, cx, "profile-menu"), "{id}");
        assert!(focused(&app, cx, "profile-options"), "{id}: focus is back");
    }
    assert_eq!(app.backend.asked().len(), before, "nothing was asked");
}

#[gpui_kit::test]
async fn about_this_account_says_what_snob_does_not_read_yet_and_closes_on_escape(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    let before = app.backend.asked().len();
    app.click(cx, "profile-options");
    app.click(cx, "profile-about-open");
    assert!(!shown(&app, cx, "profile-menu"));
    app.in_window(cx, |window, _| {
        let dialog = window.find("profile-about");
        assert_eq!(dialog.role(), Some(Role::Dialog));
        assert_eq!(dialog.label(), Some("About this account"));
        let heading = window.find("profile-about-title");
        assert_eq!(heading.role(), Some(Role::Heading));
        assert_eq!(heading.label(), Some("About this account"));
        assert_eq!(window.find("profile-about-username").label(), Some("@me"));
        let rows: Vec<_> = (0..3usize)
            .map(|at| {
                let label = window.find(("profile-about-label", at));
                let value = window.find(("profile-about-value", at));
                (
                    label.label().unwrap_or_default().to_string(),
                    value.label().unwrap_or_default().to_string(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("Date joined", "Not read yet"),
                ("Account based in", "Not read yet"),
                ("Username changes", "Not read yet"),
            ]
            .map(|(label, value)| (label.to_string(), value.to_string()))
        );
        assert!(window.try_find(("profile-about-value", 3usize)).is_none());
    });
    assert_eq!(app.title(cx).0, "Invented me (@me)");
    assert!(focused(&app, cx, "profile-about-close"), "focus is in it");
    app.press(cx, "tab");
    assert!(focused(&app, cx, "profile-about-close"), "Tab stays in it");
    app.press(cx, "shift-tab");
    assert!(focused(&app, cx, "profile-about-close"), "Shift+Tab too");

    app.press(cx, "escape");
    assert!(!shown(&app, cx, "profile-about"));
    assert!(focused(&app, cx, "profile-options"), "focus is back");

    app.click(cx, "profile-options");
    app.click(cx, "profile-about-open");
    app.click(cx, "profile-about-close");
    assert!(!shown(&app, cx, "profile-about"));
    assert!(focused(&app, cx, "profile-options"), "focus is back");
    assert_eq!(app.backend.asked().len(), before, "nothing was asked");
}

fn laid_out(app: &App, cx: &mut TestAppContext, layout: &str) {
    let (width, height) = match layout {
        "split" => (1600., 900.),
        _ => (1100., 760.),
    };
    cx.simulate_window_resize(app.window, size(px(width), px(height)));
    frames(app, cx, 2);
}

#[gpui_kit::test]
async fn the_bar_is_one_row_of_its_buttons_and_the_options_beside_the_names(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    for layout in ["stacked", "split"] {
        laid_out(&app, cx, layout);
        let (row, picture, bar, title) = app.in_window(cx, |window, _| {
            (
                ["profile-grid", "profile-list", "profile-options"]
                    .map(|id| (id, window.find(id).bounds())),
                window.find("profile-picture").bounds(),
                window.find("profile-bar").bounds(),
                window.find("title").bounds(),
            )
        });
        let middle =
            |bounds: &gpui_kit::Bounds<gpui_kit::Pixels>| (bounds.top() + bounds.bottom()) / 2.0;
        let (first, first_bounds) = row[0];
        for pair in row.windows(2) {
            let ((left, left_bounds), (right, right_bounds)) = (pair[0], pair[1]);
            assert!(
                left_bounds.right() <= right_bounds.left(),
                "{layout}: {left} {left_bounds:?} before {right} {right_bounds:?}"
            );
            assert!(
                (middle(&right_bounds) - middle(&first_bounds)).abs() <= px(2.),
                "{layout}: {right} {right_bounds:?} on the line of {first} {first_bounds:?}"
            );
        }
        match layout {
            "stacked" => assert!(
                bar.top() <= title.bottom()
                    && bar.bottom() >= title.top()
                    && bar.left() >= title.right(),
                "the bar is on the line of the names, after them: {bar:?} beside {title:?}"
            ),
            _ => assert!(
                bar.left() >= picture.right() && bar.top() <= picture.top(),
                "the bar is beside the card, from its top: {bar:?} beside {picture:?}"
            ),
        }
    }
}

#[gpui_kit::test]
async fn the_username_is_plain_words_and_the_options_copy_it(cx: &mut TestAppContext) {
    let app = own_profile(cx, me()).await;
    app.in_window(cx, |window, _| {
        let username = window.find("profile-username");
        assert_eq!(username.role(), None);
        assert_eq!(username.label(), Some("@me"));
    });
    let before = app.backend.asked().len();
    app.click(cx, "profile-options");
    app.click(cx, "profile-copy-username");
    assert_eq!(app.system.clipboard().as_deref(), Some("me"));
    assert!(
        app.label_of(cx, "announcements")
            .contains("Username copied")
    );
    assert_eq!(app.backend.asked().len(), before, "nothing was asked");
}

#[gpui_kit::test]
async fn an_account_both_follow_is_marked_friend_and_not_follows_you(cx: &mut TestAppContext) {
    let app = own_profile(cx, me()).await;
    assert!(!shown(&app, cx, "profile-friend"), "the own profile");
    assert!(!shown(&app, cx, "profile-follows-you"), "the own profile");

    app.click(cx, "profile-following");
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(("person", 0usize), cx));
    app.until(cx, |window, _| window.try_find("profile-friend").is_some())
        .await;
    app.in_window(cx, |window, _| {
        let friend = window.find("profile-friend");
        assert_eq!(friend.role(), Some(Role::Label));
        assert_eq!(friend.label(), Some("Friend"));
        assert!(window.try_find("profile-follows-you").is_none());
    });
}

#[gpui_kit::test]
async fn a_highlight_s_cover_is_an_upright_rectangle_its_picture_fills_at_every_text_size(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("cover.png");
    image::RgbaImage::from_pixel(10, 40, image::Rgba([200, 40, 120, 255]))
        .save(&file)
        .unwrap();
    for text_scale in [1.0, 2.0] {
        let backend = me();
        backend.script(|script| {
            script.highlight_cover(file.clone());
        });
        let app = common::open_with(
            cx,
            backend,
            snob_desktop::system::Settings {
                text_scale,
                ..Default::default()
            },
        );
        app.until_screen(cx, |screen| *screen == Screen::Home).await;
        app.click(cx, "account");
        app.click(cx, "menu-profile");
        app.until(cx, |window, _| {
            window
                .try_find(("profile-highlight-picture", 0usize))
                .is_some()
        })
        .await;
        cx.run_until_parked();
        let (cover, picture) = app.in_window(cx, |window, _| {
            (
                window.find(("profile-highlight-cover", 0usize)).bounds(),
                window.find(("profile-highlight-picture", 0usize)).bounds(),
            )
        });
        assert_eq!(
            (cover.size.width, cover.size.height),
            (px(72. * text_scale), px(100. * text_scale)),
            "at {text_scale}"
        );
        assert_eq!(
            picture, cover,
            "at {text_scale}: the picture fills its cover"
        );
    }
}

#[gpui_kit::test]
async fn a_post_s_thumbnail_fills_its_square_however_tall_its_picture_at_every_text_size(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("reel.png");
    image::RgbaImage::from_pixel(9, 32, image::Rgba([40, 120, 200, 255]))
        .save(&file)
        .unwrap();
    for text_scale in [1.0, 2.0] {
        let backend = me();
        backend.script(|script| {
            script.thumbnail(file.clone());
        });
        let app = common::open_with(
            cx,
            backend,
            snob_desktop::system::Settings {
                text_scale,
                ..Default::default()
            },
        );
        app.until_screen(cx, |screen| *screen == Screen::Home).await;
        app.click(cx, "account");
        app.click(cx, "menu-profile");
        app.until(cx, |window, _| {
            window.try_find(("profile-tile", 0usize)).is_some()
        })
        .await;
        let listed = px(64. * text_scale);
        for (layout, sized) in [("profile-grid", None), ("profile-list", Some(listed))] {
            app.click(cx, layout);
            app.until(cx, |window, _| {
                window.try_find(("profile-thumb-picture", 0usize)).is_some()
                    && sized.is_none_or(|width| {
                        window
                            .try_find(("profile-thumb", 0usize))
                            .is_some_and(|square| {
                                (square.bounds().size.width - width).abs() <= px(0.5)
                            })
                    })
            })
            .await;
            cx.run_until_parked();
            let (square, picture) = app.in_window(cx, |window, _| {
                (
                    window.find(("profile-thumb", 0usize)).bounds(),
                    window.find(("profile-thumb-picture", 0usize)).bounds(),
                )
            });
            assert!(
                (square.size.width - square.size.height).abs() <= px(0.5),
                "in {layout} at {text_scale}: {square:?} is a square"
            );
            assert_eq!(
                picture, square,
                "in {layout} at {text_scale}: the picture fills its square"
            );
        }
    }
}

async fn own_profile_with_pictures(cx: &mut TestAppContext, dir: &std::path::Path) -> App {
    let file = dir.join("post.png");
    image::RgbaImage::from_pixel(64, 64, image::Rgba([200, 60, 40, 255]))
        .save(&file)
        .unwrap();
    let backend = me();
    backend.script(|script| {
        script.thumbnail(file.clone());
    });
    own_profile(cx, backend).await
}

fn drawn(app: &App, cx: &mut TestAppContext, id: &'static str, at: usize) -> bool {
    app.in_window(cx, |window, _| window.try_find((id, at)).is_some())
}

fn post_open(app: &App, cx: &mut TestAppContext) -> Option<(Tab, String)> {
    app.shell.read_with(cx, |shell, cx| shell.post_open(cx))
}

async fn opens_and_closes(
    app: &App,
    cx: &mut TestAppContext,
    tab: Tab,
    code: &str,
    at: usize,
    opens: impl FnOnce(&App, &mut TestAppContext),
) {
    opens(app, cx);
    assert_eq!(post_open(app, cx), Some((tab, code.to_string())));
    app.until(cx, |window, _| window.try_find("post-media").is_some())
        .await;
    app.press(cx, "escape");
    assert_eq!(post_open(app, cx), None);
    assert!(
        app.in_window(cx, |window, _| {
            window.find(("profile-tile", at)).focused() == Some(true)
        }),
        "focus is back on the tile"
    );
}

#[gpui_kit::test]
async fn the_pointer_over_a_post_shows_the_counts_its_tile_holds_over_it_blurred_and_asks_nothing(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let app = own_profile_with_pictures(cx, dir.path()).await;
    let asked = app.backend.asked();
    assert!(!drawn(&app, cx, "profile-tile-over", 0));

    app.in_window(cx, |window, cx| window.hover(("profile-tile", 0usize), cx));
    app.until(cx, |window, _| {
        window.try_find(("profile-tile-blur", 0usize)).is_some()
    })
    .await;
    assert!(drawn(&app, cx, "profile-tile-over", 0));
    assert!(drawn(&app, cx, "profile-tile-likes", 0));
    assert!(drawn(&app, cx, "profile-tile-comments", 0));
    assert!(!drawn(&app, cx, "profile-tile-over", 1));

    app.in_window(cx, |window, cx| window.hover(("profile-tile", 2usize), cx));
    app.until(cx, |window, _| {
        window.try_find(("profile-tile-blur", 2usize)).is_some()
    })
    .await;
    assert!(
        !drawn(&app, cx, "profile-tile-over", 0),
        "the pointer left it"
    );
    assert!(drawn(&app, cx, "profile-tile-likes", 2));
    assert!(!drawn(&app, cx, "profile-tile-plays", 2));

    frames(&app, cx, 5);
    assert_eq!(app.backend.asked(), asked, "nothing is asked on hover");
    assert_eq!(
        app.backend.posts_script().asked(),
        [],
        "nor of a post's viewer"
    );
    assert_eq!(post_open(&app, cx), None, "nor opened");
}

#[gpui_kit::test]
async fn keyboard_focus_on_a_post_shows_what_the_pointer_over_it_would(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let app = own_profile_with_pictures(cx, dir.path()).await;
    let asked = app.backend.asked();
    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Posts), cx));
    let focused_on = |app: &App, cx: &mut TestAppContext, at: usize| {
        app.in_window(cx, |window, _| {
            window.find(("profile-tile", at)).focused() == Some(true)
        })
    };
    for _ in 0..12 {
        if focused_on(&app, cx, 0) {
            break;
        }
        app.press(cx, "tab");
    }
    assert!(focused_on(&app, cx, 0), "Tab comes to the first post");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile-blur", 0usize)).is_some()
    })
    .await;
    assert!(drawn(&app, cx, "profile-tile-likes", 0));

    app.press(cx, "tab");
    assert!(focused_on(&app, cx, 1));
    app.until(cx, |window, _| {
        window.try_find(("profile-tile-over", 1usize)).is_some()
    })
    .await;
    app.until(cx, |window, _| {
        window.try_find(("profile-tile-over", 0usize)).is_none()
    })
    .await;
    assert!(
        !drawn(&app, cx, "profile-tile-over", 0),
        "focus left it, fading"
    );
    assert_eq!(app.backend.asked(), asked, "nothing is asked on focus");
}

#[gpui_kit::test]
async fn a_press_enter_or_space_on_a_post_opens_it_over_the_page_and_reads_nothing_else(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    let asked = app.backend.asked();
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("profile-tile", 3usize)).role(),
            Some(Role::Button)
        );
    });

    opens_and_closes(&app, cx, Tab::Posts, "C03invented", 3, |app, cx| {
        app.in_window(cx, |window, cx| window.click(("profile-tile", 3usize), cx));
    })
    .await;
    opens_and_closes(&app, cx, Tab::Posts, "C04invented", 4, |app, cx| {
        app.press(cx, "tab");
        app.press(cx, "enter");
    })
    .await;
    opens_and_closes(&app, cx, Tab::Posts, "C05invented", 5, |app, cx| {
        app.press(cx, "tab");
        app.press(cx, "space");
    })
    .await;

    app.click(cx, "profile-list");
    app.until(cx, |window, _| {
        window.try_find("profile-list-posts").is_some()
    })
    .await;
    opens_and_closes(&app, cx, Tab::Posts, "C01invented", 1, |app, cx| {
        app.in_window(cx, |window, cx| window.click(("profile-tile", 1usize), cx));
    })
    .await;

    assert!(matches!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::Profile(_)
    ));
    assert_eq!(
        app.backend.asked(),
        asked,
        "the viewer reads through its own backend alone"
    );
}

#[gpui_kit::test]
async fn the_reels_tab_is_read_once_when_chosen_and_its_upright_posts_show_their_plays(
    cx: &mut TestAppContext,
) {
    use snob_desktop::backend::scripted::{REEL_HIDDEN_LIKES, REEL_NO_PICTURE};
    let dir = tempfile::tempdir().unwrap();
    let app = own_profile_with_pictures(cx, dir.path()).await;
    let reels_read = |app: &App| {
        app.backend
            .asked()
            .into_iter()
            .filter(|asked| *asked == Asked::Tiles(Pk::new(42), Tab::Reels))
            .count()
    };
    assert_eq!(reels_read(&app), 0, "not before it is chosen");

    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Reels), cx));
    app.until(cx, |window, _| {
        window
            .try_find(("profile-tile", 0usize))
            .and_then(|tile| tile.label().map(|label| label.contains("plays")))
            .unwrap_or(false)
    })
    .await;
    app.in_window(cx, |window, _| {
        let tab = window.find(tab_button(Tab::Reels));
        assert_eq!(tab.label(), Some("Reels of this profile"));
        assert_eq!(tab.selected(), Some(true));
        assert_eq!(
            window.find(("profile-tile", 0usize)).label(),
            Some("Reel, 100 likes, 0 comments, 1,000 plays: an invented caption, number 0")
        );
        let square = window.find(("profile-thumb", 0usize)).bounds().size;
        let tall = square.width * (16.0 / 9.0);
        assert!(
            (square.height - tall).abs() <= px(1.0),
            "upright, as Instagram's reels tab: {square:?}"
        );
    });

    let asked = app.backend.asked();
    app.in_window(cx, |window, cx| window.hover(("profile-tile", 0usize), cx));
    app.until(cx, |window, _| {
        window.try_find(("profile-tile-blur", 0usize)).is_some()
    })
    .await;
    assert!(drawn(&app, cx, "profile-tile-plays", 0));

    let hidden = REEL_HIDDEN_LIKES;
    app.in_window(cx, |window, cx| window.hover(("profile-tile", hidden), cx));
    app.until(cx, |window, _| {
        window.try_find(("profile-tile-over", hidden)).is_some()
    })
    .await;
    assert!(
        !drawn(&app, cx, "profile-tile-likes", hidden),
        "hidden likes"
    );
    assert!(drawn(&app, cx, "profile-tile-comments", hidden));
    assert!(drawn(&app, cx, "profile-tile-plays", hidden));
    app.in_window(cx, |window, _| {
        let label = window
            .find(("profile-tile", hidden))
            .label()
            .unwrap()
            .to_string();
        assert!(!label.contains("likes"), "{label}");
    });

    let bare = REEL_NO_PICTURE;
    app.in_window(cx, |window, cx| window.hover(("profile-tile", bare), cx));
    app.until(cx, |window, _| {
        window.try_find(("profile-tile-over", bare)).is_some()
    })
    .await;
    frames(&app, cx, 5);
    assert!(!drawn(&app, cx, "profile-tile-blur", bare));
    assert_eq!(app.backend.asked(), asked, "nothing is asked on hover");

    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Posts), cx));
    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Reels), cx));
    frames(&app, cx, 5);
    assert_eq!(reels_read(&app), 1, "a tab shown again is not read again");
}

#[gpui_kit::test]
async fn every_control_of_the_page_that_shows_no_words_is_named_and_at_least_24_square(
    cx: &mut TestAppContext,
) {
    let app = own_profile(cx, me()).await;
    for layout in ["stacked", "split"] {
        laid_out(&app, cx, layout);
        app.in_window(cx, |window, _| {
            for id in [
                "profile-picture",
                "profile-grid",
                "profile-list",
                "profile-options",
            ] {
                let control = window.find(id);
                assert!(control.role().is_some(), "{layout}: {id} has no role");
                assert!(
                    !control.label().unwrap_or_default().is_empty(),
                    "{layout}: {id} has no name"
                );
                let size = control.bounds().size;
                assert!(
                    size.width >= px(24.) && size.height >= px(24.),
                    "{layout}: {id} is {size:?}"
                );
            }
        });
    }
}

async fn reading_on(cx: &mut TestAppContext, backend: Scripted, width: f32, height: f32) -> App {
    let app = at_home(cx, backend).await;
    cx.simulate_window_resize(app.window, size(px(width), px(height)));
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    app
}

fn reading_on_for(pages: u32) -> Scripted {
    let backend = me();
    backend.script(|script| {
        script.more_pages(pages);
    });
    backend
}

fn pages_asked(backend: &Scripted) -> Vec<u32> {
    backend
        .asked()
        .into_iter()
        .filter_map(|asked| match asked {
            Asked::MoreTiles(pk, Tab::Posts, page) if pk == Pk::new(42) => Some(page),
            _ => None,
        })
        .collect()
}

fn frames(app: &App, cx: &mut TestAppContext, count: usize) {
    for _ in 0..count {
        cx.run_until_parked();
        app.in_window(cx, |_, _| ());
    }
    cx.run_until_parked();
}

fn entered(app: &App, cx: &mut TestAppContext) {
    let since = Instant::now();
    while since.elapsed() < motion::FRAME_OPEN + motion::ENTER {
        frames(app, cx, 1);
    }
    frames(app, cx, 30);
}

fn scroll_to_the_end(app: &App, cx: &mut TestAppContext) {
    app.in_window(cx, |window, cx| {
        let seen = window.viewport_size();
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(seen.width * 0.5, seen.height * 0.9),
                delta: ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
                ..ScrollEvent::default()
            }),
            cx,
        );
    });
}

fn found(app: &App, cx: &mut TestAppContext, id: &'static str) -> bool {
    app.in_window(cx, |window, _| window.try_find(id).is_some())
}

#[gpui_kit::test]
async fn posts_that_do_not_fill_the_window_read_on_a_page_at_a_time_to_the_tab_s_end(
    cx: &mut TestAppContext,
) {
    let backend = reading_on_for(3);
    let app = reading_on(cx, backend.clone(), 1000., 3000.).await;
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 47usize)).is_some()
    })
    .await;
    app.until(cx, |window, _| {
        window.try_find("profile-all-read").is_some()
    })
    .await;
    frames(&app, cx, 20);
    assert_eq!(
        pages_asked(&backend),
        [2, 3, 4],
        "in order, and none past the end"
    );
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find(("profile-tile", 12usize)).label(),
            Some("Photo, 184 likes, 12 comments: an invented caption, number 12")
        );
    });
    assert!(!found(&app, cx, "profile-more"));
}

#[gpui_kit::test]
async fn a_full_window_waits_and_scrolling_near_the_end_asks_for_one_page_in_a_list_too(
    cx: &mut TestAppContext,
) {
    let backend = reading_on_for(8);
    let app = reading_on(cx, backend.clone(), 1000., 700.).await;
    app.click(cx, "profile-list");
    frames(&app, cx, 30);
    let read = pages_asked(&backend).len();
    assert!(read < 8, "a full window reads no further: {read} pages");
    frames(&app, cx, 30);
    assert_eq!(pages_asked(&backend).len(), read, "nothing asked meanwhile");

    backend.hold_the_work();
    scroll_to_the_end(&app, cx);
    app.until(cx, |window, _| {
        window.try_find("profile-reading-more").is_some()
    })
    .await;
    for _ in 0..5 {
        scroll_to_the_end(&app, cx);
        frames(&app, cx, 5);
    }
    let asked = pages_asked(&backend);
    assert_eq!(
        asked.len(),
        read + 1,
        "one page, not one a frame: {asked:?}"
    );
    assert_eq!(
        app.label_of(cx, "profile-reading-more"),
        "Reading more posts\u{2026}"
    );

    backend.release();
    app.until(cx, |window, _| {
        window.try_find("profile-reading-more").is_none()
    })
    .await;
    scroll_to_the_end(&app, cx);
    let last = (read + 2) * 12 - 1;
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", last)).is_some()
    })
    .await;
    assert!(found(&app, cx, "profile-list-posts"));
}

#[gpui_kit::test]
async fn a_page_that_failed_waits_for_its_button_which_asks_from_the_same_place(
    cx: &mut TestAppContext,
) {
    let backend = reading_on_for(3);
    backend.script(|script| {
        script.more_fails(1);
    });
    let app = reading_on(cx, backend.clone(), 1000., 3000.).await;
    app.until(cx, |window, _| {
        window.try_find("profile-more-again").is_some()
    })
    .await;
    assert_eq!(
        app.label_of(cx, "profile-more-failed"),
        "More posts couldn't be read."
    );
    assert_eq!(app.label_of(cx, "profile-more-again"), "Try again");
    frames(&app, cx, 30);
    assert_eq!(
        pages_asked(&backend),
        [2],
        "the app does not try again by itself"
    );

    app.click(cx, "profile-more-again");
    app.until(cx, |window, _| {
        window.try_find("profile-all-read").is_some()
    })
    .await;
    assert_eq!(pages_asked(&backend), [2, 2, 3, 4]);
    assert!(!found(&app, cx, "profile-more-failed"));
}

#[gpui_kit::test]
async fn a_rest_the_engine_owes_is_said_with_its_hour_and_nothing_else_is_asked_meanwhile(
    cx: &mut TestAppContext,
) {
    const DAY: i64 = 24 * 60 * 60;
    let tomorrow = (snob_core::clock::now().get() / DAY + 1) * DAY;
    let until = snob_core::Epoch::new(tomorrow + 14 * 60 * 60 + 35 * 60);
    let backend = reading_on_for(3);
    backend.script(|script| {
        script.rests_until(Some(until));
    });
    backend.hold_the_work();
    let app = reading_on(cx, backend.clone(), 1000., 3000.).await;
    app.until(cx, |window, _| window.try_find("profile-resting").is_some())
        .await;
    assert_eq!(
        app.label_of(cx, "profile-resting"),
        "Waiting until 14:35 to keep a safe pace."
    );
    frames(&app, cx, 30);
    assert_eq!(pages_asked(&backend), [2], "nothing more while it rests");
    assert!(!found(&app, cx, "profile-reading-more"));

    backend.script(|script| {
        script.rests_until(None);
    });
    backend.release();
    app.until(cx, |window, _| {
        window.try_find("profile-all-read").is_some()
    })
    .await;
    assert_eq!(pages_asked(&backend), [2, 3, 4]);
    assert!(!found(&app, cx, "profile-resting"));
}

#[gpui_kit::test]
async fn leaving_the_profile_stops_the_page_on_its_way_and_nothing_more_is_asked(
    cx: &mut TestAppContext,
) {
    let backend = reading_on_for(3);
    backend.hold_the_work();
    let app = reading_on(cx, backend.clone(), 1000., 3000.).await;
    app.until(cx, |window, _| {
        window.try_find("profile-reading-more").is_some()
    })
    .await;
    assert!(!backend.more_stopped());
    app.click(cx, "band-back");
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
    assert!(backend.more_stopped(), "the page on its way is stopped");
    backend.release();
    frames(&app, cx, 20);
    assert_eq!(pages_asked(&backend), [2]);
}

#[gpui_kit::test]
async fn nothing_is_read_on_while_the_window_is_not_looked_at(cx: &mut TestAppContext) {
    let backend = reading_on_for(3);
    let app = at_home(cx, backend.clone()).await;
    cx.simulate_window_resize(app.window, size(px(1000.), px(3000.)));
    VisualTestContext::from_window(app.window, cx).deactivate_window();
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    frames(&app, cx, 30);
    assert_eq!(pages_asked(&backend), Vec::<u32>::new());

    app.in_window(cx, |window, _| window.activate_window());
    app.until(cx, |window, _| {
        window.try_find("profile-all-read").is_some()
    })
    .await;
    assert_eq!(pages_asked(&backend), [2, 3, 4]);
}

#[gpui_kit::test]
async fn a_page_stopped_by_leaving_its_tab_still_comes_and_the_tab_reads_on_after_it(
    cx: &mut TestAppContext,
) {
    let backend = reading_on_for(3);
    backend.hold_the_work();
    let app = reading_on(cx, backend.clone(), 1000., 3000.).await;
    app.until(cx, |window, _| {
        window.try_find("profile-reading-more").is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Reposts), cx));
    frames(&app, cx, 5);
    assert!(backend.more_stopped(), "the page on its way is stopped");

    backend.release();
    frames(&app, cx, 5);
    app.in_window(cx, |window, cx| window.click(tab_button(Tab::Posts), cx));
    app.until(cx, |window, _| {
        window.try_find("profile-all-read").is_some()
    })
    .await;
    assert_eq!(pages_asked(&backend), [2, 3, 4], "no page asked twice");
    assert!(!found(&app, cx, "profile-more-failed"));
}

#[gpui_kit::test]
async fn a_full_window_asks_for_nothing_on_coming_back_from_a_shorter_tab(cx: &mut TestAppContext) {
    let backend = reading_on_for(8);
    let app = reading_on(cx, backend.clone(), 1000., 700.).await;
    entered(&app, cx);
    let read = pages_asked(&backend).len();
    assert!(read < 8, "a full window reads no further: {read} pages");

    for _ in 0..3 {
        app.in_window(cx, |window, cx| window.click(tab_button(Tab::Tagged), cx));
        frames(&app, cx, 10);
        app.in_window(cx, |window, cx| window.click(tab_button(Tab::Posts), cx));
        frames(&app, cx, 10);
    }
    assert_eq!(
        pages_asked(&backend).len(),
        read,
        "the other tab's sizes are not the posts'"
    );
}

#[gpui_kit::test]
async fn switching_account_lets_go_of_the_page_on_its_way_and_of_where_the_tab_read_on(
    cx: &mut TestAppContext,
) {
    let backend = Scripted::with(vec![
        account(42, "me", true),
        account(9001, "someone", false),
    ]);
    backend.script(|script| {
        script.more_pages(3);
    });
    backend.hold_the_work();
    let app = reading_on(cx, backend.clone(), 1000., 3000.).await;
    app.until(cx, |window, _| {
        window.try_find("profile-reading-more").is_some()
    })
    .await;

    app.click(cx, "account");
    app.click(cx, "menu-switch");
    app.in_window(cx, |window, cx| window.click(("menu-account", 0usize), cx));
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell
            .read(cx)
            .active()
            .is_some_and(|active| active.named.pk == 9001.into())
    })
    .await;
    assert!(backend.more_stopped(), "the page on its way is stopped");

    backend.release();
    frames(&app, cx, 20);
    assert_eq!(
        pages_asked(&backend),
        [2],
        "nothing asked from a cursor let go of"
    );
    for id in [
        "profile-reading-more",
        "profile-more-failed",
        "profile-all-read",
    ] {
        assert!(!found(&app, cx, id), "{id} is not shown");
    }
    app.in_window(cx, |window, _| {
        assert!(
            window.try_find(("profile-tile", 12usize)).is_none(),
            "the page let go of is not shown"
        );
    });
}

async fn own_followers(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = own_profile(cx, backend).await;
    app.click(cx, "profile-followers");
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    app
}

fn scroll_the_list_down(app: &App, cx: &mut TestAppContext) {
    app.in_window(cx, |window, cx| {
        let seen = window.viewport_size();
        window.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: point(seen.width * 0.5, seen.height * 0.7),
                delta: ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
                ..ScrollEvent::default()
            }),
            cx,
        );
    });
}

fn asked_but_pictures(backend: &Scripted) -> Vec<Asked> {
    backend
        .asked()
        .into_iter()
        .filter(|asked| !matches!(asked, Asked::Pictures(_)))
        .collect()
}

fn lists_read(backend: &Scripted, pk: u64, side: Side) -> usize {
    backend
        .asked()
        .into_iter()
        .filter(|asked| *asked == Asked::List(Pk::new(pk), side))
        .count()
}

async fn until_said(app: &App, cx: &mut TestAppContext, wanted: impl Fn(&str) -> bool) {
    app.until(cx, |window, _| {
        window
            .try_find("people-progress")
            .is_some_and(|progress| progress.label().is_some_and(&wanted))
    })
    .await;
}

#[gpui_kit::test]
async fn a_list_stored_before_shows_at_once_and_is_read_again_behind_it(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.kept_list(42, Side::Followers, 30).list_size(40);
    });
    let app = own_profile(cx, backend.clone()).await;
    told_it_is(TEN_DAYS_AFTER_THE_SCAN, cx);
    backend.hold_the_work();
    app.click(cx, "profile-followers");
    until_said(&app, cx, |said| said.ends_with("Updating… 12 of 40")).await;
    assert_eq!(
        app.label_of(cx, "people-progress"),
        "30 accounts. Last scan on September 21 at 14:13. Updating… 12 of 40"
    );
    assert_eq!(lists_read(&backend, 42, Side::Followers), 1);
    scroll_the_list_down(&app, cx);
    frames(&app, cx, 2);
    app.in_window(cx, |window, _| {
        assert!(window.try_find(("person", 29usize)).is_some());
        assert!(window.try_find(("person", 30usize)).is_none());
    });

    backend.release();
    until_said(&app, cx, |said| said.starts_with("40 accounts.")).await;
    assert_eq!(
        app.label_of(cx, "people-progress"),
        "40 accounts. Last scan on September 21 at 14:13."
    );
}

#[gpui_kit::test]
async fn a_list_left_and_opened_again_shows_its_rows_at_once_and_is_read_again(
    cx: &mut TestAppContext,
) {
    let backend = me();
    let app = own_followers(cx, backend.clone()).await;
    told_it_is(TEN_DAYS_AFTER_THE_SCAN, cx);
    until_said(&app, cx, |said| said.starts_with("30 accounts.")).await;

    app.click(cx, "band-back");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    backend.hold_the_work();
    app.click(cx, "profile-followers");
    app.until_screen(cx, |screen| matches!(screen, Screen::People { .. }))
        .await;
    let said = app.label_of(cx, "people-progress");
    assert!(
        said.starts_with("30 accounts. Last scan on September 21 at 14:13. Updating…"),
        "{said}"
    );
    app.in_window(cx, |window, _| {
        assert!(window.try_find(("person", 0usize)).is_some());
    });
    assert_eq!(lists_read(&backend, 42, Side::Followers), 2);
    backend.release();
}

#[gpui_kit::test]
async fn another_account_s_stored_list_is_read_again_only_after_its_yes(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.kept_list(1000, Side::Followers, 5);
    });
    let app = own_profile(cx, backend.clone()).await;
    app.click(cx, "profile-following");
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(("person", 0usize), cx));
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;

    backend.hold_the_work();
    app.click(cx, "profile-followers");
    assert_eq!(lists_read(&backend, 1000, Side::Followers), 0);
    app.click(cx, "list-question-confirm");
    until_said(&app, cx, |said| said.starts_with("5 accounts.")).await;
    assert_eq!(lists_read(&backend, 1000, Side::Followers), 1);
    backend.release();
    until_said(&app, cx, |said| said.starts_with("30 accounts.")).await;

    app.click(cx, "band-back");
    app.until_screen(
        cx,
        |screen| matches!(screen, Screen::Profile(who) if who.pk == Pk::new(1000)),
    )
    .await;
    app.click(cx, "profile-followers");
    assert!(shown(&app, cx, "list-question"));
    app.press(cx, "escape");
    assert_eq!(
        lists_read(&backend, 1000, Side::Followers),
        1,
        "a no reads nothing"
    );
    app.click(cx, "profile-followers");
    app.click(cx, "list-question-confirm");
    until_said(&app, cx, |said| said.starts_with("30 accounts.")).await;
    assert_eq!(lists_read(&backend, 1000, Side::Followers), 2);
}

#[gpui_kit::test]
async fn the_line_under_the_title_says_how_many_and_when_they_were_scanned_in_both_languages(
    cx: &mut TestAppContext,
) {
    for (locale, one, scanned) in [
        (
            "en",
            "1 account.",
            "1 account. Last scan on September 21 at 14:13.",
        ),
        (
            "es",
            "1 cuenta.",                                                 // i18n-allow
            "1 cuenta. Último escaneo el 21 de septiembre a las 14:13.", // i18n-allow
        ),
    ] {
        let backend = me();
        backend.script(|script| {
            script.list_size(1);
        });
        let app = common::open_with(
            cx,
            backend,
            Settings {
                locale: locale.to_string(),
                ..Default::default()
            },
        );
        told_it_is(TEN_DAYS_AFTER_THE_SCAN, cx);
        app.until_screen(cx, |screen| *screen == Screen::Home).await;
        app.click(cx, "account");
        app.click(cx, "menu-profile");
        app.until(cx, |window, _| {
            window.try_find(("profile-tile", 0usize)).is_some()
        })
        .await;
        app.click(cx, "profile-followers");
        until_said(&app, cx, |said| said.starts_with(one)).await;
        assert_eq!(app.label_of(cx, "people-progress"), scanned);
    }
}

#[gpui_kit::test]
async fn the_options_hold_choosing_and_a_window_of_its_own_and_close_on_escape(
    cx: &mut TestAppContext,
) {
    let app = own_followers(cx, me()).await;
    app.click(cx, "people-options");
    app.in_window(cx, |window, _| {
        let menu = window.find("people-menu");
        assert_eq!(menu.role(), Some(Role::Menu));
        assert_eq!(menu.label(), Some("List options"));
        assert_eq!(window.find("people-options").expanded(), Some(true));
        let select = window.find("people-select");
        assert_eq!(select.role(), Some(Role::MenuItem));
        assert_eq!(select.label(), Some("Select"));
        assert_eq!(
            window.find("people-detach").label(),
            Some("Open in another window")
        );
    });
    app.press(cx, "escape");
    assert!(!shown(&app, cx, "people-menu"));
    assert!(focused(&app, cx, "people-options"), "focus is back");
    assert!(matches!(
        app.shell.read_with(cx, |shell, _| shell.shown().clone()),
        Screen::People { .. }
    ));

    app.click(cx, "people-options");
    app.click(cx, "people-detach");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
}

#[gpui_kit::test]
async fn rows_chosen_and_all_of_them_have_their_usernames_copied_sending_nothing(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.list_size(5);
    });
    let app = own_followers(cx, backend.clone()).await;
    until_said(&app, cx, |said| said.starts_with("5 accounts.")).await;
    let before = asked_but_pictures(&backend);

    app.click(cx, "people-options");
    app.click(cx, "people-select");
    assert_eq!(app.label_of(cx, "people-selected"), "0 selected");
    assert!(disabled(&app, cx, "people-copy"));
    person_shown(&app, cx, 2).await;
    app.in_window(cx, |window, cx| {
        let row = window.find(("person", 2usize));
        assert_eq!(row.role(), Some(Role::CheckBox));
        assert_eq!(row.label(), Some("Select @user2"));
        assert_eq!(row.checked(), Some(false));
        window.click(("person", 2usize), cx);
    });
    app.in_window(cx, |window, _| {
        assert_eq!(window.find(("person", 2usize)).checked(), Some(true));
    });
    assert_eq!(app.label_of(cx, "people-selected"), "1 selected");
    assert!(
        matches!(
            app.shell.read_with(cx, |shell, _| shell.shown().clone()),
            Screen::People { .. }
        ),
        "a row chosen opens nothing"
    );

    app.click(cx, "people-copy");
    assert_eq!(app.system.clipboard().as_deref(), Some("user2"));
    assert_eq!(app.label_of(cx, "people-selected"), "1 username copied");

    app.click(cx, "people-select-all");
    assert_eq!(app.label_of(cx, "people-selected"), "5 selected");
    assert!(disabled(&app, cx, "people-select-all"));
    app.click(cx, "people-copy");
    assert_eq!(
        app.system.clipboard().as_deref(),
        Some("user0\nuser1\nuser2\nuser3\nuser4")
    );
    assert!(
        app.label_of(cx, "announcements")
            .contains("5 usernames copied")
    );
    assert_eq!(asked_but_pictures(&backend), before, "nothing was asked");

    app.press(cx, "escape");
    assert!(!shown(&app, cx, "people-selection"));
    app.in_window(cx, |window, _| {
        assert_eq!(window.find(("person", 2usize)).role(), Some(Role::Button));
    });
}

#[gpui_kit::test]
async fn pictures_are_asked_for_the_rows_on_screen_and_a_few_around_once_each(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.list_size(200);
    });
    let app = own_followers(cx, backend.clone()).await;
    until_said(&app, cx, |said| said.starts_with("200 accounts.")).await;
    cx.executor().advance_clock(Duration::from_millis(200));
    frames(&app, cx, 2);

    let asked = |backend: &Scripted| -> Vec<Vec<u64>> {
        backend
            .asked()
            .into_iter()
            .filter_map(|asked| match asked {
                Asked::Pictures(rows) => Some(rows.into_iter().map(|pk| pk.get() - 1000).collect()),
                _ => None,
            })
            .collect()
    };
    let drawn: Vec<u64> = app.in_window(cx, |window, _| {
        (0..200u64)
            .filter(|at| window.try_find(("person", *at as usize)).is_some())
            .collect()
    });
    let last = *drawn.last().expect("rows drawn");
    let batches = asked(&backend);
    let mut wanted: Vec<u64> = batches.last().expect("pictures asked for").clone();
    wanted.sort_unstable();
    assert_eq!(
        wanted,
        (0..=last + 4).collect::<Vec<_>>(),
        "the rows drawn, {drawn:?}, and four below"
    );

    scroll_the_list_down(&app, cx);
    frames(&app, cx, 2);
    cx.executor().advance_clock(Duration::from_millis(200));
    frames(&app, cx, 2);
    let batches = asked(&backend);
    let all: Vec<u64> = batches.iter().flatten().copied().collect();
    let mut once = all.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), all.len(), "a row's picture is asked for once");
    assert!(all.contains(&199), "the last rows, once drawn");
    assert!(!all.contains(&100), "rows never drawn are not asked for");
}

fn pictures_asked(backend: &Scripted) -> Vec<Vec<u64>> {
    backend
        .asked()
        .into_iter()
        .filter_map(|asked| match asked {
            Asked::Pictures(rows) => Some(rows.into_iter().map(|pk| pk.get() - 1000).collect()),
            _ => None,
        })
        .collect()
}

fn wheel(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App, by: f32) {
    let seen = window.viewport_size();
    window.dispatch_event(
        PlatformInput::Scroll(ScrollEvent {
            position: point(seen.width * 0.5, seen.height * 0.7),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            ..ScrollEvent::default()
        }),
        cx,
    );
}

fn settle(app: &App, cx: &mut TestAppContext) {
    frames(app, cx, 2);
    cx.executor().advance_clock(Duration::from_millis(200));
    frames(app, cx, 2);
}

fn top_row(app: &App, cx: &mut TestAppContext) -> (usize, String) {
    app.in_window(cx, |window, _| {
        let at = (0..400usize)
            .find(|at| window.try_find(("person", *at)).is_some())
            .expect("a row drawn");
        let row = window.find(("person", at));
        (at, row.label().unwrap_or_default().to_string())
    })
}

async fn moved_out(app: &App, cx: &mut TestAppContext) -> gpui_kit::AnyWindowHandle {
    app.click(cx, "people-options");
    app.click(cx, "people-detach");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    let main = app.window;
    cx.update(|cx| cx.windows())
        .into_iter()
        .find(|window| *window != main)
        .expect("the list's own window")
}

fn in_its_window<R>(
    cx: &mut TestAppContext,
    window: gpui_kit::AnyWindowHandle,
    act: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> R,
) -> R {
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        act(window, cx)
    })
    .expect("the list's window is open")
}

#[gpui_kit::test]
async fn closing_the_window_of_a_list_closes_it_alone(cx: &mut TestAppContext) {
    let app = own_followers(cx, me()).await;
    let list = moved_out(&app, cx).await;
    in_its_window(cx, list, |window, cx| {
        window.dispatch_action(Box::new(snob_desktop::ui::CloseWindow), cx);
    });
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows()), [app.window]);
}

#[gpui_kit::test]
async fn the_settings_asked_for_from_a_list_s_window_open_in_the_main_one(cx: &mut TestAppContext) {
    let app = own_followers(cx, me()).await;
    let list = moved_out(&app, cx).await;
    in_its_window(cx, list, |window, cx| {
        window.dispatch_action(Box::new(snob_desktop::ui::OpenSettings), cx);
    });
    app.until_settings(cx).await;
}

#[gpui_kit::test]
async fn a_batch_of_pictures_a_scroll_stopped_is_asked_again_and_one_batch_goes_at_a_time(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.list_size(200);
    });
    let app = own_followers(cx, backend.clone()).await;
    until_said(&app, cx, |said| said.starts_with("200 accounts.")).await;
    backend.hold_the_work();
    settle(&app, cx);
    let asked = pictures_asked(&backend);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(&0));

    scroll_the_list_down(&app, cx);
    settle(&app, cx);
    assert_eq!(pictures_asked(&backend).len(), 1, "one batch at a time");
    backend.release();
    frames(&app, cx, 2);
    let asked = pictures_asked(&backend);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[1].contains(&199) && !asked[1].contains(&0));

    app.in_window(cx, |window, cx| wheel(window, cx, 100_000.));
    settle(&app, cx);
    let asked = pictures_asked(&backend);
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert!(asked[2].contains(&0));
}

#[gpui_kit::test]
async fn pictures_are_asked_for_only_once_the_rows_have_stayed_still(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.list_size(200);
    });
    let app = own_followers(cx, backend.clone()).await;
    until_said(&app, cx, |said| said.starts_with("200 accounts.")).await;
    settle(&app, cx);
    let before = pictures_asked(&backend).len();

    scroll_the_list_down(&app, cx);
    frames(&app, cx, 2);
    cx.executor().advance_clock(Duration::from_millis(100));
    frames(&app, cx, 2);
    assert_eq!(pictures_asked(&backend).len(), before, "not while it moves");
    cx.executor().advance_clock(Duration::from_millis(100));
    frames(&app, cx, 2);
    assert_eq!(pictures_asked(&backend).len(), before + 1);
}

#[gpui_kit::test]
async fn no_picture_is_asked_for_while_the_app_rests_and_they_are_once_it_wakes(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.list_size(200);
    });
    let app = own_followers(cx, backend.clone()).await;
    until_said(&app, cx, |said| said.starts_with("200 accounts.")).await;
    backend.hold_the_work();
    settle(&app, cx);
    let asked = pictures_asked(&backend);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let below = asked[0].iter().max().copied().unwrap_or_default();
    cx.simulate_window_resize(app.window, size(px(900.), px(2400.)));
    settle(&app, cx);
    assert_eq!(pictures_asked(&backend).len(), 1);

    VisualTestContext::from_window(app.window, cx).deactivate_window();
    cx.executor().advance_clock(QUIET_FOR * 2);
    cx.run_until_parked();
    assert!(app.system.is_resting());
    backend.release();
    cx.run_until_parked();
    assert_eq!(pictures_asked(&backend).len(), 1, "nothing while it rests");

    cx.update_window(app.window, |_, window, _| window.activate_window())
        .expect("the window is open");
    cx.run_until_parked();
    assert!(!app.system.is_resting());
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    let asked = pictures_asked(&backend);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[1].iter().any(|row| *row > below), "{asked:?}");
}

#[gpui_kit::test]
async fn a_list_in_its_own_window_keeps_the_app_awake_and_its_pictures_coming(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.list_size(200);
    });
    let app = own_followers(cx, backend.clone()).await;
    until_said(&app, cx, |said| said.starts_with("200 accounts.")).await;
    settle(&app, cx);
    let before = pictures_asked(&backend).len();
    let alone = moved_out(&app, cx).await;
    cx.update_window(alone, |_, window, _| window.activate_window())
        .expect("the list's window is open");
    cx.run_until_parked();

    cx.executor().advance_clock(QUIET_FOR * 2);
    cx.run_until_parked();
    assert!(
        !app.system.is_resting(),
        "the list's own window is looked at"
    );
    in_its_window(cx, alone, |_, _| ());
    in_its_window(cx, alone, |window, cx| wheel(window, cx, -100_000.));
    in_its_window(cx, alone, |_, _| ());
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    let asked = pictures_asked(&backend);
    assert_eq!(asked.len(), before + 1, "{asked:?}");
    assert!(asked[before].contains(&199));
}

#[gpui_kit::test]
async fn a_list_in_its_own_window_chooses_copies_and_stops_choosing_on_escape(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.list_size(5);
    });
    let app = own_followers(cx, backend.clone()).await;
    until_said(&app, cx, |said| said.starts_with("5 accounts.")).await;
    let alone = moved_out(&app, cx).await;
    let before = asked_but_pictures(&backend);

    in_its_window(cx, alone, |window, cx| window.click("people-options", cx));
    in_its_window(cx, alone, |window, cx| window.click("people-select", cx));
    in_its_window(cx, alone, |window, cx| window.click(("person", 3usize), cx));
    in_its_window(cx, alone, |window, _| {
        assert_eq!(window.find(("person", 3usize)).checked(), Some(true));
        assert_eq!(window.find("people-selected").label(), Some("1 selected"));
    });
    in_its_window(cx, alone, |window, cx| window.click("people-copy", cx));
    assert_eq!(app.system.clipboard().as_deref(), Some("user3"));
    assert_eq!(asked_but_pictures(&backend), before, "nothing was asked");

    in_its_window(cx, alone, |window, cx| window.press("escape", cx));
    in_its_window(cx, alone, |window, _| {
        assert!(window.try_find("people-selection").is_none());
        assert_eq!(window.find(("person", 3usize)).role(), Some(Role::Button));
    });
}

#[gpui_kit::test]
async fn a_row_scrolled_away_with_focus_leaves_it_on_the_title_and_tab_goes_on(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.list_size(40);
    });
    let app = own_followers(cx, backend).await;
    until_said(&app, cx, |said| said.starts_with("40 accounts.")).await;
    app.click(cx, "people-options");
    app.click(cx, "people-select");
    person_shown(&app, cx, 1).await;
    app.in_window(cx, |window, cx| window.click(("person", 1usize), cx));
    app.in_window(cx, |window, _| {
        let row = window.find(("person", 1usize));
        assert_eq!(row.focused(), Some(true), "the row chosen has focus");
    });

    scroll_the_list_down(&app, cx);
    cx.run_until_parked();
    app.in_window(cx, |window, _| {
        assert!(
            window.try_find(("person", 1usize)).is_none(),
            "scrolled away"
        );
    });
    assert!(focused(&app, cx, "title"), "focus is on the title");
    app.press(cx, "tab");
    assert!(!focused(&app, cx, "title"), "Tab goes on from it");
}

#[gpui_kit::test]
async fn a_list_shown_again_before_its_stored_rows_arrive_is_read_once(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.kept_list(42, Side::Followers, 30).list_size(40);
    });
    let app = own_profile(cx, backend.clone()).await;
    backend.hold_the_kept_lists();
    app.click(cx, "profile-followers");
    app.until_screen(cx, |screen| matches!(screen, Screen::People { .. }))
        .await;
    cx.run_until_parked();
    assert_eq!(lists_read(&backend, 42, Side::Followers), 0);

    app.click(cx, "band-back");
    app.until_screen(cx, |screen| matches!(screen, Screen::Profile(_)))
        .await;
    app.click(cx, "profile-followers");
    app.until_screen(cx, |screen| matches!(screen, Screen::People { .. }))
        .await;
    cx.run_until_parked();
    assert_eq!(lists_read(&backend, 42, Side::Followers), 1);
    backend.release();
    frames(&app, cx, 2);
    until_said(&app, cx, |said| said.starts_with("40 accounts.")).await;
    assert_eq!(lists_read(&backend, 42, Side::Followers), 1, "read once");
}

#[gpui_kit::test]
async fn rows_chosen_stay_chosen_when_the_read_behind_them_ends(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.kept_list(42, Side::Followers, 30).list_size(40);
    });
    let app = own_profile(cx, backend.clone()).await;
    backend.hold_the_work();
    app.click(cx, "profile-followers");
    until_said(&app, cx, |said| said.starts_with("30 accounts.")).await;
    app.click(cx, "people-options");
    app.click(cx, "people-select");
    person_shown(&app, cx, 2).await;
    app.in_window(cx, |window, cx| window.click(("person", 2usize), cx));
    assert_eq!(app.label_of(cx, "people-selected"), "1 selected");

    backend.release();
    until_said(&app, cx, |said| said.starts_with("40 accounts.")).await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find(("person", 2usize)).checked(), Some(true));
    });
    assert_eq!(app.label_of(cx, "people-selected"), "1 selected");
}

#[gpui_kit::test]
async fn the_row_at_the_top_stays_there_when_the_read_brings_rows_above_it(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script
            .kept_list_from(42, Side::Followers, 10, 30)
            .list_size(40);
    });
    let app = own_profile(cx, backend.clone()).await;
    backend.hold_the_work();
    app.click(cx, "profile-followers");
    until_said(&app, cx, |said| said.starts_with("30 accounts.")).await;
    app.in_window(cx, |window, cx| wheel(window, cx, -400.));
    frames(&app, cx, 2);
    let (at, said) = top_row(&app, cx);
    assert!(at > 0, "scrolled");

    backend.release();
    until_said(&app, cx, |said| said.starts_with("40 accounts.")).await;
    frames(&app, cx, 2);
    assert_eq!(top_row(&app, cx), (at + 10, said));
}

fn scrolls_recorded(backend: &Scripted) -> Vec<snob_core::telemetry::Event> {
    backend
        .recorded()
        .into_iter()
        .filter(|event| matches!(event, snob_core::telemetry::Event::Scrolled { .. }))
        .collect()
}

#[gpui_kit::test]
async fn scrolling_a_list_is_recorded_once_a_gesture(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.list_size(200);
    });
    let app = own_followers(cx, backend.clone()).await;
    until_said(&app, cx, |said| said.starts_with("200 accounts.")).await;
    cx.executor().advance_clock(Duration::from_secs(2));
    frames(&app, cx, 2);
    assert!(
        scrolls_recorded(&backend).is_empty(),
        "a list shown is no scroll"
    );

    for _ in 0..5 {
        app.in_window(cx, |window, cx| {
            let seen = window.viewport_size();
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(seen.width * 0.5, seen.height * 0.7),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-300.))),
                    ..ScrollEvent::default()
                }),
                cx,
            );
        });
        frames(&app, cx, 1);
        cx.executor().advance_clock(Duration::from_millis(50));
    }
    frames(&app, cx, 2);
    assert!(
        scrolls_recorded(&backend).is_empty(),
        "nothing while the wheel turns"
    );
    cx.executor()
        .advance_clock(snob_desktop::state::telemetry::RESTED + Duration::from_millis(100));
    frames(&app, cx, 2);
    let scrolled = scrolls_recorded(&backend);
    assert!(
        matches!(
            scrolled.as_slice(),
            [snob_core::telemetry::Event::Scrolled {
                screen: snob_core::telemetry::Screen::People,
                pages: 1..,
                down: true,
            }]
        ),
        "one gesture, down the list: {scrolled:?}"
    );
}

async fn user0_profile(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = own_profile(cx, backend).await;
    assert!(!shown(&app, cx, "profile-follow"), "the own profile");
    app.click(cx, "profile-following");
    app.until(cx, |window, _| {
        window.try_find(("person", 0usize)).is_some()
    })
    .await;
    app.in_window(cx, |window, cx| window.click(("person", 0usize), cx));
    app.until(cx, |window, _| window.try_find("profile-follow").is_some())
        .await;
    app
}

fn follow_words(app: &App, cx: &mut TestAppContext) -> String {
    app.in_window(cx, |window, _| {
        window
            .find("profile-follow")
            .label()
            .unwrap_or_default()
            .to_string()
    })
}

fn follows_asked(backend: &Scripted) -> Vec<bool> {
    backend
        .asked()
        .into_iter()
        .filter_map(|asked| match asked {
            Asked::Follow(pk, wanted) if pk == Pk::new(1000) => Some(wanted),
            _ => None,
        })
        .collect()
}

fn profile_reads(backend: &Scripted) -> usize {
    backend
        .asked()
        .into_iter()
        .filter(|asked| *asked == Asked::Profile(Pk::new(1000)))
        .count()
}

async fn announced(app: &App, cx: &mut TestAppContext, said: &str) {
    app.until(cx, |_, cx| app.shell.read(cx).announced == said)
        .await;
}

#[gpui_kit::test]
async fn the_follow_button_says_how_you_stand_and_the_press_is_the_yes(cx: &mut TestAppContext) {
    let backend = me();
    let app = user0_profile(cx, backend.clone()).await;
    assert_eq!(follow_words(&app, cx), "Following");
    let reads = profile_reads(&backend);

    app.click(cx, "profile-follow");
    announced(&app, cx, "You no longer follow @user0.").await;
    assert_eq!(follow_words(&app, cx), "Follow back");
    assert_eq!(follows_asked(&backend), [false]);

    app.click(cx, "profile-follow");
    announced(&app, cx, "You follow @user0 now.").await;
    assert_eq!(follow_words(&app, cx), "Following");
    assert_eq!(follows_asked(&backend), [false, true]);
    assert_eq!(profile_reads(&backend), reads, "no read of its own");
}

#[gpui_kit::test]
async fn an_unfollow_shows_in_a_toast_whose_undo_follows_again(cx: &mut TestAppContext) {
    let backend = me();
    let app = user0_profile(cx, backend.clone()).await;
    app.click(cx, "profile-follow");
    announced(&app, cx, "You no longer follow @user0.").await;
    assert_eq!(
        app.shell
            .read_with(cx, |shell, _| shell.toast_action().map(str::to_string)),
        Some("Undo".to_string())
    );
    app.click(cx, "toast-action");
    announced(&app, cx, "You follow @user0 now.").await;
    assert_eq!(follow_words(&app, cx), "Following");
    assert_eq!(follows_asked(&backend), [false, true]);
    assert_eq!(
        app.shell
            .read_with(cx, |shell, _| shell.toast_action().map(str::to_string)),
        None,
        "a follow has nothing to undo"
    );
}

#[gpui_kit::test]
async fn a_private_account_is_asked_and_its_request_is_withdrawn_on_the_press(
    cx: &mut TestAppContext,
) {
    let backend = me();
    backend.script(|script| {
        script.private(1000).standing(1000, false, false);
    });
    let app = user0_profile(cx, backend.clone()).await;
    assert_eq!(follow_words(&app, cx), "Follow back");

    app.click(cx, "profile-follow");
    announced(&app, cx, "You asked to follow @user0. They have to accept.").await;
    assert_eq!(follow_words(&app, cx), "Requested");

    app.click(cx, "profile-follow");
    announced(&app, cx, "The request to follow @user0 was withdrawn.").await;
    assert_eq!(follow_words(&app, cx), "Follow back");
    assert_eq!(follows_asked(&backend), [true, false]);
}

#[gpui_kit::test]
async fn a_follow_instagram_would_hold_goes_back_saying_when(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script
            .standing(1000, false, false)
            .follows_refused(FeedUnread::Later(Epoch::new(1_790_010_600)));
    });
    let app = user0_profile(cx, backend.clone()).await;
    app.click(cx, "profile-follow");
    app.until(cx, |_, cx| {
        app.shell
            .read(cx)
            .announced
            .starts_with("Instagram's pace allows the next follow or unfollow after")
    })
    .await;
    assert_eq!(follow_words(&app, cx), "Follow back", "as it was");
    assert_eq!(follows_asked(&backend), [true]);
}

#[gpui_kit::test]
async fn a_profile_that_could_not_be_read_is_read_again_on_a_press(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.profile_fails(1);
    });
    let app = at_home(cx, backend.clone()).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until(cx, |window, _| window.try_find("profile-again").is_some())
        .await;
    let own_reads = |backend: &Scripted| {
        backend
            .asked()
            .into_iter()
            .filter(|asked| *asked == Asked::Profile(Pk::new(42)))
            .count()
    };
    assert_eq!(own_reads(&backend), 1);
    app.click(cx, "profile-again");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    assert!(!shown(&app, cx, "profile-again"));
    assert_eq!(own_reads(&backend), 2, "read again once, on the press");
}

#[gpui_kit::test]
async fn a_tab_that_could_not_be_read_is_read_again_on_a_press(cx: &mut TestAppContext) {
    let backend = me();
    backend.script(|script| {
        script.tiles_fail(1);
    });
    let app = at_home(cx, backend.clone()).await;
    app.click(cx, "account");
    app.click(cx, "menu-profile");
    app.until(cx, |window, _| {
        window.try_find("profile-tab-again").is_some()
    })
    .await;
    app.click(cx, "profile-tab-again");
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    let reads = backend
        .asked()
        .into_iter()
        .filter(|asked| *asked == Asked::Tiles(Pk::new(42), Tab::Posts))
        .count();
    assert_eq!(reads, 2);
}

#[gpui_kit::test]
async fn a_picture_saved_as_proposes_the_account_s_name(cx: &mut TestAppContext) {
    let app = own_profile(cx, me()).await;
    app.system.set_chosen_file(None);
    app.click(cx, "profile-picture");
    app.until(cx, |window, _| window.try_find("viewer-close").is_some())
        .await;
    app.in_window(cx, |window, cx| {
        let at = window.find("viewer-picture").bounds().center();
        for event in [
            gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                button: gpui_kit::MouseButton::Right,
                position: at,
                click_count: 1,
                ..Default::default()
            }),
            gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent {
                button: gpui_kit::MouseButton::Right,
                position: at,
                click_count: 1,
                ..Default::default()
            }),
        ] {
            window.dispatch_event(event, cx);
        }
    });
    app.click(cx, "viewer-menu-save");
    cx.run_until_parked();
    assert_eq!(app.system.names_proposed(), ["me.jpg"]);
    assert!(
        !app.backend
            .asked()
            .contains(&Asked::SavePicture(Pk::new(42))),
        "a panel given up saves nothing"
    );
}
