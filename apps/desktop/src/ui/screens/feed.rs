//! Home's left column: the row of stories of the accounts followed, those
//! not seen first with their ring, and the home feed under it, a card a
//! post with its author, how old it is, its picture, its heart, its
//! comments, its copy kept, its likes and its caption (`ui::shell::home`
//! keeps what it shows). **A press is the only thing that sends**: a story
//! opens the story viewer, a post or its comments the post viewer, a heart
//! its like, and the feed reads its next page as the person nears its end,
//! as a profile's posts do.

use gpui_kit::base::{Button, ObservedElement, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Div, FocusHandle, FontWeight, ObjectFit, Role, Stateful, Window, div, img, px,
};
use snob_core::Epoch;

use super::profile::grouped;
use super::{handle, words};
use crate::backend::feed::{FeedPost, TrayEntry};
use crate::backend::{Account, TileKind};
use crate::state::home::{self as design};
use crate::state::stories::age;
use crate::theme::tokens::{Rgb, shape};
use crate::ui::assets;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, icon};
use crate::ui::shell::FeedPress;
use crate::ui::shell::{FeedDue, FeedMeasured, Load, Shell, unread_words};
use snob_engine::actions::writes::like::HeartState;

/// A story's circle, its ring included, at the default text size.
const STORY: f32 = 66.0;

/// What is drawn over a picture: white whatever the theme, as the
/// profile's grid draws its counts.
const INK: Rgb = Rgb(0xff, 0xff, 0xff);

/// An account as the feed and the tray draw it: its picture as the read
/// gave it.
fn drawn(owner: &crate::state::flow::Named, picture: Option<&std::path::PathBuf>) -> Account {
    Account {
        named: owner.clone(),
        full_name: None,
        biography: None,
        picture: picture.cloned(),
        picture_kept_at: None,
        active: false,
    }
}

/// Home's left column: the tray when it has stories, and the feed.
pub(super) fn column(
    shell: &mut Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> ObservedElement<Stateful<Div>> {
    let (tray, feed, failed_more, reading_more, resting_until, presses, keeping, ended) = {
        let home = shell.home.read(cx);
        (
            home.tray.clone(),
            home.feed.clone(),
            home.further.failed.clone(),
            home.further.is_reading(),
            home.further.resting_until,
            Presses {
                hearts: home.hearts.clone(),
                bookmarks: home.bookmarks.clone(),
                reposts: home.reposts.clone(),
                paused: home.paused(crate::ui::now::of(cx)),
            },
            home.keeping.clone(),
            home.next.is_none(),
        )
    };
    let now = crate::ui::now::of(cx);
    let mut column = div()
        .id("home-feed-column")
        .test_support()
        .role(Role::Region)
        .aria_label(look.tr("home-feed-region"))
        .flex()
        .flex_col()
        .gap(sp(22.));
    if let Load::Read(entries) = &tray
        && !entries.is_empty()
    {
        column = column.child(stories(shell, entries, look, cx));
    }
    column = match &feed {
        Load::Reading => column.child(
            div()
                .id("home-feed-reading")
                .test_support()
                .role(Role::Status)
                .aria_label(look.tr("home-feed-reading"))
                .w_full()
                .py(sp(40.))
                .flex()
                .justify_center()
                .child(parts::ring(28., look, window)),
        ),
        Load::NotYet => column.child(
            parts::paragraph("home-feed-not-yet", look.tr("home-feed-not-yet"), look).text_left(),
        ),
        Load::Failed(why) => column.child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap(sp(12.))
                .child(
                    parts::paragraph("home-feed-failed", unread_words(why, look), look).text_left(),
                )
                .child(
                    parts::small_button("home-feed-again", look.tr("error-retry"), true, look)
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.feed_again(window, cx);
                        })),
                ),
        ),
        Load::Read(posts) if posts.is_empty() => column.child(
            parts::paragraph("home-feed-empty", look.tr("home-feed-empty"), look).text_left(),
        ),
        Load::Read(posts) => {
            let focus: Vec<FocusHandle> = shell.home.update(cx, |home, cx| {
                posts
                    .iter()
                    .map(|post| home.post_focus(&post.tile.code, cx))
                    .collect()
            });
            let mut list = div()
                .id("home-feed")
                .test_support()
                .role(Role::List)
                .aria_label(look.tr("home-feed"))
                .flex()
                .flex_col()
                .gap(sp(22.));
            for (at, (post, focus)) in posts.iter().zip(focus).enumerate() {
                let pressed = Pressed {
                    heart: presses
                        .hearts
                        .get(&post.tile.code)
                        .copied()
                        .unwrap_or_default(),
                    bookmark: presses
                        .bookmarks
                        .get(&post.tile.code)
                        .copied()
                        .unwrap_or_default(),
                    repost: presses
                        .reposts
                        .get(&post.tile.code)
                        .copied()
                        .unwrap_or_default(),
                    paused: presses.paused,
                    keeping: keeping.contains(&post.tile.code),
                };
                list = list.child(card(shell, at, post, pressed, &focus, now, look, cx));
            }
            column.child(list).children(further(
                failed_more.is_some(),
                ended,
                reading_more,
                resting_until,
                now,
                look,
                window,
                cx,
            ))
        }
    };
    column
}

