//! A comment as every list of them draws it, the Reels section's panel and
//! the post viewer's alike: its author's initial in a circle (**no
//! picture**: a comment brings none), who and when, its words, and under
//! them its likes and the way to its replies, which open under it. And what
//! stands in for comments while there are none to show.
//!
//! **No text field**: snob never comments. Every user-authored string comes
//! already sanitized through `snob_core::model::printable`.

use gpui_kit::base::{Button, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, FontWeight, Role, Window, div, px};

use crate::backend::reels::CommentItem;
use crate::state::comments::ThreadState;
use crate::state::reels::compact_count;
use crate::theme::tokens::shape;
use crate::ui::assets;
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, icon};
use crate::ui::screens::words;

/// The circle a comment's author is known by, and a reply's.
pub(crate) const AUTHOR: f32 = 30.0;
const REPLY_AUTHOR: f32 = 22.0;

/// The ids a list registers its comments under, for a screen reader and a
/// test: each comment's and each reply's by its place, and the way to a
/// comment's replies.
pub(crate) struct Ids {
    pub comment: &'static str,
    /// Registered as the comment's place times a hundred and the reply's.
    pub reply: &'static str,
    pub replies: &'static str,
}

/// One comment of a list, the `idx`th: its replies shown under it when
/// `thread` is, and the way to them when it has some. `hides` when that way
/// closes them; `loading` while they are read. `on_replies` is its press.
#[allow(clippy::too_many_arguments)]
pub(crate) fn comment_row(
    ids: &Ids,
    idx: usize,
    comment: &CommentItem,
    thread: Option<&ThreadState>,
    hides: bool,
    loading: bool,
    on_replies: impl Fn(&mut Window, &mut App) + 'static,
    now: snob_core::Epoch,
    look: &Look,
) -> AnyElement {
    let palette = look.palette;
    let number = (idx + 1).to_string();

    // Its replies open and close under its words, beside its likes.
    let replies = (comment.replies > 0).then(|| {
        let text = if hides {
            look.tr("reels-replies-hide")
        } else {
            look.tr_count("reels-replies", comment.replies, &[])
        };
        let aria = if hides {
            look.tr_with("reels-replies-hide-label", &[("number", &number)])
        } else {
            look.tr_count(
                "reels-replies-label",
                comment.replies,
                &[("number", &number)],
            )
        };
        Button::new((ids.replies, idx))
            .aria_label(aria)
            .aria_expanded(hides)
            .disabled(loading)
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
            .when(!loading, |button| {
                button.child(Lively::tint(&palette, 0.07).round())
            })
            .child(text)
            .child(chevron(hides, look))
            .on_click(move |_, window, cx| on_replies(window, cx))
    });

    let mut said = comment_body(comment, now, replies, look);

    if let Some(thread) = thread.filter(|thread| thread.expanded) {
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
                    .id((ids.reply, idx * 100 + r_idx))
                    .test_support()
                    .flex()
                    .items_start()
                    .gap(sp(8.))
                    .child(author(reply.username.as_deref(), REPLY_AUTHOR, look))
                    .child(comment_body(reply, now, None, look)),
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
        .id((ids.comment, idx))
        .test_support()
        .flex_none()
        .flex()
        .items_start()
        .gap(sp(10.))
        .child(author(comment.username.as_deref(), AUTHOR, look))
        .child(said)
        .into_any_element()
}

/// Words a screen reader and a test find by `id`.
pub(crate) fn label_node(id: &'static str, text: impl Into<String>) -> AnyElement {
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
pub(crate) fn note(id: &'static str, drawing: &'static str, words: String, look: &Look) -> Div {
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
pub(crate) fn author(username: Option<&str>, size: f32, look: &Look) -> Div {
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

/// Something's own words, with whose they are, as a comment is written.
pub(crate) fn said_by(username: &str, words: &str, look: &Look) -> Div {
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
    now: snob_core::Epoch,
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
        .map(|at| words::moment_words(at, now, look));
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
