//! The post viewer, drawn over a profile and its frame's rail, under the
//! band: a veil, and in its middle a card with the media on a dark stage
//! at its left and a panel at its right, under the media where the window
//! or the text leaves no room beside it (`state::post::layout`). The card
//! takes the media's shape, so beside the panel the media fills its stage.
//! The media is the item the post is at (a photo, a video's frames, or its
//! cover where nothing plays it), with the ways to the items beside it,
//! which of how many it is, a video's controls and progress, and on a photo
//! with people placed on it the way to show them, each a pill under their
//! point. The panel's header says whose post it is, with the people it
//! names stacked behind its owner and counted, a way to the list of them
//! under it; when and where, the place under the date where both do not
//! fit on one line; and holds the post on Instagram and the way out. Under
//! it its words, what it says of itself, its counts and its comments as
//! every list of them is drawn (`screens::comments`), each author with
//! their small picture.
//!
//! **Nothing here likes, comments or follows.** A comment's author, and a
//! reply's, is a way to their profile, and so is each of the post's people
//! and each person placed on it, and its owner, where that profile is not
//! the one under the viewer; whom it mentions and who liked it are labels.
//! No glass: the veil and the card are flat, as a photo is looked at.
//!
//! What moves: the veil and the card come in; the card eases to the shape
//! of the item shown as a carousel's step slides the picture left out and
//! the next in; the people's list eases open as the stacked pictures fly
//! to their rows and the rest fade in; a pill grows from its point; an
//! author's picture comes in over their initial; each control under the
//! pointer. Under "reduce motion" the card fades in and changes shape at
//! once, a step's picture fades in over the one left, and the list and the
//! pills fade.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{Button, FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Div, Entity, FocusHandle, FontWeight, KeyDownEvent, MouseButton,
    ObjectFit, RenderImage, Role, ScrollEvent, TextRun, Toggled, Window, div, img, point, px,
    relative, svg,
};
use snob_core::Pk;

use super::comments::{self, label_node};
use super::people::Open;
use super::profile::{as_account, counted};
use super::words::moment_words;
use crate::backend::posts::{ItemTag, Person, PostShown, Spot};
use crate::state::comments::{scrolled_by, scrolled_to};
use crate::state::flow::Named;
use crate::state::post::{self, DOTS_AT_MOST, KeyAction, Layout, Media, Phase, Standing, Unshown};
use crate::state::profile::Rect;
use crate::state::reels::Step;
use crate::theme::motion;
use crate::theme::tokens::{Rgb, frame};
use crate::ui::assets;
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Kind, icon};
use crate::ui::shell::{PostPage, Shell, column_of, eased, paused_words, placed};

/// The veil over the page, dark in either theme, and how dark at most.
const VEIL: Rgb = Rgb::hex(0x0b0b0f);
const VEIL_AT_MOST: f32 = 0.78;
/// The stage the media sits on: dark in either theme, as a photo is looked
/// at.
const STAGE: Rgb = Rgb::hex(0x0b0b0f);
/// What is written and drawn over the stage, whatever the theme.
const INK: Rgb = Rgb(0xff, 0xff, 0xff);
const SUBTLE: Rgb = Rgb(0xd8, 0xd8, 0xe0);
const SHADE: Rgb = Rgb(0x00, 0x00, 0x00);
/// The card's corners.
const CORNER: f32 = 12.0;
/// A round control over the media, and how far in from its edge.
const ROUND: f32 = 32.0;
const INSET: f32 = 10.0;
/// A carousel's dots, the one shown larger, and the pill around them.
const DOT: f32 = 6.0;
const DOT_SHOWN: f32 = 7.0;
const DOTS_PAD_X: f32 = 6.0;
const DOTS_PAD_Y: f32 = 4.0;

/// What the panel registers its comments under.
const IDS: comments::Ids = comments::Ids {
    comment: "post-comment",
    reply: "post-reply",
    replies: "post-replies",
    author: "post-comment-author",
    reply_author: "post-reply-author",
};

/// The viewer, when one is open.
pub fn render(
    shell: &mut Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let entity = shell.post.clone()?;
    entity.update(cx, |page, _| page.settle(window));
    let (_, layout) = placed(entity.read(cx), window, look);
    let column = column_of(&layout, window);
    entity.update(cx, |page, _| page.column_measured(column));
    let now = crate::ui::now::of(cx);
    let cx: &Context<Shell> = cx;
    let page = entity.read(cx);
    let palette = look.palette;

    let moved = look.moved(motion::ENTER, 12.0, 1.0);
    let came = eased(page.since, moved.lasts, window);
    let card = layout.card;

    let media = stage_of(page, &entity, &layout, look, window, cx);
    let panel = panel_of(page, &entity, &layout, now, look, window, cx);
    let title = look.tr_with(
        if page.is_reel() {
            "post-title-reel"
        } else {
            "post-title"
        },
        &[("username", page.owner())],
    );

    let card = div()
        .id("post-card")
        .absolute()
        .left(px(card.x))
        .top(px(card.y + moved.travels * (1.0 - came)))
        .w(px(card.w))
        .h(px(card.h))
        .rounded(px(CORNER))
        .overflow_hidden()
        .bg(color(palette.panel))
        .opacity(came)
        // A press in the card is the card's, never the veil's.
        .occlude()
        .child(media)
        .child(panel)
        // Its edge over everything in it, so the dark stage keeps one too.
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(CORNER))
                .border_1()
                .border_color(color(palette.line)),
        );

    let scroll = page.panel_scroll.clone();
    Some(
        div()
            .id("post-viewer")
            .test_support()
            .role(Role::Dialog)
            .aria_label(title)
            .key_context("SnobPost")
            .absolute()
            .left_0()
            .right_0()
            .top(px(frame::BAND))
            .bottom_0()
            .occlude()
            .bg(color_at(VEIL, VEIL_AT_MOST * came))
            .on_key_down({
                let page = entity.clone();
                move |event: &KeyDownEvent, window, cx| {
                    // Keys with Ctrl, Cmd or Alt are the window's.
                    let held = event.keystroke.modifiers;
                    if held.control || held.platform || held.alt {
                        return;
                    }
                    let key = event.keystroke.key.as_str();
                    if let Some(action) = post::key_action(key, event.is_held) {
                        let done = page.update(cx, |page, cx| {
                            // What a control in focus does with Space is its
                            // own.
                            if action == KeyAction::TogglePause && !page.focus.is_focused(window) {
                                return false;
                            }
                            page.key(action, window, cx);
                            true
                        });
                        if done {
                            cx.stop_propagation();
                        }
                    } else if event.is_held && post::key_action(key, false).is_some() {
                        cx.stop_propagation();
                    } else {
                        let seen = f32::from(scroll.bounds().size.height).max(120.0);
                        if let Some(by) = scrolled_by(key, seen) {
                            let most = f32::from(scroll.max_offset().y);
                            let to = scrolled_to(f32::from(scroll.offset().y), by, most);
                            scroll.set_offset(point(px(0.), px(to)));
                            window.refresh();
                            page.update(cx, |page, cx| page.check_more(window, cx));
                            cx.stop_propagation();
                        }
                    }
                }
            })
            // Nothing scrolls the page under it.
            .on_scroll(|_: &ScrollEvent, _, cx| cx.stop_propagation())
            // A press on the veil closes the viewer.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| shell.close_the_post(window, cx)),
            )
            // Focus stays inside for as long as it is open.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(card)
                    .focus_trap("post-viewer-trap", &page.focus),
            )
            .into_any_element(),
    )
}

