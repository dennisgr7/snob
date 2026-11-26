//! The Reels screen (E.2): one 9:16 video column fitted in whole physical
//! pixels, quiet caption and non-interactive progress bar, mute toggle in the
//! video's top-right corner, play/pause, like, comments and share controls
//! beside the video, previous and next buttons at the right edge, an optional
//! comments side panel (`reels_comments`), a share menu (`reels-share-menu`),
//! and dedicated states for loading, error, push-back, end-of-feed, and
//! missing ffmpeg.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::base::{
    Align, Button, FocusTrapElement as _, Placement, Positioner, TestSupportExt as _,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Bounds, Context, Entity, FocusHandle, FontWeight, KeyDownEvent, MouseButton,
    MouseDownEvent, ObjectFit, Pixels, Role, ScrollDelta, ScrollEvent, Toggled, TouchPhase,
    Transformation, Window, deferred, div, img, px, radians, relative, svg,
};

use super::reels_comments;
use crate::player::fit_column;
use crate::state::reels::{
    Phase as ReelsPhase, ReelStatus, ScrollPhase, Step, WheelDelta, compact_count, key_action,
};
use crate::theme::motion;
use crate::theme::tokens::{Rgb, shape};
use crate::ui::assets;
use crate::ui::frame::clock;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Kind, icon};
use crate::ui::shell::{Phase, ReelsPage, Shell, eased};

/// Priority for deferred floating share menu above overlays backdrop.
const SHARE_MENU_PRIORITY: usize = 10;

/// Dark surface color behind video frames and video overlays.
const VIDEO_SURFACE: Rgb = Rgb(0x14, 0x14, 0x18);
/// Pure white ink on dark video overlays.
const VIDEO_INK: Rgb = Rgb(0xff, 0xff, 0xff);
/// Subtle secondary ink on dark video overlays.
const VIDEO_SUBTLE: Rgb = Rgb(0xd8, 0xd8, 0xe0);