/// The row of stories: each its circle, ringed while not seen, and its
/// name; it scrolls sideways when the stories are more than fit.
fn stories(
    shell: &mut Shell,
    entries: &[TrayEntry],
    look: &Look,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let palette = look.palette;
    let scale = look.settings.text_scale();
    let spots: Vec<_> = shell.home.update(cx, |home, cx| {
        entries
            .iter()
            .map(|entry| {
                (
                    home.story_focus(entry.owner.pk, cx),
                    home.story_drawn(entry.owner.pk),
                )
            })
            .collect()
    });
    let mut row = div()
        .id("home-tray")
        .test_support()
        .role(Role::List)
        .aria_label(look.tr("home-tray"))
        .w_full()
        .flex()
        .gap(sp(16.))
        .overflow_x_scroll()
        .pb(sp(12.))
        .border_b_1()
        .border_color(color(palette.line));
    for (at, (entry, (focus, at_drawn))) in entries.iter().zip(spots).enumerate() {
        let name = handle(&entry.owner);
        let label = if entry.seen {
            look.tr_with("home-story", &[("account", &name)])
        } else {
            look.tr_with("home-story-new", &[("account", &name)])
        };
        let account = drawn(&entry.owner, entry.picture.as_ref());
        let ring = div()
            .size(sp(STORY))
            .rounded_full()
            .p(sp(2.5))
            .bg(color(if entry.seen {
                palette.line
            } else {
                palette.accent
            }))
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .border(sp(3.))
                    .border_color(color(palette.panel))
                    .bg(color(palette.panel))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(parts::avatar(&account, (STORY - 11.0) * scale, look, 1.0)),
            );
        let pk = entry.owner.pk;
        row = row.child(
            Button::new(("home-story", at))
                .accessibility_label(label.clone())
                .tooltip(parts::tip(label))
                .track_focus(&focus)
                .flex_none()
                .w(sp(STORY + 4.))
                .flex()
                .flex_col()
                .items_center()
                .gap(sp(6.))
                .p(sp(2.))
                .rounded(px(shape::CONTROL_RADIUS))
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .child(parts::drawn_at(&at_drawn, false, ring))
                .child(
                    div()
                        .w_full()
                        .text_size(sp(12.))
                        .line_height(sp(16.))
                        .text_center()
                        .truncate()
                        .text_color(color(if entry.seen {
                            palette.secondary
                        } else {
                            palette.text
                        }))
                        .child(entry.owner.username.clone().unwrap_or_else(|| name.clone())),
                )
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.open_a_tray_story(pk, window, cx);
                })),
        );
    }
    row
}

/// The presses of every post of the feed, as Home keeps them.
struct Presses {
    hearts: std::collections::HashMap<String, HeartState>,
    bookmarks: std::collections::HashMap<String, HeartState>,
    reposts: std::collections::HashMap<String, HeartState>,
    paused: bool,
}

/// What a card's buttons show: its heart, its bookmark, its repost,
/// whether Instagram asked for a pause, and whether its copy is being kept.
#[derive(Clone, Copy)]
struct Pressed {
    heart: HeartState,
    bookmark: HeartState,
    repost: HeartState,
    paused: bool,
    keeping: bool,
}

