//! The story viewer, drawn over a profile and its frame's rail, under the
//! band: a dark stage with the account at its top left and its way out at
//! its top right, and a carousel of 9:16 cards in its middle. The card
//! shown holds the item it is at (a photo, a video's frames, or a video's
//! cover where nothing plays it), its segments, whose it is and how old,
//! what it says of itself (its song, whose story it shares, who it
//! mentions, what it was made with) and its controls; the cards beside it
//! are their highlight's cover blurred under its thumbnail, title and age,
//! and a press on one goes to it.
//!
//! **Nothing here replies, reacts or marks a story as seen**, and a mention
//! is a label, not a way to a profile. The mask says whether Incognito is
//! on, and opens the setting.
//!
//! What moves: the stage's veil and the card, which grows from what opened
//! it and goes back there (`leaving`); the cards beside it, one after the
//! other; the carousel, one place a step; an item's picture over the one
//! before; the segments; each control under the pointer; the play drawing
//! over the card; and the notices. Under "reduce motion" each is a fade.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::{Align, Button, FocusTrapElement as _, Placement, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Corners, Div, ElementId, Entity, FontWeight, KeyDownEvent,
    MouseButton, ObjectFit, PowerMode, RenderImage, Role, ScrollDelta, ScrollEvent, Toggled,
    TouchPhase, Window, canvas, div, fill, img, linear_color_stop, linear_gradient, point, px,
    size, svg,
};
use snob_core::Epoch;

use super::handle;
use super::profile::as_account;
use crate::backend::stories::{StoryItem, Whole};
use crate::state::pace;
use crate::state::profile::{self, Rect, Way};
use crate::state::reels::{ScrollPhase, Step, WheelDelta};
use crate::state::stories::{self, Age, Card, KeyAction, Media, Phase};
use crate::theme::motion;
use crate::theme::tokens::{Rgb, frame, shape};
use crate::ui::assets;
use crate::ui::frame::clock;
use crate::ui::frames;
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Kind, icon};
use crate::ui::shell::{Shell, StoriesPage, card_place, column_in, eased, place_of, stage};

/// The stage: dark in either theme, as a photo is looked at.
const STAGE: Rgb = Rgb::hex(0x0b0b0f);
/// A card with nothing drawn on it yet.
const SURFACE: Rgb = Rgb(0x14, 0x14, 0x18);
/// What is written and drawn over a card or the stage, whatever the theme.
const INK: Rgb = Rgb(0xff, 0xff, 0xff);
const SUBTLE: Rgb = Rgb(0xd8, 0xd8, 0xe0);
const SHADE: Rgb = Rgb(0x00, 0x00, 0x00);

/// How dark a card beside the one shown is under its thumbnail.
const BESIDE_DIMMED: f32 = 0.45;
/// How long after the one before it each card beside the one shown comes
/// in, and each of an item's labels.
const ONE_AFTER_THE_OTHER: Duration = Duration::from_millis(45);
/// The shortest and the longest between two frames asked for a segment
/// that fills: 60 a second is as smooth as its end is drawn, whatever the
/// display refreshes at, and a quarter of a second is a wait nobody sees of
/// a segment that moves a pixel in twice that.
const SEGMENT_FRAME: Duration = Duration::from_millis(16);
const SEGMENT_FRAME_AT_MOST: Duration = Duration::from_millis(250);

/// The options' place over everything the stage draws.
const MENU_PRIORITY: usize = 10;

/// What every part of the viewer is drawn from.
struct Drawn<'a> {
    page: &'a StoriesPage,
    entity: &'a Entity<StoriesPage>,
    look: &'a Look,
    app: &'a App,
    /// The moment a photo's time is counted by.
    now: Instant,
    today: Epoch,
}