pub fn render(
    shell: &mut Shell,
    phase: Phase,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look::now(cx).clone();
    let palette = look.palette;
    let title_text = look.tr("reels-title");

    let Some(page_entity) = shell.reels.clone() else {
        return div()
            .id("reels-viewer")
            .test_support()
            .role(Role::Group)
            .aria_label(title_text.clone())
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(parts::title(&shell.title, title_text, &look))
            .into_any_element();
    };

    // Measure available stage area in whole even physical pixels.
    let scale = window.scale_factor();
    let vp = window.viewport_size();
    let panel_w = shell.panel_width(window, cx);
    let comments_open = {
        let page = page_entity.read(cx);
        page.state.comments.open && matches!(page.state.phase, ReelsPhase::Showing(_))
    };
    let comments_w = if comments_open {
        (panel_w * 0.42)
            .clamp(280.0, 360.0)
            .min((panel_w - 280.0).max(240.0))
    } else {
        0.0
    };
    // Reserve room for right-side action column + right-edge arrows + optional comments panel.
    let reserve_w = if comments_open {
        176.0 + comments_w + 16.0
    } else {
        176.0
    };
    let stage_w = (panel_w - reserve_w).max(160.0);
    // Reserve room for band (44) + compact title bar & vertical padding (scaled with text_scale).
    let chrome_h = 60.0 + 64.0 * look.settings.text_scale;
    let stage_h = (f32::from(vp.height) - chrome_h).max(200.0);
    let (_, _, col_w_phys, col_h_phys) = fit_column((
        (stage_w * scale).round().max(2.0) as u32,
        (stage_h * scale).round().max(2.0) as u32,
    ));
    page_entity.update(cx, |page, cx| {
        page.column_measured((col_w_phys, col_h_phys), window, cx);
    });
    let col_w = col_w_phys as f32 / scale;
    let col_h = col_h_phys as f32 / scale;

    let viewer_label = page_entity
        .read(cx)
        .current_announcement(cx)
        .unwrap_or_else(|| title_text.clone());

    let fixed_now = crate::ui::now::is_fixed(cx);
    let (
        focus,
        like_focus,
        comments_focus,
        share_focus,
        share_drawn,
        share_menu_focus,
        share_menu_since,
        screen_phase,
        muted,
        paused,
        can_prev,
        can_next,
        can_like,
        share_open,
        share_no_downloads,
        saving,
        progress,
        current,
        liked,
        like_count,
        comment_count,
        frame,
    ) = {
        let page = page_entity.read(cx);
        let current = page.state.current().cloned();
        let comment_count = if page.state.comments.reel == current.as_ref().map(|i| i.id) {
            page.state
                .comments
                .count
                .or_else(|| current.as_ref().and_then(|i| i.comment_count))
        } else {
            current.as_ref().and_then(|i| i.comment_count)
        };
        let liked = current
            .as_ref()
            .is_some_and(|item| page.state.is_liked(item.id));
        let like_count = current
            .as_ref()
            .and_then(|item| page.state.displayed_like_count(item));
        let frame = page
            .frame
            .clone()
            .filter(|_| page.frame_reel == page.state.current_id());
        let progress = if fixed_now {
            0.0
        } else {
            page.state.progress()
        };
        (
            page.focus.clone(),
            page.like_button.clone(),
            page.comments_button.clone(),
            page.share_button.clone(),
            Rc::clone(&page.share_drawn),
            page.share_menu_focus.clone(),
            page.share_menu_since,
            page.state.phase.clone(),
            page.state.muted,
            page.state.paused,
            page.state.can_previous(),
            page.state.can_next(),
            page.state.can_like(),
            page.state.share_open,
            page.state.share_no_downloads,
            page.state.saving,
            progress,
            current,
            liked,
            like_count,
            comment_count,
            frame,
        )
    };

    let comments_panel = if comments_open {
        reels_comments::render(&page_entity, comments_w, col_h, &look, window, cx)
    } else {
        None
    };

    let share_popup = if share_open {
        Some(share_menu(
            &page_entity,
            &share_drawn,
            &share_menu_focus,
            share_menu_since,
            share_no_downloads,
            saving,
            &look,
            window,
            cx,
        ))
    } else {
        None
    };

    let body: AnyElement = match screen_phase {
        ReelsPhase::NoFfmpeg { command } => no_ffmpeg(&command, &look, cx),
        ReelsPhase::Failed { .. } => feed_failed(&look, cx),
        ReelsPhase::PausedUntil(until) => paused_until(until, &look, cx),
        ReelsPhase::NoSession => no_session(&look),
        ReelsPhase::End => end_of_feed(&page_entity, &look),
        ReelsPhase::Checking | ReelsPhase::Loading => loading_stage(col_w, col_h, &look, window),
        ReelsPhase::Showing(reel_status) => {
            let show_edge_next = !matches!(reel_status, ReelStatus::Failed { .. });
            showing_stage(
                &page_entity,
                col_w,
                col_h,
                &reel_status,
                current.as_ref(),
                frame,
                muted,
                paused,
                liked,
                can_like,
                like_count,
                comment_count,
                comments_open,
                share_open,
                like_focus,
                comments_focus,
                share_focus,
                share_drawn,
                comments_panel,
                progress,
                can_prev,
                can_next,
                show_edge_next,
                &look,
                window,
                cx,
            )
        }
    };

    let title_focus = shell.title.clone();
    div()
        .id("reels-viewer")
        .test_support()
        .role(Role::Group)
        .aria_label(viewer_label)
        .key_context("SnobReels")
        .track_focus(&focus)
        .on_key_down({
            let page = page_entity.clone();
            move |event: &KeyDownEvent, window, cx| {
                // Bubble-phase handler on the viewer group: a focused Button inside
                // handles Space/Enter first and stops propagation; held auto-repeat
                // keys (`is_held`) move nothing; shortcuts with Ctrl/Cmd/Alt are
                // left to window bindings.
                let m = event.keystroke.modifiers;
                if m.control || m.platform || m.alt {
                    return;
                }
                if let Some(action) = key_action(&event.keystroke.key, event.is_held) {
                    let handled = page.update(cx, |page, cx| {
                        // Space only toggles play/pause when the viewer itself or the
                        // screen title holds focus; a focused Button handles Space alone.
                        if action == crate::state::reels::KeyAction::TogglePause
                            && !title_focus.is_focused(window)
                            && !page.focus.is_focused(window)
                        {
                            return false;
                        }
                        page.key(action, window, cx);
                        true
                    });
                    if handled {
                        cx.stop_propagation();
                    }
                } else if event.is_held && key_action(&event.keystroke.key, false).is_some() {
                    cx.stop_propagation();
                }
            }
        })
        .on_scroll({
            let page = page_entity.clone();
            move |event: &ScrollEvent, window, cx| {
                let phase = match event.touch_phase {
                    TouchPhase::Started => ScrollPhase::Started,
                    TouchPhase::Moved => ScrollPhase::Moved,
                    _ => ScrollPhase::Ended,
                };
                let delta = match event.delta {
                    ScrollDelta::Lines(p) => WheelDelta::Lines(-p.y),
                    ScrollDelta::Pixels(p) => WheelDelta::Pixels {
                        delta: -f32::from(p.y),
                        phase,
                    },
                };
                page.update(cx, |page, cx| page.wheel(delta, window, cx));
                cx.stop_propagation();
            }
        })
        .flex_1()
        .size_full()
        .flex()
        .flex_col()
        .px(sp(24.))
        .pt(sp(12.))
        .pb(sp(16.))
        .relative()
        .top(px(phase.rise))
        .opacity(phase.presence)
        .child(
            // Compact top title bar: always one H1 heading ("title").
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .pb(sp(10.))
                .child(
                    div()
                        .id("title")
                        .test_support()
                        .role(Role::Heading)
                        .aria_level(1)
                        .aria_label(title_text.clone())
                        .track_focus(&shell.title)
                        .font_weight(FontWeight::BOLD)
                        .text_size(sp(20.))
                        .line_height(sp(26.))
                        .text_color(color(palette.text))
                        .child(title_text),
                ),
        )
        .child(
            div()
                .flex_1()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .relative()
                .child(body),
        )
        .children(share_popup)
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn showing_stage(
    page_entity: &Entity<ReelsPage>,
    col_w: f32,
    col_h: f32,
    status: &ReelStatus,
    current: Option<&crate::backend::reels::ReelItem>,
    frame: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    muted: bool,
    paused: bool,
    liked: bool,
    can_like: bool,
    like_count: Option<u64>,
    comment_count: Option<u64>,
    comments_open: bool,
    share_open: bool,
    like_focus: FocusHandle,
    comments_focus: FocusHandle,
    share_focus: FocusHandle,
    share_drawn: Rc<Cell<Bounds<Pixels>>>,
    comments_panel: Option<AnyElement>,
    progress: f32,
    can_prev: bool,
    can_next: bool,
    show_edge_next: bool,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let is_ready = matches!(status, ReelStatus::Ready { .. });

    // The 9:16 video box.
    let mut video_box = div()
        .id("reels-video")
        .test_support()
        .w(px(col_w))
        .h(px(col_h))
        .rounded(px(shape::CARD_RADIUS))
        .bg(color(VIDEO_SURFACE))
        .overflow_hidden()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(color(palette.line));

    match status {
        ReelStatus::Loading => {
            video_box = video_box.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(sp(12.))
                    .child(parts::ring(28.0, look, window))
                    .child(
                        div()
                            .text_size(sp(14.))
                            .text_color(color(VIDEO_SUBTLE))
                            .child(label_node("reels-loading-label", look.tr("reels-loading"))),
                    ),
            );
        }
        ReelStatus::Failed { .. } => {
            video_box = video_box.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(sp(14.))
                    .px(sp(24.))
                    .child(icon(assets::ERROR, 24.0).text_color(color(VIDEO_INK)))
                    .child(
                        div()
                            .text_size(sp(15.))
                            .text_color(color(VIDEO_INK))
                            .text_center()
                            .child(label_node("reels-failed-text", look.tr("reels-failed"))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(sp(10.))
                            .child(
                                parts::button(
                                    "reels-retry",
                                    look.tr("reels-try-again"),
                                    Kind::Primary,
                                    true,
                                    look,
                                )
                                .on_click(cx.listener(
                                    |shell, _, window, cx| {
                                        shell.retry_reels(window, cx);
                                    },
                                )),
                            )
                            .when(can_next, |row| {
                                row.child(
                                    parts::button(
                                        "reels-next",
                                        look.tr("reels-next"),
                                        Kind::Secondary,
                                        true,
                                        look,
                                    )
                                    .on_click({
                                        let page = page_entity.clone();
                                        move |_, window, cx| {
                                            page.update(cx, |page, cx| {
                                                page.step(Step::Next, window, cx);
                                            });
                                        }
                                    }),
                                )
                            }),
                    ),
            );
        }
        ReelStatus::Ready { .. } => {
            if let Some(image) = frame {
                video_box = video_box.child(
                    img(image)
                        .size_full()
                        .rounded(px(shape::CARD_RADIUS))
                        .object_fit(ObjectFit::Contain)
                        .on_mouse_down(MouseButton::Left, {
                            let page = page_entity.clone();
                            move |event: &MouseDownEvent, window, cx| {
                                // Single click toggles pause; double-click does nothing (E.3).
                                if event.click_count == 1 {
                                    page.update(cx, |page, cx| page.toggle_pause(window, cx));
                                }
                            }
                        }),
                );
            } else {
                video_box = video_box.child(parts::ring(28.0, look, window));
            }

            // Big play glyph centered when paused.
            if paused {
                video_box = video_box.child(
                    div()
                        .id("reels-paused-glyph")
                        .test_support()
                        .absolute()
                        .size(px(64.))
                        .rounded_full()
                        .bg(color_at(VIDEO_SURFACE, 0.65))
                        .border_1()
                        .border_color(color_at(VIDEO_INK, 0.3))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path(assets::PLAY)
                                .size(px(28.))
                                .text_color(color(VIDEO_INK)),
                        ),
                );
            }
        }
    }

    // Mute button inside top-right corner of the video (E.2 & E.4).
    let mute_label = look.tr("reels-mute");
    let mute_icon = if muted { assets::MUTED } else { assets::SOUND };
    video_box = video_box.child(
        div().absolute().top(px(10.)).right(px(10.)).child(
            Button::new("reels-mute")
                .aria_label(mute_label.clone())
                .aria_toggled(if muted { Toggled::True } else { Toggled::False })
                .aria_keyshortcuts("m")
                .tooltip(parts::tip(mute_label))
                .size(px(36.))
                .rounded_full()
                .bg(color_at(VIDEO_SURFACE, 0.72))
                .border_1()
                .border_color(color_at(VIDEO_INK, 0.22))
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(color_at(VIDEO_SURFACE, 0.9)))
                .focus_visible(parts::focus_ring(&palette))
                .child(
                    svg()
                        .path(mute_icon)
                        .size(px(16.))
                        .text_color(color(VIDEO_INK)),
                )
                .on_click({
                    let page = page_entity.clone();
                    move |_, window, cx| {
                        page.update(cx, |page, cx| page.toggle_mute(window, cx));
                    }
                }),
        ),
    );

    // Bottom overlay: author (plain text, no link), 2-line caption, thin
    // non-interactive progress bar.
    if let Some(item) = current
        && !matches!(status, ReelStatus::Failed { .. })
    {
        let author_text = if item.author.is_empty() {
            String::new()
        } else {
            format!("@{}", item.author)
        };
        let caption = item
            .caption
            .as_deref()
            .map(|text| truncate_caption(text, 110));
        video_box = video_box.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .rounded_b(px(shape::CARD_RADIUS))
                .overflow_hidden()
                .flex()
                .flex_col()
                .bg(color_at(VIDEO_SURFACE, 0.62))
                .child(
                    div()
                        .px(px(12.))
                        .pt(px(10.))
                        .pb(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .when(!author_text.is_empty(), |box_div| {
                            box_div.child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(sp(14.))
                                    .line_height(sp(18.))
                                    .text_color(color(VIDEO_INK))
                                    .child(label_node("reels-author", author_text)),
                            )
                        })
                        .when_some(caption, |box_div, cap| {
                            box_div.child(
                                div()
                                    .text_size(sp(13.))
                                    .line_height(sp(17.))
                                    .max_h(sp(34.))
                                    .overflow_hidden()
                                    .text_color(color(VIDEO_SUBTLE))
                                    .child(label_node("reels-caption", cap)),
                            )
                        }),
                )
                .child(
                    // Thin non-interactive progress bar (no seeking).
                    div()
                        .id("reels-progress")
                        .w_full()
                        .h(px(3.))
                        .bg(color_at(VIDEO_INK, 0.22))
                        .child(
                            div()
                                .h_full()
                                .w(relative(progress.clamp(0.0, 1.0)))
                                .bg(color(VIDEO_INK)),
                        ),
                ),
        );
    }

    // Action column beside the video: play/pause, like, comments, share.
    let play_pause_label = if paused {
        look.tr("reels-play")
    } else {
        look.tr("reels-pause")
    };
    let play_pause_icon = if paused { assets::PLAY } else { assets::PAUSE };

    let like_label = if can_like {
        look.tr("reels-like")
    } else {
        look.tr("reels-like-paused")
    };
    let like_icon = if liked {
        assets::HEART_FILLED
    } else {
        assets::HEART
    };
    let like_ink = if !can_like {
        palette.disabled_text
    } else if liked {
        palette.error
    } else {
        palette.text
    };
    let like_btn = round_control_ink(
        "reels-like",
        like_label,
        like_icon,
        like_ink,
        false,
        can_like,
        Some("l"),
        look,
    )
    .track_focus(&like_focus)
    .aria_toggled(if liked { Toggled::True } else { Toggled::False })
    .on_click({
        let page = page_entity.clone();
        move |_, window, cx| {
            page.update(cx, |page, cx| page.toggle_like(window, cx));
        }
    });

    let comments_label = look.tr("reels-comments-button");
    let comments_btn = round_control(
        "reels-comments",
        comments_label,
        assets::COMMENT,
        false,
        current.is_some(),
        Some("c"),
        look,
    )
    .track_focus(&comments_focus)
    .aria_expanded(comments_open)
    .on_click({
        let page = page_entity.clone();
        move |_, window, cx| {
            page.update(cx, |page, cx| page.toggle_comments(window, cx));
        }
    });

    let share_label = look.tr("reels-share");
    let share_btn = round_control(
        "reels-share",
        share_label,
        assets::SHARE,
        false,
        current.is_some(),
        Some("s"),
        look,
    )
    .track_focus(&share_focus)
    .aria_expanded(share_open)
    .on_click({
        let page = page_entity.clone();
        move |_, window, cx| {
            page.update(cx, |page, cx| page.toggle_share(window, cx));
        }
    });

    let action_col = div()
        .w(px(52.))
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .justify_end()
        .h(px(col_h))
        .pb(px(8.))
        .gap(px(8.))
        .child(
            round_control(
                "reels-play-pause",
                play_pause_label,
                play_pause_icon,
                false,
                is_ready,
                Some("Space"),
                look,
            )
            .on_click({
                let page = page_entity.clone();
                move |_, window, cx| {
                    page.update(cx, |page, cx| page.toggle_pause(window, cx));
                }
            }),
        )
        .child(action_with_count(like_btn, like_count, look))
        .child(action_with_count(comments_btn, comment_count, look))
        .child(parts::drawn_at(&share_drawn, share_open, share_btn));

    // Previous / Next arrows at the right edge of the stage.
    let edge_nav = div()
        .absolute()
        .right(px(0.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.))
        .child(
            round_control(
                "reels-previous",
                look.tr("reels-previous"),
                assets::CHEVRON,
                true,
                can_prev,
                Some("k"),
                look,
            )
            .on_click({
                let page = page_entity.clone();
                move |_, window, cx| {
                    page.update(cx, |page, cx| page.step(Step::Previous, window, cx));
                }
            }),
        )
        .when(show_edge_next, |col| {
            col.child(
                round_control(
                    "reels-next",
                    look.tr("reels-next"),
                    assets::CHEVRON,
                    false,
                    can_next,
                    Some("j"),
                    look,
                )
                .on_click({
                    let page = page_entity.clone();
                    move |_, window, cx| {
                        page.update(cx, |page, cx| page.step(Step::Next, window, cx));
                    }
                }),
            )
        });

    div()
        .w_full()
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .relative()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .when(comments_open, |row| row.pr(px(52.)))
                .child(video_box)
                .child(action_col)
                .children(comments_panel),
        )
        .child(edge_nav)
        .into_any_element()
}