/// One post of the feed.
#[allow(clippy::too_many_arguments)]
fn card(
    shell: &Shell,
    at: usize,
    post: &FeedPost,
    pressed: Pressed,
    focus: &FocusHandle,
    now: Epoch,
    look: &Look,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let palette = look.palette;
    let scale = look.settings.text_scale();
    let language = look.texts.language();
    let who = handle(&post.owner);
    let account = drawn(&post.owner, post.owner_picture.as_ref());
    let shown = parts::shown_of(shell.pictures_shown(), &account);
    let ago = post
        .tile
        .taken_at
        .map(|at| super::stories::age_words(age(now, at), look));

    let owner = post.owner.clone();
    let author = Button::new(("home-post-author", at))
        .accessibility_label(look.tr_with("home-post-author", &[("account", &who)]))
        .flex()
        .items_center()
        .gap(sp(10.))
        .min_w_0()
        .py(sp(2.))
        .pr(sp(6.))
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&palette))
        .cursor_pointer()
        .child(parts::avatar(&account, 32. * scale, look, shown))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(sp(14.))
                .text_color(color(palette.text))
                .child(post.owner.username.clone().unwrap_or_else(|| who.clone())),
        )
        .children(ago.clone().map(|ago| {
            div()
                .flex_none()
                .text_size(sp(13.))
                .text_color(color(palette.secondary))
                .child(format!("\u{b7} {ago}"))
        }))
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.open_a_feed_profile(owner.clone(), window, cx);
        }));

    let shape = design::card_shape(post.size);
    let placeholder = move || {
        div()
            .w_full()
            .aspect_ratio(shape)
            .bg(color_at(palette.text, 0.06))
            .into_any_element()
    };
    let picture = match &post.tile.thumb {
        Some(path) => img(path.clone())
            .w_full()
            .aspect_ratio(shape)
            .object_fit(ObjectFit::Cover)
            .with_fallback(placeholder)
            .into_any_element(),
        None => placeholder(),
    };
    let kind = match post.tile.kind {
        TileKind::Carousel(_) => Some(assets::CAROUSEL),
        TileKind::Video => Some(assets::VIDEO),
        TileKind::Reel => Some(assets::REELS),
        _ => None,
    };
    let open_label = {
        let open = look.tr_with("home-post-open", &[("account", &who)]);
        match post
            .tile
            .caption
            .as_deref()
            .filter(|caption| !caption.is_empty())
        {
            Some(caption) => format!("{open}. {caption}"),
            None => open,
        }
    };
    let code = post.tile.code.clone();
    let opens = Button::new(("home-post", at))
        .accessibility_label(open_label)
        .track_focus(focus)
        .w_full()
        .relative()
        .overflow_hidden()
        .rounded(px(8.))
        .focus_visible(parts::focus_ring(&palette))
        .cursor_pointer()
        .child(picture)
        .children(kind.map(|drawing| {
            div()
                .absolute()
                .top(sp(10.))
                .right(sp(10.))
                .child(icon(drawing, 18.).text_color(color(INK)))
        }))
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.open_a_feed_post(&code, window, cx);
        }));

    let toggled = |on: bool| {
        if on {
            gpui_kit::Toggled::True
        } else {
            gpui_kit::Toggled::False
        }
    };
    let liked = pressed.heart.shows();
    let code = post.tile.code.clone();
    let like_label = if pressed.paused {
        look.tr("reels-like-paused")
    } else {
        look.tr(if liked { "home-unlike" } else { "reels-like" })
    };
    let like = action(
        ("home-post-like", at),
        like_label,
        if liked {
            assets::HEART_FILLED
        } else {
            assets::HEART
        },
        if liked { palette.accent } else { palette.text },
        !pressed.paused,
        look,
    )
    .aria_toggled(toggled(liked))
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.press_feed_post(FeedPress::Heart, code.clone(), window, cx);
    }));
    let saved = pressed.bookmark.shows();
    let code = post.tile.code.clone();
    let bookmark_label = if pressed.paused {
        look.tr("home-save-paused")
    } else {
        look.tr(if saved {
            "home-post-unbookmark"
        } else {
            "home-post-bookmark"
        })
    };
    let bookmark = action(
        ("home-post-bookmark", at),
        bookmark_label,
        if saved {
            assets::BOOKMARK_FILLED
        } else {
            assets::BOOKMARK
        },
        palette.text,
        !pressed.paused,
        look,
    )
    .aria_toggled(toggled(saved))
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.press_feed_post(FeedPress::Bookmark, code.clone(), window, cx);
    }));
    let code = post.tile.code.clone();
    let comments = action(
        ("home-post-comments", at),
        look.tr("post-comments"),
        assets::COMMENT,
        palette.text,
        true,
        look,
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.open_a_feed_post(&code, window, cx);
    }));
    let reposted = pressed.repost.shows();
    let code = post.tile.code.clone();
    let repost_label = if pressed.paused {
        look.tr("home-repost-paused")
    } else {
        look.tr(if reposted {
            "home-post-unrepost"
        } else {
            "home-post-repost"
        })
    };
    let repost = action(
        ("home-post-repost", at),
        repost_label,
        assets::REPOST,
        if reposted {
            palette.accent
        } else {
            palette.text
        },
        !pressed.paused,
        look,
    )
    .aria_toggled(toggled(reposted))
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.press_feed_post(FeedPress::Repost, code.clone(), window, cx);
    }));
    let code = post.tile.code.clone();
    let save = action(
        ("home-post-save", at),
        look.tr("home-post-save"),
        assets::DOWNLOAD,
        palette.text,
        !pressed.keeping,
        look,
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.keep_feed_post(code.clone(), window, cx);
    }));
    let likes = if post.likes_hidden {
        Some(look.tr("post-likes-hidden"))
    } else {
        post.tile.likes.map(|count| {
            look.tr_count(
                "profile-likes",
                count,
                &[("count", &grouped(count, language))],
            )
        })
    };

    let mut article = div()
        .id(("home-feed-post", at))
        .test_support()
        .role(Role::ListItem)
        .aria_label(look.tr_with("home-post", &[("account", &who)]))
        .w_full()
        .flex()
        .flex_col()
        .gap(sp(10.))
        .pb(sp(18.))
        .border_b_1()
        .border_color(color(palette.line))
        .child(div().flex().items_center().child(author))
        .child(opens)
        .child(
            div()
                .flex()
                .items_center()
                .gap(sp(4.))
                .ml(sp(-8.))
                .child(like)
                .child(comments)
                .child(repost)
                .child(bookmark)
                .child(save)
                .children(likes.map(|likes| {
                    div()
                        .id(("home-post-likes", at))
                        .test_support()
                        .aria_label(likes.clone())
                        .ml_auto()
                        .text_size(sp(13.))
                        .text_color(color(palette.secondary))
                        .child(likes)
                })),
        );
    if let Some(caption) = post
        .tile
        .caption
        .as_deref()
        .filter(|caption| !caption.is_empty())
    {
        article = article.child(
            div()
                .id(("home-post-caption", at))
                .test_support()
                .flex()
                .flex_wrap()
                .gap_x(sp(5.))
                .text_size(sp(14.))
                .line_height(sp(20.))
                .text_color(color(palette.text))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(post.owner.username.clone().unwrap_or_else(|| who.clone())),
                )
                .child(div().line_clamp(3).child(caption.to_string())),
        );
    }
    article
}

