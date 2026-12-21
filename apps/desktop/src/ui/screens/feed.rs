use std::sync::Arc;

use gpui_kit::base::{
    Align, Button, ElementExt as _, FocusTrapElement as _, ObservedElement, Placement,
    TestSupportExt as _,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, FocusHandle, FontWeight, MouseButton, ObjectFit, Role, ScrollDelta,
    ScrollHandle, Stateful, Window, div, img, point, px, svg,
};
use snob_core::Epoch;

use super::profile::{Segment, grouped, visible_band, windowed_segments};
use super::{handle, words};
use crate::backend::feed::{FeedPost, TrayEntry};
use crate::backend::{Account, TileKind};
use crate::state::home::{self as design};
use crate::state::stories::age;
use crate::theme::tokens::{Rgb, shape};
use crate::ui::assets;
use crate::ui::glow::{Fit, Key, Picture};
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, icon};
use crate::ui::shell::FeedPress;
use crate::ui::shell::{FeedDue, FeedMeasured, Load, Shell, unread_words};
use snob_engine::actions::writes::like::HeartState;

const STORY: f32 = 66.0;

const TRAY_ARROW: f32 = 32.0;

const TRAY_ARROW_INSET: f32 = 4.0;

const FEED_OVERSCAN_POSTS: usize = 3;

const INK: Rgb = Rgb(0xff, 0xff, 0xff);

fn feed_at_most(window: &Window, look: &Look) -> u32 {
    if window.scale_factor() * look.settings.text_scale() > 1.25 {
        1440
    } else {
        960
    }
}

fn estimate_card_height(post: &FeedPost, feed_width: f32, scale: f32) -> f32 {
    let shape = design::card_shape(post.size);
    let picture = feed_width / shape;
    let chrome = 36.0 * scale + 40.0 * scale + 2.0 * 10.0 * scale + 18.0 * scale + 1.0;
    let caption = match post
        .tile
        .caption
        .as_deref()
        .filter(|caption| !caption.is_empty())
    {
        Some(text) => {
            let chars_per_line = (feed_width / (7.5 * scale)).max(20.0);
            let name_len = post.owner.username.as_deref().map_or(8, str::len);
            let lines = ((text.len() + name_len + 1) as f32 / chars_per_line)
                .ceil()
                .clamp(1.0, 3.0);
            10.0 * scale + lines * 20.0 * scale
        }
        None => 0.0,
    };
    picture + chrome + caption
}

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

pub(super) fn column(
    shell: &mut Shell,
    stacked: bool,
    room: f32,
    rise: f32,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> ObservedElement<Stateful<Div>> {
    let (tray, feed, failed_more, reading_more, resting_until, presses, ended) = {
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
        column = column.child(stories(shell, entries, look, window, cx));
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
                .child(parts::ring(shape::RING, look, window)),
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
                    parts::small_button("home-feed-again", look.tr("try-again"), true, look)
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.feed_again(window, cx);
                        })),
                ),
        ),
        Load::Read(posts) if posts.is_empty() => column.child(
            parts::paragraph("home-feed-empty", look.tr("home-feed-empty"), look).text_left(),
        ),
        Load::Read(posts) => {
            let scale = look.settings.text_scale();
            let at_most = feed_at_most(window, look);
            let (measured, origin_at_zero_y, measured_width) =
                shell.home.read(cx).feed_band(stacked, scale);
            let fallback_width = (design::FEED_WIDTH * scale).min(room).max(1.0);
            let feed_width = if measured && measured_width > 0.0 {
                measured_width
            } else {
                fallback_width
            };
            let heights: Vec<f32> = {
                let home = shell.home.read(cx);
                posts
                    .iter()
                    .map(|post| {
                        home.post_height(&post.tile.code)
                            .unwrap_or_else(|| estimate_card_height(post, feed_width, scale))
                    })
                    .collect()
            };
            let gap = 22.0 * scale;
            let (vis_top, vis_bottom) =
                visible_band(&shell.scroll, measured, origin_at_zero_y, window);
            let focused = shell.home.read(cx).focused_post(posts, window);
            let segments = windowed_segments(
                &heights,
                gap,
                vis_top,
                vis_bottom,
                FEED_OVERSCAN_POSTS,
                focused,
            );
            let home_entity = shell.home.clone();
            let scroll = shell.scroll.clone();
            let mut list = div()
                .id("home-feed")
                .test_support()
                .role(Role::List)
                .aria_label(look.tr("home-feed"))
                .flex()
                .flex_col()
                .gap(sp(22.))
                .on_prepaint(move |bounds, window, cx| {
                    let origin = f32::from(bounds.origin.y) - rise - f32::from(scroll.offset().y);
                    let width = f32::from(bounds.size.width);
                    if home_entity
                        .read(cx)
                        .record_feed_bounds(stacked, scale, origin, width)
                    {
                        crate::ui::frames::ask(window);
                    }
                });
            for segment in segments {
                match segment {
                    Segment::Spacer(height) => {
                        list = list.child(div().w_full().h(px(height)).flex_none());
                    }
                    Segment::Range(range) => {
                        for at in range {
                            let post = &posts[at];
                            let focus = shell
                                .home
                                .update(cx, |home, cx| home.post_focus(&post.tile.code, cx));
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
                            };
                            let home_entity = shell.home.clone();
                            let code = post.tile.code.clone();
                            list = list.child(
                                card(
                                    shell, at, post, pressed, &focus, at_most, now, look, window,
                                    cx,
                                )
                                .on_prepaint(
                                    move |bounds, _, cx| {
                                        home_entity.read(cx).record_post_height(
                                            &code,
                                            f32::from(bounds.size.height),
                                        );
                                    },
                                ),
                            );
                        }
                    }
                }
            }
            column.child(
                div()
                    .w_full()
                    .max_w(sp(design::FEED_WIDTH))
                    .flex()
                    .flex_col()
                    .gap(sp(22.))
                    .child(list)
                    .children(further(
                        failed_more.is_some(),
                        ended,
                        reading_more,
                        resting_until,
                        now,
                        look,
                        window,
                        cx,
                    )),
            )
        }
    };
    column
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Previous,
    Next,
}