fn action_with_count(button: Button, count: Option<u64>, look: &Look) -> gpui_kit::Div {
    let palette = look.palette;
    div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px(2.))
        .child(button)
        .when_some(count, |col, n| {
            col.child(
                div()
                    .text_size(sp(12.))
                    .line_height(sp(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color(palette.secondary))
                    .child(compact_count(n)),
            )
        })
}

#[allow(clippy::too_many_arguments)]
fn share_menu(
    page_entity: &Entity<ReelsPage>,
    anchor: &Rc<Cell<Bounds<Pixels>>>,
    trap: &FocusHandle,
    since: Option<Instant>,
    no_downloads: bool,
    saving: bool,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let moved = look.moved(motion::ENTER, 1.0, 4.0);
    let came = since.map_or(1.0, |since| eased(since, moved.lasts, window));

    let menu_item = |id: &'static str, label: String, drawing: &'static str, enabled: bool| {
        let ink = if enabled {
            palette.text
        } else {
            palette.disabled_text
        };
        Button::new(id)
            .role(Role::MenuItem)
            .disabled(!enabled)
            .accessibility_label(label.clone())
            .w_full()
            .min_h(sp(40.))
            .px(sp(10.))
            .py(sp(6.))
            .gap(sp(10.))
            .justify_start()
            .rounded(px(shape::CONTROL_RADIUS))
            .text_size(sp(14.))
            .text_color(color(ink))
            .when(enabled, |btn| {
                btn.hover(move |style| style.bg(color(palette.frame)))
                    .cursor_pointer()
            })
            .focus_visible(parts::focus_ring(&palette))
            .child(icon(drawing, 16.).flex_none().text_color(color(ink)))
            .child(div().flex_1().min_w_0().child(label))
    };

    let mut items = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            menu_item(
                "reels-copy-link",
                look.tr("reels-copy-link"),
                assets::COPY,
                true,
            )
            .on_click({
                let page = page_entity.clone();
                move |_, window, cx| {
                    page.update(cx, |page, cx| page.copy_link(window, cx));
                }
            }),
        )
        .child(
            menu_item(
                "reels-download",
                look.tr("reels-download"),
                assets::DOWNLOAD,
                !saving,
            )
            .on_click({
                let page = page_entity.clone();
                move |_, window, cx| {
                    page.update(cx, |page, cx| page.save_to_downloads(window, cx));
                }
            }),
        );

    if no_downloads {
        items = items
            .child(parts::menu_separator(look))
            .child(
                div()
                    .px(sp(10.))
                    .py(sp(4.))
                    .text_size(sp(12.))
                    .line_height(sp(17.))
                    .text_color(color(palette.secondary))
                    .child(label_node(
                        "reels-no-downloads-text",
                        look.tr("reels-no-downloads"),
                    )),
            )
            .child(
                menu_item(
                    "reels-choose-folder",
                    look.tr("reels-choose-folder"),
                    assets::DOWNLOAD,
                    !saving,
                )
                .on_click({
                    let page = page_entity.clone();
                    move |_, window, cx| {
                        page.update(cx, |page, cx| page.choose_save_folder(window, cx));
                    }
                }),
            );
    }

    let avail = (f32::from(window.viewport_size().width) - f32::from(anchor.get().right()) - 16.0)
        .max(160.0);
    let menu = div()
        .id("reels-share-menu")
        .test_support()
        .role(Role::Menu)
        .aria_label(look.tr("reels-share-menu"))
        .key_context("SnobMenu")
        .on_action(cx.listener(|shell, _: &crate::ui::MenuUp, window, cx| {
            shell.move_in_the_menu(false, window, cx);
        }))
        .on_action(cx.listener(|shell, _: &crate::ui::MenuDown, window, cx| {
            shell.move_in_the_menu(true, window, cx);
        }))
        .occlude()
        .w(sp(220.))
        .max_w(px(avail))
        .p(sp(6.))
        .bg(color(palette.panel))
        .border_1()
        .border_color(color(palette.control_line))
        .rounded(px(shape::CARD_RADIUS))
        .shadow_lg()
        .relative()
        .top(px(moved.travels * (1.0 - came)))
        .opacity(came)
        .child(items.focus_trap("reels-share-items", trap));

    deferred(
        Positioner::side(anchor.get())
            .placement(Placement::Right)
            .align(Align::End)
            .offset(px(8.))
            .margin(px(8.))
            .child(menu),
    )
    .with_priority(SHARE_MENU_PRIORITY)
    .into_any_element()
}

