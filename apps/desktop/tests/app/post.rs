//! The post viewer, driven in process on the scripted backend and a
//! simulated system: what opens it and what it asks then (the post, then
//! the item it is at, and nothing ahead), a carousel's steps and their
//! ends, a reel's shape, the next page of comments as the end of those
//! read nears, a thread on a press, the counts as a tile says them, the
//! way out and where focus goes back, an author's profile and the way back
//! from it, the authors' small pictures, the people a post names (its list,
//! the way to each, their pictures) and those placed on its photos, and
//! what lets go of it. **Nothing it
//! asks likes, comments or reports a play**: the backend it asks has no
//! such call, and the one Reels reports plays to hears nothing.

#![cfg(feature = "testing")]

use crate::common::{App, focused, open};
use gpui_kit::TestAppContext;
use gpui_kit::px;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ScrollDelta, point};
use snob_core::Pk;
use snob_core::telemetry::{AppAction, Event as Recorded};
use snob_desktop::backend::posts::{ItemId, PostsError};
use snob_desktop::backend::reels::CommentId;
use snob_desktop::backend::scripted::posts::{
    A_PAGE, NO_ID, NO_PICTURE, OWNER, PEOPLE, PostsAsked, Said, WRITERS, commenter, replier,
};
use snob_desktop::backend::scripted::reels::ReelsAsked;
use snob_desktop::backend::scripted::{Asked, Scripted, account};
use snob_desktop::state::flow::Screen;
use snob_desktop::state::profile::Tab;

fn me() -> Scripted {
    Scripted::with(vec![account(42, "me", true)])
}