/// The dark stage and the media on it, with what is drawn over the media.
fn stage_of(
    page: &PostPage,
    entity: &Entity<PostPage>,
    layout: &Layout,
    look: &Look,
    window: &mut Window,
    cx: &Context<Shell>,
) -> AnyElement {
    let state = &page.state;
    let (stage, media) = (layout.stage, layout.media);
    // Where the media is in the stage.
    let inside = Rect {
        x: media.x - stage.x,
        y: media.y - stage.y,
        ..media
    };
    // GPUI clips to a box, never to its corners: the picture rounds its
    // own where it meets the card's.
    let fills_tall = inside.y <= 0.5 && inside.h >= stage.h - 0.5;
    let fills_wide = inside.x <= 0.5 && inside.w >= stage.w - 0.5;
    let rounds = Rounds {
        stacked: layout.stacked,
        fills_tall,
        fills_wide,
    };
    // A step's two pictures, across the whole stage so neither shows past
    // it as it goes.
    let slide = page.slide(stage.w);
    let (gone, come) = match page
        .leaving
        .as_ref()
        .and_then(|leaving| leaving.since.map(|since| (leaving.dir, since)))
    {
        Some((dir, since)) => {
            // The frame after its end lets go of the picture left.
            crate::ui::frames::ask(window);
            post::slid(dir, eased(since, slide.lasts, window), slide.travels)
        }
        None => (0.0, 0.0),
    };
    let leaving = page
        .leaving
        .as_ref()
        .map(|leaving| picture(leaving.image.clone(), 1.0, gone, rounds));
    let waited = page.leaving.as_ref().is_some_and(|leaving| {
        leaving.since.is_none() && leaving.stepped.elapsed() >= post::WAIT_UNSAID
    });
    let picture = page.image.as_ref().map(|(_, image)| {
        let shown = page
            .image_since
            .map_or(1.0, |since| eased(since, motion::FADE, window));
        picture(image.clone(), shown, come, rounds)
    });

    let again = |id: &'static str| {
        let page = entity.clone();
        parts::button(id, look.tr("reels-try-again"), Kind::Primary, true, look)
            .on_click(move |_, window, cx| page.update(cx, |page, cx| page.retry(window, cx)))
    };
    let said = |id: &'static str, text: String, button: Option<Button>| {
        div()
            .absolute()
            .inset_0()
            .p(sp(20.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(sp(14.))
            .child(
                div()
                    .max_w(sp(320.))
                    .text_size(sp(14.))
                    .line_height(sp(21.))
                    .text_color(color(SUBTLE))
                    .text_center()
                    .child(label_node(id, text)),
            )
            .children(button.map(|button| div().occlude().child(button)))
            .into_any_element()
    };
    let waiting = |window: &mut Window| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(sp(12.))
            .child(parts::ring(28.0, look, window))
            .when(state.phase == Phase::Opening, |waiting| {
                waiting.child(
                    div()
                        .text_size(sp(14.))
                        .text_color(color(SUBTLE))
                        .child(label_node("post-loading", look.tr("post-loading"))),
                )
            })
            .into_any_element()
    };
    let middle = match (&state.phase, &state.media) {
        (Phase::Opening, _) => Some(waiting(window)),
        (Phase::Unshown(why), _) => Some(match why {
            Unshown::Paused(until) => said(
                "post-paused",
                paused_words(*until, look),
                Some(again("post-retry")),
            ),
            Unshown::NoSession => said("post-no-session", look.tr("post-no-session"), None),
            Unshown::Gone => said("post-gone", look.tr("post-gone"), None),
            Unshown::Failed => said(
                "post-failed",
                look.tr("post-failed"),
                Some(again("post-retry")),
            ),
        }),
        (Phase::Showing, Media::Loading | Media::Video { frame_shown: false }) => {
            (picture.is_none() && (leaving.is_none() || waited)).then(|| waiting(window))
        }
        (Phase::Showing, Media::Failed) => Some(said(
            "post-item-failed",
            look.tr("post-item-failed"),
            Some(again("post-retry")),
        )),
        (Phase::Showing, Media::Cover { command }) => Some(
            div()
                .absolute()
                .inset_0()
                .bg(color_at(SHADE, 0.55))
                .child(said(
                    "post-no-ffmpeg",
                    look.tr_with("stories-no-ffmpeg", &[("command", command)]),
                    None,
                ))
                .into_any_element(),
        ),
        (Phase::Showing, Media::Photo | Media::Video { frame_shown: true }) => None,
    };

    let item_words = page.item_words(cx);
    let alt = state.item().and_then(|item| item.alt.clone());
    let media_label = match (item_words, alt) {
        (Some(words), Some(alt)) => format!("{words}: {alt}"),
        (Some(words), None) => words,
        (None, _) => look.tr("post-loading"),
    };
    let video = state.phase == Phase::Showing && state.is_video();
    let placed = state.placed_tags();
    let media_box = div()
        .id("post-media")
        .test_support()
        .role(Role::Image)
        .aria_label(media_label)
        .absolute()
        .left(px(inside.x))
        .top(px(inside.y))
        .w(px(inside.w))
        .h(px(inside.h))
        .children(leaving)
        .children(picture)
        .when(video, |media_box| {
            let page = entity.clone();
            media_box
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    page.update(cx, |page, cx| page.toggle_pause(window, cx));
                })
                .child(progress(state.progress(), look))
        })
        // A press on a photo with people placed on it shows or hides them.
        .when(!placed.is_empty(), |media_box| {
            let page = entity.clone();
            media_box.cursor_pointer().on_click(move |_, window, cx| {
                page.update(cx, |page, cx| page.toggle_tags(window, cx));
            })
        });

    // Under the ways to the other items and the dots, which stay over them,
    // and after those ways for Tab, which take theirs first
    // ([`arrow`]).
    let tags = (!placed.is_empty() && page.leaving.is_none())
        .then(|| tags_of(page, entity, &placed, inside, look, window, cx));

    // The ways to the items beside it, at the media's middles: none past
    // either end.
    let showing = state.phase == Phase::Showing;
    let middle_y = inside.y + inside.h / 2.0 - ROUND / 2.0;
    let arrows = [
        (
            Step::Previous,
            "post-previous",
            &page.previous_button,
            inside.x + INSET,
        ),
        (
            Step::Next,
            "post-next",
            &page.next_button,
            inside.x + inside.w - INSET - ROUND,
        ),
    ]
    .into_iter()
    .filter(|(dir, ..)| showing && state.can_step(*dir))
    .map(|(dir, id, focus, x)| arrow(entity, id, focus, dir, x, middle_y, look));

    let count = state.count();
    let position = (showing && count > 1).then(|| {
        let label = page.item_words(cx).unwrap_or_default();
        if count <= DOTS_AT_MOST {
            // On a pill of shade, so they read on a light picture too.
            let pill = DOT_SHOWN + 2.0 * DOTS_PAD_Y;
            div()
                .absolute()
                .left(px(inside.x))
                .w(px(inside.w))
                .top(px(inside.y + inside.h
                    - INSET
                    - pill
                    - if video { 4.0 } else { 0.0 }))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("post-position")
                        .test_support()
                        .role(Role::Group)
                        .aria_label(label)
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .px(px(DOTS_PAD_X))
                        .py(px(DOTS_PAD_Y))
                        .rounded_full()
                        .bg(color_at(SHADE, 0.45))
                        .children((0..count).map(|at| {
                            let shown = at == state.at;
                            div()
                                .size(px(if shown { DOT_SHOWN } else { DOT }))
                                .rounded_full()
                                .bg(color_at(INK, if shown { 0.95 } else { 0.5 }))
                        })),
                )
                .into_any_element()
        } else {
            div()
                .id("post-position")
                .test_support()
                .role(Role::Group)
                .aria_label(label)
                .absolute()
                .top(px(inside.y + INSET))
                .right(px(stage.w - inside.x - inside.w + INSET))
                .px(sp(8.))
                .py(sp(2.))
                .rounded_full()
                .bg(color_at(SHADE, 0.55))
                .text_size(sp(12.))
                .text_color(color(INK))
                .child(format!("{} / {count}", state.at + 1))
                .into_any_element()
        }
    });

    let controls = video.then(|| {
        let control =
            |id: &'static str, label: String, drawing: &'static str, keys: &'static str| {
                Button::new(id)
                    .accessibility_label(label.clone())
                    .aria_keyshortcuts(keys)
                    .tooltip(parts::tip(label))
                    .size(px(ROUND))
                    .rounded_full()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(color_at(SHADE, 0.45))
                    .focus_visible(parts::focus_ring(&look.palette))
                    .cursor_pointer()
                    .child(Lively::over(INK).round().glyph(drawing, 16., color(INK)))
            };
        let play = {
            let page = entity.clone();
            control(
                "post-play-pause",
                look.tr(if state.paused {
                    "reels-play"
                } else {
                    "reels-pause"
                }),
                if state.paused {
                    assets::PLAY
                } else {
                    assets::PAUSE
                },
                post::aria_of(KeyAction::TogglePause),
            )
            .on_click(move |_, window, cx| {
                page.update(cx, |page, cx| page.toggle_pause(window, cx))
            })
        };
        let sound = page.has_sound().then(|| {
            let page = entity.clone();
            control(
                "post-mute",
                look.tr("reels-mute"),
                if state.muted {
                    assets::MUTED
                } else {
                    assets::SOUND
                },
                post::aria_of(KeyAction::ToggleMute),
            )
            .aria_toggled(if state.muted {
                Toggled::True
            } else {
                Toggled::False
            })
            .on_click(move |_, window, cx| page.update(cx, |page, cx| page.toggle_mute(window, cx)))
        });
        div()
            .absolute()
            .right(px(stage.w - inside.x - inside.w + INSET))
            .top(px(inside.y + inside.h - INSET - ROUND - 4.0))
            .occlude()
            .flex()
            .gap(px(6.))
            .children(sound)
            .child(play)
    });

    let notice = page.notice.as_ref().map(|notice| {
        let shown = eased(notice.since, motion::FADE, window);
        div()
            .absolute()
            .left(px(inside.x))
            .w(px(inside.w))
            .top(px(inside.y + inside.h * 0.75))
            .flex()
            .justify_center()
            .opacity(shown)
            .child(
                div()
                    .max_w(px((inside.w - 2.0 * INSET).max(1.0)))
                    .px(sp(12.))
                    .py(sp(6.))
                    .rounded(px(CORNER))
                    .bg(color_at(SHADE, 0.78))
                    .text_size(sp(13.))
                    .text_color(color(INK))
                    .child(label_node("post-notice", notice.text.clone())),
            )
    });

    let corner = px(CORNER);
    div()
        .id("post-stage")
        .absolute()
        .left(px(stage.x))
        .top(px(stage.y))
        .w(px(stage.w))
        .h(px(stage.h))
        .overflow_hidden()
        .bg(color(STAGE))
        .map(|stage| {
            if layout.stacked {
                stage.rounded_t(corner)
            } else {
                stage.rounded_l(corner)
            }
        })
        .child(media_box)
        .children(middle)
        .children(tags)
        .children(arrows)
        .children(position)
        .children(controls)
        .children(notice)
        .into_any_element()
}