/// The viewer, when one is open.
pub fn render(
    shell: &mut Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let entity = shell.stories.clone()?;
    let column = column_in(window);
    entity.update(cx, |page, _| page.column_measured(column));
    let today = crate::ui::now::of(cx);
    let cx: &Context<Shell> = cx;
    let page = entity.read(cx);
    let drawn = Drawn {
        page,
        entity: &entity,
        look,
        app: cx,
        now: cx.background_executor().now(),
        today,
    };
    let state = &page.state;
    let reduce = look.settings.reduce_motion;

    let stage = stage(window);
    let (card, carousel) = card_place(window);
    let local = |rect: Rect| Rect {
        y: rect.y - stage.y,
        ..rect
    };

    // The veil darkens as the card comes from what opened it; what is
    // around the card comes in once it has arrived.
    let (at, arrived) = page.along(look);
    if !arrived {
        frames::ask(window);
    }
    let around = if arrived {
        eased(page.arrives(look), motion::FADE, window)
    } else {
        0.0
    };
    let (opening, corner, card_shown) = match page.way {
        Way::Moves => {
            let (rect, corner) =
                profile::moved_picture(place_of(&page.origin), card, shape::CARD_RADIUS, at);
            (rect, corner, 1.0)
        }
        Way::Fades => (card, shape::CARD_RADIUS, at),
    };

    // A step between cards slides every card one place; under "reduce
    // motion" they stay and what they show crosses.
    let (offset, crossed) = match page.stepped {
        Some((dir, since)) => {
            let through = eased(since, look.moved(motion::REEL_STEP, 0.0, 1.0).lasts, window);
            (
                if reduce {
                    0.0
                } else {
                    stories::slide(dir, through)
                },
                through,
            )
        }
        None => (0.0, 1.0),
    };

    let middle = stage.w / 2.0;
    let mut cards = Vec::new();
    for (index, each) in state.cards.iter().enumerate() {
        let places = index as f32 - state.at as f32 + offset;
        if places.abs() > carousel.sides as f32 + 1.0 {
            continue;
        }
        let slot = carousel.slot(places);
        if slot.shown <= 0.0 {
            continue;
        }
        let place = Rect {
            x: middle + slot.x - slot.w / 2.0,
            y: (stage.h - slot.h) / 2.0,
            w: slot.w,
            h: slot.h,
        };
        if index == state.at {
            let place = if arrived { place } else { local(opening) };
            cards.push(shown_card(
                &drawn,
                place,
                corner,
                card_shown,
                around * slot.central,
                crossed,
                window,
                cx,
            ));
        } else {
            // Each comes in a little after the one nearer the card shown.
            let nth = (index.abs_diff(state.at)).min(4) as u32;
            let came = if arrived {
                staggered(page.arrives(look), nth, motion::ENTER, look, window)
            } else {
                0.0
            };
            cards.push(card_beside(
                &drawn,
                index,
                each,
                place,
                slot.shown * came,
                crossed,
            ));
        }
    }

    let account = as_account(&page.who, None, page.picture.clone());
    let whose = div()
        .id("stories-account")
        .test_support()
        .role(Role::Group)
        .aria_label(handle(&page.who))
        .absolute()
        .left(px(20.))
        .top(px(16.))
        .flex()
        .items_center()
        .gap(px(10.))
        .opacity(around)
        .child(parts::avatar(&account, 36., look, 1.0))
        .child(
            parts::username(look)
                .text_color(color(INK))
                .text_size(sp(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(handle(&page.who)),
        );

    let close_label = look.tr("stories-close");
    let close = div()
        .absolute()
        .right(px(20.))
        .top(px(14.))
        .occlude()
        .opacity(around)
        .child(
            Button::new("stories-close")
                .accessibility_label(close_label.clone())
                .tooltip(parts::tip(close_label))
                .track_focus(&page.close_button)
                .size(px(40.))
                .rounded_full()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .bg(color_at(INK, 0.12))
                .focus_visible(parts::focus_ring(&look.palette))
                .child(
                    Lively::over(INK)
                        .round()
                        .glyph(assets::CLOSE, 18., color(INK)),
                )
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.close_the_stories(window, cx);
                })),
        );

    // The ways to the item before and the one after, beside the card.
    let steps = state.phase == Phase::Showing || state.cards.len() > 1;
    let first = state.at == 0 && state.card().is_none_or(|card| card.at == 0);
    let beside = carousel.arrow(stage.w);
    let arrows = [
        (!first, Step::Previous, "stories-previous", -beside),
        (true, Step::Next, "stories-next", beside),
    ]
    .into_iter()
    .filter(|(there, ..)| *there && steps && arrived)
    .map(|(_, dir, id, x)| arrow(&drawn, id, dir, middle + x, stage.h / 2.0, around))
    .collect::<Vec<_>>();

    let notice = notice(&drawn, (stage.h - card.h) / 2.0 + card.h * 0.2, window);
    let menu = state.menu_open.then(|| menu(&drawn, window, cx));
    let menu_backdrop = state.menu_open.then(|| {
        let page = entity.clone();
        parts::menu_backdrop("stories-menu-backdrop").on_mouse_down(
            MouseButton::Left,
            move |_, window, cx| {
                page.update(cx, |page, cx| {
                    page.close_menu(window, cx);
                });
            },
        )
    });

    let username = page
        .who
        .username
        .clone()
        .unwrap_or_else(|| page.who.pk.to_string());
    Some(
        div()
            .id("stories-viewer")
            .test_support()
            .role(Role::Dialog)
            .aria_label(look.tr_with("stories-title", &[("username", &username)]))
            .key_context("SnobStories")
            .absolute()
            .left_0()
            .right_0()
            .top(px(frame::BAND))
            .bottom_0()
            .occlude()
            .overflow_hidden()
            .bg(color_at(STAGE, at))
            .on_key_down({
                let page = entity.clone();
                move |event: &KeyDownEvent, window, cx| {
                    // What a control in focus does with Space is its own;
                    // keys with Ctrl, Cmd or Alt are the window's.
                    let held = event.keystroke.modifiers;
                    if held.control || held.platform || held.alt {
                        return;
                    }
                    let key = &event.keystroke.key;
                    if let Some(action) = stories::key_action(key, event.is_held) {
                        let done = page.update(cx, |page, cx| {
                            if page.state.menu_open && action != KeyAction::OpenMenu {
                                return false;
                            }
                            if action == KeyAction::TogglePause && !page.focus.is_focused(window) {
                                return false;
                            }
                            page.key(action, window, cx);
                            true
                        });
                        if done {
                            cx.stop_propagation();
                        }
                    } else if event.is_held && stories::key_action(key, false).is_some() {
                        cx.stop_propagation();
                    }
                }
            })
            .on_scroll(wheel(&entity))
            // A press on the stage closes the viewer; one on a card, a
            // control or the options is theirs.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| shell.close_the_stories(window, cx)),
            )
            .on_mouse_up(MouseButton::Left, released(&entity, false))
            // Focus stays inside for as long as it is open.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .children(cards)
                    .child(whose)
                    .child(close)
                    .children(arrows)
                    .children(notice)
                    .children(menu_backdrop)
                    .children(menu)
                    .focus_trap("stories-viewer-trap", &page.focus),
            )
            .into_any_element(),
    )
}