/// A button of a post's row of actions: its drawing alone, named.
fn action(
    id: impl Into<gpui_kit::ElementId>,
    label: String,
    drawing: &'static str,
    ink: Rgb,
    enabled: bool,
    look: &Look,
) -> Button {
    let palette = look.palette;
    Button::new(id)
        .accessibility_label(label.clone())
        .tooltip(parts::tip(label))
        .disabled(!enabled)
        .size(sp(40.))
        .min_w(px(shape::MIN_TARGET))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&palette))
        .when(enabled, |button| {
            button
                .cursor_pointer()
                .hover(|style| style.bg(color_at(palette.text, 0.06)))
        })
        .child(icon(drawing, 22.).text_color(color(if enabled {
            ink
        } else {
            palette.disabled_text
        })))
}

/// What the feed says past its last post: its next page on its way, the
/// pause it rests for, that it was not read and its "Try again", or, with
/// no page after it to read, that this is all for now.
#[allow(clippy::too_many_arguments)]
fn further(
    failed: bool,
    ended: bool,
    reading: bool,
    resting_until: Option<Epoch>,
    now: Epoch,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if failed {
        return Some(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(sp(12.))
                .child(parts::paragraph(
                    "home-feed-more-failed",
                    look.tr("home-feed-more-failed"),
                    look,
                ))
                .child(
                    parts::small_button("home-feed-more-again", look.tr("error-retry"), true, look)
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.feed_again(window, cx);
                        })),
                ),
        );
    }
    if let Some(until) = resting_until {
        return Some(parts::paragraph(
            "home-feed-resting",
            look.tr_with(
                "home-feed-resting",
                &[("until", &words::until_words(until, now, look))],
            ),
            look,
        ));
    }
    if ended && !reading {
        return Some(
            div().w_full().py(sp(8.)).flex().justify_center().child(
                div()
                    .id("home-feed-end")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(look.tr("home-feed-end"))
                    .child(parts::paragraph(
                        "home-feed-end-words",
                        look.tr("home-feed-end"),
                        look,
                    )),
            ),
        );
    }
    reading.then(|| {
        div().w_full().child(
            div()
                .id("home-feed-more")
                .test_support()
                .role(Role::Status)
                .aria_label(look.tr("home-feed-reading-more"))
                .w_full()
                .py(sp(12.))
                .flex()
                .justify_center()
                .child(parts::ring(22., look, window)),
        )
    })
}