/// A tag's pill: its text's size and how far its sides are from it, in the
/// text's own pixels.
const PILL_TEXT: f32 = 12.0;
const PILL_SIDE: f32 = 10.0;
const PILL_TALL: f32 = 24.0;

/// The way to the people placed on the photo shown, at its lower left, and
/// each of them under their point as far as they are shown: a way to their
/// profile where there is one, a label otherwise.
#[allow(clippy::too_many_arguments)]
fn tags_of(
    page: &PostPage,
    entity: &Entity<PostPage>,
    placed: &[(&ItemTag, Spot)],
    inside: Rect,
    look: &Look,
    window: &mut Window,
    cx: &Context<Shell>,
) -> AnyElement {
    let state = &page.state;
    let shown = page.tags_now(window);
    let label = look.tr("post-tags");
    let way = {
        let page = entity.clone();
        Button::new("post-tags")
            .accessibility_label(label.clone())
            .aria_toggled(if state.tags.open {
                Toggled::True
            } else {
                Toggled::False
            })
            .tooltip(parts::tip(label))
            .size(px(ROUND))
            .rounded_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .bg(color_at(SHADE, 0.45))
            .focus_visible(parts::focus_ring(&look.palette))
            .cursor_pointer()
            .occlude()
            .child(
                Lively::over(INK)
                    .round()
                    .glyph(assets::PROFILE, 16., color(INK)),
            )
            .on_click(move |_, window, cx| page.update(cx, |page, cx| page.toggle_tags(window, cx)))
    };
    let unit = f32::from(window.rem_size()) / 16.0;
    let tall = PILL_TALL * unit;
    let calm = look.settings.reduce_motion;
    let pills = (shown > 0.0).then(|| {
        placed.iter().enumerate().map(|(at, (tag, spot))| {
            let name = format!("@{}", tag.username);
            let wide = (text_wide(&name, PILL_TEXT * unit, window) + 2.0 * PILL_SIDE * unit)
                .min((inside.w - 2.0 * post::PILL_INSET).max(tall));
            let (x, y) = post::pill_at(*spot, (inside.w, inside.h), (wide, tall));
            // It grows from its point, or only fades in under reduce motion.
            let grown = if calm { 1.0 } else { shown };
            let (from_x, from_y) = (spot.x * inside.w, spot.y * inside.h);
            let (w, h) = (wide * grown, tall * grown);
            let (left, top) = (from_x + (x - from_x) * grown, from_y + (y - from_y) * grown);
            let underline = look.palette.underline;
            let written = move || {
                div()
                    .absolute()
                    .left(px((w - wide) / 2.0))
                    .top(px((h - tall) / 2.0))
                    .w(px(wide))
                    .h(px(tall))
                    .px(sp(PILL_SIDE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(sp(PILL_TEXT))
                            // Taller than the letters, so the underline
                            // under them is not cut.
                            .line_height(sp(PILL_TEXT + 4.0))
                            .text_color(color(INK))
                            .underline()
                            .text_decoration_2()
                            .text_decoration_color(color(underline))
                            .child(name.clone()),
                    )
            };
            let who = tag.pk.filter(|pk| *pk != page.who.pk).map(|pk| Named {
                pk,
                username: Some(tag.username.clone()),
            });
            let pill = match who {
                Some(who) => {
                    let open = to_a_profile(cx);
                    Button::new(("post-tag", at))
                        .accessibility_label(
                            look.tr_with("post-tag-open", &[("username", &tag.username)]),
                        )
                        .size_full()
                        .relative()
                        .rounded_full()
                        .overflow_hidden()
                        .bg(color_at(SHADE, 0.72))
                        .focus_visible(parts::focus_ring(&look.palette))
                        .cursor_pointer()
                        .occlude()
                        .child(Lively::over(INK).round())
                        .child(written())
                        .on_click(move |_, window, cx| open(who.clone(), window, cx))
                        .into_any_element()
                }
                None => div()
                    .id(("post-tag", at))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(look.tr_with("post-tag", &[("username", &tag.username)]))
                    .size_full()
                    .relative()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(color_at(SHADE, 0.72))
                    .child(written())
                    .into_any_element(),
            };
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(w))
                .h(px(h))
                .opacity(shown)
                .child(pill)
        })
    });
    div()
        .absolute()
        .left(px(inside.x))
        .top(px(inside.y))
        .w(px(inside.w))
        .h(px(inside.h))
        .children(pills.into_iter().flatten())
        .child(
            div()
                .absolute()
                .left(px(INSET))
                .top(px(inside.h - INSET - ROUND))
                .child(way),
        )
        .into_any_element()
}