/// What the viewer closed leaves on its way back: what it showed, going to
/// where the page draws what opened it, or fading where it was, the veil
/// lifting with it.
pub fn leaving(shell: &mut Shell, look: &Look, window: &mut Window) -> Option<AnyElement> {
    if shell.stories_leaving.as_ref()?.done {
        if let Some(image) = shell.stories_leaving.take().and_then(|left| left.image) {
            window.drop_image(image).ok();
        }
        return None;
    }
    let leaving = shell.stories_leaving.as_mut()?;
    let (at, arrived) = leaving.along(look);
    // Drawn at its end once more: never a frame with neither it nor the
    // page's own.
    frames::ask(window);
    leaving.done = arrived;
    let stage = stage(window);
    let (card, _) = card_place(window);
    let (rect, corner, shown) = match leaving.way {
        Way::Moves => {
            let (rect, corner) =
                profile::moved_picture(place_of(&leaving.origin), card, shape::CARD_RADIUS, at);
            (rect, corner, 1.0)
        }
        Way::Fades => (card, shape::CARD_RADIUS, at),
    };
    Some(
        div()
            .id("stories-leaving")
            .test_support()
            .absolute()
            .left_0()
            .right_0()
            .top(px(frame::BAND))
            .bottom_0()
            .overflow_hidden()
            .bg(color_at(STAGE, at))
            .child(
                div()
                    .absolute()
                    .left(px(rect.x))
                    .top(px(rect.y - stage.y))
                    .w(px(rect.w))
                    .h(px(rect.h))
                    .rounded(px(corner))
                    .overflow_hidden()
                    .bg(color(SURFACE))
                    .opacity(shown)
                    .children(
                        leaving
                            .image
                            .clone()
                            // It fills what it goes back into, whose
                            // shape is not the card's: never the card's
                            // own dark around it on the way.
                            .map(|image| picture(image, 1.0, corner, ObjectFit::Cover)),
                    ),
            )
            .into_any_element(),
    )
}

/// How far what comes in `nth` after `since` is, each a little after the
/// one before it.
fn staggered(since: Instant, nth: u32, lasts: Duration, look: &Look, window: &mut Window) -> f32 {
    let since = since + ONE_AFTER_THE_OTHER * nth;
    if Instant::now() < since {
        frames::ask(window);
        0.0
    } else {
        eased(since, look.moved(lasts, 0.0, 1.0).lasts, window)
    }
}

/// How much of a segment is filled, `full` of it, its end drawn to a part
/// of a pixel. Laid out it would stand on whole pixels, and on a card of
/// many items step from one to the next a few times a second.
fn filled(full: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let scale = window.scale_factor();
            let high = bounds.size.height;
            if full >= 1.0 {
                window.paint_quad(fill(bounds, color(INK)).corner_radii(high / 2.));
                return;
            }
            let wide = f32::from(bounds.size.width) * scale * full.max(0.0);
            let (whole, part) = (wide.floor(), wide.fract());
            if whole > 0.0 {
                let done = Bounds::new(bounds.origin, size(px(whole / scale), high));
                window.paint_quad(fill(done, color(INK)).corner_radii(Corners {
                    top_left: high / 2.,
                    bottom_left: high / 2.,
                    ..Corners::default()
                }));
            }
            if part > 0.0 {
                let end = Bounds::new(
                    point(bounds.origin.x + px(whole / scale), bounds.origin.y),
                    size(px(1.0 / scale), high),
                );
                window.paint_quad(fill(end, color_at(INK, part)));
            }
        },
    )
    .size_full()
}

/// A picture in the card it is in: whole with [`ObjectFit::Contain`],
/// filling it with [`ObjectFit::Cover`].
fn picture(image: Arc<RenderImage>, shown: f32, corner: f32, fit: ObjectFit) -> AnyElement {
    // GPUI clips to a box, never to its corners: the picture rounds its own.
    img(image)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .rounded(px(corner))
        .object_fit(fit)
        .opacity(shown)
        .into_any_element()
}

/// What the wheel does over the stage or a card: a card on or back.
fn wheel(entity: &Entity<StoriesPage>) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    let page = entity.clone();
    move |event: &ScrollEvent, window, cx| {
        let phase = match event.touch_phase {
            TouchPhase::Started => ScrollPhase::Started,
            TouchPhase::Moved => ScrollPhase::Moved,
            _ => ScrollPhase::Ended,
        };
        let delta = match event.delta {
            ScrollDelta::Lines(lines) => WheelDelta::Lines(-lines.y),
            ScrollDelta::Pixels(pixels) => WheelDelta::Pixels {
                delta: -f32::from(pixels.y),
                phase,
            },
        };
        page.update(cx, |page, cx| page.wheel(delta, window, cx));
        cx.stop_propagation();
    }
}

/// The press on the card ended: `click` when over the card itself.
fn released(
    entity: &Entity<StoriesPage>,
    click: bool,
) -> impl Fn(&gpui_kit::MouseUpEvent, &mut Window, &mut App) + 'static {
    let page = entity.clone();
    move |_, window, cx| page.update(cx, |page, cx| page.release(click, window, cx))
}

/// Something to press over the card: the press is its own, not the
/// card's, and one that began on the card ends there.
fn own(entity: &Entity<StoriesPage>) -> Div {
    div()
        .occlude()
        .on_mouse_up(MouseButton::Left, released(entity, false))
}

/// How old something is, in words.
pub(crate) fn age_words(age: Age, look: &Look) -> String {
    let counted = |id: &str, n: u64| look.tr_with(id, &[("n", &n.to_string())]);
    match age {
        Age::Now => look.tr("stories-age-now"),
        Age::Minutes(n) => counted("stories-age-minutes", n),
        Age::Hours(n) => counted("stories-age-hours", n),
        Age::Days(n) => counted("stories-age-days", n),
        Age::Weeks(n) => counted("stories-age-weeks", n),
    }
}

/// Words registered by `id`, for a screen reader and for a test.
fn words(
    id: &'static str,
    text: impl Into<String>,
) -> gpui_kit::base::ObservedElement<gpui_kit::Stateful<Div>> {
    let text = text.into();
    div()
        .id(id)
        .test_support()
        .aria_label(text.clone())
        .child(parts::said(format!("{id}-said"), text))
}

