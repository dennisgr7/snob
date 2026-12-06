//! A key as it is drawn on the keyboard: a cap with the key's name in the
//! mono font, never a control by itself. **A screen reader is told keys by
//! the control they belong to** (`aria-keyshortcuts`, from `ui::keys`), so a
//! cap is no node of its own.

use gpui_kit::prelude::*;
use gpui_kit::{Div, SharedString, div, px};

use crate::theme::fonts::MONO;
use crate::theme::tokens::shape;
use crate::ui::look::{Look, color, sp};

/// One cap.
pub fn cap(key: &'static str, look: &Look) -> Div {
    let palette = look.palette;
    // Under more contrast the line is already the text's color.
    let outline = if look.settings.more_contrast {
        palette.control_line
    } else {
        palette.line
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .min_w(sp(shape::KEY))
        .h(sp(shape::KEY))
        .px(sp(5.))
        .rounded(px(shape::KEY_RADIUS))
        .border_1()
        .border_color(color(outline))
        .bg(super::glass::wash(look))
        .font_family(MONO)
        .text_size(sp(shape::MIN_TEXT))
        .line_height(sp(shape::MIN_TEXT))
        .text_color(color(palette.secondary))
        .child(key)
}

/// The caps of a shortcut, side by side.
pub fn caps(keys: &[&'static str], look: &Look) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(sp(3.))
        .children(keys.iter().map(|key| cap(key, look)))
}

/// A legend's entry: caps and what they do, for a footer.
pub fn hint(keys: &[&'static str], label: impl Into<SharedString>, look: &Look) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(sp(6.))
        .child(caps(keys, look))
        .child(
            div()
                .text_size(sp(shape::MIN_TEXT))
                .text_color(color(look.palette.secondary))
                .child(label.into()),
        )
}
