//! The Reels comments side panel (`reels-comments-panel`, E.2 & E.3):
//! rendered beside the video in its own key context (`SnobComments`) with a
//! focus trap, keyboard scrolling (`Up`, `Down`, `PageUp`, `PageDown`, `Home`,
//! `End`), wheel scroll isolation (never stepping the reel behind it), more
//! pages as the person nears the end, and expandable first-page reply threads.
//!
//! Its title stays over the list, which shows through it (`scroll::Stays`).
//! The list starts with the reel's own words, whole, since the video shows
//! two lines of them; each comment is then drawn as every list of them
//! draws one (`screens::comments`), as are the keys that scroll it and when
//! the next page is read (`state::comments`). Its authors are labels drawn
//! by their initials: the panel offers no way to a profile and fetches no
//! picture.
//!
//! **No text field**: snob never comments.

use std::time::Instant;

use gpui_kit::base::{Button, FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Div, Entity, FontWeight, KeyDownEvent, Role, ScrollEvent, Window, div, point,
    px,
};

use super::comments;
use crate::state::comments::{scrolled_by, scrolled_to};
use crate::state::reels::{CommentsPanel, compact_count};
use crate::theme::motion;
use crate::theme::tokens::shape;
use crate::ui::assets;
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, sp};
use crate::ui::now;
use crate::ui::parts;
use crate::ui::scroll;
use crate::ui::shell::{ReelsPage, eased};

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
    let body = body_content(page_entity, panel, current_now, look, window, cx);
    // The reel's own words, whole, before what was said of it.
    let about = page
        .state
        .current()
        .filter(|reel| panel.reel == Some(reel.id))
        .and_then(|reel| {
            let words = reel.caption.as_deref().filter(|words| !words.is_empty())?;
            Some(comments::said_by(&reel.author, words, look))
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
                    if let Some(by) = scrolled_by(event.keystroke.key.as_str(), seen) {
                        let most = f32::from(scroll_key.max_offset().y);
                        let cur = f32::from(scroll_key.offset().y);
                        let to = scrolled_to(cur, by, most);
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

/// What the panel registers its comments under.
const IDS: comments::Ids = comments::Ids {
    comment: "reels-comment",
    reply: "reels-reply",
    replies: "reels-comment-replies",
    author: "reels-comment-author",
    reply_author: "reels-reply-author",
};

fn body_content(
    page_entity: &Entity<ReelsPage>,
    panel: &CommentsPanel,
    current_now: snob_core::Epoch,
    look: &Look,
    window: &mut Window,
    cx: &App,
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
            .child(parts::ring(22.0, look, window, cx))
            .child(
                div()
                    .text_size(sp(13.))
                    .text_color(color(palette.secondary))
                    .child(comments::label_node(
                        "reels-comments-loading",
                        look.tr("reels-comments-loading"),
                    )),
            );
    }
    if panel.disabled {
        return comments::note(
            "reels-comments-off",
            assets::COMMENT,
            look.tr("reels-comments-off"),
            look,
        );
    }
    if panel.failed && panel.comments.is_empty() {
        return comments::note(
            "reels-comments-failed",
            assets::ERROR,
            look.tr("reels-comments-failed"),
            look,
        );
    }
    if panel.comments.is_empty() {
        return comments::note(
            "reels-comments-empty",
            assets::COMMENT,
            look.tr("reels-comments-empty"),
            look,
        );
    }

    // An author is a label here, drawn by their initial: leaving the feed
    // for a profile is not offered from its panel.
    let authors = comments::Authors::default();
    let mut list = div().flex_none().flex().flex_col().gap(sp(16.));
    for (idx, comment) in panel.comments.iter().enumerate() {
        let thread = panel.threads.get(&comment.id);
        let cid = comment.id;
        let page = page_entity.clone();
        list = list.child(comments::comment_row(
            &IDS,
            idx,
            comment,
            thread,
            thread.is_some_and(|thread| thread.expanded),
            panel.loading_replies == Some(comment.id),
            move |window, cx| page.update(cx, |page, cx| page.toggle_replies(cid, window, cx)),
            &authors,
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
                .child(parts::ring(18.0, look, window, cx)),
        );
    }
    list
}