/// The profile of the account in use, opened from its menu.
async fn own_profile(cx: &mut TestAppContext, backend: Scripted) -> App {
    let app = open(cx, backend);
    app.until_screen(cx, |screen| *screen == Screen::Home).await;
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

/// The post at `at` of the tab shown, opened by a press on its tile, once
/// what it is at is shown.
async fn opened(app: &App, cx: &mut TestAppContext, at: usize) {
    app.in_window(cx, |window, cx| window.click(("profile-tile", at), cx));
    until_shown(app, cx, "post-counts").await;
}

async fn until_shown(app: &App, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    app.until(cx, move |window, _| window.try_find(id.clone()).is_some())
        .await;
}

async fn until_gone(app: &App, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) {
    let id = id.into();
    app.until(cx, move |window, _| window.try_find(id.clone()).is_none())
        .await;
}

async fn until_said(app: &App, cx: &mut TestAppContext, said: &str) {
    let want = said.to_string();
    app.until(cx, |_, cx| {
        app.shell.read(cx).announced.to_string().contains(&want)
    })
    .await;
}

/// Waits until the media is named `label`.
async fn media_says(app: &App, cx: &mut TestAppContext, label: &str) {
    let want = label.to_string();
    app.until(cx, |window, _| {
        window
            .try_find("post-media")
            .and_then(|media| media.label().map(str::to_string))
            .is_some_and(|label| label == want)
    })
    .await;
}

fn there(app: &App, cx: &mut TestAppContext, id: impl Into<gpui_kit::ElementId>) -> bool {
    let id = id.into();
    app.in_window(cx, |window, _| window.try_find(id).is_some())
}

fn label_at(app: &App, cx: &mut TestAppContext, id: &'static str, at: usize) -> String {
    app.in_window(cx, |window, _| {
        window
            .find((id, at))
            .label()
            .unwrap_or_default()
            .to_string()
    })
}

fn asked(backend: &Scripted) -> Vec<PostsAsked> {
    backend.posts_script().asked()
}

fn opened_as(code: &str, from: Tab) -> PostsAsked {
    PostsAsked::Open {
        code: code.into(),
        from,
        viewer: Pk::new(42),
    }
}

#[gpui_kit::test]
async fn a_post_opens_in_one_read_over_its_page_and_fetches_only_the_item_shown(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    let before = backend.asked();
    opened(&app, cx, 0).await;
    media_says(&app, cx, "Photo: An invented photo").await;

    assert_eq!(
        asked(&backend),
        [
            opened_as("C00invented", Tab::Posts),
            PostsAsked::Prepare(ItemId(1)),
        ]
    );
    let others = backend.asked();
    assert_eq!(others[..before.len()], before[..]);
    assert!(
        others[before.len()..]
            .iter()
            .all(|asked| matches!(asked, Asked::Pictures(_))),
        "nothing through the app's others but the authors' pictures: {others:?}"
    );
    app.in_window(cx, |window, _| {
        let viewer = window.find("post-viewer");
        assert_eq!(viewer.role(), Some(gpui_kit::Role::Dialog));
        assert_eq!(viewer.label(), Some("Post by @someone"));
        assert_eq!(window.find("post-owner").label(), Some("@someone"));
        assert_eq!(
            window.find("post-caption").label(),
            Some("An invented caption of C00invented\nand a second line of it")
        );
        assert_eq!(window.find("post-likes").label(), Some("1,234 likes"));
        // The comments' count is their heading.
        let heading = window.find("post-comments");
        assert_eq!(heading.role(), Some(gpui_kit::Role::Heading));
        assert_eq!(heading.label(), Some("30 comments"));
        assert_eq!(
            window.find("post-liked-by").label(),
            Some("Liked by @a_friend")
        );
        assert!(
            window.try_find("post-people-toggle").is_none(),
            "nobody but its owner"
        );
        assert!(
            window.try_find("post-tags").is_none(),
            "nobody placed on it"
        );
        // The tile knew it is pinned; the read did not say.
        assert_eq!(window.find("post-pinned").label(), Some("Pinned"));
        assert!(window.try_find("post-plays").is_none(), "a photo");
        assert!(window.try_find("post-next").is_none(), "a post of one");
        assert!(window.try_find("post-previous").is_none());
        assert!(window.try_find("post-position").is_none());
        assert!(window.try_find("post-mute").is_none(), "nothing to hear");
        assert!(window.try_find(("post-comment", A_PAGE - 1)).is_some());
        assert!(window.try_find(("post-comment", A_PAGE)).is_none());
    });
}

#[gpui_kit::test]
async fn a_carousel_steps_one_item_at_a_time_fetching_each_as_it_comes_and_none_past_its_ends(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 1).await;
    media_says(&app, cx, "Photo, 1 of 3: The first invented photo").await;
    assert!(!there(&app, cx, "post-previous"), "none before the first");
    assert_eq!(app.label_of(cx, "post-position"), "Photo, 1 of 3");
    assert_eq!(
        app.in_window(cx, |window, _| window
            .find("post-next")
            .label()
            .map(str::to_string)),
        Some("Next photo or video".into())
    );

    app.click(cx, "post-next");
    media_says(&app, cx, "Video, 2 of 3").await;
    until_said(&app, cx, "Video, 2 of 3").await;
    assert!(there(&app, cx, "post-previous"));
    app.press(cx, "right");
    media_says(&app, cx, "Photo, 3 of 3: The last invented photo").await;
    assert!(!there(&app, cx, "post-next"), "none after the last");
    let at_the_end = asked(&backend);
    app.press(cx, "right");
    assert_eq!(
        asked(&backend),
        at_the_end,
        "a step past the end asks nothing"
    );

    assert!(
        focused(&app, cx, "post-previous"),
        "focus goes to the way back, not out"
    );
    app.press(cx, "left");
    media_says(&app, cx, "Video, 2 of 3").await;
    assert_eq!(
        asked(&backend),
        [
            opened_as("C01invented", Tab::Posts),
            PostsAsked::Prepare(ItemId(1)),
            PostsAsked::Prepare(ItemId(2)),
            PostsAsked::Prepare(ItemId(3)),
            PostsAsked::Prepare(ItemId(2)),
        ],
        "only the item shown, as it is shown"
    );
}