/// How wide `text` is in the semibold the pills are written in, `size`
/// logical pixels.
fn text_wide(text: &str, size: f32, window: &Window) -> f32 {
    let mut font = window.text_style().font();
    font.weight = FontWeight::SEMIBOLD;
    let run = TextRun {
        len: text.len(),
        font,
        color: color(INK),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    f32::from(
        window
            .text_system()
            .shape_line(text.to_string().into(), px(size), &[run], None)
            .width(),
    )
}

/// Which corners of the card the media meets.
#[derive(Clone, Copy)]
struct Rounds {
    stacked: bool,
    fills_tall: bool,
    fills_wide: bool,
}

/// A picture of the media, whole in its box and `across` from it, rounding
/// the corners it shares with the card.
fn picture(image: Arc<RenderImage>, shown: f32, across: f32, rounds: Rounds) -> AnyElement {
    let corner = px(CORNER);
    img(image)
        .absolute()
        .top_0()
        .left(px(across))
        .size_full()
        .object_fit(ObjectFit::Contain)
        .opacity(shown)
        .when(!rounds.stacked && rounds.fills_tall, |picture| {
            picture.rounded_tl(corner).rounded_bl(corner)
        })
        .when(rounds.stacked && rounds.fills_wide, |picture| {
            picture.rounded_tl(corner).rounded_tr(corner)
        })
        .into_any_element()
}

/// How far the video shown has played: a thin line at the media's foot.
fn progress(through: f32, look: &Look) -> AnyElement {
    div()
        .id("post-progress")
        .test_support()
        .role(Role::Group)
        .aria_label(look.tr("post-video-progress"))
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(px(2.))
        .bg(color_at(INK, 0.25))
        .child(
            div()
                .h_full()
                .w(relative(through.clamp(0.0, 1.0)))
                .bg(color_at(INK, 0.9)),
        )
        .into_any_element()
}

/// A round, quiet way to the item before or the one after, at `x`, `y` of
/// the stage.
#[allow(clippy::too_many_arguments)]
fn arrow(
    entity: &Entity<PostPage>,
    id: &'static str,
    focus: &FocusHandle,
    dir: Step,
    x: f32,
    y: f32,
    look: &Look,
) -> AnyElement {
    let label = look.tr(id);
    // The chevron points down as it is drawn.
    let (turn, keys) = match dir {
        Step::Previous => (
            std::f32::consts::FRAC_PI_2,
            post::aria_of(KeyAction::Previous),
        ),
        Step::Next => (-std::f32::consts::FRAC_PI_2, post::aria_of(KeyAction::Next)),
    };
    let page = entity.clone();
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .occlude()
        .child(
            Button::new(id)
                .track_focus(focus)
                // Before the photo's tags for Tab, which are drawn under it.
                .tab_index(-1)
                .accessibility_label(label.clone())
                .aria_keyshortcuts(keys)
                .tooltip(parts::tip(label))
                .size(px(ROUND))
                .rounded_full()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .bg(color_at(INK, 0.85))
                .focus_visible(parts::focus_ring(&look.palette))
                .cursor_pointer()
                .child(Lively::over(STAGE).round())
                .child(
                    svg()
                        .path(assets::CHEVRON)
                        .size(px(14.))
                        .flex_none()
                        .text_color(color(STAGE))
                        .with_transformation(gpui_kit::Transformation::rotate(gpui_kit::radians(
                            turn,
                        ))),
                )
                .on_click(move |_, window, cx| {
                    page.update(cx, |page, cx| page.step(dir, window, cx));
                }),
        )
        .into_any_element()
}

/// The panel: whose post and when, its words and counts, its comments, and
/// the post on Instagram.
fn panel_of(
    page: &PostPage,
    entity: &Entity<PostPage>,
    layout: &Layout,
    now: snob_core::Epoch,
    look: &Look,
    window: &mut Window,
    cx: &Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let at = layout.panel;
    let shown = page.state.post.as_ref();
    let scroll = page.panel_scroll.clone();

    // The list of the post's people, in the text's own pixels: under the
    // header, as tall as the header was drawn last.
    let unit = f32::from(window.rem_size()) / 16.0;
    let reduce = look.settings.reduce_motion;
    let open = page.people_now(window);
    let rows = shown.map(post::rows).unwrap_or_default();
    let header_tall = page
        .panel_parts
        .bounds_for_item(0)
        .map_or(56.0, |drawn| f32::from(drawn.size.height) / unit);
    let unfolded = post::unfolded(open, reduce, post::list_tall(rows.len(), at.h / unit));
    let pictures = pictures_now(page, look, window);
    let others = shown.map(post::others).unwrap_or_default();
    let flown = others.len().min(post::STACKED);
    let list = (open > 0.0 && rows.len() > 1)
        .then(|| people_of(page, &rows, flown, unfolded, &pictures, look, cx));
    let fliers =
        unfolded.flying.then(|| {
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_0()
                .h(sp(header_tall + unfolded.tall))
                .overflow_hidden()
                .children(others.iter().take(flown).enumerate().map(|(k, person)| {
                    let to = post::row_at(k + 1, header_tall);
                    let circle = post::stacked_at(k, header_tall).toward(to, open);
                    div().absolute().left(sp(circle.x)).top(sp(circle.y)).child(
                        comments::author_drawn(
                            Some(&person.username),
                            person.pk.and_then(|pk| pictures.get(&pk)),
                            circle.size,
                            look,
                        ),
                    )
                }))
        });

    let body = div()
        .id("post-panel-scroll")
        .test_support()
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .px(sp(16.))
        .pt(sp(4.))
        .pb(sp(16.))
        .flex()
        .flex_col()
        .gap(sp(14.))
        .children(shown.map(|post| about(post, look)))
        .children(shown.map(|_| comments_of(page, entity, now, look, window, cx)));

    div()
        .id("post-panel")
        .test_support()
        .role(Role::Group)
        .aria_label(look.tr("post-panel"))
        .absolute()
        .left(px(at.x))
        .top(px(at.y))
        .w(px(at.w))
        .h(px(at.h))
        .track_scroll(&page.panel_parts)
        .flex()
        .flex_col()
        .bg(color(palette.panel))
        .border_color(color(palette.line))
        .map(|panel| {
            if layout.stacked {
                panel.border_t_1()
            } else {
                panel.border_l_1()
            }
        })
        .on_scroll({
            let page = entity.clone();
            move |_: &ScrollEvent, window, cx| {
                page.update(cx, |page, cx| page.check_more(window, cx));
                cx.stop_propagation();
            }
        })
        .child(header(
            page, entity, &others, open, &pictures, now, look, cx,
        ))
        .children(list)
        .child(div().flex_1().min_h_0().relative().child(body).child(
            div().absolute().inset_0().child(parts::scrollbar(
                "post-panel-scrollbar",
                &scroll,
                sp(4.),
                look,
            )),
        ))
        .children(fliers)
        .into_any_element()
}

/// The small pictures of the post's people and its comments' authors that
/// came, each as far as it has come in.
fn pictures_now(page: &PostPage, look: &Look, window: &mut Window) -> HashMap<Pk, (PathBuf, f32)> {
    let arrives = look.moved(motion::PICTURE_ARRIVES, 0.0, 1.0).lasts;
    page.authors
        .iter()
        .map(|(pk, (picture, since))| {
            let shown = since.map_or(1.0, |since| eased(since, arrives, window));
            (*pk, (picture.clone(), shown))
        })
        .collect()
}

/// The owner's circle: the profile's picture where the post is its own,
/// their initial otherwise.
fn owner_circle(page: &PostPage, look: &Look) -> Div {
    match page.picture() {
        Some(picture) => parts::avatar(
            &as_account(&page.who, None, Some(picture)),
            post::OWNER_CIRCLE * look.settings.text_scale(),
            look,
            1.0,
        ),
        None => comments::author(Some(page.owner()), post::OWNER_CIRCLE, look),
    }
}

/// The owner's circle in front, and behind it, each further right, as many
/// of `others` as the header stacks: in a ring of the panel's color, as the
/// account menu stacks accounts. Under "reduce motion" they fade as the list
/// opens; otherwise they leave for it ([`panel_of`]).
fn stack(
    owner: Div,
    others: &[&Person],
    open: f32,
    pictures: &HashMap<Pk, (PathBuf, f32)>,
    look: &Look,
) -> Div {
    let palette = look.palette;
    let stacked = others.len().min(post::STACKED);
    let shown = if look.settings.reduce_motion {
        1.0 - open
    } else if open > 0.0 {
        0.0
    } else {
        1.0
    };
    let ringed = |circle: Div, x: f32, y: f32| {
        div()
            .absolute()
            .left(sp(x - RING))
            .top(sp(y - RING))
            .p(sp(RING))
            .rounded_full()
            .bg(color(palette.panel))
            .child(circle)
    };
    div()
        .relative()
        .flex_none()
        .w(sp(post::stack_wide(stacked)))
        .h(sp(post::OWNER_CIRCLE))
        .children((0..stacked).rev().map(|k| {
            let person = others[k];
            let at = post::stacked_at(k, post::OWNER_CIRCLE);
            ringed(
                comments::author_drawn(
                    Some(&person.username),
                    person.pk.and_then(|pk| pictures.get(&pk)),
                    post::STACKED_CIRCLE,
                    look,
                ),
                at.x - post::HEADER_LEFT,
                at.y,
            )
            .opacity(shown)
        }))
        .child(ringed(owner, 0.0, 0.0))
}

/// The ring between two circles of the stack.
const RING: f32 = 2.0;
/// How far the way to the post's people reaches past its stack and its
/// words.
const TOGGLE_PAD: f32 = 6.0;

/// The list of the post's people under the header, open as far as
/// `unfolded` says: each a row with their picture, their name and what they
/// are to the post, a way to their profile where they have one that is not
/// the profile under the viewer. The first `flown` people's pictures are
/// on their way from the stack while it opens.
fn people_of(
    page: &PostPage,
    rows: &[post::Row],
    flown: usize,
    unfolded: post::Unfolded,
    pictures: &HashMap<Pk, (PathBuf, f32)>,
    look: &Look,
    cx: &Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let rows = rows.iter().enumerate().map(|(at, row)| {
        let stacked = (1..=flown).contains(&at);
        let role = look.tr(match row.standing {
            Standing::Author => "post-role-author",
            Standing::CoAuthor => "post-role-coauthor",
            Standing::Tagged => "post-role-tagged",
        });
        let picture = if stacked && unfolded.flying {
            div().size(sp(post::ROW_CIRCLE)).flex_none()
        } else if at == 0 {
            match page.picture() {
                Some(picture) => comments::author_drawn(
                    Some(&row.username),
                    Some(&(picture, 1.0)),
                    post::ROW_CIRCLE,
                    look,
                ),
                None => comments::author(Some(&row.username), post::ROW_CIRCLE, look),
            }
        } else {
            comments::author_drawn(
                Some(&row.username),
                row.pk.and_then(|pk| pictures.get(&pk)),
                post::ROW_CIRCLE,
                look,
            )
        }
        .opacity(if stacked { 1.0 } else { unfolded.rest });
        let drawn = div()
            .w_full()
            .h(sp(post::ROW))
            .px(sp(post::LIST_LEFT))
            .flex()
            .items_center()
            .gap(sp(10.))
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(sp(8.))
                    .opacity(unfolded.names)
                    .child(
                        parts::username(look)
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(sp(13.))
                            .line_height(sp(18.))
                            .child(format!("@{}", row.username)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(sp(12.))
                            .line_height(sp(16.))
                            .text_color(color(palette.secondary))
                            .child(role.clone()),
                    ),
            );
        let values = [("username", row.username.as_str()), ("role", role.as_str())];
        match row.pk.filter(|pk| *pk != page.who.pk) {
            Some(pk) => {
                let open = to_a_profile(cx);
                let who = Named {
                    pk,
                    username: Some(row.username.clone()),
                };
                Button::new(("post-person", at))
                    .accessibility_label(look.tr_with("post-person-open", &values))
                    .relative()
                    .focus_visible(parts::focus_ring(&palette))
                    .cursor_pointer()
                    .child(Lively::tint(&palette, 0.06).radius(0.))
                    .child(drawn)
                    .on_click(move |_, window, cx| open(who.clone(), window, cx))
                    .into_any_element()
            }
            None => div()
                .id(("post-person", at))
                .test_support()
                .role(Role::Label)
                .aria_label(look.tr_with("post-person", &values))
                .child(drawn)
                .into_any_element(),
        }
    });
    let scroll = page.people_scroll.clone();
    div()
        .flex_none()
        .relative()
        .h(sp(unfolded.tall))
        .opacity(unfolded.list)
        .border_b_1()
        .border_color(color(palette.line))
        .child(
            div()
                .id("post-people")
                .test_support()
                .role(Role::List)
                .aria_label(look.tr("post-people-list"))
                .track_focus(&page.people_list)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .child(
                    div()
                        .py(sp(post::LIST_PAD))
                        .flex()
                        .flex_col()
                        .children(rows),
                ),
        )
        .child(div().absolute().inset_0().child(parts::scrollbar(
            "post-people-scrollbar",
            &scroll,
            sp(4.),
            look,
        )))
        .into_any_element()
}

/// A round control of the header, as quiet as the way out.
fn round_button(
    id: &'static str,
    label: String,
    tip: String,
    drawing: &'static str,
    enabled: bool,
    look: &Look,
) -> Button {
    let palette = look.palette;
    Button::new(id)
        .accessibility_label(label)
        .tooltip(parts::tip(tip))
        .disabled(!enabled)
        .size(px(ROUND))
        .flex_none()
        .rounded_full()
        .relative()
        .focus_visible(parts::focus_ring(&palette))
        .map(|button| {
            if enabled {
                button
                    .cursor_pointer()
                    .child(Lively::tint(&palette, 0.08).round().glyph(
                        drawing,
                        14.,
                        color(palette.text),
                    ))
            } else {
                button
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(drawing, 14.).text_color(color(palette.disabled_text)))
            }
        })
}

