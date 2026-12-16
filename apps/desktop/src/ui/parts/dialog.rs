//! A dialog over the window: its veil, and on the glass a header (a drawing
//! in a tile, the title, a line under it, a close button), what it holds,
//! scrolling where the window is short, and its answers at the foot, the
//! one that does it last. **Focus stays inside it** (the caller's trap),
//! **the close button does what Cancel does**, and it comes in on a spring
//! and leaves a short trace (`ui::arrive`).
//!
//! **Every dialog of the app is this one shape**, its ids the caller's, so
//! the tests and the harness that name them keep doing so. What it is laid
//! on is a [`Card`]: the veil, the glass, the arrival and the role. The
//! settings, which are two panes and no header, body and answers, are laid
//! on the same card (`screens::settings`).

use gpui_kit::base::{FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, FontWeight, MouseButton,
    MouseDownEvent, Role, ScrollHandle, SharedString, Window, div, px, relative,
};

use super::{close_button, glass, icon, room_for_focus, said, scrollbar_round_room};
use crate::theme::tokens::{frame, shape};
use crate::ui::look::{Look, color, color_at, sp};

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
type OnPress = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

/// The room at a dialog's sides.
const SIDE: f32 = 24.0;

/// The button at a dialog's corner.
struct Close {
    id: ElementId,
    name: String,
    on: OnClick,
    focus: Option<FocusHandle>,
}

/// A dialog, built and then drawn with [`Dialog::render`].
#[must_use]
pub struct Dialog {
    id: &'static str,
    title: String,
    /// What the dialog is called, where it is not its title.
    label: Option<String>,
    subtitle: Option<String>,
    drawing: Option<&'static str>,
    /// What a screen reader reads after its name.
    description: Option<String>,
    alert: bool,
    /// Logical pixels at the default text size.
    width: f32,
    least_width: Option<f32>,
    /// The share of the window's height it may take; all of it by default.
    max_height: Option<f32>,
    body: Vec<AnyElement>,
    scroll: Option<(ScrollHandle, &'static str)>,
    answers: Vec<AnyElement>,
    close: Option<Close>,
    outside: Option<OnPress>,
    trap: FocusHandle,
    title_id: ElementId,
    body_id: ElementId,
    backdrop_id: ElementId,
    trap_id: ElementId,
}

impl FluentBuilder for Dialog {}

impl Dialog {
    /// A dialog known by `id`, headed `title`, whose focus `trap` keeps.
    pub fn new(id: &'static str, title: impl Into<String>, trap: &FocusHandle) -> Self {
        let named = |part: &str| ElementId::from(SharedString::from(format!("{id}-{part}")));
        Self {
            id,
            title: title.into(),
            label: None,
            subtitle: None,
            drawing: None,
            description: None,
            alert: false,
            width: 460.0,
            least_width: None,
            max_height: None,
            body: Vec::new(),
            scroll: None,
            answers: Vec::new(),
            close: None,
            outside: None,
            trap: trap.clone(),
            title_id: named("title"),
            body_id: named("body"),
            backdrop_id: named("backdrop"),
            trap_id: named("answers"),
        }
    }

    /// A line under the title.
    pub fn subtitle(mut self, text: impl Into<String>) -> Self {
        self.subtitle = Some(text.into());
        self
    }

    /// The drawing in a tile before the title.
    pub fn drawing(mut self, drawing: &'static str) -> Self {
        self.drawing = Some(drawing);
        self
    }

    /// A question that asks for an answer before anything else: an alert
    /// dialog, `description` read after its name.
    pub fn alert(mut self, description: impl Into<String>) -> Self {
        self.alert = true;
        self.description = Some(description.into());
        self
    }

    /// An alert dialog whose name says it all.
    pub fn asks_first(mut self) -> Self {
        self.alert = true;
        self
    }