/// The card shown, at `place` of the stage: `shown` of it is drawn, and
/// `over` of what lies over its picture.
#[allow(clippy::too_many_arguments)]
fn shown_card(
    drawn: &Drawn,
    place: Rect,
    corner: f32,
    shown: f32,
    over: f32,
    crossed: f32,
    window: &mut Window,
    cx: &Context<Shell>,
) -> AnyElement {
    let Drawn {
        page, entity, look, ..
    } = *drawn;
    let state = &page.state;
    let card = state.card();
    let item = state.item();

    // The picture of the item comes in over the one before, which is held
    // until then: never a frame with neither.
    let came = match (&page.image, page.image_since) {
        (Some(_), Some(since)) => eased(since, motion::FADE, window),
        (Some(_), None) => 1.0,
        (None, _) => 0.0,
    };
    let before = page
        .before
        .as_ref()
        .filter(|before| before.card == state.at && came < 1.0);
    // The cover of the card, blurred, under a card that slides in, and
    // under its picture until that has come in when it came during the
    // slide: never the bare card between the two.
    let came_sliding = match (page.stepped, page.image_since) {
        (Some((_, since)), Some(came_at)) => {
            came_at < since + look.moved(motion::REEL_STEP, 0.0, 1.0).lasts
        }
        _ => false,
    };
    let blur = card
        .and_then(|card| page.blurs.get(&card.id))
        .filter(|_| before.is_none())
        .filter(|_| match page.image {
            None => crossed < 1.0,
            Some(_) => came < 1.0 && came_sliding,
        });
    let nothing_yet = page.image.is_none() && before.is_none();

    let said = |id: &'static str, text: String, button: Option<Button>| {
        div()
            .absolute()
            .inset_0()
            .p(px(20.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(sp(14.))
            .child(
                div()
                    .text_size(sp(14.))
                    .line_height(sp(21.))
                    .text_color(color(SUBTLE))
                    .text_center()
                    .child(words(id, text)),
            )
            .children(button.map(|button| own(entity).child(button)))
            .into_any_element()
    };
    let again = |kind: Kind| {
        let page = entity.clone();
        parts::button(
            "stories-retry",
            look.tr("reels-try-again"),
            kind,
            true,
            look,
        )
        .on_click(move |_, window, cx| page.update(cx, |page, cx| page.retry(window, cx)))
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
            .child(parts::ring(28.0, look, window, cx))
            .child(
                div()
                    .text_size(sp(14.))
                    .text_color(color(SUBTLE))
                    .child(words("stories-loading", look.tr("stories-loading"))),
            )
            .into_any_element()
    };
    let middle = match (&state.phase, &state.media) {
        (Phase::Loading, _) => Some(waiting(window)),
        (Phase::Failed, _) => Some(said(
            "stories-failed",
            look.tr("stories-failed"),
            Some(again(Kind::Primary)),
        )),
        (Phase::PausedUntil(until), _) => Some(said(
            "stories-paused",
            match until {
                Some(at) => look.tr_with("reels-paused-until", &[("time", &clock(*at))]),
                None => look.tr("reels-paused"),
            },
            Some(again(Kind::Secondary)),
        )),
        (Phase::Empty, _) => Some(said("stories-empty", look.tr("stories-empty"), None)),
        (Phase::NoSession, _) => Some(said(
            "stories-no-session",
            look.tr("stories-no-session"),
            None,
        )),
        (Phase::Showing, Media::Loading | Media::Video { frame_shown: false }) => {
            nothing_yet.then(|| waiting(window))
        }
        (Phase::Showing, Media::Failed) => Some(said(
            "stories-item-failed",
            look.tr("stories-item-failed"),
            Some(again(Kind::Primary)),
        )),
        (Phase::Showing, Media::Cover { command }) => Some(
            div()
                .absolute()
                .inset_0()
                .bg(color_at(SHADE, 0.55))
                .child(said(
                    "stories-no-ffmpeg",
                    look.tr_with("stories-no-ffmpeg", &[("command", command)]),
                    None,
                ))
                .into_any_element(),
        ),
        (Phase::Showing, Media::Photo | Media::Video { frame_shown: true }) => None,
    };

    // What lies over the picture fades while the card is held.
    let (held, since) = page.held;
    let let_go = eased(since, motion::FADE, window);
    let over = over * if held { 1.0 - let_go } else { let_go };
    // Nothing of it is laid out in a card too small for it.
    let over = ((over - 0.5) * 2.0).clamp(0.0, 1.0);
    let showing = state.phase == Phase::Showing;

    let label = page
        .item_announcement(cx)
        .unwrap_or_else(|| look.tr("stories-loading"));
    div()
        .id("stories-card")
        .test_support()
        .role(Role::Group)
        .aria_label(label)
        .absolute()
        .left(px(place.x))
        .top(px(place.y))
        .w(px(place.w))
        .h(px(place.h))
        .rounded(px(corner))
        .overflow_hidden()
        .bg(color(SURFACE))
        .opacity(shown)
        .occlude()
        .on_scroll(wheel(entity))
        .on_mouse_down(MouseButton::Left, {
            let page = entity.clone();
            move |_, window, cx| page.update(cx, |page, cx| page.press(window, cx))
        })
        .on_mouse_up(MouseButton::Left, released(entity, true))
        .on_mouse_up_out(MouseButton::Left, released(entity, false))
        .children(blur.map(|blur| {
            div()
                .absolute()
                .inset_0()
                .opacity(1.0 - crossed)
                .child(
                    img(blur.clone())
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(corner))
                        .object_fit(ObjectFit::Cover),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(corner))
                        .bg(color_at(SHADE, BESIDE_DIMMED)),
                )
        }))
        .children(
            before.map(|before| picture(before.image.clone(), 1.0, corner, ObjectFit::Contain)),
        )
        .children(
            page.image
                .as_ref()
                .map(|(_, image)| picture(image.clone(), came, corner, ObjectFit::Contain)),
        )
        .children(middle)
        .when(showing && over > 0.0, |card_box| {
            card_box
                .children(item.map(|item| labels(drawn, item, corner, over, window)))
                .child(above(drawn, card, item, corner, over, window))
                .children(play_drawing(drawn, over, window))
        })
        .into_any_element()
}

