//! A comment as every list of them draws it, the Reels section's panel and
//! the post viewer's alike: its author in a circle, their small picture
//! once it came and their initial until then and where there is none, who
//! and when, its words, and under them its likes and the way to its
//! replies, which open under it. And what stands in for comments while
//! there are none to show.
//!
//! **Where the list offers it, an author is a way to their profile**: the
//! circle and the name are one control, a button a screen reader and Tab
//! know by the circle, which the name answers to under the pointer as
//! well. An author whose id the answer did not name stays a label.
//!
//! **No text field**: snob never comments. Every user-authored string comes
//! already sanitized through `snob_core::model::printable`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::base::{Button, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, FontWeight, Role, Window, div, img, px};
use snob_core::Pk;

use crate::backend::reels::CommentItem;
use crate::state::comments::ThreadState;
use crate::state::flow::Named;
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
    /// The way to a comment's author's profile, and to a reply's, under the
    /// comment's and the reply's.
    pub author: &'static str,
    pub reply_author: &'static str,
}

/// How a list draws its comments' authors.
#[derive(Default)]
pub(crate) struct Authors {
    /// Each author's small picture on disk, and how far it has come in.
    pub pictures: HashMap<Pk, (PathBuf, f32)>,
    /// What opens an author's profile: none where the list offers no way to
    /// one.
    pub open: Option<Rc<dyn Fn(Named, &mut Window, &mut App)>>,
}

impl Authors {
    fn picture(&self, comment: &CommentItem) -> Option<&(PathBuf, f32)> {
        self.pictures.get(&comment.author?)
    }
}

/// One comment of a list, the `idx`th: its replies shown under it when
/// `thread` is, and the way to them when it has some. `hides` when that way
/// closes them; `loading` while they are read. `on_replies` is its press.
/// Its authors are drawn as `authors` says.
#[allow(clippy::too_many_arguments)]
pub(crate) fn comment_row(
    ids: &Ids,
    idx: usize,
    comment: &CommentItem,
    thread: Option<&ThreadState>,
    hides: bool,
    loading: bool,
    on_replies: impl Fn(&mut Window, &mut App) + 'static,
    authors: &Authors,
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

    // The way to an author's profile, named by what `label` says of whom.
    let way = |id: ElementId, comment: &CommentItem, label: &dyn Fn(&str) -> String| {
        let who = Named {
            pk: comment.author?,
            username: comment.username.clone(),
        };
        let open = authors.open.clone()?;
        let label = label(who.username.as_deref().unwrap_or_default());
        Some(Way {
            id,
            label,
            who,
            open,
        })
    };
    let way_to_author = way((ids.author, idx).into(), comment, &|name| {
        look.tr_with(
            "comment-author-open",
            &[("username", name), ("number", &number)],
        )
    });
    let mut said = comment_body(comment, now, replies, way_to_author.as_ref(), look);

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
            let place = (r_idx + 1).to_string();
            let way = way(
                (ids.reply_author, idx * 100 + r_idx).into(),
                reply,
                &|name| {
                    look.tr_with(
                        "reply-author-open",
                        &[("username", name), ("reply", &place), ("number", &number)],
                    )
                },
            );
            let circle = author_drawn(
                reply.username.as_deref(),
                authors.picture(reply),
                REPLY_AUTHOR,
                look,
            );
            replies_box = replies_box.child(
                div()
                    .id((ids.reply, idx * 100 + r_idx))
                    .test_support()
                    .flex()
                    .items_start()
                    .gap(sp(8.))
                    .child(way_or_label(circle, REPLY_AUTHOR, way.as_ref(), look))
                    .child(comment_body(reply, now, None, way.as_ref(), look)),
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

    let circle = author_drawn(
        comment.username.as_deref(),
        authors.picture(comment),
        AUTHOR,
        look,
    );
    div()
        .id((ids.comment, idx))
        .test_support()
        .flex_none()
        .flex()
        .items_start()
        .gap(sp(10.))
        .child(way_or_label(circle, AUTHOR, way_to_author.as_ref(), look))
        .child(said)
        .into_any_element()
}

/// The way to an author's profile: under its id, named `label`.
pub(crate) struct Way {
    pub id: ElementId,
    pub label: String,
    pub who: Named,
    pub open: Rc<dyn Fn(Named, &mut Window, &mut App)>,
}

impl Way {
    /// What a press on it does.
    fn press(&self) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
        let (who, open) = (self.who.clone(), Rc::clone(&self.open));
        move |_, window, cx| open(who.clone(), window, cx)
    }
}

/// An author's circle, `size` across, as the way to their profile when
/// there is one, else as it is. **Its place is the circle's**: the button
/// reaches a pixel past it all round, so a reply's 22 is the 24 a target
/// takes at least, and the comment around it does not move.
pub(crate) fn way_or_label(circle: Div, size: f32, way: Option<&Way>, look: &Look) -> AnyElement {
    let Some(way) = way else {
        return circle.into_any_element();
    };
    let palette = look.palette;
    div()
        .relative()
        .flex_none()
        .size(sp(size))
        .child(
            Button::new(way.id.clone())
                .accessibility_label(way.label.clone())
                .absolute()
                .top(px(-1.))
                .left(px(-1.))
                .right(px(-1.))
                .bottom(px(-1.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .child(circle)
                // Over the picture, so it shows on one as well.
                .child(Lively::tint(&palette, 0.1).round())
                .on_click(way.press()),
        )
        .into_any_element()
}

/// An author's name, `@name`, as the way to their profile answers to it
/// under the pointer: underlined there. Not a control of its own: the
/// circle beside it is, for Tab and a screen reader.
pub(crate) fn name_of(name: Div, way: Option<&Way>) -> AnyElement {
    match way {
        // Under the comment's own id or the reply's, which tells it apart.
        Some(way) => name
            .id("author-name")
            .cursor_pointer()
            .hover(|style| style.underline())
            .on_click(way.press())
            .into_any_element(),
        None => name.into_any_element(),
    }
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
    author_drawn(username, None, size, look)
}

/// The circle with the author's small picture, on disk, coming in over the
/// initial as far as `shown`: the initial stays under it, and is all there
/// is where the picture never came or is no picture.
pub(crate) fn author_drawn(
    username: Option<&str>,
    picture: Option<&(PathBuf, f32)>,
    size: f32,
    look: &Look,
) -> Div {
    let palette = look.palette;
    let initial = username
        .and_then(|name| name.chars().find(|c| c.is_alphanumeric()))
        .map_or_else(|| "?".to_string(), |c| c.to_uppercase().collect());
    div()
        .size(sp(size))
        .flex_none()
        .relative()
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
        .when_some(picture.cloned(), |circle, (picture, shown)| {
            circle.child(
                img(picture)
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded_full()
                    .object_fit(gpui_kit::ObjectFit::Cover)
                    .opacity(shown.clamp(0.0, 1.0))
                    .with_fallback(|| div().into_any_element()),
            )
        })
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
/// and `replies`, the way to what was answered. Its author's name answers
/// to `way` under the pointer.
fn comment_body(
    comment: &CommentItem,
    now: snob_core::Epoch,
    replies: Option<Button>,
    way: Option<&Way>,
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
        let name = div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(sp(13.))
            .line_height(sp(18.))
            .text_color(color(palette.text))
            .child(author);
        meta = meta.child(name_of(name, way));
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
