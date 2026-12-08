//! The rail of sections at the left of an open frame: one button a section,
//! the one the app is in chosen.
//!
//! **The section chosen is told apart by more than a color**: a wash behind
//! its button, a bar of the accent at its left and its drawing in the text's
//! color, and with more contrast an outline. Its measures are the frame's,
//! in logical pixels: twice the text does not widen it.
//!
//! A thin line sets Automations apart from the sections above it
//! (`state::frame::SET_APART`): a drawing alone, with no node a screen
//! reader or Tab reaches.

use gpui_kit::base::{Button, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Role, div, px};

use super::assets;
use super::lively::Lively;
use super::look::{Look, color, color_at};
use super::parts;
use super::shell::{FrameNow, Shell};
use crate::state::flow::Place;
use crate::state::frame as frame_shape;
use crate::theme::tokens::{frame, shape};

/// The drawing of a section.
pub(crate) fn drawing(place: Place) -> &'static str {
    match place {
        Place::Home => assets::HOME,
        Place::Search => assets::SEARCH,
        Place::Reels => assets::REELS,
        Place::Automations => assets::AUTOMATIONS,
    }
}

/// A section's button, as a test and the log name it.
pub fn id(place: Place) -> &'static str {
    match place {
        Place::Home => "rail-home",
        Place::Search => "rail-search",
        Place::Reels => "rail-reels",
        Place::Automations => "rail-automations",
    }
}

/// The rail, when the frame is open or on its way: nothing while it is
/// closed.
pub(crate) fn render(now: &FrameNow, look: &Look, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if now.openness <= 0.0 && now.icons.iter().all(|icon| icon.presence <= 0.0) {
        return None;
    }
    let palette = look.palette;
    let contrast = look.settings.more_contrast;
    let inset = (frame::RAIL - frame::RAIL_BUTTON) / 2.0;
    let row = |at: f32| frame_shape::rail_top(at, now.places);

    // Behind the buttons, so a press reaches the button over it.
    let pill = now.pill.map(|pill| {
        let presence = pill.presence * now.icons[0].presence;
        div()
            .absolute()
            .top(px(row(pill.row)))
            .left(px(inset))
            .size(px(frame::RAIL_BUTTON))
            .rounded(px(shape::CONTROL_RADIUS))
            .bg(color_at(palette.text, 0.08))
            .when(contrast, |pill| {
                pill.border_1().border_color(color(palette.line))
            })
            .opacity(presence)
            .child(
                div()
                    .absolute()
                    .left(px(-inset))
                    .top(px(10.))
                    .bottom(px(10.))
                    .w(px(3.))
                    .rounded_r(px(2.))
                    .bg(color(palette.accent)),
            )
    });

    let buttons = now.places.iter().copied().enumerate().map(|(at, place)| {
        let icon = now.icons[at];
        let chosen = now.selected == Some(at);
        let name = super::screens::section_title(place, look);
        let tip = name.clone();
        let ink = if chosen {
            palette.text
        } else {
            palette.secondary
        };
        Button::new(id(place))
            .accessibility_label(name)
            .aria_selected(chosen)
            .absolute()
            .top(px(row(at as f32)))
            .left(px(inset))
            .size(px(frame::RAIL_BUTTON))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(shape::CONTROL_RADIUS))
            .opacity(icon.presence)
            .when(!chosen, |button| button.child(Lively::tint(&palette, 0.05)))
            .focus_visible(parts::focus_ring(&palette))
            .cursor_pointer()
            .tooltip(parts::tip(tip))
            .on_click(cx.listener(move |shell, _, window, cx| shell.go(place, window, cx)))
            .child(
                gpui_kit::svg()
                    .path(drawing(place))
                    .size(px(20. * icon.scale))
                    .relative()
                    .left(px(icon.shift))
                    .text_color(color(ink)),
            )
    });

    // In the line's own color, the contrast's included, and there as the
    // section under it is.
    let apart = now
        .places
        .iter()
        .position(|place| *place == frame_shape::SET_APART)
        .and_then(|at| now.icons.get(at))
        .map(|icon| {
            div()
                .absolute()
                .top(px(frame_shape::rail_line_top(now.places)))
                .left(px((frame::RAIL - frame::RAIL_LINE) / 2.0))
                .w(px(frame::RAIL_LINE))
                .h(px(1.))
                .bg(color(palette.line))
                .opacity(icon.presence)
        });

    Some(
        div()
            .id("rail")
            .test_support()
            .role(Role::Navigation)
            .aria_label(look.tr("rail"))
            .absolute()
            .top(px(frame::BAND))
            .left_0()
            .bottom_0()
            .w(px(frame::RAIL))
            .children(pill)
            .children(apart)
            .children(buttons)
            .into_any_element(),
    )
}