fn tray_arrow(scroll: &ScrollHandle, side: Side, look: &Look) -> impl IntoElement {
    let palette = look.palette;
    let (id, turn, edge) = match side {
        Side::Previous => ("home-tray-previous", std::f32::consts::FRAC_PI_2, true),
        Side::Next => ("home-tray-next", -std::f32::consts::FRAC_PI_2, false),
    };
    let label = look.tr(id);
    let scroll = scroll.clone();
    let top = (STORY + 4.0 - TRAY_ARROW) / 2.0;
    div()
        .absolute()
        .top(sp(top))
        .map(|place| {
            if edge {
                place.left(sp(TRAY_ARROW_INSET))
            } else {
                place.right(sp(TRAY_ARROW_INSET))
            }
        })
        .occlude()
        .child(
            Button::new(id)
                .tab_index(-1)
                .accessibility_label(label.clone())
                .tooltip(parts::tip(label))
                .size(sp(TRAY_ARROW))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(color(palette.panel))
                .border_1()
                .border_color(color(palette.line))
                .shadow_md()
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .relative()
                .child(Lively::tint(&palette, shape::HOVER_TINT).round())
                .child(
                    svg()
                        .path(assets::CHEVRON)
                        .size(sp(14.))
                        .flex_none()
                        .text_color(color(palette.text))
                        .with_transformation(gpui_kit::Transformation::rotate(gpui_kit::radians(
                            turn,
                        ))),
                )
                .on_click(move |_, window, _| {
                    let most = f32::from(scroll.max_offset().x);
                    let seen = f32::from(scroll.bounds().size.width);
                    let step = (seen * 0.8).max(1.0);
                    let offset = scroll.offset();
                    let by = if side == Side::Next { -step } else { step };
                    let at = (f32::from(offset.x) + by).clamp(-most, 0.0);
                    scroll.set_offset(point(px(at), offset.y));
                    window.refresh();
                }),
        )
}

fn stories(
    shell: &mut Shell,
    entries: &[TrayEntry],
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let palette = look.palette;
    let scale = look.settings.text_scale();
    let scroll = window
        .use_keyed_state("home-tray-scroll", cx, |_, _| ScrollHandle::new())
        .read(cx)
        .clone();
    let wheel = scroll.clone();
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
        .track_scroll(&scroll)
        .on_scroll(move |event, window, cx| {
            if let ScrollDelta::Lines(lines) = event.delta {
                let most = f32::from(wheel.max_offset().x);
                if most > 0.0 && lines.y != 0.0 {
                    let offset = wheel.offset();
                    let at = (f32::from(offset.x) + lines.y * 40.0).clamp(-most, 0.0);
                    if (at - f32::from(offset.x)).abs() > 0.5 {
                        wheel.set_offset(point(px(at), offset.y));
                        cx.stop_propagation();
                    }
                }
            }
            window.refresh();
        })
        .pb(sp(12.));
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
    let most = f32::from(scroll.max_offset().x);
    let at = -f32::from(scroll.offset().x);
    div()
        .w_full()
        .relative()
        .border_b_1()
        .border_color(color(palette.line))
        .child(row)
        .when(most > 0.5 && at > 0.5, |tray| {
            tray.child(tray_arrow(&scroll, Side::Previous, look))
        })
        .when(most > 0.5 && at < most - 0.5, |tray| {
            tray.child(tray_arrow(&scroll, Side::Next, look))
        })
}

