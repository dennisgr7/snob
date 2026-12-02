//! The Reels comments side panel (`reels-comments-panel`, E.2 & E.3):
//! rendered beside the video in its own key context (`SnobComments`) with a
//! focus trap, keyboard scrolling (`Up`, `Down`, `PageUp`, `PageDown`, `Home`,
//! `End`), wheel scroll isolation (never stepping the reel behind it), more
//! pages as the person nears the end, and expandable first-page reply threads.
//!
//! Its title stays over the list, which shows through it (`scroll::Stays`).
//! The list starts with the reel's own words, whole, since the video shows
//! two lines of them; each comment then has its author's initial in a
//! circle (**no picture**: a comment brings none), its words, and under
//! them its likes and the way to its replies.
//!
//! **No text field**: snob never comments. Every user-authored string comes
//! already sanitized through `snob_core::model::printable`.

use std::time::Instant;

use gpui_kit::base::{Button, FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Div, Entity, FontWeight, KeyDownEvent, Role, ScrollEvent, Window, div, point,
    px,
};

use crate::backend::reels::CommentItem;
use crate::state::reels::{CommentsPanel, compact_count};
use crate::theme::motion;
use crate::theme::tokens::shape;
use crate::ui::assets;
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::now;
use crate::ui::parts::{self, icon};
use crate::ui::screens::words;
use crate::ui::scroll;
use crate::ui::shell::{ReelsPage, eased};

/// The circle a comment's author is known by, and a reply's.
const AUTHOR: f32 = 30.0;
const REPLY_AUTHOR: f32 = 22.0;