/// Whose post it is, when and where; the post on Instagram, in the
/// person's browser, **where Instagram counts the visit**, which its
/// tooltip says, its address copied, or its files kept in the system's
/// downloads; and the way out. Whose it is is a
/// way to their profile where it is not the profile's own. A post that
/// names `others` stacks them behind its owner, says how many, and the
/// stack and its words are one way to the list of them, which is then the
/// way to every profile, the owner's too.
#[allow(clippy::too_many_arguments)]
fn header(
    page: &PostPage,
    entity: &Entity<PostPage>,
    others: &[&Person],
    open: f32,
    pictures: &HashMap<Pk, (PathBuf, f32)>,
    now: snob_core::Epoch,
    look: &Look,
    cx: &Context<Shell>,
) -> Div {
    let palette = look.palette;
    let shown = page.state.post.as_ref();
    let owner = format!("@{}", page.owner());
    let elsewhere = page
        .owner_elsewhere()
        .filter(|_| others.is_empty())
        .map(|who| comments::Way {
            id: "post-owner-open".into(),
            label: look.tr_with(
                "post-owner-open",
                &[("username", who.username.as_deref().unwrap_or_default())],
            ),
            who,
            open: to_a_profile(cx),
        });
    let avatar = owner_circle(page, look);
    let when = shown
        .and_then(|post| post.taken_at)
        .map(|at| moment_words(at, now, look));
    let place = shown.and_then(|post| post.location.clone());
    let close_label = look.tr("post-close");
    let there = page.address().is_some();
    let browse = {
        let page = entity.clone();
        let label = look.tr("post-open-browser");
        round_button(
            "post-open-on-instagram",
            label,
            look.tr("post-open-browser-tip"),
            assets::NEW_WINDOW,
            there,
            look,
        )
        .on_click(move |_, window, cx| page.update(cx, |page, cx| page.open_in_browser(window, cx)))
    };
    let copy = {
        let page = entity.clone();
        let label = look.tr("post-copy-link");
        round_button(
            "post-copy-link",
            label.clone(),
            label,
            assets::COPY,
            there,
            look,
        )
        .on_click(move |_, window, cx| page.update(cx, |page, cx| page.copy_link(window, cx)))
    };
    let keep = {
        let page_entity = entity.clone();
        let label = look.tr("home-post-save");
        round_button(
            "post-save",
            label.clone(),
            label,
            assets::DOWNLOAD,
            there && !page.keeping,
            look,
        )
        .on_click(move |_, window, cx| page_entity.update(cx, |page, cx| page.keep(window, cx)))
    };
    // Cut where it is longer than the panel is wide, and whole under the
    // pointer.
    let words = |name: AnyElement, whole: String| {
        div()
            .id("post-owner-name")
            .tooltip(parts::tip(whole))
            .min_w_0()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(sp(14.))
            .line_height(sp(19.))
            .text_color(color(palette.text))
            .child(name)
    };
    let said = || {
        parts::username(look)
            .min_w_0()
            .max_w_full()
            .truncate()
            .child(label_node("post-owner", owner.clone()))
    };
    let when_where = when_and_where(when, place, look);
    let mut header = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(sp(10.))
        .pl(sp(post::HEADER_LEFT))
        .pr(sp(10.))
        .py(sp(10.))
        .border_b_1()
        .border_color(color(palette.line));
    if others.is_empty() {
        let name = words(said().into_any_element(), owner.clone());
        let name = match &elsewhere {
            Some(way) => name
                .cursor_pointer()
                .on_click({
                    let (who, open) = (way.who.clone(), Rc::clone(&way.open));
                    move |_, window, cx| open(who.clone(), window, cx)
                })
                .into_any_element(),
            None => name.into_any_element(),
        };
        header = header
            .child(comments::way_or_label(
                avatar,
                post::OWNER_CIRCLE,
                elsewhere.as_ref(),
                look,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(name)
                    .children(when_where),
            );
    } else {
        let whole = look.tr_count(
            "post-owner-and-others",
            others.len() as u64,
            &[("username", page.owner())],
        );
        // The count goes under a name that leaves it no room, rather than
        // the name being cut for it.
        let (before, after) = whole.split_once(&owner).unwrap_or_default();
        let (before, after) = (before.trim(), after.trim());
        let line = div()
            .flex()
            .flex_wrap()
            .gap_x(sp(4.))
            .min_w_0()
            .when(!before.is_empty(), |line| {
                line.child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .child(before.to_string()),
                )
            })
            .child(said())
            .child(
                div()
                    .flex_none()
                    .whitespace_nowrap()
                    .child(after.to_string()),
            );
        let name = words(line.into_any_element(), whole.clone())
            .test_support()
            .role(Role::Label)
            .aria_label(whole.clone());
        let count = (others.len() + 1).to_string();
        let toggling = entity.clone();
        header = header.child(
            Button::new("post-people-toggle")
                .track_focus(&page.people_button)
                .accessibility_label(look.tr_with("post-people", &[("count", &count)]))
                .aria_expanded(page.state.people.open)
                .flex_1()
                .min_w_0()
                .relative()
                .flex()
                .items_center()
                .gap(sp(10.))
                .ml(-sp(TOGGLE_PAD))
                .px(sp(TOGGLE_PAD))
                .py(sp(4.))
                .rounded(px(8.))
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .child(Lively::tint(&palette, 0.06).radius(8.))
                .child(stack(avatar, others, open, pictures, look))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(name)
                        .children(when_where),
                )
                .on_click(move |_, window, cx| {
                    toggling.update(cx, |page, cx| page.toggle_people(window, cx));
                }),
        );
    }
    header
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(browse)
                .child(copy)
                .child(keep),
        )
        .child(
            Button::new("post-close")
                .track_focus(&page.close_button)
                .accessibility_label(close_label.clone())
                .aria_keyshortcuts("Escape")
                .tooltip(parts::tip(close_label))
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
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.close_the_post(window, cx);
                })),
        )
}