/// The top of the card shown: its segments, whose it is and how old the
/// item, and its controls.
fn above(
    drawn: &Drawn,
    card: Option<&Card>,
    item: Option<&StoryItem>,
    corner: f32,
    shown: f32,
    window: &mut Window,
) -> AnyElement {
    let Drawn {
        page,
        entity,
        look,
        app,
        now,
        today,
    } = *drawn;
    let state = &page.state;

    // Each segment fills as its item plays; the one shown runs back as a
    // video plays again. A frame is asked for each half pixel its end
    // moves, which is drawn to a part of one (`filled`): no more often than
    // `SEGMENT_FRAME`, since every frame draws the whole window, and paced
    // where the battery is saved. Under "reduce motion" a photo's is paced
    // and a video's moves with its frames.
    let mut fills = state.segments(now);
    if state.is_filling(now) {
        if !look.settings.reduce_motion {
            let (place, _) = card_place(window);
            let wide = place.w * window.scale_factor() / fills.len().max(1) as f32;
            let half_a_pixel = state
                .lasts()
                .map_or(SEGMENT_FRAME, |lasts| lasts.div_f32((wide * 2.0).max(1.0)));
            let saving = look.settings.saving_battery || app.power_mode() == PowerMode::LowPower;
            let least = if saving { pace::PACED } else { SEGMENT_FRAME };
            frames::ask_in(
                half_a_pixel.clamp(least, SEGMENT_FRAME_AT_MOST),
                window,
                app,
            );
        } else if matches!(state.media, Media::Photo | Media::Cover { .. }) {
            frames::pace(window, app);
        }
    }
    if let Some((from, since)) = page.rewound {
        let back = eased(
            since,
            look.moved(motion::INTERACTION, 0.0, 1.0).lasts,
            window,
        );
        if back < 1.0
            && let Some(fill) = card.and_then(|card| fills.get_mut(card.at))
        {
            *fill = (from * (1.0 - back)).max(*fill);
        }
    }
    let segments = div()
        .id("stories-segments")
        .test_support()
        .role(Role::Group)
        .aria_label(page.item_announcement(app).unwrap_or_default())
        .w_full()
        .flex()
        .gap(px(3.))
        .children(fills.into_iter().map(|fill| {
            div()
                .flex_1()
                .h(px(3.))
                .rounded_full()
                .overflow_hidden()
                .bg(color_at(INK, 0.32))
                .child(filled(fill))
        }));

    // A highlight is known by its cover and title, what is up now by the
    // account.
    let highlight = page.is_highlights();
    let thumbnail = if highlight {
        card.and_then(|card| page.covers.get(&card.id)).cloned()
    } else {
        page.picture.clone()
    };
    let name = match card {
        Some(card) if highlight => card.title.clone(),
        _ => page
            .who
            .username
            .clone()
            .unwrap_or_else(|| page.who.pk.to_string()),
    };
    let age = item.map(|item| age_words(stories::age(today, item.taken_at), look));
    let whose = div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(parts::avatar(
            &as_account(&page.who, None, thumbnail),
            30.,
            look,
            1.0,
        ))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(sp(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(INK))
                .child(words("stories-name", name)),
        )
        .children(age.map(|age| {
            div()
                .flex_none()
                .text_size(sp(13.))
                .text_color(color(SUBTLE))
                .child(words("stories-age", age))
        }));

    let control = |id: &'static str,
                   label: String,
                   drawing: &'static str,
                   keys: &'static str,
                   on: Option<bool>| {
        let mut glyph = Lively::over(INK).round().glyph(drawing, 16., color(INK));
        if let Some(on) = on {
            glyph = glyph.on(on);
        }
        Button::new(id)
            .accessibility_label(label.clone())
            .aria_keyshortcuts(keys)
            .tooltip(parts::tip(label))
            .size(px(32.))
            .rounded_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(parts::focus_ring(&look.palette))
            .child(glyph)
    };
    let toggled = |on: bool| {
        if on { Toggled::True } else { Toggled::False }
    };
    let acts = |act: fn(&mut StoriesPage, &mut Window, &mut Context<StoriesPage>)| {
        let page = entity.clone();
        move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            page.update(cx, |page, cx| act(page, window, cx));
        }
    };
    let sound = item.is_some_and(|item| item.video && item.sound).then(|| {
        control(
            "stories-mute",
            look.tr("reels-mute"),
            if state.muted {
                assets::MUTED
            } else {
                assets::SOUND
            },
            "m",
            None,
        )
        .aria_toggled(toggled(state.muted))
        .on_click(acts(StoriesPage::toggle_mute))
    });
    let play = control(
        "stories-play-pause",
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
        "Space",
        None,
    )
    .on_click(acts(StoriesPage::toggle_pause));
    let advance = control(
        "stories-advance",
        look.tr("stories-advance"),
        if state.advance {
            assets::ADVANCE
        } else {
            assets::LOOP
        },
        "a",
        Some(state.advance),
    )
    .aria_toggled(toggled(state.advance))
    .on_click(acts(StoriesPage::toggle_advance));
    let heart = page.heart().map(|liked| {
        let label = look.tr(if liked { "home-unlike" } else { "reels-like" });
        let mut glyph = Lively::over(INK).round().glyph(
            if liked {
                assets::HEART_FILLED
            } else {
                assets::HEART
            },
            16.,
            color(if liked { look.palette.error } else { INK }),
        );
        glyph = glyph.on(liked);
        Button::new("stories-like")
            .accessibility_label(label.clone())
            .aria_keyshortcuts("l")
            .tooltip(parts::tip(label))
            .size(px(32.))
            .rounded_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(parts::focus_ring(&look.palette))
            .child(glyph)
            .aria_toggled(toggled(liked))
            .on_click(acts(StoriesPage::toggle_like))
    });
    let mask = page.mask().map(|(said, words)| {
        let label = look.tr(words);
        let glyph = Lively::over(INK).round().glyph(
            if said {
                assets::SHOW
            } else {
                assets::INCOGNITO
            },
            16.,
            color(INK),
        );
        Button::new("stories-incognito")
            .accessibility_label(label.clone())
            .tooltip(parts::tip(label))
            .size(px(32.))
            .rounded_full()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .focus_visible(parts::focus_ring(&look.palette))
            .child(glyph)
            .on_click(acts(StoriesPage::open_incognito))
    });
    let options = parts::drawn_at(
        &page.menu_drawn,
        state.menu_open,
        control(
            "stories-options",
            look.tr("stories-options"),
            assets::MORE,
            "s",
            None,
        )
        .track_focus(&page.menu_button)
        .aria_expanded(state.menu_open)
        .on_click(acts(StoriesPage::toggle_menu)),
    );
    let controls = own(entity)
        .flex_none()
        .flex()
        .items_center()
        .gap(px(2.))
        .children(mask)
        .children(heart)
        .children(sound)
        .child(play)
        .child(advance)
        .child(options);

    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .px(px(12.))
        .pt(px(10.))
        .pb(px(30.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .rounded_t(px(corner))
        .opacity(shown)
        // Dark where the words are, and gone into the picture under them.
        .bg(linear_gradient(
            0.,
            linear_color_stop(color_at(SHADE, 0.), 0.),
            linear_color_stop(color_at(SHADE, 0.6), 1.),
        ))
        .child(segments)
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(whose)
                .child(controls),
        )
        .into_any_element()
}