#[gpui_kit::test]
async fn a_reel_is_nine_by_sixteen_plays_and_never_reports_a_play(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 2).await;
    until_shown(&app, cx, "post-play-pause").await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("post-viewer").label(), Some("Reel by @someone"));
        let media = window.find("post-media").bounds();
        let shape = f32::from(media.size.width) / f32::from(media.size.height);
        assert!((shape - 9.0 / 16.0).abs() < 0.01, "{shape}");
        assert!(window.try_find("post-progress").is_some());
        assert_eq!(window.find("post-plays").label(), Some("25,000 plays"));
        assert_eq!(window.find("post-mute").checked(), Some(true), "muted");
    });

    let label = |app: &App, cx: &mut TestAppContext| app.label_of(cx, "post-play-pause");
    let before = label(&app, cx);
    app.press(cx, "space");
    assert_ne!(label(&app, cx), before, "Space plays or pauses it");
    app.click(cx, "post-mute");
    assert!(backend.asked().contains(&Asked::RememberReelsMuted(false)));
    until_said(&app, cx, "Sound on").await;
    app.press(cx, "m");
    until_said(&app, cx, "Muted").await;

    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;
    assert!(
        !backend
            .reels_script()
            .asked()
            .iter()
            .any(|asked| matches!(asked, ReelsAsked::Played(..))),
        "a post's video is never reported as played"
    );

    // A reel of the reels tab opens the same way, read as the tab's.
    app.in_window(cx, |window, cx| {
        let at = Tab::ALL.iter().position(|tab| *tab == Tab::Reels).unwrap();
        window.click(("profile-tab", at), cx);
    });
    until_shown(&app, cx, ("profile-tile", 0usize)).await;
    backend.posts_script().forget_asked();
    opened(&app, cx, 0).await;
    assert_eq!(
        asked(&backend).first(),
        Some(&opened_as("C00invented", Tab::Reels))
    );
}

#[gpui_kit::test]
async fn escape_the_close_button_and_the_veil_close_it_and_focus_goes_back_to_the_tile(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    let tile_focused = |app: &App, cx: &mut TestAppContext, at: usize| -> bool {
        app.in_window(cx, |window, _| {
            window.find(("profile-tile", at)).focused() == Some(true)
        })
    };

    opened(&app, cx, 0).await;
    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;
    assert!(tile_focused(&app, cx, 0));
    assert_eq!(asked(&backend).last(), Some(&PostsAsked::Close));

    opened(&app, cx, 1).await;
    assert_eq!(app.label_of(cx, "post-close"), "Close the post");
    app.click(cx, "post-close");
    until_gone(&app, cx, "post-viewer").await;
    assert!(tile_focused(&app, cx, 1));

    opened(&app, cx, 3).await;
    app.in_window(cx, |window, cx| {
        window.click_at("post-viewer", point(px(4.), px(4.)), cx);
    });
    until_gone(&app, cx, "post-viewer").await;
    assert!(tile_focused(&app, cx, 3));

    // A press inside the card is the card's.
    opened(&app, cx, 0).await;
    app.click(cx, "post-likes");
    assert!(there(&app, cx, "post-viewer"));

    let recorded = backend.recorded();
    for action in [AppAction::OpenPost, AppAction::PostClose] {
        assert!(
            recorded.iter().any(
                |event| matches!(event, Recorded::Action { action: done, .. } if *done == action)
            ),
            "{action:?} is recorded"
        );
    }
    let written = serde_json::to_string(&recorded).unwrap();
    for never in ["C00invented", "C01invented", "someone"] {
        assert!(!written.contains(never), "{never} is never recorded");
    }
}

#[gpui_kit::test]
async fn the_next_comments_are_read_once_as_the_end_nears_and_not_again_after_a_failure(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let posts = backend.posts_script();
    posts.more_fails(Some(PostsError::Failed("no".into())));
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 0).await;
    let more = |backend: &Scripted| {
        asked(backend)
            .iter()
            .filter(|asked| **asked == PostsAsked::MoreComments)
            .count()
    };
    assert_eq!(more(&backend), 0, "nothing ahead of the person");

    app.press(cx, "end");
    until_shown(&app, cx, "post-comments-failed").await;
    assert_eq!(more(&backend), 1);
    app.press(cx, "home");
    app.press(cx, "end");
    app.press(cx, "pagedown");
    assert_eq!(more(&backend), 1, "not again by itself after a failure");

    posts.more_fails(None);
    app.click(cx, "post-comments-retry");
    until_shown(&app, cx, ("post-comment", 2 * A_PAGE - 1)).await;
    assert_eq!(more(&backend), 2);
    assert!(!there(&app, cx, "post-comments-failed"));
    app.press(cx, "end");
    app.press(cx, "end");
    assert_eq!(more(&backend), 2, "the last page was read");
}