/// Renders the comments panel beside the Reels column.
pub fn render(
    page_entity: &Entity<ReelsPage>,
    width: f32,
    height: f32,
    look: &Look,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    if !page_entity.read(cx).state.comments.open {
        return None;
    }
    // Kept for as long as the panel is drawn: when it came, and how tall
    // its title is.
    let came = *window
        .use_keyed_state("reels-comments-came", cx, |_, _| Instant::now())
        .read(cx);
    let stays = scroll::stays("reels-comments-heading", window, cx);
    let covered = stays.tall(sp(52.).to_pixels(window.rem_size()));
    let moved = look.moved(motion::ENTER, 14.0, 1.0);
    let here = eased(came, moved.lasts, window);

    let page = page_entity.read(cx);
    let palette = look.palette;
    let panel = &page.state.comments;
    let trap = page.comments_focus.clone();
    let close_focus = page.comments_close.clone();
    let scroll = page.comments_scroll.clone();
    let scroll_key = page.comments_scroll.clone();
    let current_now = now::of(cx);

    let title = match panel.count {
        Some(count) => look.tr_with("reels-comments", &[("count", &compact_count(count))]),
        None => look.tr("reels-comments-button"),
    };

    let listed = !panel.comments.is_empty() && !panel.disabled;
    let body = body_content(page_entity, panel, current_now, look, window);
    // The reel's own words, whole, before what was said of it.
    let about = page
        .state
        .current()
        .filter(|reel| panel.reel == Some(reel.id))
        .and_then(|reel| {
            let words = reel.caption.as_deref().filter(|words| !words.is_empty())?;
            Some(said_by(&reel.author, words, look))
        });

    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(sp(8.))
        .pl(sp(16.))
        .pr(sp(10.))
        .py(sp(10.))
        .child(
            div()
                .id("reels-comments-title")
                .test_support()
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(title.clone())
                .font_weight(FontWeight::BOLD)
                .text_size(sp(15.))
                .line_height(sp(20.))
                .text_color(color(palette.text))
                .truncate()
                .child(title.clone()),
        )
        .child(
            Button::new("reels-comments-close")
                .track_focus(&close_focus)
                .aria_label(look.tr("reels-comments-close"))
                .tooltip(parts::tip(look.tr("reels-comments-close")))
                .size(px(32.))
                .flex_none()
                .rounded_full()
                .relative()
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .child(Lively::tint(&palette, 0.08).round().glyph(
                    assets::CLOSE,
                    14.,
                    color(palette.text),
                ))
                .on_click({
                    let page = page_entity.clone();
                    move |_, window, cx| {
                        page.update(cx, |page, cx| page.close_comments(window, cx));
                    }
                }),
        );

    let scroll_area = div()
        .relative()
        .size_full()
        .flex()
        .flex_col()
        .tab_group()
        .child(
            div()
                .id("reels-comments-scroll")
                .test_support()
                .role(Role::Group)
                .aria_label(look.tr("reels-comments-list"))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .pl(sp(16.))
                .pr(sp(18.))
                // Under the title that stays over the list.
                .pt(covered + sp(4.).to_pixels(window.rem_size()))
                .pb(sp(16.))
                .flex()
                .flex_col()
                .gap(sp(14.))
                .children(about.map(|about| {
                    about.pb(sp(14.)).when(listed, |about| {
                        about.border_b_1().border_color(color(palette.line))
                    })
                }))
                // What stands in for the comments is in the middle of the
                // room the list has.
                .when(!listed, |list| list.child(div().flex_1()))
                .child(body)
                .when(!listed, |list| list.child(div().flex_1())),
        )
        .children(stays.edges(&scroll, look))
        .child(
            div()
                .absolute()
                .top(covered)
                .bottom_0()
                .left_0()
                .right_0()
                .child(parts::scrollbar(
                    "reels-comments-scrollbar",
                    &stays.under(&scroll),
                    sp(4.),
                    look,
                )),
        );

    Some(
        div()
            .id("reels-comments-panel")
            .test_support()
            .role(Role::Dialog)
            .aria_label(title)
            .key_context("SnobComments")
            .w(px(width))
            .h(px(height))
            .flex_none()
            .flex()
            .flex_col()
            .bg(color(palette.panel))
            .border_1()
            .border_color(color(palette.line))
            .rounded(px(shape::CARD_RADIUS))
            .overflow_hidden()
            // It comes in from the side of the reel it is about.
            .relative()
            .left(px(-moved.travels * (1.0 - here)))
            .opacity(here)
            .on_scroll({
                let page = page_entity.clone();
                move |_: &ScrollEvent, window, cx| {
                    // Keep wheel scrolling inside comments; never step the reel.
                    page.update(cx, |page, cx| page.comments_check_more(window, cx));
                    cx.stop_propagation();
                }
            })
            .on_key_down({
                let page = page_entity.clone();
                move |event: &KeyDownEvent, window, cx| {
                    let m = event.keystroke.modifiers;
                    if m.control || m.platform || m.alt {
                        return;
                    }
                    let seen = f32::from(scroll_key.bounds().size.height).max(120.0);
                    let delta = match event.keystroke.key.as_str() {
                        "down" => Some(-48.0),
                        "up" => Some(48.0),
                        "pagedown" => Some(-seen),
                        "pageup" => Some(seen),
                        "home" => Some(f32::MAX),
                        "end" => Some(f32::MIN),
                        _ => None,
                    };
                    if let Some(by) = delta {
                        let most = f32::from(scroll_key.max_offset().y);
                        let cur = f32::from(scroll_key.offset().y);
                        let to = (cur + by).clamp(-most, 0.0);
                        scroll_key.set_offset(point(px(0.), px(to)));
                        window.refresh();
                        page.update(cx, |page, cx| page.comments_check_more(window, cx));
                        cx.stop_propagation();
                        return;
                    }
                    // Swallow reel navigation/action shortcuts while comments are focused
                    // (Escape bubbles to Snob -> Dismiss; Tab/Enter/Space reach focused buttons).
                    if crate::state::reels::key_action(&event.keystroke.key, false).is_some()
                        && !event.keystroke.key.eq_ignore_ascii_case("space")
                    {
                        cx.stop_propagation();
                    }
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(scroll_area)
                    .child(stays.over(header, look))
                    .focus_trap("reels-comments-items", &trap),
            )
            .into_any_element(),
    )
}

fn label_node(id: &'static str, text: impl Into<String>) -> AnyElement {
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text)
        .into_any_element()
}

/// What stands in for the comments while there are none to show: a
/// drawing in a quiet circle, and the words under it.
fn note(id: &'static str, drawing: &'static str, words: String, look: &Look) -> Div {
    let palette = look.palette;
    div()
        .flex_none()
        .py(sp(24.))
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(12.))
        .child(
            div()
                .size(sp(44.))
                .rounded_full()
                .bg(color_at(palette.text, 0.06))
                .flex()
                .items_center()
                .justify_center()
                .child(icon(drawing, 20.).text_color(color(palette.secondary))),
        )
        .child(
            div()
                .max_w(sp(240.))
                .text_center()
                .text_size(sp(14.))
                .line_height(sp(20.))
                .text_color(color(palette.secondary))
                .child(label_node(id, words)),
        )
}