fn round_control(
    id: &'static str,
    label: String,
    drawing: &'static str,
    flip_y: bool,
    enabled: bool,
    shortcut: Option<&'static str>,
    look: &Look,
) -> Button {
    let ink = if enabled {
        look.palette.text
    } else {
        look.palette.disabled_text
    };
    round_control_ink(id, label, drawing, ink, flip_y, enabled, shortcut, look)
}

#[allow(clippy::too_many_arguments)]
fn round_control_ink(
    id: &'static str,
    label: String,
    drawing: &'static str,
    ink: Rgb,
    flip_y: bool,
    enabled: bool,
    shortcut: Option<&'static str>,
    look: &Look,
) -> Button {
    let palette = look.palette;
    let bg = if enabled {
        palette.panel
    } else {
        palette.disabled_fill
    };
    let border = if enabled {
        palette.control_line
    } else {
        palette.line
    };
    let glyph = if flip_y {
        svg()
            .path(drawing)
            .size(px(16.0))
            .text_color(color(ink))
            .with_transformation(Transformation::rotate(radians(std::f32::consts::PI)))
    } else {
        icon(drawing, 16.0).text_color(color(ink))
    };
    let mut btn = Button::new(id)
        .disabled(!enabled)
        .aria_label(label.clone())
        .tooltip(parts::tip(label))
        .size(px(40.))
        .rounded_full()
        .bg(color(bg))
        .border_1()
        .border_color(color(border))
        .flex()
        .items_center()
        .justify_center()
        .focus_visible(parts::focus_ring(&palette))
        .child(glyph);
    if let Some(keys) = shortcut {
        btn = btn.aria_keyshortcuts(keys);
    }
    if enabled {
        let hover_bg = palette.frame;
        btn = btn.hover(move |s| s.bg(color(hover_bg)));
    }
    btn
}