#[gpui_kit::test]
async fn a_thread_shows_what_came_with_its_comment_and_is_read_whole_on_a_press(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 0).await;
    let thread = CommentId(17_000_000_000_000_001);
    assert!(
        there(&app, cx, ("post-reply", 0usize)),
        "the reply it came with"
    );
    assert!(!there(&app, cx, ("post-reply", 1usize)));
    assert_eq!(
        label_at(&app, cx, "post-replies", 0),
        "View 3 replies to comment 1"
    );

    app.in_window(cx, |window, cx| window.click(("post-replies", 0usize), cx));
    until_shown(&app, cx, ("post-reply", 2usize)).await;
    assert_eq!(
        asked(&backend)
            .iter()
            .filter(|asked| matches!(asked, PostsAsked::Replies(_)))
            .collect::<Vec<_>>(),
        [&PostsAsked::Replies(thread)]
    );
    assert_eq!(
        label_at(&app, cx, "post-replies", 0),
        "Hide replies to comment 1"
    );

    // Read whole, they close and open again with nothing asked.
    let before = asked(&backend);
    app.in_window(cx, |window, cx| window.click(("post-replies", 0usize), cx));
    until_gone(&app, cx, ("post-reply", 0usize)).await;
    app.in_window(cx, |window, cx| window.click(("post-replies", 0usize), cx));
    until_shown(&app, cx, ("post-reply", 2usize)).await;
    // Every reply of the second came with it.
    app.in_window(cx, |window, cx| {
        window.scroll(
            ("post-comment", 0usize),
            ScrollDelta::Pixels(point(px(0.), px(-120.))),
            cx,
        );
    });
    assert!(there(&app, cx, ("post-reply", 101usize)));
    app.in_window(cx, |window, cx| window.click(("post-replies", 1usize), cx));
    until_gone(&app, cx, ("post-reply", 101usize)).await;
    assert_eq!(asked(&backend), before);
}

#[gpui_kit::test]
async fn hidden_likes_say_so_and_comments_turned_off_or_refused_say_why(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = me();
    let posts = backend.posts_script();
    posts
        .likes_hidden("C00invented")
        .comments_of("C00invented", Said::Off)
        .comments_of("C01invented", Said::Refused)
        .comments_of("C03invented", Said::None);
    let app = own_profile(cx, backend.clone()).await;

    opened(&app, cx, 0).await;
    app.in_window(cx, |window, _| {
        assert_eq!(window.find("post-likes").label(), Some("Likes are hidden"));
        assert!(window.try_find("post-liked-by").is_none());
        assert_eq!(
            window.find("post-comments-off").label(),
            Some("Comments are off for this post.")
        );
    });
    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;

    opened(&app, cx, 1).await;
    until_shown(&app, cx, "post-comments-refused").await;
    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;

    opened(&app, cx, 3).await;
    assert_eq!(app.label_of(cx, "post-comments-empty"), "No comments yet.");
}

#[gpui_kit::test]
async fn a_post_not_opened_says_why_in_the_apps_words(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = me();
    let posts = backend.posts_script();
    posts.open_fails(Some(PostsError::Gone));
    let app = own_profile(cx, backend.clone()).await;
    app.in_window(cx, |window, cx| window.click(("profile-tile", 0usize), cx));
    until_shown(&app, cx, "post-gone").await;
    assert_eq!(
        app.label_of(cx, "post-gone"),
        "This post is no longer there."
    );
    assert!(!there(&app, cx, "post-retry"), "nothing to ask again");
    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;

    posts.open_fails(Some(PostsError::Failed("no".into())));
    app.in_window(cx, |window, cx| window.click(("profile-tile", 0usize), cx));
    until_shown(&app, cx, "post-failed").await;
    posts.open_fails(None);
    posts.forget_asked();
    app.click(cx, "post-retry");
    until_shown(&app, cx, "post-counts").await;
    assert_eq!(
        asked(&backend).first(),
        Some(&opened_as("C00invented", Tab::Posts))
    );
    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;

    posts.open_fails(Some(PostsError::Paused(None)));
    app.in_window(cx, |window, cx| window.click(("profile-tile", 0usize), cx));
    until_shown(&app, cx, "post-paused").await;
    assert!(there(&app, cx, "post-retry"));
}