/// The width of what parts the date from the place.
const PARTS: f32 = 14.0;

/// When the post was published and where, under whose it is: on one line
/// where both fit, else the date on one and the place on the next, on two
/// of its own where it needs them. **Each part is drawn behind a dot of
/// its own**, and the line one starts is drawn a dot's width left of the
/// box, which cuts it: so no line starts or ends with a dot. A date longer
/// than its line, or a place than its two, is cut, and shown whole under
/// the pointer; a screen reader hears both whole.
fn when_and_where(when: Option<String>, place: Option<String>, look: &Look) -> Option<AnyElement> {
    let palette = look.palette;
    let whole = match (&when, &place) {
        (Some(when), Some(place)) => format!("{when} · {place}"),
        (Some(one), None) | (None, Some(one)) => one.clone(),
        (None, None) => return None,
    };
    let part = |id: &'static str, text: String, lines: usize| {
        div()
            .id(id)
            .tooltip(parts::tip(text.clone()))
            .min_w_0()
            .max_w_full()
            .flex()
            .child(
                div()
                    .flex_none()
                    .w(sp(PARTS))
                    .flex()
                    .justify_center()
                    .child("·"),
            )
            .child(
                div()
                    .min_w_0()
                    .map(|cut| {
                        if lines > 1 {
                            cut.line_clamp(lines).text_ellipsis()
                        } else {
                            cut.truncate()
                        }
                    })
                    .child(text),
            )
    };
    Some(
        div()
            .id("post-when")
            .test_support()
            .role(Role::Label)
            .aria_label(whole)
            .overflow_hidden()
            .text_size(sp(12.))
            .line_height(sp(16.))
            .text_color(color(palette.secondary))
            .child(
                div()
                    .ml(-sp(PARTS))
                    .flex()
                    .flex_wrap()
                    .children(when.map(|when| part("post-when-date", when, 1)))
                    .children(place.map(|place| part("post-when-place", place, 2))),
            )
            .into_any_element(),
    )
}