/// What the item says of itself, at the foot of its card: its song, whose
/// story it shares, who it mentions, what it was made with. **Labels
/// alone**: none of them is a way to anything.
fn labels(
    drawn: &Drawn,
    item: &StoryItem,
    corner: f32,
    shown: f32,
    window: &mut Window,
) -> AnyElement {
    let Drawn { page, look, .. } = *drawn;
    let mut said: Vec<(ElementId, &'static str, String, String)> = Vec::new();
    if let Some(song) = &item.song {
        let text = match &song.artist {
            Some(artist) => format!("{} · {artist}", song.title),
            None => song.title.clone(),
        };
        let label = look.tr_with("stories-song", &[("song", &text)]);
        said.push(("stories-song".into(), assets::MUSIC, text, label));
    }
    if let Some(user) = &item.reshared_from {
        let text = look.tr_with("stories-reshared", &[("user", user)]);
        said.push((
            "stories-reshared".into(),
            assets::REPOST,
            text.clone(),
            text,
        ));
    }
    for (nth, user) in item.mentions.iter().enumerate() {
        said.push((
            ("stories-mention", nth).into(),
            assets::MENTION,
            user.clone(),
            look.tr_with("stories-mention", &[("user", user)]),
        ));
    }
    if let Some(device) = &item.made_with {
        let text = look.tr_with("stories-made-with", &[("device", device)]);
        said.push((
            "stories-made-with".into(),
            assets::GLASSES,
            text.clone(),
            text,
        ));
    }
    if said.is_empty() {
        return div().into_any_element();
    }
    // Each rises a little after the one before it, once the item is drawn.
    let moved = look.moved(motion::ENTER, 6.0, 1.0);
    let since = page.image_since;
    let chips = said
        .into_iter()
        .enumerate()
        .map(|(nth, (id, drawing, text, label))| {
            let here = since.map_or(0.0, |since| {
                staggered(since, nth.min(6) as u32, motion::ENTER, look, window)
            });
            div()
                .id(id)
                .test_support()
                .aria_label(label)
                .max_w_full()
                .h(sp(28.))
                .px(sp(10.))
                .flex()
                .items_center()
                .gap(sp(6.))
                .rounded_full()
                .bg(color_at(SHADE, 0.5))
                .border_1()
                .border_color(color_at(INK, 0.2))
                .text_size(sp(12.))
                .text_color(color(INK))
                .relative()
                .top(px(moved.travels * (1.0 - here)))
                .opacity(here)
                .child(icon(drawing, 14.).text_color(color(INK)))
                .child(div().min_w_0().truncate().child(text))
        })
        .collect::<Vec<_>>();
    div()
        .id("stories-labels")
        .test_support()
        .role(Role::Group)
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .px(px(12.))
        .pt(px(36.))
        .pb(px(14.))
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .rounded_b(px(corner))
        .opacity(shown)
        .bg(linear_gradient(
            180.,
            linear_color_stop(color_at(SHADE, 0.), 0.),
            linear_color_stop(color_at(SHADE, 0.55), 1.),
        ))
        .children(chips)
        .into_any_element()
}

/// The play drawing over the card while it waits: it pops in as the item is
/// paused, and grows and fades as it plays again.
fn play_drawing(drawn: &Drawn, shown: f32, window: &mut Window) -> Option<AnyElement> {
    let Drawn { page, look, .. } = *drawn;
    let state = &page.state;
    if !state.is_ready() {
        return None;
    }
    let moved = look.moved(motion::POP, 0.0, 0.8);
    let through = page
        .pulse
        .map_or(1.0, |(_, since)| eased(since, moved.lasts, window));
    let (there, scale) = if state.paused {
        (through, moved.scales + (1.0 - moved.scales) * through)
    } else if page.pulse.is_some() && through < 1.0 {
        (1.0 - through, 1.0 + (1.0 / moved.scales - 1.0) * through)
    } else {
        return None;
    };
    let size = 64.0 * scale;
    Some(
        div()
            .id("stories-waits")
            .test_support()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .opacity(shown * there)
            .child(
                div()
                    .size(px(size))
                    .rounded_full()
                    .bg(color_at(SHADE, 0.5))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path(assets::PLAY)
                            .size(px(28.0 * scale))
                            .flex_none()
                            .text_color(color(INK)),
                    ),
            )
            .into_any_element(),
    )
}