#[gpui_kit::test]
async fn the_post_is_copied_or_opened_on_instagram_at_its_own_address(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 0).await;
    app.click(cx, "post-copy-link");
    assert_eq!(
        app.system.clipboard().as_deref(),
        Some("https://www.instagram.com/p/C00invented/")
    );
    until_said(&app, cx, "Link copied").await;
    app.click(cx, "post-open-on-instagram");
    assert_eq!(
        app.system.links().last().map(String::as_str),
        Some("https://www.instagram.com/p/C00invented/")
    );
    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;

    opened(&app, cx, 2).await;
    app.click(cx, "post-copy-link");
    assert_eq!(
        app.system.clipboard().as_deref(),
        Some("https://www.instagram.com/reel/C02invented/")
    );
}

#[gpui_kit::test]
async fn the_posts_files_are_kept_on_a_press_of_its_download_once_at_a_time(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 0).await;
    let kept = |backend: &Scripted| {
        backend
            .asked()
            .into_iter()
            .filter(|asked| matches!(asked, Asked::KeepFeedPost(code) if code == "C00invented"))
            .count()
    };
    assert_eq!(kept(&backend), 0, "nothing is kept before a press");
    app.click(cx, "post-save");
    until_said(&app, cx, "Saved as C00invented.jpg").await;
    assert_eq!(kept(&backend), 1);
}

#[gpui_kit::test]
async fn an_account_switched_under_an_open_viewer_closes_it_and_asks_nothing(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = Scripted::with(vec![
        account(42, "me", true),
        account(9001, "someone", false),
    ]);
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 1).await;
    backend.posts_script().forget_asked();

    // The band stays over the viewer: its menu is walked with the keys.
    app.click(cx, "account");
    for _ in 0..12 {
        if focused(&app, cx, "menu-switch") {
            break;
        }
        app.press(cx, "down");
    }
    app.press(cx, "enter");
    until_shown(&app, cx, ("menu-account", 0usize)).await;
    for _ in 0..12 {
        if app.in_window(cx, |window, _| {
            window.find(("menu-account", 0usize)).focused() == Some(true)
        }) {
            break;
        }
        app.press(cx, "down");
    }
    app.press(cx, "enter");
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        shell
            .read(cx)
            .active()
            .is_some_and(|active| active.named.pk == 9001.into())
    })
    .await;
    assert!(!there(&app, cx, "post-viewer"));
    assert_eq!(
        asked(&backend),
        [PostsAsked::Close],
        "let go of, and nothing asked"
    );
}

/// Waits until the screen shown is the profile of `pk`.
async fn on_the_profile_of(app: &App, cx: &mut TestAppContext, pk: Pk) {
    app.until_screen(
        cx,
        move |screen| matches!(screen, Screen::Profile(who) if who.pk == pk),
    )
    .await;
}

/// Every author whose small picture was asked for, in the order asked.
fn pictures_asked(backend: &Scripted) -> Vec<Pk> {
    backend
        .asked()
        .into_iter()
        .filter_map(|asked| match asked {
            Asked::Pictures(rows) => Some(rows),
            _ => None,
        })
        .flatten()
        .collect()
}

#[gpui_kit::test]
async fn a_comments_author_opens_their_profile_closing_the_viewer_and_back_returns(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 0).await;
    assert_eq!(
        label_at(&app, cx, "post-comment-author", 0),
        "Open the profile of @commenter_0, who wrote comment 1"
    );

    app.in_window(cx, |window, cx| {
        window.click(("post-comment-author", 0usize), cx);
    });
    on_the_profile_of(&app, cx, commenter(0)).await;
    assert!(!there(&app, cx, "post-viewer"));
    assert_eq!(asked(&backend).last(), Some(&PostsAsked::Close));

    app.click(cx, "band-back");
    on_the_profile_of(&app, cx, Pk::new(42)).await;
}