/// What opens a profile from the viewer: the viewer closes first.
fn to_a_profile(cx: &Context<Shell>) -> Open {
    let shell = cx.weak_entity();
    Rc::new(move |who, window, cx| {
        shell
            .update(cx, |shell, cx| shell.open_from_the_post(who, window, cx))
            .ok();
    })
}

/// What the post says: its words, under the header that says whose they
/// are, what it says of itself, and its counts.
fn about(post: &PostShown, look: &Look) -> Div {
    let palette = look.palette;
    let mut about = div().flex_none().flex().flex_col().gap(sp(12.)).pt(sp(8.));

    let words: Vec<&String> = post
        .caption
        .iter()
        .filter(|line| !line.is_empty())
        .collect();
    if !words.is_empty() {
        let whole = words
            .iter()
            .map(|line| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        about = about.child(
            div()
                .id("post-caption")
                .test_support()
                .role(Role::Group)
                .aria_label(whole)
                .flex()
                .flex_col()
                .gap(sp(2.))
                .text_size(sp(14.))
                .line_height(sp(20.))
                .text_color(color(palette.text))
                .children(words.iter().map(|line| div().child((*line).clone())))
                .when(post.caption_edited, |said| {
                    said.child(
                        div()
                            .text_size(sp(12.))
                            .line_height(sp(16.))
                            .text_color(color(palette.secondary))
                            .child(look.tr("post-edited")),
                    )
                }),
        );
    }

    // What it says of itself: labels alone, none a way to anything.
    let mut chips: Vec<(&'static str, Option<&'static str>, String, String)> = Vec::new();
    if post.pinned {
        let said = look.tr("post-pinned");
        chips.push(("post-pinned", None, said.clone(), said));
    }
    if post.paid_partnership {
        let said = look.tr("post-paid");
        chips.push(("post-paid", None, said.clone(), said));
    }
    if let Some(label) = &post.ai_label {
        let short = look.tr("profile-ai-label");
        chips.push((
            "post-ai-label",
            None,
            short.clone(),
            format!("{short}: {label}"),
        ));
    }
    if let Some(music) = &post.music
        && let Some(artist) = &music.artist
    {
        let (shown, said) = match &music.title {
            Some(title) => (
                format!("{title} · {artist}"),
                look.tr_with("post-music", &[("title", title), ("artist", artist)]),
            ),
            None => (
                artist.clone(),
                look.tr_with("post-music-untitled", &[("artist", artist)]),
            ),
        };
        chips.push(("post-music", Some(assets::MUSIC), shown, said));
    }
    if !chips.is_empty() {
        about =
            about.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(sp(6.))
                    .children(chips.into_iter().map(|(id, drawing, shown, said)| {
                        div()
                            .id(id)
                            .test_support()
                            .role(Role::Label)
                            .aria_label(said)
                            .max_w_full()
                            .flex()
                            .items_center()
                            .gap(sp(4.))
                            .px(sp(8.))
                            .py(sp(2.))
                            .rounded_full()
                            .border_1()
                            .border_color(color(palette.line))
                            .text_size(sp(12.))
                            .line_height(sp(16.))
                            .text_color(color(palette.secondary))
                            .children(drawing.map(|drawing| {
                                icon(drawing, 12.).text_color(color(palette.secondary))
                            }))
                            .child(div().truncate().child(shown))
                    })),
            );
    }

    let names = |names: &[String]| {
        names
            .iter()
            .map(|name| format!("@{name}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    // Who it is with and whom it tags are the header's list.
    if !post.mentions.is_empty() {
        about = about.child(
            div()
                .text_size(sp(12.))
                .line_height(sp(17.))
                .text_color(color(palette.secondary))
                .child(label_node(
                    "post-mentions",
                    look.tr_with("post-mentions", &[("users", &names(&post.mentions))]),
                )),
        );
    }

    // Its counts, in the words a tile's say them with; the comments' heads
    // the comments.
    let likes = if post.likes_hidden {
        Some(look.tr("post-likes-hidden"))
    } else {
        post.likes.map(|n| counted("profile-likes", n, look))
    };
    let liked_by = !post.liked_by.is_empty() && !post.likes_hidden;
    if likes.is_none() && post.plays.is_none() && !liked_by {
        return about;
    }
    let mut counts = div()
        .id("post-counts")
        .test_support()
        .role(Role::Group)
        .aria_label(look.tr("post-counts"))
        .flex()
        .flex_col()
        .gap(sp(2.))
        .text_size(sp(13.))
        .line_height(sp(19.))
        .text_color(color(palette.text));
    let mut line = div()
        .flex()
        .flex_wrap()
        .gap_x(sp(12.))
        .font_weight(FontWeight::SEMIBOLD);
    if let Some(likes) = likes {
        line = line.child(label_node("post-likes", likes));
    }
    if let Some(n) = post.plays {
        line = line.child(label_node("post-plays", counted("profile-plays", n, look)));
    }
    counts = counts.child(line);
    if liked_by {
        counts = counts.child(
            div()
                .text_size(sp(12.))
                .text_color(color(palette.secondary))
                .child(label_node(
                    "post-liked-by",
                    look.tr_count(
                        "post-liked-by",
                        post.liked_by.len() as u64,
                        &[("users", &names(&post.liked_by))],
                    ),
                )),
        );
    }
    about.child(counts)
}

/// The comments read so far, and what stands in for them.
fn comments_of(
    page: &PostPage,
    entity: &Entity<PostPage>,
    now: snob_core::Epoch,
    look: &Look,
    window: &mut Window,
    cx: &Context<Shell>,
) -> Div {
    let palette = look.palette;
    let c = &page.state.comments;
    let named = c.count.map_or_else(
        || look.tr("post-comments"),
        |n| counted("profile-comments", n, look),
    );
    let heading = div()
        .id("post-comments")
        .test_support()
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(named.clone())
        .border_t_1()
        .border_color(color(palette.line))
        .pt(sp(12.))
        .font_weight(FontWeight::BOLD)
        .text_size(sp(14.))
        .text_color(color(palette.text))
        .child(named);
    let mut list = div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(sp(16.))
        .child(heading);
    if c.disabled {
        return list.child(comments::note(
            "post-comments-off",
            assets::COMMENT,
            look.tr("post-comments-off"),
            look,
        ));
    }
    if c.refused {
        return list.child(comments::note(
            "post-comments-refused",
            assets::COMMENT,
            look.tr("post-comments-refused"),
            look,
        ));
    }
    if c.list.is_empty() {
        return list.child(comments::note(
            "post-comments-empty",
            assets::COMMENT,
            look.tr("reels-comments-empty"),
            look,
        ));
    }
    let authors = comments::Authors {
        pictures: pictures_now(page, look, window),
        open: Some(to_a_profile(cx)),
    };
    for (idx, comment) in c.list.iter().enumerate() {
        let (thread, hides) = c.shown(comment.id);
        let id = comment.id;
        let page = entity.clone();
        list = list.child(comments::comment_row(
            &IDS,
            idx,
            comment,
            thread,
            hides,
            c.loading_replies == Some(comment.id),
            move |window, cx| page.update(cx, |page, cx| page.toggle_replies(id, window, cx)),
            &authors,
            now,
            look,
        ));
    }
    if c.loading_more {
        list = list.child(
            div()
                .flex_none()
                .py(sp(8.))
                .flex()
                .justify_center()
                .child(parts::ring(18.0, look, window)),
        );
    } else if c.more_failed {
        let page = entity.clone();
        list = list.child(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .items_center()
                .gap(sp(8.))
                .py(sp(8.))
                .child(
                    div()
                        .text_size(sp(13.))
                        .text_color(color(palette.secondary))
                        .child(label_node(
                            "post-comments-failed",
                            look.tr("post-comments-failed"),
                        )),
                )
                .child(
                    parts::button(
                        "post-comments-retry",
                        look.tr("reels-try-again"),
                        Kind::Secondary,
                        true,
                        look,
                    )
                    .on_click(move |_, window, cx| {
                        page.update(cx, |page, cx| page.retry_comments(window, cx));
                    }),
                ),
        );
    }
    list
}