/// A card beside the one shown: its highlight's cover blurred and dimmed,
/// under its thumbnail, its title and how old its latest story is. A press
/// on it goes to it.
fn card_beside(
    drawn: &Drawn,
    index: usize,
    card: &Card,
    place: Rect,
    shown: f32,
    crossed: f32,
) -> AnyElement {
    let Drawn {
        page,
        entity,
        look,
        today,
        ..
    } = *drawn;
    let age = card
        .latest_at
        .map(|at| age_words(stories::age(today, at), look));
    let label = match &age {
        Some(age) => look.tr_with("stories-card-aged", &[("title", &card.title), ("age", age)]),
        None => look.tr_with("stories-card", &[("title", &card.title)]),
    };
    let radius = shape::CARD_RADIUS * stories::SIDE.max(0.6);
    // What the card showed while it was the one shown, as it is left.
    let left = page
        .before
        .as_ref()
        .filter(|before| before.card == index && crossed < 1.0);
    let cover = page.covers.get(&card.id).cloned();
    let thumbnail = (place.w * 0.3).clamp(28.0, 56.0);
    let to = entity.clone();
    div()
        .absolute()
        .left(px(place.x))
        .top(px(place.y))
        .w(px(place.w))
        .h(px(place.h))
        .opacity(shown)
        .occlude()
        // The wheel is the stage's over it too: a card that slides away
        // from the middle is one of these while it does.
        .on_scroll(wheel(entity))
        .child(
            Button::new(("stories-beside", index))
                .accessibility_label(label)
                .size_full()
                .p(px(0.))
                .rounded(px(radius))
                .overflow_hidden()
                .relative()
                .bg(color(SURFACE))
                .focus_visible(parts::focus_ring(&look.palette))
                .cursor_pointer()
                .children(page.blurs.get(&card.id).map(|blur| {
                    img(blur.clone())
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(px(radius))
                        .object_fit(ObjectFit::Cover)
                }))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(radius))
                        .bg(color_at(SHADE, BESIDE_DIMMED)),
                )
                .children(left.map(|left| {
                    picture(
                        left.image.clone(),
                        1.0 - crossed,
                        radius,
                        ObjectFit::Contain,
                    )
                }))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .p(px(8.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex_none()
                                .p(px(2.))
                                .rounded_full()
                                .border_2()
                                .border_color(color_at(INK, 0.85))
                                .child(parts::avatar(
                                    &as_account(&page.who, None, cover),
                                    thumbnail,
                                    look,
                                    1.0,
                                )),
                        )
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_size(sp(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(INK))
                                .child(card.title.clone()),
                        )
                        .children(age.map(|age| {
                            div()
                                .text_size(sp(11.))
                                .text_color(color(SUBTLE))
                                .child(age)
                        })),
                )
                .child(Lively::over(INK).radius(radius))
                .on_click(move |_, window, cx| {
                    to.update(cx, |page, cx| page.go_to_card(index, window, cx));
                }),
        )
        .into_any_element()
}

/// A round way to the item before or the one after, centered at `x`, `y`
/// of the stage.
fn arrow(drawn: &Drawn, id: &'static str, dir: Step, x: f32, y: f32, shown: f32) -> AnyElement {
    let Drawn { entity, look, .. } = *drawn;
    let label = look.tr(id);
    // The chevron points down as it is drawn.
    let (turn, keys) = match dir {
        Step::Previous => (std::f32::consts::FRAC_PI_2, "ArrowLeft"),
        Step::Next => (-std::f32::consts::FRAC_PI_2, "ArrowRight"),
    };
    let page = entity.clone();
    div()
        .absolute()
        .left(px(x - 18.0))
        .top(px(y - 18.0))
        .occlude()
        .opacity(shown)
        .child(
            Button::new(id)
                .accessibility_label(label.clone())
                .aria_keyshortcuts(keys)
                .tooltip(parts::tip(label))
                .size(px(36.))
                .rounded_full()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .bg(color_at(INK, 0.9))
                .focus_visible(parts::focus_ring(&look.palette))
                .cursor_pointer()
                .child(Lively::over(STAGE).round())
                .child(
                    svg()
                        .path(assets::CHEVRON)
                        .size(px(16.))
                        .flex_none()
                        .text_color(color(STAGE))
                        .with_transformation(gpui_kit::Transformation::rotate(gpui_kit::radians(
                            turn,
                        ))),
                )
                .on_click(move |_, window, cx| {
                    page.update(cx, |page, cx| page.step_story(dir, false, window, cx));
                }),
        )
        .into_any_element()
}

/// What the viewer last said, `up` from the stage's foot: it rises, stays
/// and leaves, and offers to stop what it tells of when that goes on.
fn notice(drawn: &Drawn, up: f32, window: &mut Window) -> Option<AnyElement> {
    let Drawn {
        page, entity, look, ..
    } = *drawn;
    let notice = page.notice.as_ref()?;
    let moved = look.moved(motion::ENTER, 10.0, 1.0);
    let came = eased(notice.since, moved.lasts, window);
    let left = notice.leaving.map_or(0.0, |since| {
        eased(since, look.moved(motion::EXIT, 0.0, 1.0).lasts, window)
    });
    let stop = notice.stops.then(|| {
        let page = entity.clone();
        own(entity).child(
            parts::button(
                "stories-stop-saving",
                look.tr("stories-stop-saving"),
                Kind::Secondary,
                true,
                look,
            )
            .on_click(move |_, _, cx| page.update(cx, |page, cx| page.stop_saving(cx))),
        )
    });
    Some(
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(up - moved.travels * (1.0 - came)))
            .flex()
            .justify_center()
            .opacity(came * (1.0 - left))
            .child(
                div()
                    .max_w(sp(360.))
                    .px(sp(14.))
                    .py(sp(8.))
                    .flex()
                    .items_center()
                    .gap(sp(12.))
                    .rounded(px(shape::CARD_RADIUS))
                    .bg(color_at(SHADE, 0.78))
                    .border_1()
                    .border_color(color_at(INK, 0.18))
                    .text_size(sp(13.))
                    .line_height(sp(19.))
                    .text_color(color(INK))
                    .child(words("stories-notice", notice.text.to_string()))
                    .children(stop),
            )
            .into_any_element(),
    )
}