struct Presses {
    hearts: std::collections::HashMap<String, HeartState>,
    bookmarks: std::collections::HashMap<String, HeartState>,
    reposts: std::collections::HashMap<String, HeartState>,
    paused: bool,
}

#[derive(Clone, Copy)]
struct Pressed {
    heart: HeartState,
    bookmark: HeartState,
    repost: HeartState,
    paused: bool,
}

#[allow(clippy::too_many_arguments)]
fn card(
    shell: &Shell,
    at: usize,
    post: &FeedPost,
    pressed: Pressed,
    focus: &FocusHandle,
    at_most: u32,
    now: Epoch,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> ObservedElement<Stateful<Div>> {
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
    let loaded = post
        .tile
        .thumb
        .as_deref()
        .and_then(|path| crate::ui::pictures::scaled(path, at_most, window, cx));
    let arrived = crate::ui::pictures::arriving(
        gpui_kit::SharedString::from(format!("home-post-arrives-{}", post.tile.code)),
        loaded.is_some(),
        look,
        window,
        cx,
    );
    let picture = match (&post.tile.thumb, loaded) {
        (Some(path), Some(image)) => shell
            .glow
            .under(
                div()
                    .w_full()
                    .aspect_ratio(shape)
                    .overflow_hidden()
                    .when(arrived < 1.0, |frame| {
                        frame.bg(color_at(palette.text, 0.06))
                    })
                    .child(
                        img(Arc::clone(&image))
                            .size_full()
                            .aspect_ratio(shape)
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(placeholder)
                            .id(("home-post-picture", at))
                            .test_support()
                            .when(arrived < 1.0, |picture| picture.opacity(arrived)),
                    ),
                Key::post(path, at),
                Picture::Drawn(image),
                Fit::Cover,
                1.0,
            )
            .into_any_element(),
        (Some(_), None) => div()
            .w_full()
            .aspect_ratio(shape)
            .overflow_hidden()
            .child(
                div()
                    .size_full()
                    .bg(color_at(palette.text, 0.06))
                    .id(("home-post-picture", at))
                    .test_support(),
            )
            .into_any_element(),
        (None, _) => placeholder(),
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
        .rounded(px(shape::MEDIA_RADIUS))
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
        &who,
        if liked {
            assets::HEART_FILLED
        } else {
            assets::HEART
        },
        if liked { palette.liked } else { palette.text },
        Some(liked),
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
        &who,
        if saved {
            assets::BOOKMARK_FILLED
        } else {
            assets::BOOKMARK
        },
        palette.text,
        None,
        !pressed.paused,
        look,
    )
    .aria_toggled(toggled(saved))
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.press_feed_post(FeedPress::Bookmark, code.clone(), window, cx);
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
        &who,
        assets::REPOST,
        if reposted {
            palette.accent
        } else {
            palette.text
        },
        None,
        !pressed.paused,
        look,
    )
    .aria_toggled(toggled(reposted))
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.press_feed_post(FeedPress::Repost, code.clone(), window, cx);
    }));
    let code = post.tile.code.clone();
    let open_here = shell
        .home
        .read(cx)
        .menu
        .as_ref()
        .is_some_and(|menu| menu.code == code);
    let more = action(
        ("home-post-more", at),
        look.tr("stories-options"),
        &who,
        assets::MORE,
        palette.text,
        None,
        true,
        look,
    )
    .aria_expanded(open_here)
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.toggle_feed_menu(code.clone(), window, cx);
    }));
    let more = if open_here {
        parts::drawn_at(&shell.home.read(cx).menu_drawn, true, more).into_any_element()
    } else {
        more.into_any_element()
    };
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
                .child(repost)
                .child(bookmark)
                .child(more)
                .children(likes.map(|likes| {
                    div()
                        .ml_auto()
                        .text_size(sp(13.))
                        .text_color(color(palette.secondary))
                        .child(parts::said(("home-post-likes", at), likes))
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

#[expect(
    clippy::too_many_arguments,
    reason = "a post action's id, words, account, drawing, ink, state, whether it may be pressed and the look"
)]
fn action(
    id: impl Into<gpui_kit::ElementId>,
    label: String,
    who: &str,
    drawing: &'static str,
    ink: Rgb,
    on: Option<bool>,
    enabled: bool,
    look: &Look,
) -> Button {
    let palette = look.palette;
    Button::new(id)
        .accessibility_label(
            look.tr_with("home-post-action", &[("action", &label), ("account", who)]),
        )
        .tooltip(parts::tip(label))
        .disabled(!enabled)
        .size(sp(40.))
        .min_w(px(shape::MIN_TARGET))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&palette))
        .relative()
        .when(enabled, |button| button.cursor_pointer())
        .when(enabled, |button| {
            let lively = Lively::tint(&palette, shape::HOVER_TINT).glyph(drawing, 22., color(ink));
            button.child(match on {
                Some(on) => lively.on(on),
                None => lively,
            })
        })
        .when(!enabled, |button| {
            button.child(icon(drawing, 22.).text_color(color(palette.disabled_text)))
        })
}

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
                    look.tr("more-posts-failed"),
                    look,
                ))
                .child(
                    parts::small_button("home-feed-more-again", look.tr("try-again"), true, look)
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
                "paused-reading-until",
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
                .aria_label(look.tr("reading-more-posts"))
                .w_full()
                .py(sp(12.))
                .flex()
                .justify_center()
                .child(parts::ring(shape::RING, look, window)),
        )
    })
}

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