fn loading_stage(col_w: f32, col_h: f32, look: &Look, window: &mut Window) -> AnyElement {
    let palette = look.palette;
    div()
        .id("reels-video")
        .test_support()
        .w(px(col_w))
        .h(px(col_h))
        .rounded(px(shape::CARD_RADIUS))
        .bg(color(VIDEO_SURFACE))
        .border_1()
        .border_color(color(palette.line))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(sp(12.))
        .child(parts::ring(28.0, look, window))
        .child(
            div()
                .text_size(sp(14.))
                .text_color(color(VIDEO_SUBTLE))
                .child(label_node("reels-loading-label", look.tr("reels-loading"))),
        )
        .into_any_element()
}

fn no_ffmpeg(command: &str, look: &Look, cx: &mut Context<Shell>) -> AnyElement {
    let palette = look.palette;
    let text = look.tr_with("reels-no-ffmpeg", &[("command", command)]);
    div()
        .max_w(sp(460.))
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(16.))
        .child(icon(assets::ERROR, 28.0).text_color(color(palette.secondary)))
        .child(
            div()
                .text_size(sp(15.))
                .line_height(sp(22.))
                .text_color(color(palette.secondary))
                .text_center()
                .child(label_node("reels-no-ffmpeg-text", text)),
        )
        .child(
            parts::button(
                "reels-look-again",
                look.tr("reels-look-again"),
                Kind::Primary,
                true,
                look,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.retry_reels(window, cx);
            })),
        )
        .into_any_element()
}