/// The options, under their button: a copy of the item, of every item of
/// the card or of every highlight; the item's address; and the item on
/// Instagram in the person's own browser, **where Instagram counts it as
/// seen**, which its row says.
fn menu(drawn: &Drawn, window: &mut Window, cx: &Context<Shell>) -> AnyElement {
    let Drawn {
        page, entity, look, ..
    } = *drawn;
    let palette = look.palette;
    let state = &page.state;
    let moved = look.moved(motion::MENU_ENTER, 6.0, 1.0);
    let came = page
        .menu_since
        .map_or(1.0, |since| eased(since, moved.lasts, window));

    let row = |id: &'static str, label: String, drawing: &'static str, enabled: bool| {
        let ink = if enabled {
            palette.text
        } else {
            palette.disabled_text
        };
        Button::new(id)
            .role(Role::MenuItem)
            .disabled(!enabled)
            .accessibility_label(label)
            .w_full()
            .min_h(sp(40.))
            .px(sp(10.))
            .py(sp(6.))
            .gap(sp(10.))
            .justify_start()
            .rounded(px(shape::CONTROL_RADIUS))
            .text_size(sp(14.))
            .text_color(color(ink))
            .when(enabled, |row| {
                row.cursor_pointer().child(parts::glass::lively(look))
            })
            .focus_visible(parts::focus_ring(&palette))
            .child(icon(drawing, 16.).flex_none().text_color(color(ink)))
    };
    let named = |label: String| div().flex_1().min_w_0().child(label);
    // Where the machine has no Downloads folder, each copy asks where.
    let choosing = state.no_downloads;
    let saves = |what: Option<Whole>| {
        let page = entity.clone();
        move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            let what = what.clone();
            page.update(cx, |page, cx| {
                if choosing {
                    page.choose_save_folder(what, window, cx);
                } else {
                    page.save_to_downloads(what, window, cx);
                }
            });
        }
    };

    let highlights = page.is_highlights();
    let whole = state.card().map(|card| Whole::Reel(card.id.clone()));
    let address = page.address();
    let mut items = div().flex().flex_col().gap(px(2.));
    if choosing {
        items = items.child(
            div()
                .px(sp(10.))
                .py(sp(4.))
                .text_size(sp(12.))
                .line_height(sp(17.))
                .text_color(color(palette.secondary))
                .child(words("stories-no-downloads", look.tr("reels-no-downloads"))),
        );
    }
    let label = look.tr("stories-save");
    items = items.child(
        row(
            "stories-save",
            label.clone(),
            assets::DOWNLOAD,
            !state.saving,
        )
        .child(named(label))
        .on_click(saves(None)),
    );
    let label = look.tr("stories-save-to");
    items = items.child(
        row(
            "stories-save-to",
            label.clone(),
            assets::FOLDER,
            !state.saving,
        )
        .child(named(label))
        .on_click({
            let page = entity.clone();
            move |_, window, cx| {
                page.update(cx, |page, cx| page.choose_save_folder(None, window, cx));
            }
        }),
    );
    if let Some(whole) = whole {
        let label = look.tr(if highlights {
            "stories-save-highlight"
        } else {
            "stories-save-all"
        });
        items = items.child(
            row(
                "stories-save-all",
                label.clone(),
                assets::DOWNLOAD,
                !state.saving_all,
            )
            .child(named(label))
            .on_click(saves(Some(whole))),
        );
    }
    if highlights && state.cards.len() > 1 {
        let label = look.tr("stories-save-tray");
        items = items.child(
            row(
                "stories-save-tray",
                label.clone(),
                assets::DOWNLOAD,
                !state.saving_all,
            )
            .child(named(label))
            .on_click(saves(Some(Whole::Tray))),
        );
    }
    let label = look.tr("reels-copy-link");
    let (open, note) = (
        look.tr("stories-open-browser"),
        look.tr("stories-open-browser-note"),
    );
    items = items
        .child(parts::menu_separator(look))
        .child(
            row(
                "stories-copy-link",
                label.clone(),
                assets::COPY,
                address.is_some(),
            )
            .child(named(label))
            .on_click({
                let page = entity.clone();
                move |_, window, cx| page.update(cx, |page, cx| page.copy_link(window, cx))
            }),
        )
        .child(
            row(
                "stories-open-browser",
                format!("{open}. {note}"),
                assets::NEW_WINDOW,
                address.is_some(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(open)
                    .child(
                        div()
                            .text_size(sp(12.))
                            .line_height(sp(17.))
                            .text_color(color(palette.secondary))
                            .child(note),
                    ),
            )
            .on_click({
                let page = entity.clone();
                move |_, window, cx| page.update(cx, |page, cx| page.open_in_browser(window, cx))
            }),
        );

    let menu = parts::menu("stories-menu", look.tr("stories-menu"), 300., look);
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
    .top(px(-moved.travels * (1.0 - came)))
    .opacity(came)
    .child(items.focus_trap("stories-menu-items", &page.menu_focus));

    parts::menu_beside(
        page.menu_drawn.get(),
        Placement::Bottom,
        Align::End,
        8.,
        MENU_PRIORITY,
        menu,
    )
}