#[gpui_kit::test]
async fn a_replys_author_opens_their_profile_and_one_with_no_id_is_a_label(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 0).await;
    assert!(there(&app, cx, ("post-comment", NO_ID)));
    assert!(
        !there(&app, cx, ("post-comment-author", NO_ID)),
        "no id, no way to the profile"
    );
    assert_eq!(
        label_at(&app, cx, "post-reply-author", 0),
        "Open the profile of @replier_0, who wrote reply 1 to comment 1"
    );

    app.in_window(cx, |window, cx| {
        window.click(("post-reply-author", 0usize), cx);
    });
    on_the_profile_of(&app, cx, replier(0)).await;
    assert!(!there(&app, cx, "post-viewer"));
    app.click(cx, "band-back");
    on_the_profile_of(&app, cx, Pk::new(42)).await;
}

#[gpui_kit::test]
async fn the_owner_is_a_way_to_their_profile_only_over_another_profile(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    // Every invented post is `someone`'s, opened here over `me`.
    opened(&app, cx, 0).await;
    assert_eq!(
        app.label_of(cx, "post-owner-open"),
        "Open the profile of @someone"
    );
    app.click(cx, "post-owner-open");
    on_the_profile_of(&app, cx, OWNER).await;
    assert!(!there(&app, cx, "post-viewer"));

    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 0usize)).is_some()
    })
    .await;
    opened(&app, cx, 0).await;
    assert!(
        !there(&app, cx, "post-owner-open"),
        "over its owner's own profile"
    );
}

#[gpui_kit::test]
async fn each_authors_picture_is_asked_for_once_and_one_that_never_came_leaves_the_initial(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let picture = std::env::temp_dir().join("snob-test-commenter.png");
    backend.script(|script| {
        script.picture(commenter(0).get(), picture.clone());
    });
    let app = own_profile(cx, backend.clone()).await;
    let before = pictures_asked(&backend).len();

    opened(&app, cx, 0).await;
    let shell = app.shell.clone();
    app.until(cx, move |_, cx| {
        !shell.read(cx).post_pictured(cx).is_empty()
    })
    .await;
    let first = pictures_asked(&backend)[before..].to_vec();
    let mut once = first.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), first.len(), "each author once: {first:?}");
    // The first page's writers but the one with no id and the one with
    // Instagram's default picture, and the replies that came with it.
    let mut wanted: Vec<Pk> = (0..WRITERS)
        .filter(|n| ![NO_ID as u64, NO_PICTURE as u64].contains(n))
        .map(commenter)
        .chain([replier(0), replier(1)])
        .collect();
    wanted.sort_unstable();
    assert_eq!(once, wanted);
    assert_eq!(
        app.shell.read_with(cx, |shell, cx| shell.post_pictured(cx)),
        [commenter(0)],
        "the others never came: their initials stay"
    );

    // The next page asks for its new writers alone.
    let known = before + first.len();
    app.press(cx, "end");
    until_shown(&app, cx, ("post-comment", 2 * A_PAGE - 1)).await;
    let watched = backend.clone();
    app.until(cx, move |_, _| pictures_asked(&watched).len() > known)
        .await;
    let mut next = pictures_asked(&backend)[known..].to_vec();
    next.sort_unstable();
    assert_eq!(next, [commenter(5), commenter(6)]);

    // A thread's own repliers when it is read whole: only the new one.
    let known = pictures_asked(&backend).len();
    app.press(cx, "home");
    app.in_window(cx, |window, cx| window.click(("post-replies", 0usize), cx));
    until_shown(&app, cx, ("post-reply", 2usize)).await;
    let watched = backend.clone();
    app.until(cx, move |_, _| pictures_asked(&watched).len() > known)
        .await;
    assert_eq!(pictures_asked(&backend)[known..], [replier(2)]);

    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;
    assert!(
        app.shell
            .read_with(cx, |shell, cx| shell.post_pictured(cx))
            .is_empty()
    );
}

/// Waits until the list of the post's people is open far enough to show
/// row `row` whole.
async fn until_listed(app: &App, cx: &mut TestAppContext, row: usize) {
    app.until(cx, move |window, _| {
        let (Some(list), Some(person)) = (
            window.try_find("post-people"),
            window.try_find(("post-person", row)),
        ) else {
            return false;
        };
        let (list, person) = (list.bounds(), person.bounds());
        person.origin.y + person.size.height <= list.origin.y + list.size.height
    })
    .await;
}