fn feed_failed(look: &Look, cx: &mut Context<Shell>) -> AnyElement {
    let palette = look.palette;
    div()
        .max_w(sp(420.))
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(16.))
        .child(icon(assets::ERROR, 28.0).text_color(color(palette.secondary)))
        .child(
            div()
                .text_size(sp(15.))
                .line_height(sp(22.))
                .text_color(color(palette.secondary))
                .text_center()
                .child(label_node(
                    "reels-feed-failed-text",
                    look.tr("reels-feed-failed"),
                )),
        )
        .child(
            parts::button(
                "reels-retry",
                look.tr("reels-try-again"),
                Kind::Primary,
                true,
                look,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.retry_reels(window, cx);
            })),
        )
        .into_any_element()
}

fn paused_until(
    until: Option<snob_core::Epoch>,
    look: &Look,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let text = match until {
        Some(at) => look.tr_with("reels-paused-until", &[("time", &clock(at))]),
        None => look.tr("reels-paused"),
    };
    div()
        .max_w(sp(420.))
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(16.))
        .child(icon(assets::PAUSED, 28.0).text_color(color(palette.secondary)))
        .child(
            div()
                .text_size(sp(15.))
                .line_height(sp(22.))
                .text_color(color(palette.secondary))
                .text_center()
                .child(label_node("reels-paused-text", text)),
        )
        .child(
            parts::button(
                "reels-retry",
                look.tr("reels-try-again"),
                Kind::Secondary,
                true,
                look,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.retry_reels(window, cx);
            })),
        )
        .into_any_element()
}

