//! The Reels screen (E.2): one 9:16 video column fitted in whole physical
//! pixels, quiet caption and non-interactive progress bar, mute toggle in the
//! video's top-right corner, play/pause control beside the video, previous and
//! next buttons at the right edge, and dedicated states for loading, error,
//! push-back, end-of-feed, and missing ffmpeg.

use gpui_kit::base::{Button, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, ObjectFit, Role,
    ScrollDelta, ScrollEvent, Toggled, TouchPhase, Transformation, Window, div, img, px, radians,
    relative, svg,
};

use crate::player::fit_column;
use crate::state::reels::{
    Phase as ReelsPhase, ReelStatus, ScrollPhase, Step, WheelDelta, key_action,
};
use crate::theme::fonts::MONO;
use crate::theme::tokens::{Rgb, shape};
use crate::ui::assets;
use crate::ui::frame::clock;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Kind, icon};
use crate::ui::shell::{Phase, Shell};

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

    // Measure available stage area in whole even physical pixels.
    let scale = window.scale_factor();
    let vp = window.viewport_size();
    let panel_w = shell.panel_width(window, cx);
    // Reserve room for right-side action column + right-edge arrows + padding.
    let stage_w = (panel_w - 176.0).max(160.0);
    // Reserve room for band (44) + compact title bar & vertical padding (scaled with text_scale).
    let chrome_h = 60.0 + 64.0 * look.settings.text_scale;
    let stage_h = (f32::from(vp.height) - chrome_h).max(200.0);
    let (_, _, col_w_phys, col_h_phys) = fit_column((
        (stage_w * scale).round().max(2.0) as u32,
        (stage_h * scale).round().max(2.0) as u32,
    ));
    shell.reels_column_measured((col_w_phys, col_h_phys), window, cx);
    let col_w = col_w_phys as f32 / scale;
    let col_h = col_h_phys as f32 / scale;

    let viewer_label = shell
        .reels_current_announcement(cx)
        .unwrap_or_else(|| title_text.clone());

    let Some(page) = &shell.reels else {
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

    let focus = page.focus.clone();
    let screen_phase = page.state.phase.clone();
    let muted = page.state.muted;
    let paused = page.state.paused;
    let can_prev = page.state.can_previous();
    let can_next = page.state.can_next();
    let progress = if crate::ui::now::is_fixed(cx) {
        0.0
    } else {
        page.state.progress()
    };
    let current = page.state.current().cloned();
    let frame = page
        .frame
        .clone()
        .filter(|_| page.frame_reel == page.state.current_id());

    let body: AnyElement = match screen_phase {
        ReelsPhase::NoFfmpeg { command } => no_ffmpeg(&command, &look, cx),
        ReelsPhase::Failed { .. } => feed_failed(&look, cx),
        ReelsPhase::PausedUntil(until) => paused_until(until, &look, cx),
        ReelsPhase::NoSession => no_session(&look),
        ReelsPhase::End => end_of_feed(&look, cx),
        ReelsPhase::Checking | ReelsPhase::Loading => loading_stage(col_w, col_h, &look, window),
        ReelsPhase::Showing(reel_status) => {
            let show_edge_next = !matches!(reel_status, ReelStatus::Failed { .. });
            showing_stage(
                col_w,
                col_h,
                &reel_status,
                current.as_ref(),
                frame,
                muted,
                paused,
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

    div()
        .id("reels-viewer")
        .test_support()
        .role(Role::Group)
        .aria_label(viewer_label)
        .key_context("SnobReels")
        .track_focus(&focus)
        .on_key_down(cx.listener(|shell, event: &KeyDownEvent, window, cx| {
            // Bubble-phase handler on the viewer group: a focused Button inside
            // handles Space/Enter first and stops propagation; held auto-repeat
            // keys (`is_held`) move nothing; shortcuts with Ctrl/Cmd/Alt are
            // left to window bindings.
            let m = event.keystroke.modifiers;
            if m.control || m.platform || m.alt {
                return;
            }
            if let Some(action) = key_action(&event.keystroke.key, event.is_held) {
                // Space only toggles play/pause when the viewer itself or the
                // screen title holds focus; a focused Button handles Space alone.
                if action == crate::state::reels::KeyAction::TogglePause {
                    let viewer_or_title = shell.title.is_focused(window)
                        || shell
                            .reels
                            .as_ref()
                            .is_some_and(|p| p.focus.is_focused(window));
                    if !viewer_or_title {
                        return;
                    }
                }
                shell.reels_key(action, window, cx);
                cx.stop_propagation();
            } else if event.is_held && key_action(&event.keystroke.key, false).is_some() {
                cx.stop_propagation();
            }
        }))
        .on_scroll(cx.listener(|shell, event: &ScrollEvent, window, cx| {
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
            shell.reels_wheel(delta, window, cx);
            cx.stop_propagation();
        }))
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
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn showing_stage(
    col_w: f32,
    col_h: f32,
    status: &ReelStatus,
    current: Option<&crate::backend::reels::ReelItem>,
    frame: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    muted: bool,
    paused: bool,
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
                                    .on_click(cx.listener(
                                        |shell, _, window, cx| {
                                            shell.reels_step(Step::Next, window, cx);
                                        },
                                    )),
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
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|shell, event: &MouseDownEvent, window, cx| {
                                // Single click toggles pause; double-click does nothing (E.3).
                                if event.click_count == 1 {
                                    shell.reels_toggle_pause(window, cx);
                                }
                            }),
                        ),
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
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.reels_toggle_mute(window, cx);
                })),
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

    // Action column beside the video: play/pause button (A4 adds like,
    // comment, share here).
    let play_pause_label = if paused {
        look.tr("reels-play")
    } else {
        look.tr("reels-pause")
    };
    let play_pause_icon = if paused { assets::PLAY } else { assets::PAUSE };
    let action_col = div()
        .flex()
        .flex_col()
        .items_center()
        .justify_end()
        .h(px(col_h))
        .pb(px(12.))
        .gap(px(10.))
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
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.reels_toggle_pause(window, cx);
            })),
        );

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
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.reels_step(Step::Previous, window, cx);
            })),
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
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.reels_step(Step::Next, window, cx);
                })),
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
                .child(video_box)
                .child(action_col),
        )
        .child(edge_nav)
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
    let palette = look.palette;
    let ink = if enabled {
        palette.text
    } else {
        palette.disabled_text
    };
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
    div()
        .max_w(sp(460.))
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(16.))
        .child(icon(assets::ERROR, 28.0).text_color(color(palette.secondary)))
        .child(parts::paragraph(
            "reels-no-ffmpeg-text",
            look.tr("reels-no-ffmpeg"),
            look,
        ))
        .child(
            div()
                .px(sp(14.))
                .py(sp(10.))
                .rounded(px(shape::CONTROL_RADIUS))
                .bg(color(palette.frame))
                .border_1()
                .border_color(color(palette.line))
                .font_family(MONO)
                .text_size(sp(13.))
                .text_color(color(palette.text))
                .child(label_node("reels-ffmpeg-command", command)),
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

fn end_of_feed(look: &Look, cx: &mut Context<Shell>) -> AnyElement {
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
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.reels_back_to_first(window, cx);
            })),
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