/// On a frame of Home with its feed: what the frame before measured of the
/// panel's scroll, for the feed to read its next page when it is due.
pub(super) fn read_on(
    shell: &mut Shell,
    settled: bool,
    stacked: bool,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let posts = match &shell.home.read(cx).feed {
        Load::Read(posts) => posts.len(),
        _ => return,
    };
    let scroll = shell.scroll.clone();
    let seen = f32::from(scroll.bounds().size.height);
    let sizes = (
        -f32::from(scroll.offset().y),
        seen + f32::from(scroll.max_offset().y),
        seen,
    );
    let measured = FeedMeasured {
        posts,
        window: window.viewport_size(),
        text_scale: look.settings.text_scale(),
        stacked,
    };
    let at_rest = shell.is_resting();
    shell.home.update(cx, |home, cx| {
        home.read_on_when_due(
            FeedDue {
                sizes,
                measured,
                settled,
                held_back: false,
                at_rest,
            },
            window,
            cx,
        );
    });
}

/// The question a repost asks before anything is sent: whose post, and
/// that the account's followers will see it. **Only a yes reposts**; focus
/// starts on "Cancel".
pub(crate) fn repost_question(
    shell: &mut Shell,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<gpui_kit::AnyElement> {
    use crate::ui::parts::Kind;
    use crate::ui::parts::dialog::{Dialog, paragraph};

    let home = shell.home.read(cx);
    let asking = home.repost_question.as_ref()?;
    let (focus, cancel) = (asking.focus.clone(), asking.cancel.clone());
    let title = look.tr_with("home-repost-title", &[("account", &handle(&asking.owner))]);
    let body = look.tr("home-repost-body");
    let answers = [
        parts::button(
            "home-repost-cancel",
            look.tr("cancel"),
            Kind::Secondary,
            true,
            look,
        )
        .track_focus(&cancel)
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.keep_from_reposting(window, cx);
        }))
        .into_any_element(),
        parts::button(
            "home-repost-confirm",
            look.tr("home-repost-confirm"),
            Kind::Primary,
            true,
            look,
        )
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.repost_the_post(window, cx);
        }))
        .into_any_element(),
    ];
    Some(
        Dialog::new("home-repost-question", title, &focus)
            .alert(body.clone())
            .drawing(assets::REPOST)
            .body([paragraph("home-repost-body", body, look).into_any_element()])
            .answers(answers)
            .close(
                None,
                cx.listener(|shell, _, window, cx| shell.keep_from_reposting(window, cx)),
            )
            .outside(cx.listener(|shell, _, window, cx| shell.keep_from_reposting(window, cx)))
            .render(look, window),
    )
}