    /// What a screen reader reads after its name.
    pub fn described(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// What it is called, where that is not its title.
    pub fn named(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// The least it narrows to, past which it is the window that is short.
    pub fn least_width(mut self, width: f32) -> Self {
        self.least_width = Some(width);
        self
    }

    pub fn max_height(mut self, share: f32) -> Self {
        self.max_height = Some(share);
        self
    }

    pub fn body(mut self, body: impl IntoIterator<Item = AnyElement>) -> Self {
        self.body.extend(body);
        self
    }

    /// Its body scrolls by `handle` where the window is too low for it, its
    /// bar (`scrollbar`) shown while there is more.
    pub fn scrolls(mut self, handle: &ScrollHandle, scrollbar: &'static str) -> Self {
        self.scroll = Some((handle.clone(), scrollbar));
        self
    }

    pub fn answers(mut self, answers: impl IntoIterator<Item = AnyElement>) -> Self {
        self.answers.extend(answers);
        self
    }

    /// The X at its corner, which does `on`: what its Cancel does. Named
    /// "Close" and the title unless `name` says otherwise.
    pub fn close(
        mut self,
        name: Option<String>,
        on: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.close = Some(Close {
            id: SharedString::from(format!("{}-dismiss", self.id)).into(),
            name: name.unwrap_or_default(),
            on: Box::new(on),
            focus: None,
        });
        self
    }

    /// The X known by `id`, holding `focus`: for a dialog whose one answer
    /// is to close, where the X is that answer.
    pub fn close_as(mut self, id: impl Into<ElementId>, focus: &FocusHandle) -> Self {
        if let Some(close) = &mut self.close {
            close.id = id.into();
            close.focus = Some(focus.clone());
        }
        self
    }

    /// A press on the veil, outside the dialog.
    pub fn outside(
        mut self,
        on: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.outside = Some(Box::new(on));
        self
    }

    pub fn title_id(mut self, id: impl Into<ElementId>) -> Self {
        self.title_id = id.into();
        self
    }

    pub fn body_id(mut self, id: impl Into<ElementId>) -> Self {
        self.body_id = id.into();
        self
    }

    pub fn backdrop_id(mut self, id: impl Into<ElementId>) -> Self {
        self.backdrop_id = id.into();
        self
    }

    pub fn trap_id(mut self, id: impl Into<ElementId>) -> Self {
        self.trap_id = id.into();
        self
    }

    /// The veil and the dialog on it, arriving (`arrive::dialog`).
    pub fn render(self, look: &Look, window: &Window) -> AnyElement {
        let palette = look.palette;
        let Dialog {
            id,
            title,
            label,
            subtitle,
            drawing,
            description,
            alert,
            width,
            least_width,
            max_height,
            body,
            scroll,
            answers,
            close,
            outside,
            trap,
            title_id,
            body_id,
            backdrop_id,
            trap_id,
        } = self;

        let heading = div()
            .id(title_id)
            .test_support()
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(title.clone())
            .font_weight(FontWeight::BOLD)
            .text_size(sp(18.))
            .line_height(sp(26.))
            .text_color(color(palette.text))
            .child(title.clone());
        let close = close.map(|close| {
            let name = if close.name.is_empty() {
                look.tr_with("dialog-close", &[("title", &title)])
            } else {
                close.name
            };
            let on = close.on;
            close_button(close.id, name, look)
                .when_some(close.focus, |button, focus| button.track_focus(&focus))
                .mt(sp(-2.))
                .mr(sp(-6.))
                .on_click(move |event, window, cx| on(event, window, cx))
        });
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(sp(12.))
            .px(sp(SIDE))
            .pt(sp(20.))
            .pb(sp(14.))
            .children(drawing.map(|drawing| tile(drawing, look)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(sp(2.))
                    .child(heading)
                    .children(subtitle.map(|subtitle| {
                        div()
                            .text_size(sp(13.))
                            .line_height(sp(19.))
                            .text_color(color(palette.secondary))
                            .child(said(SharedString::from(format!("{id}-subtitle")), subtitle))
                    })),
            )
            .children(close);

        let held = (!body.is_empty()).then(|| match scroll {
            Some((handle, scrollbar)) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .px(sp(SIDE))
                .pb(sp(16.))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(room_for_focus(
                            div()
                                .id(body_id)
                                .test_support()
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&handle)
                                .flex()
                                .flex_col()
                                .gap(sp(14.))
                                .children(body),
                        ))
                        .child(scrollbar_round_room(
                            scrollbar,
                            &handle,
                            sp(SIDE - 4.),
                            look,
                        )),
                ),
            None => div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .gap(sp(14.))
                .px(sp(SIDE))
                .pb(sp(16.))
                .children(body),
        });
        let foot = (!answers.is_empty()).then(|| {
            div()
                .flex_none()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(sp(10.))
                .px(sp(SIDE))
                .py(sp(16.))
                .border_t_1()
                .border_color(glass::edge(look))
                .children(answers)
        });
        // The glass's outline is a pixel inside the card; the content keeps
        // clear of it.
        let content = div()
            .relative()
            .min_h_0()
            .max_h_full()
            .p(px(1.))
            .flex()
            .flex_col()
            .child(header)
            .children(held)
            .children(foot)
            .focus_trap(trap_id, &trap);

        Card {
            id,
            label: label.unwrap_or(title),
            description,
            alert,
            width,
            least_width,
            height: None,
            max_height,
            outside,
            backdrop_id,
        }
        .render(content, look, window)
    }
}

/// What a dialog is laid on: the veil over the window, and on it a card on
/// the glass that keeps the pointer from what is under it, arriving
/// (`arrive::dialog`). What the card holds, and the focus it keeps, are the
/// caller's.
#[must_use]
pub struct Card {
    id: &'static str,
    label: String,
    description: Option<String>,
    alert: bool,
    /// Logical pixels at the default text size.
    width: f32,
    least_width: Option<f32>,
    /// How tall it is whatever it holds, where the window leaves the room.
    height: Option<f32>,
    /// The share of the window's height it may take; all of it by default.
    max_height: Option<f32>,
    outside: Option<OnPress>,
    backdrop_id: ElementId,
}

impl Card {
    /// A card known by `id`, which a screen reader calls `label`.
    pub fn new(id: &'static str, label: impl Into<String>) -> Self {
        Self {
            id,
            label: label.into(),
            description: None,
            alert: false,
            width: 460.0,
            least_width: None,
            height: None,
            max_height: None,
            outside: None,
            backdrop_id: SharedString::from(format!("{id}-backdrop")).into(),
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// As tall as this whatever it holds, so what it shows can change
    /// without the card changing size; less where the window is lower.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// A press on the veil, outside the card.
    pub fn outside(
        mut self,
        on: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.outside = Some(Box::new(on));
        self
    }

    /// The veil and the card on it, holding `content`.
    pub fn render(self, content: impl IntoElement, look: &Look, window: &Window) -> AnyElement {
        let palette = look.palette;
        let Card {
            id,
            label,
            description,
            alert,
            width,
            least_width,
            height,
            max_height,
            outside,
            backdrop_id,
        } = self;
        let arrival = crate::ui::arrive::dialog(id, look, window);
        let card = div()
            .id(id)
            .test_support()
            .role(if alert {
                Role::AlertDialog
            } else {
                Role::Dialog
            })
            .aria_label(label)
            .when_some(description, |card, description| {
                card.aria_description(description)
            })
            .occlude()
            .relative()
            .w(sp(width))
            .when_some(least_width, |card, least| card.min_w(sp(least)))
            .max_w_full()
            .when_some(height, |card, height| card.h(sp(height)))
            .map(|card| match max_height {
                Some(share) => card.max_h(relative(share)),
                None => card.max_h_full(),
            })
            .flex()
            .flex_col()
            .text_color(color(palette.text))
            .child(glass::layer(id, arrival, look))
            .child(content);
        div()
            .id(backdrop_id)
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(frame::SIDE * 2.))
            // Below the band, which holds the window's own buttons.
            .pt(px(frame::BAND + frame::SIDE))
            .bg(arrival.veil(id, &palette, window))
            .when_some(outside, |veil, on| {
                veil.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    on(event, window, cx)
                })
            })
            .child(arrival.lands(card))
            .into_any_element()
    }
}

/// The tile a dialog's drawing is in: the glass's wash and its edge, the
/// drawing in the text's color.
fn tile(drawing: &'static str, look: &Look) -> Div {
    let palette = look.palette;
    let g = glass::of(look);
    div()
        .flex_none()
        .size(sp(32.))
        .rounded(px(shape::CONTROL_RADIUS + 2.))
        .border_1()
        .border_color(color_at(g.edge, g.edge_alpha))
        .bg(if look.translucent() {
            color_at(palette.text, g.wash * 1.5)
        } else {
            color(palette.frame)
        })
        .flex()
        .items_center()
        .justify_center()
        .child(icon(drawing, 18.).text_color(color(palette.text)))
}

/// A dialog's paragraph: secondary text, a label a screen reader and a
/// test find by `id`.
pub fn paragraph(id: impl Into<ElementId>, text: impl Into<SharedString>, look: &Look) -> Div {
    let text = text.into();
    div()
        .text_size(sp(14.))
        .line_height(sp(21.))
        .text_color(color(look.palette.secondary))
        .child(
            div()
                .id(id)
                .test_support()
                .role(Role::Label)
                .aria_label(text.clone())
                .child(text),
        )
}