fn end_of_feed(page_entity: &Entity<ReelsPage>, look: &Look) -> AnyElement {
    let palette = look.palette;
    div()
        .max_w(sp(420.))
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(16.))
        .child(icon(assets::REELS, 28.0).text_color(color(palette.secondary)))
        .child(
            div()
                .text_size(sp(15.))
                .line_height(sp(22.))
                .text_color(color(palette.secondary))
                .text_center()
                .child(label_node("reels-end-text", look.tr("reels-end"))),
        )
        .child(
            parts::button(
                "reels-back-to-first",
                look.tr("reels-back-to-first"),
                Kind::Primary,
                true,
                look,
            )
            .on_click({
                let page = page_entity.clone();
                move |_, window, cx| {
                    page.update(cx, |page, cx| page.back_to_first(window, cx));
                }
            }),
        )
        .into_any_element()
}

fn no_session(look: &Look) -> AnyElement {
    let palette = look.palette;
    div()
        .max_w(sp(420.))
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(16.))
        .child(icon(assets::ERROR, 28.0).text_color(color(palette.secondary)))
        .child(
            div()
                .text_size(sp(15.))
                .line_height(sp(22.))
                .text_color(color(palette.secondary))
                .text_center()
                .child(label_node(
                    "reels-no-session-text",
                    look.tr("reels-no-session"),
                )),
        )
        .into_any_element()
}

/// Text node registered with test support and an accessible label so both
/// screen readers and harness/tests can read it by `id`.
fn label_node(
    id: &'static str,
    text: impl Into<String>,
) -> gpui_kit::base::ObservedElement<gpui_kit::Stateful<gpui_kit::Div>> {
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .child(parts::said(format!("{id}-said"), text))
}

/// Truncates a caption cleanly to at most `max_chars` characters on a single
/// line-clamped preview.
fn truncate_caption(text: &str, max_chars: usize) -> String {
    let single: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single.chars();
    let kept: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{kept}…")
    } else {
        kept
    }
}