fn role_at(
    app: &App,
    cx: &mut TestAppContext,
    id: &'static str,
    at: usize,
) -> Option<gpui_kit::Role> {
    app.in_window(cx, |window, _| window.find((id, at)).role())
}

#[gpui_kit::test]
async fn a_post_with_others_says_how_many_and_its_toggle_or_escape_folds_their_list(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 1).await;
    let expanded = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| window.find("post-people-toggle").expanded())
    };
    app.in_window(cx, |window, _| {
        assert_eq!(
            window.find("post-owner-name").label(),
            Some("@someone and 5 others")
        );
        assert_eq!(window.find("post-owner").label(), Some("@someone"));
        assert_eq!(
            window.find("post-people-toggle").label(),
            Some("Show the 6 people of this post")
        );
        assert!(
            window.try_find("post-owner-open").is_none(),
            "the list is the way"
        );
        assert!(window.try_find("post-people").is_none());
    });
    assert_eq!(expanded(&app, cx), Some(false));

    app.click(cx, "post-people-toggle");
    until_listed(&app, cx, 2).await;
    assert_eq!(expanded(&app, cx), Some(true));
    assert_eq!(app.label_of(cx, "post-people"), "People of this post");
    for (at, said) in [
        (0, "Open the profile of @someone, Author"),
        (1, "Open the profile of @partner_one, Collaborator"),
        (2, "Open the profile of @tagged_one, Tagged"),
        (3, "Open the profile of @tagged_two, Tagged"),
        (4, "@tagged_three, Tagged"),
        (5, "Open the profile of @commenter_1, Tagged"),
    ] {
        assert_eq!(label_at(&app, cx, "post-person", at), said);
    }
    assert_eq!(
        role_at(&app, cx, "post-person", 4),
        Some(gpui_kit::Role::Label),
        "no id, no way to the profile"
    );

    app.click(cx, "post-people-toggle");
    until_gone(&app, cx, "post-people").await;
    assert_eq!(expanded(&app, cx), Some(false));

    // Escape folds the list first, and only then closes the viewer.
    app.click(cx, "post-people-toggle");
    until_listed(&app, cx, 2).await;
    app.press(cx, "escape");
    until_gone(&app, cx, "post-people").await;
    assert!(there(&app, cx, "post-viewer"));
    assert_eq!(expanded(&app, cx), Some(false));
    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;
}

#[gpui_kit::test]
async fn a_person_of_the_list_opens_their_profile_and_one_whose_profile_is_under_it_is_a_label(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    let partner = PEOPLE[0].0.unwrap();
    opened(&app, cx, 1).await;
    app.click(cx, "post-people-toggle");
    until_listed(&app, cx, 1).await;
    app.in_window(cx, |window, cx| window.click(("post-person", 1usize), cx));
    on_the_profile_of(&app, cx, partner).await;
    assert!(!there(&app, cx, "post-viewer"));
    assert_eq!(asked(&backend).last(), Some(&PostsAsked::Close));

    // Over the co-author's own profile, they are not a way to it.
    app.until(cx, |window, _| {
        window.try_find(("profile-tile", 1usize)).is_some()
    })
    .await;
    opened(&app, cx, 1).await;
    app.click(cx, "post-people-toggle");
    until_listed(&app, cx, 1).await;
    assert_eq!(
        label_at(&app, cx, "post-person", 1),
        "@partner_one, Collaborator"
    );
    assert_eq!(
        role_at(&app, cx, "post-person", 1),
        Some(gpui_kit::Role::Label)
    );
    app.press(cx, "escape");
    app.press(cx, "escape");
    until_gone(&app, cx, "post-viewer").await;

    app.click(cx, "band-back");
    on_the_profile_of(&app, cx, Pk::new(42)).await;
}

