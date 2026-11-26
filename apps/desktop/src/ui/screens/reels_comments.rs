//! The Reels comments side panel (`reels-comments-panel`, E.2 & E.3):
//! rendered beside the video in its own key context (`SnobComments`) with a
//! focus trap, keyboard scrolling (`Up`, `Down`, `PageUp`, `PageDown`, `Home`,
//! `End`), wheel scroll isolation (never stepping the reel behind it), more
//! pages as the person nears the end, and expandable first-page reply threads.
//!
//! **No text field**: snob never comments. Every user-authored string comes
//! already sanitized through `snob_core::model::printable`.

use gpui_kit::base::{Button, FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Div, Entity, FontWeight, KeyDownEvent, Role, ScrollEvent, Window, div, point,
    px,
};

use crate::backend::reels::CommentItem;
use crate::state::reels::{CommentsPanel, compact_count};
use crate::theme::tokens::shape;
use crate::ui::assets;
use crate::ui::look::{Look, color, sp};
use crate::ui::now;
use crate::ui::parts::{self, icon};
use crate::ui::screens::words;
use crate::ui::shell::ReelsPage;

/// Renders the comments panel beside the Reels column.
pub fn render(
    page_entity: &Entity<ReelsPage>,
    width: f32,
    height: f32,
    look: &Look,
    window: &mut Window,
    cx: &App,
) -> Option<AnyElement> {
    let page = page_entity.read(cx);
    if !page.state.comments.open {
        return None;
    }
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

    let body = body_content(page_entity, panel, current_now, look, window);

    let header = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_between()
        .gap(sp(8.))
        .px(sp(14.))
        .py(sp(10.))
        .border_b_1()
        .border_color(color(palette.line))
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
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .hover(move |s| s.bg(color(palette.frame)))
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .child(icon(assets::CLOSE, 14.).text_color(color(palette.text)))
                .on_click({
                    let page = page_entity.clone();
                    move |_, window, cx| {
                        page.update(cx, |page, cx| page.close_comments(window, cx));
                    }
                }),
        );

    let scroll_area = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_col()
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
                .px(sp(14.))
                .py(sp(10.))
                .pr(sp(18.))
                .flex()
                .flex_col()
                .gap(sp(12.))
                .child(body),
        )
        .child(parts::scrollbar(
            "reels-comments-scrollbar",
            &scroll,
            sp(4.),
            look,
        ));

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
            .border_color(color(palette.control_line))
            .rounded(px(shape::CARD_RADIUS))
            .overflow_hidden()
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
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(scroll_area)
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
        return div()
            .flex_none()
            .py(sp(24.))
            .text_size(sp(14.))
            .line_height(sp(20.))
            .text_color(color(palette.secondary))
            .child(label_node(
                "reels-comments-off",
                look.tr("reels-comments-off"),
            ));
    }
    if panel.failed && panel.comments.is_empty() {
        return div()
            .flex_none()
            .py(sp(24.))
            .text_size(sp(14.))
            .line_height(sp(20.))
            .text_color(color(palette.secondary))
            .child(label_node(
                "reels-comments-failed",
                look.tr("reels-comments-failed"),
            ));
    }
    if panel.comments.is_empty() {
        return div()
            .flex_none()
            .py(sp(24.))
            .text_size(sp(14.))
            .line_height(sp(20.))
            .text_color(color(palette.secondary))
            .child(label_node(
                "reels-comments-empty",
                look.tr("reels-comments-empty"),
            ));
    }

    let mut list = div().flex_none().flex().flex_col().gap(sp(12.));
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

    let mut row = div()
        .id(("reels-comment", idx))
        .test_support()
        .flex_none()
        .flex()
        .flex_col()
        .gap(sp(4.))
        .child(comment_body(comment, current_now, look));

    if comment.replies > 0 {
        let expanded = thread.is_some_and(|t| t.expanded);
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
        row = row.child(
            div().flex().items_center().child(
                Button::new(("reels-comment-replies", idx))
                    .aria_label(aria)
                    .aria_expanded(expanded)
                    .disabled(loading_this)
                    .min_h(px(shape::MIN_TARGET))
                    .px(sp(6.))
                    .rounded(px(shape::CONTROL_RADIUS))
                    .text_size(sp(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(palette.secondary))
                    .hover(move |s| s.bg(color(palette.frame)))
                    .focus_visible(parts::focus_ring(&palette))
                    .cursor_pointer()
                    .child(text)
                    .on_click({
                        let page = page_entity.clone();
                        move |_, window, cx| {
                            page.update(cx, |page, cx| page.toggle_replies(cid, window, cx));
                        }
                    }),
            ),
        );
    }

    if let Some(thread) = thread
        && thread.expanded
    {
        let mut replies_box = div()
            .pl(sp(14.))
            .border_l_2()
            .border_color(color(palette.line))
            .flex()
            .flex_col()
            .gap(sp(8.));
        for (r_idx, reply) in thread.replies.iter().enumerate() {
            replies_box = replies_box.child(
                div()
                    .id(("reels-reply", idx * 100 + r_idx))
                    .test_support()
                    .child(comment_body(reply, current_now, look)),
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
        row = row.child(replies_box);
    }

    row.into_any_element()
}

fn comment_body(comment: &CommentItem, current_now: snob_core::Epoch, look: &Look) -> Div {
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
    let likes = comment
        .likes
        .filter(|&n| n > 0)
        .map(|n| look.tr_count("reels-comment-likes", n, &[]));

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

    div()
        .flex()
        .flex_col()
        .gap(sp(2.))
        .child(meta)
        .child(
            div()
                .text_size(sp(13.))
                .line_height(sp(18.))
                .text_color(color(palette.text))
                .child(comment.text.clone()),
        )
        .when_some(likes, |col, likes_text| {
            col.child(
                div()
                    .text_size(sp(12.))
                    .line_height(sp(16.))
                    .text_color(color(palette.secondary))
                    .child(likes_text),
            )
        })
}