fn body_content(
    page_entity: &Entity<ReelsPage>,
    panel: &CommentsPanel,
    current_now: snob_core::Epoch,
    look: &Look,
    window: &mut Window,
) -> Div {
    let palette = look.palette;
    if panel.loading && panel.comments.is_empty() {
        return div()
            .flex_none()
            .py(sp(24.))
            .flex()
            .flex_col()
            .items_center()
            .gap(sp(10.))
            .child(parts::ring(22.0, look, window))
            .child(
                div()
                    .text_size(sp(13.))
                    .text_color(color(palette.secondary))
                    .child(label_node(
                        "reels-comments-loading",
                        look.tr("reels-comments-loading"),
                    )),
            );
    }
    if panel.disabled {
        return note(
            "reels-comments-off",
            assets::COMMENT,
            look.tr("reels-comments-off"),
            look,
        );
    }
    if panel.failed && panel.comments.is_empty() {
        return note(
            "reels-comments-failed",
            assets::ERROR,
            look.tr("reels-comments-failed"),
            look,
        );
    }
    if panel.comments.is_empty() {
        return note(
            "reels-comments-empty",
            assets::COMMENT,
            look.tr("reels-comments-empty"),
            look,
        );
    }

    let mut list = div().flex_none().flex().flex_col().gap(sp(16.));
    for (idx, comment) in panel.comments.iter().enumerate() {
        list = list.child(comment_row(
            page_entity,
            idx,
            comment,
            panel,
            current_now,
            look,
        ));
    }
    if panel.loading_more {
        list = list.child(
            div()
                .flex_none()
                .py(sp(8.))
                .flex()
                .justify_center()
                .child(parts::ring(18.0, look, window)),
        );
    }
    list
}

fn comment_row(
    page_entity: &Entity<ReelsPage>,
    idx: usize,
    comment: &CommentItem,
    panel: &CommentsPanel,
    current_now: snob_core::Epoch,
    look: &Look,
) -> AnyElement {
    let palette = look.palette;
    let thread = panel.threads.get(&comment.id);
    let loading_this = panel.loading_replies == Some(comment.id);
    let cid = comment.id;
    let number = (idx + 1).to_string();
    let expanded = thread.is_some_and(|t| t.expanded);

    // Its replies open and close under its words, beside its likes.
    let replies = (comment.replies > 0).then(|| {
        let text = if expanded {
            look.tr("reels-replies-hide")
        } else {
            look.tr_count("reels-replies", comment.replies, &[])
        };
        let aria = if expanded {
            look.tr_with("reels-replies-hide-label", &[("number", &number)])
        } else {
            look.tr_count(
                "reels-replies-label",
                comment.replies,
                &[("number", &number)],
            )
        };
        Button::new(("reels-comment-replies", idx))
            .aria_label(aria)
            .aria_expanded(expanded)
            .disabled(loading_this)
            .relative()
            .min_h(px(shape::MIN_TARGET))
            .pl(sp(8.))
            .pr(sp(6.))
            .gap(sp(4.))
            .rounded_full()
            .text_size(sp(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(color(palette.secondary))
            .focus_visible(parts::focus_ring(&palette))
            .cursor_pointer()
            .when(!loading_this, |button| {
                button.child(Lively::tint(&palette, 0.07).round())
            })
            .child(text)
            .child(chevron(expanded, look))
            .on_click({
                let page = page_entity.clone();
                move |_, window, cx| {
                    page.update(cx, |page, cx| page.toggle_replies(cid, window, cx));
                }
            })
    });

    let mut said = comment_body(comment, current_now, replies, look);

    if let Some(thread) = thread
        && thread.expanded
    {
        let mut replies_box = div()
            .mt(sp(6.))
            .pl(sp(12.))
            .border_l_2()
            .border_color(color(palette.line))
            .flex()
            .flex_col()
            .gap(sp(12.));
        for (r_idx, reply) in thread.replies.iter().enumerate() {
            replies_box = replies_box.child(
                div()
                    .id(("reels-reply", idx * 100 + r_idx))
                    .test_support()
                    .flex()
                    .items_start()
                    .gap(sp(8.))
                    .child(author(reply.username.as_deref(), REPLY_AUTHOR, look))
                    .child(comment_body(reply, current_now, None, look)),
            );
        }
        if thread.more {
            replies_box = replies_box.child(
                div()
                    .text_size(sp(12.))
                    .text_color(color(palette.secondary))
                    .child(look.tr("reels-replies-more")),
            );
        }
        said = said.child(replies_box);
    }

    div()
        .id(("reels-comment", idx))
        .test_support()
        .flex_none()
        .flex()
        .items_start()
        .gap(sp(10.))
        .child(author(comment.username.as_deref(), AUTHOR, look))
        .child(said)
        .into_any_element()
}

/// The chevron of a comment's replies: down while they are closed, up
/// while they are open.
fn chevron(open: bool, look: &Look) -> gpui_kit::Svg {
    let drawn = icon(assets::CHEVRON, 12.).text_color(color(look.palette.secondary));
    if open {
        drawn.with_transformation(gpui_kit::Transformation::rotate(gpui_kit::radians(
            std::f32::consts::PI,
        )))
    } else {
        drawn
    }
}

/// The circle a comment's author is known by: the initial of the name, on
/// a quiet tint. Not named: the name is beside it.
fn author(username: Option<&str>, size: f32, look: &Look) -> Div {
    let palette = look.palette;
    let initial = username
        .and_then(|name| name.chars().find(|c| c.is_alphanumeric()))
        .map_or_else(|| "?".to_string(), |c| c.to_uppercase().collect());
    div()
        .size(sp(size))
        .flex_none()
        .rounded_full()
        .bg(color_at(palette.text, 0.08))
        .border_1()
        .border_color(color(palette.line))
        .flex()
        .items_center()
        .justify_center()
        .font_weight(FontWeight::BOLD)
        .text_size(sp(size * 0.42))
        .text_color(color(palette.secondary))
        .child(initial)
}

/// The reel's own words, with whose they are, as a comment is written.
fn said_by(username: &str, words: &str, look: &Look) -> Div {
    let palette = look.palette;
    div()
        .flex_none()
        .flex()
        .items_start()
        .gap(sp(10.))
        .child(author(Some(username), AUTHOR, look))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(sp(2.))
                .when(!username.is_empty(), |said| {
                    said.child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(sp(13.))
                            .line_height(sp(18.))
                            .text_color(color(palette.text))
                            .child(format!("@{username}")),
                    )
                })
                .child(
                    div()
                        .text_size(sp(13.))
                        .line_height(sp(19.))
                        .text_color(color(palette.text))
                        .child(words.to_string()),
                ),
        )
}