#[gpui_kit::test]
async fn the_people_on_a_photo_show_on_its_button_or_a_press_stay_shown_across_steps_and_open_a_profile(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    opened(&app, cx, 1).await;
    media_says(&app, cx, "Photo, 1 of 3: The first invented photo").await;
    let pressed = |app: &App, cx: &mut TestAppContext| {
        app.in_window(cx, |window, _| window.find("post-tags").checked())
    };
    assert_eq!(app.label_of(cx, "post-tags"), "People in this photo");
    assert_eq!(pressed(&app, cx), Some(false));
    assert!(!there(&app, cx, ("post-tag", 0usize)), "hidden until asked");

    app.click(cx, "post-tags");
    until_shown(&app, cx, ("post-tag", 1usize)).await;
    assert_eq!(pressed(&app, cx), Some(true));
    assert_eq!(
        label_at(&app, cx, "post-tag", 0),
        "Open the profile of @tagged_one, tagged in this photo"
    );
    assert_eq!(
        label_at(&app, cx, "post-tag", 1),
        "Open the profile of @tagged_two, tagged in this photo"
    );
    // Each stays inside the photo, the one placed in its corner too.
    app.in_window(cx, |window, _| {
        let media = window.find("post-media").bounds();
        for at in 0..2usize {
            let pill = window.find(("post-tag", at)).bounds();
            assert!(pill.origin.x >= media.origin.x, "{at}");
            assert!(pill.origin.y >= media.origin.y, "{at}");
            assert!(
                pill.origin.x + pill.size.width <= media.origin.x + media.size.width,
                "{at}"
            );
            assert!(
                pill.origin.y + pill.size.height <= media.origin.y + media.size.height,
                "{at}"
            );
        }
    });

    app.click(cx, "post-tags");
    until_gone(&app, cx, ("post-tag", 0usize)).await;
    app.click(cx, "post-media");
    until_shown(&app, cx, ("post-tag", 0usize)).await;
    assert_eq!(pressed(&app, cx), Some(true));

    // A video's people have no place on it: no way to show them.
    app.click(cx, "post-next");
    media_says(&app, cx, "Video, 2 of 3").await;
    assert!(!there(&app, cx, "post-tags"));
    assert!(!there(&app, cx, ("post-tag", 0usize)));

    // The choice stays with the next photo.
    app.click(cx, "post-next");
    media_says(&app, cx, "Photo, 3 of 3: The last invented photo").await;
    until_shown(&app, cx, ("post-tag", 0usize)).await;
    assert_eq!(
        label_at(&app, cx, "post-tag", 0),
        "Open the profile of @commenter_1, tagged in this photo"
    );
    app.in_window(cx, |window, cx| window.click(("post-tag", 0usize), cx));
    on_the_profile_of(&app, cx, commenter(1)).await;
    assert!(!there(&app, cx, "post-viewer"));
    app.click(cx, "band-back");
    on_the_profile_of(&app, cx, Pk::new(42)).await;
}

#[gpui_kit::test]
async fn each_persons_picture_is_asked_for_once_the_stacks_at_once_and_the_rest_as_the_list_opens(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let backend = me();
    let app = own_profile(cx, backend.clone()).await;
    let before = pictures_asked(&backend).len();
    let [partner, one, two, _, _] = PEOPLE.map(|(pk, ..)| pk);
    let (partner, one, two) = (partner.unwrap(), one.unwrap(), two.unwrap());

    opened(&app, cx, 1).await;
    let watched = backend.clone();
    app.until(cx, move |_, _| {
        let asked = pictures_asked(&watched);
        [one, commenter(0), replier(1)]
            .iter()
            .all(|pk| asked[before..].contains(pk))
    })
    .await;
    let at_open = pictures_asked(&backend)[before..].to_vec();
    assert!(at_open.contains(&partner), "{at_open:?}");
    assert!(!at_open.contains(&two), "the rest wait for the list");
    let mut once = at_open.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), at_open.len(), "each once: {at_open:?}");

    let known = before + at_open.len();
    app.click(cx, "post-people-toggle");
    let watched = backend.clone();
    app.until(cx, move |_, _| pictures_asked(&watched).len() > known)
        .await;
    until_listed(&app, cx, 2).await;
    // The commenter tagged on it was asked for with the comments, and the
    // one named by name alone has no picture to ask for.
    assert_eq!(pictures_asked(&backend)[known..], [two]);

    let known = pictures_asked(&backend).len();
    app.click(cx, "post-people-toggle");
    until_gone(&app, cx, "post-people").await;
    app.click(cx, "post-people-toggle");
    until_listed(&app, cx, 2).await;
    assert_eq!(pictures_asked(&backend).len(), known, "nothing again");
}