pub fn menu(
    shell: &mut Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let (code, since, focus, drawn) = {
        let home = shell.home.read(cx);
        let Some(menu) = home.menu.as_ref() else {
            return Vec::new();
        };
        (
            menu.code.clone(),
            menu.since,
            menu.focus.clone(),
            home.menu_drawn.get(),
        )
    };
    let (at, paused, keeping) = {
        let home = shell.home.read(cx);
        let at = home
            .feed
            .read()
            .and_then(|posts| posts.iter().position(|post| post.tile.code == code))
            .unwrap_or_default();
        (
            at,
            home.paused(crate::ui::now::of(cx)),
            home.keeping.contains(&code),
        )
    };
    let opening = crate::ui::arrive::menu_since("home-post-menu", Some(since), look, window);
    let item = |id: (&'static str, usize), label: String, drawing: &'static str, enabled: bool| {
        parts::menu_row_of(id, label.clone(), drawing, enabled, look)
            .child(div().flex_1().min_w_0().child(label))
    };
    let items = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            item(
                ("home-post-save", at),
                look.tr(if paused {
                    "home-post-save-paused"
                } else {
                    "home-post-save"
                }),
                assets::DOWNLOAD,
                !keeping && !paused,
            )
            .on_click({
                let code = code.clone();
                cx.listener(move |shell, _, window, cx| {
                    shell.close_feed_menu(window, cx);
                    shell.keep_feed_post(code.clone(), window, cx);
                })
            }),
        )
        .child(
            item(
                ("home-post-copy-link", at),
                look.tr("post-copy-link"),
                assets::COPY,
                true,
            )
            .on_click({
                let code = code.clone();
                cx.listener(move |shell, _, window, cx| {
                    shell.close_feed_menu(window, cx);
                    shell.copy_feed_link(&code, cx);
                })
            }),
        )
        .child(parts::menu_separator(look))
        .child(
            item(
                ("home-post-open-on-instagram", at),
                look.tr("post-open-browser"),
                assets::NEW_WINDOW,
                true,
            )
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.close_feed_menu(window, cx);
                shell.open_feed_post_in_browser(&code, cx);
            })),
        );
    let menu = parts::menu("home-post-menu", look.tr("post-menu"), 240., look);
    let menu = parts::menu_arrows(
        menu,
        cx.listener(|shell, _: &crate::ui::MenuUp, window, cx| {
            shell.move_in_the_menu(false, window, cx);
        }),
        cx.listener(|shell, _: &crate::ui::MenuDown, window, cx| {
            shell.move_in_the_menu(true, window, cx);
        }),
    )
    .relative()
    .top(px(opening.off()))
    .when(opening.shown() < 1.0, |menu| menu.opacity(opening.shown()))
    .child(items.focus_trap("home-post-menu-items", &focus));
    let backdrop = parts::menu_backdrop("home-post-menu-backdrop")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _, window, cx| {
                shell.close_feed_menu(window, cx);
                cx.stop_propagation();
            }),
        )
        .into_any_element();
    vec![
        backdrop,
        parts::menu_beside(
            drawn,
            Placement::Bottom,
            Align::Start,
            8.,
            gpui_kit::base::POPUP_PRIORITY,
            menu,
        ),
    ]
}