/// A comment's words: who and when, what was said, and under it its likes
/// and `replies`, the way to what was answered.
fn comment_body(
    comment: &CommentItem,
    current_now: snob_core::Epoch,
    replies: Option<Button>,
    look: &Look,
) -> Div {
    let palette = look.palette;
    let author = comment
        .username
        .as_deref()
        .filter(|u| !u.is_empty())
        .map(|u| format!("@{u}"))
        .unwrap_or_default();
    let when = comment
        .created_at
        .map(|at| words::moment_words(at, current_now, look));
    let likes = comment.likes.filter(|&n| n > 0).map(|n| {
        (
            compact_count(n),
            look.tr_count("reels-comment-likes", n, &[]),
        )
    });

    let mut meta = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(sp(6.))
        .gap_y(sp(2.));
    if !author.is_empty() {
        meta = meta.child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(sp(13.))
                .line_height(sp(18.))
                .text_color(color(palette.text))
                .child(author),
        );
    }
    if comment.is_verified {
        meta = meta.child(
            div()
                .px(sp(5.))
                .py(px(1.))
                .rounded_full()
                .border_1()
                .border_color(color(palette.verified))
                .text_size(sp(12.))
                .line_height(sp(14.))
                .text_color(color(palette.text))
                .child(look.tr("profile-verified")),
        );
    }
    if let Some(when) = when {
        meta = meta.child(
            div()
                .text_size(sp(12.))
                .line_height(sp(16.))
                .text_color(color(palette.secondary))
                .child(when),
        );
    }
    if comment.edited {
        meta = meta.child(
            div()
                .text_size(sp(12.))
                .line_height(sp(16.))
                .text_color(color(palette.secondary))
                .child(look.tr("reels-comment-edited")),
        );
    }

    let under = (likes.is_some() || replies.is_some()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(sp(10.))
            .min_h(sp(22.))
            .when_some(likes, |under, (count, said)| {
                // A heart and the count; a screen reader hears the words.
                under.child(
                    div()
                        .id("likes")
                        .role(Role::Label)
                        .aria_label(said)
                        .flex()
                        .items_center()
                        .gap(sp(4.))
                        .text_size(sp(12.))
                        .line_height(sp(16.))
                        .text_color(color(palette.secondary))
                        .child(icon(assets::HEART, 12.).text_color(color(palette.secondary)))
                        .child(count),
                )
            })
            .children(replies)
    });

    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(sp(2.))
        .child(meta)
        .child(
            div()
                .text_size(sp(13.))
                .line_height(sp(19.))
                .text_color(color(palette.text))
                .child(comment.text.clone()),
        )
        .children(under)
}
