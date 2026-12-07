//! The frame every screen is in: the gray that holds the panel, its top
//! band with the status, the brand in its middle, the account and the
//! window's own buttons, and once somebody is signed in the rail of sections
//! at its left.
//!
//! **Four sides only on the way in.** On the screens before anybody is
//! signed in the frame holds the panel on every side; once somebody is, it
//! opens (`state::frame`): the panel meets the window's right and bottom and
//! the frame left of it is the rail.
//!
//! **The band stays and the panel scrolls under it**, showing through: the
//! band is a veil of the frame's color (`frame::VEIL`), which goes on under
//! its edge as a fade (`scroll::edges`), and the panel's sides are shaded
//! inside with the same color. GPUI blurs nothing behind an element, so
//! what is under is seen sharp and dimmed, **and a picture under it lights
//! the band with its colors** (`glow`), as a frosted bar would. Where the
//! system asks for more contrast or less transparency the band is opaque,
//! nothing fades and nothing glows: the lines that outline the panel are
//! what set it apart.
//!
//! **The panel's top corners are painted over what is under them**, in the
//! frame's color, below the band: the panel scrolls with the frame, which
//! takes its own rounded corner up under the band, and GPUI clips to
//! rectangles only, so a picture or a background at a screen's top would
//! square it too.
//!
//! **On Windows 11 the frame lets the system's material through** (Mica
//! Alt, `Look::backdrop`): the root is the frame's veil
//! (`Palette::backdrop`), the panel stays opaque, and the band is clear but
//! for its veil over what scrolls under it, so at rest it is the same
//! material as the sides. The corners are painted in what the veil looks
//! like over the material, since nothing here can paint the material
//! itself. The window is told in this render, from the same look the frame
//! is drawn with, so the two never disagree.
//!
//! **The brand never leaves the middle**: the status and what is right of
//! the brand each get half of what the brand leaves. The status sits at the
//! band's left edge, and is cut short with an ellipsis before it pushes
//! anything.

use std::rc::Rc;

use gpui_kit::base::{Button, ObservedElement, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Bounds, BoxShadow, Canvas, Context, CursorStyle, Decorations, Div, Edges,
    FontWeight, Hsla, MouseButton, NavigationDirection, PathBuilder, ResizeEdge, Role,
    ScrollHandle, Stateful, Window, WindowControlArea, accesskit, canvas, div, fill, point, px,
    size,
};

use super::assets;
use super::lively::Lively;
use super::look::{Backdrop, Look, color, color_at, sp};
use super::parts::{self, icon};
use super::shell::Shell;
use crate::state::frame as frame_shape;
use crate::state::status::Status;
use crate::system::System;
use crate::theme::fonts::{MONO, SANS};
use crate::theme::tokens::{MATERIAL_DARK, MATERIAL_LIGHT, Rgb, Scheme, frame, shape};
use snob_core::telemetry::How;

/// How wide each of the window's buttons is where the app draws them:
/// Windows 11's own caption buttons.
pub const CAPTION_WIDTH: f32 = 46.0;

/// What macOS's own buttons take of the band's left.
const TRAFFIC_LIGHTS: f32 = 78.0;

/// How far the way back sits from the band's left edge, where there are no
/// traffic lights: as far as the account's picture from the right one's
/// buttons.
pub const BACK_FROM_THE_EDGE: f32 = 8.0;

/// How close to the window's edge a press resizes it, where the app is its
/// own decoration.
const RESIZE_EDGE: f32 = 6.0;

/// The time of day `at` on the clock a person reads, as the band says it.
pub fn clock(at: snob_core::Epoch) -> String {
    super::now::on_the_clock(at).strftime("%H:%M").to_string()
}

/// The icon and the words of a status, a moment in it said against `now`.
pub fn status_line(status: &Status, now: snob_core::Epoch, look: &Look) -> (&'static str, String) {
    use crate::state::profile::Side;
    use crate::ui::screens::words::moment_words;
    match status {
        Status::Offline => (assets::OFFLINE, look.tr("status-offline")),
        Status::Paused { until } => (
            assets::PAUSED,
            look.tr_with("status-paused", &[("time", &clock(*until))]),
        ),
        Status::Resuming => (assets::RESUMING, look.tr("status-resuming")),
        Status::Starting => (assets::RESUMING, look.tr("status-starting")),
        Status::Loading => (assets::RESUMING, look.tr("status-loading")),
        Status::Downloading {
            percent: Some(percent),
        } => (
            assets::DOWNLOADING,
            look.tr_with("status-downloading", &[("percent", &percent.to_string())]),
        ),
        Status::Downloading { percent: None } => {
            (assets::DOWNLOADING, look.tr("status-downloading-unknown"))
        }
        Status::Scanning {
            for_the_day: Some(until),
            ..
        } => (
            assets::PAUSED,
            look.tr_with(
                "status-scanning-day",
                &[("when", &moment_words(*until, now, look))],
            ),
        ),
        Status::Scanning {
            resting_until: Some(until),
            ..
        } => (
            assets::PAUSED,
            look.tr_with(
                "status-scanning-resting",
                &[(
                    "until",
                    &crate::ui::screens::words::until_words(*until, now, look),
                )],
            ),
        ),
        Status::Scanning {
            side: Some(side),
            percent: Some(percent),
            ..
        } => {
            let id = match side {
                Side::Followers => "status-scanning-followers",
                Side::Following => "status-scanning-following",
            };
            (
                assets::RESUMING,
                look.tr_with(id, &[("percent", &percent.to_string())]),
            )
        }
        Status::Scanning { .. } => (assets::RESUMING, look.tr("status-scanning")),
        Status::UpdateAvailable => (assets::UPDATE, look.tr("status-update-available")),
    }
}

/// The frame around `screen`.
pub fn render(
    shell: &mut Shell,
    screen: AnyElement,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let look = Look::now(cx).clone();
    let backdrop = look.backdrop();
    if shell.backdrop != backdrop {
        tracing::info!(?backdrop, "the window is laid on another backdrop");
        window.set_background_appearance(backdrop.appearance());
        shell.backdrop = backdrop;
    }
    let palette = look.palette;
    let language = look.texts.language();
    let announced = shell.announced.clone();
    let now = shell.frame_now(window, cx);
    let geometry = frame_shape::geometry(now.openness);
    let [top_left, top_right, bottom_right, bottom_left] = geometry.radii;
    let open = now.openness >= 1.0;
    let itself = shell.scrolls_itself();
    let band = band(shell, &geometry, itself, &look, window, cx);
    // Built before the veils that lift are asked for, which are those no
    // dialog of this frame drew, and drawn over them.
    let mut over = super::menu::render(shell, &look, window, cx);
    over.extend(super::menu::sign_out_question(shell, &look, window, cx));
    over.extend(super::offer::render(shell, &look, window, cx));
    over.extend(super::start_offer::render(shell, &look, window, cx));
    over.extend(super::screens::settings::forget_question(
        shell, &look, window, cx,
    ));
    over.extend(super::screens::settings::recorded_view(
        shell, &look, window, cx,
    ));
    over.extend(super::screens::settings::connect_view(
        shell, &look, window, cx,
    ));
    over.extend(super::screens::settings::key_question(
        shell, &look, window, cx,
    ));
    over.extend(super::overlays::render(shell, &look, window, cx));
    over.extend(super::palette::render(shell, &look, window, cx));
    let lifting = super::arrive::lifting(&look, window);

    div()
        .id("window")
        .role(Role::Group)
        .aria_label(look.tr("window-title"))
        // The language the words are in, so a screen reader says them right.
        .a11y_synthetic_children(move |tree| {
            tree.parent_node().set_language(language);
        })
        .key_context("Snob")
        .on_action(cx.listener(|shell, _: &super::Dismiss, window, cx| {
            shell.dismiss(window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::OpenSettings, window, cx| {
            shell.open_settings(window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::OpenPalette, window, cx| {
            shell.toggle_the_palette(window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::GoBack, window, cx| {
            shell.go_back(window, cx);
        }))
        // The pointer's own back button goes back too, wherever it is.
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            cx.listener(|shell, _, window, cx| shell.go_back(window, cx)),
        )
        .relative()
        .size_full()
        .bg(ground(&look))
        .font_family(SANS)
        .text_size(sp(15.))
        .text_color(color(palette.text))
        // How the person acts, for the control it reaches to be recorded
        // with, heard before anything else: what was pressed or typed is
        // not kept.
        .child(super::input::heard(How::Click, true))
        // Before the panel, so Tab comes to the sections first.
        .children(super::rail::render(&now, &look, cx))
        .child(
            div()
                .id("content")
                .absolute()
                .inset_0()
                // A screen that scrolls on its own holds the panel still.
                .when(!itself, |content| {
                    content.overflow_y_scroll().track_scroll(&shell.scroll)
                })
                .child(
                    div()
                        .when(itself, |inside| inside.h_full())
                        .when(!itself, |inside| inside.min_h_full())
                        .flex()
                        .flex_col()
                        .pt(px(frame::BAND))
                        .pl(px(geometry.left))
                        .pr(px(geometry.right))
                        .pb(px(geometry.bottom))
                        .child(
                            div()
                                .id("panel")
                                .test_support()
                                .role(Role::Main)
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .bg(color(palette.panel))
                                .rounded_tl(px(top_left))
                                .rounded_tr(px(top_right))
                                .rounded_br(px(bottom_right))
                                .rounded_bl(px(bottom_left))
                                .overflow_hidden()
                                // Outlined where the frame is around it: on
                                // every side, or, open, where the rail and
                                // the band are.
                                .when(look.settings.more_contrast, |panel| {
                                    let panel = panel.border_color(color(palette.line));
                                    if open {
                                        panel.border_t_1().border_l_1()
                                    } else {
                                        panel.border_1()
                                    }
                                })
                                .child(screen),
                        ),
                ),
        )
        .children(sides(&geometry, &look))
        .child(corners(&geometry, &look))
        // A screen that scrolls on its own fades its own edges.
        .children(
            super::scroll::edges(
                &shell.scroll,
                Edges {
                    top: px(frame::BAND),
                    right: px(geometry.right),
                    bottom: px(geometry.bottom),
                    left: px(geometry.left),
                },
                &look,
            )
            .filter(|_| !itself),
        )
        .child(band)
        .children(lifting)
        .children(over)
        // What a screen reader is told that no control says: a status that
        // changed, an error, the welcome. Not drawn.
        .child(
            div()
                .id("announcements")
                .test_support()
                .role(Role::Status)
                .aria_label(announced)
                .a11y_synthetic_children(|tree| {
                    tree.parent_node().set_live(accesskit::Live::Polite);
                })
                .absolute()
                .size(px(1.))
                .overflow_hidden(),
        )
        .children(resize_edges(window))
}

/// What the frame is painted in: its color, or its veil over the material.
fn ground(look: &Look) -> Hsla {
    match look.backdrop() {
        Backdrop::Opaque => color(look.palette.frame),
        Backdrop::Mica => color_at(look.palette.backdrop.color, look.palette.backdrop.alpha()),
    }
}

/// The color of what is outside the panel's round top corners: the frame's,
/// or, on the material, what its veil looks like over the material's own
/// color, which no tint of a wallpaper moves far from the veil round it
/// (the tokens' tests).
fn corner_color(look: &Look) -> Rgb {
    match look.backdrop() {
        Backdrop::Opaque => look.palette.frame,
        Backdrop::Mica => look.palette.backdrop.over(match look.scheme {
            Scheme::Light => MATERIAL_LIGHT,
            Scheme::Dark => MATERIAL_DARK,
        }),
    }
}

/// The shadow inside the panel's left and right sides, over what it shows,
/// so content dissolves toward the frame. Its box reaches past the panel's
/// top and bottom, where the band covers it, the window ends or it lies on
/// the frame's own color, so the shadow is the sides' alone. On the
/// material, where the band and the frame let it through, it is cut at the
/// panel's top and bottom instead. No room, no press, no accessibility node.
fn sides(geometry: &frame_shape::Geometry, look: &Look) -> Option<Div> {
    if !look.translucent() {
        return None;
    }
    let past = 3.0 * frame::SIDE_SHADOW_BLUR;
    let shade = div()
        .absolute()
        .left(px(geometry.left))
        .right(px(geometry.right))
        .shadow(vec![
            BoxShadow::new(
                px(0.),
                px(0.),
                color_at(look.palette.frame, frame::SIDE_SHADOW_ALPHA),
            )
            .blur_radius(px(frame::SIDE_SHADOW_BLUR))
            .inset(),
        ]);
    Some(match look.backdrop() {
        Backdrop::Opaque => shade
            .top(px(frame::BAND - past))
            .bottom(px(geometry.bottom - past)),
        Backdrop::Mica => div()
            .absolute()
            .top(px(frame::BAND))
            .bottom(px(geometry.bottom))
            .left_0()
            .right_0()
            .overflow_hidden()
            .child(shade.top(px(-past)).bottom(px(-past))),
    })
}

/// What is outside the panel's round top corners, in the frame's color, over
/// whatever the screen draws there and fixed under the band: the panel's own
/// corners go with its scroll and are cut square by what it shows. Takes no
/// room and no press.
fn corners(geometry: &frame_shape::Geometry, look: &Look) -> Canvas<()> {
    let color = corner_color(look);
    let (left, right) = (geometry.left, geometry.right);
    let [top_left, top_right, ..] = geometry.radii;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let top = bounds.origin.y + px(frame::BAND);
            for (radius, x, leftward) in [
                (top_left, bounds.origin.x + px(left), false),
                (top_right, bounds.right() - px(right), true),
            ] {
                if radius < 0.5 {
                    continue;
                }
                let (edge, reach) = (px(radius), if leftward { -1. } else { 1. });
                let mut path = PathBuilder::fill();
                path.move_to(point(x, top));
                path.line_to(point(x + edge * reach, top));
                path.arc_to(
                    point(edge, edge),
                    px(0.),
                    false,
                    leftward,
                    point(x, top + edge),
                );
                path.close();
                if let Ok(path) = path.build() {
                    window.paint_path(path, color_at(color, 1.0));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

/// On the material, the band's veil over what of the panel has scrolled
/// under it, and nothing over the rest: at rest the band is the material
/// the sides are, and what goes under it is veiled as it is on an opaque
/// frame. Read from the scroll as it is painted. No room, no press, no
/// accessibility node.
fn veil_under_the_band(
    scroll: &ScrollHandle,
    geometry: &frame_shape::Geometry,
    look: &Look,
) -> Canvas<()> {
    let scroll = scroll.clone();
    let (left, right) = (geometry.left, geometry.right);
    let veil = color_at(look.palette.frame, frame::VEIL);
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let under = (-scroll.offset().y).clamp(px(0.), px(frame::BAND));
            let width = bounds.size.width - px(left + right);
            if under <= px(0.) || width <= px(0.) {
                return;
            }
            window.paint_quad(fill(
                Bounds::new(
                    point(
                        bounds.origin.x + px(left),
                        bounds.origin.y + px(frame::BAND) - under,
                    ),
                    size(width, under),
                ),
                veil,
            ));
        },
    )
    .absolute()
    .inset_0()
}

fn band(
    shell: &mut Shell,
    geometry: &frame_shape::Geometry,
    itself: bool,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> ObservedElement<Stateful<Div>> {
    let palette = look.palette;
    let on_the_material = look.backdrop() == Backdrop::Mica;

    let said_at = super::now::of(cx);
    let status = shell
        .status()
        .map(|status| status_line(status, said_at, look));
    let status = div()
        .id("status")
        .test_support()
        .role(Role::Status)
        .aria_label(
            status
                .as_ref()
                .map(|(_, said)| said.clone())
                .unwrap_or_default(),
        )
        .min_w_0()
        .flex()
        .items_center()
        .gap(sp(6.))
        .text_size(sp(12.5))
        .text_color(color(palette.secondary))
        .when_some(status, |line, (drawing, said)| {
            line.child(icon(drawing, 14.).text_color(color(palette.secondary)))
                .child(div().min_w_0().truncate().child(said))
        });

    let brand = div()
        .id("brand")
        .test_support()
        .role(Role::Label)
        .aria_label(look.tr("brand"))
        .aria_value(look.tr("brand"))
        .flex_none()
        .font_family(MONO)
        .font_weight(FontWeight::BOLD)
        .italic()
        .text_size(px(18.))
        .text_color(color(palette.accent))
        .child(look.tr("brand"));

    // Each side is half of what the brand leaves, whatever is in it: what
    // a side holds is padded inside it, since padding of its own would be
    // width the other side does not have.
    let side = || {
        div()
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .flex()
            .items_center()
    };
    // The way back at the band's far left once somebody is signed in, and
    // the status after it, wherever the brand is.
    let back = back(shell, look, cx);
    let left = side().justify_start().child(
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(match (cfg!(target_os = "macos"), back.is_some()) {
                (true, _) => TRAFFIC_LIGHTS,
                (false, true) => BACK_FROM_THE_EDGE,
                (false, false) => frame::SIDE,
            }))
            .pr(px(14.))
            .children(back)
            .child(status),
    );

    let right = side()
        .justify_end()
        .when(look.testing, |right| {
            right.child(
                div()
                    .id("test-badge")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(look.tr("test-badge"))
                    .aria_value(look.tr("test-badge"))
                    .flex_none()
                    .ml(px(14.))
                    .mr(px(12.))
                    .px(px(6.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(color(palette.control_line))
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(11.))
                    .text_color(color(palette.text))
                    .child(look.tr("test-badge")),
            )
        })
        .children(account(shell, look, cx))
        .children(caption_buttons(look, &shell.system, window));

    div()
        .id("band")
        .test_support()
        .role(Role::Banner)
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(frame::BAND))
        .when(!on_the_material, |band| {
            band.bg(color_at(
                palette.frame,
                if look.translucent() { frame::VEIL } else { 1.0 },
            ))
        })
        .when(look.settings.more_contrast, |band| {
            band.border_b_1().border_color(color(palette.line))
        })
        .flex()
        .items_center()
        // A screen that scrolls on its own holds the panel under the band.
        .when(on_the_material && !itself, |band| {
            band.child(veil_under_the_band(&shell.scroll, geometry, look))
        })
        // The light of what goes under the band, under everything in it.
        .children(shell.glow.band())
        // What the window is dragged by: under everything else in the band
        // and a sibling of the buttons, which is what lets Windows show its
        // snap layouts over the one that maximizes.
        .child(drag_area())
        .child(left)
        .child(brand)
        .child(right)
}

/// The part of the band the window is moved by, and maximized by with a
/// double click where the system does that.
fn drag_area() -> Stateful<Div> {
    let area = div().id("band-drag").absolute().inset_0();
    if cfg!(target_os = "windows") {
        area.window_control_area(WindowControlArea::Drag)
    } else {
        area.on_mouse_down(MouseButton::Left, |event, window, _| {
            if event.click_count == 2 {
                if cfg!(target_os = "macos") {
                    window.titlebar_double_click();
                } else {
                    window.zoom_window();
                }
            } else {
                window.start_window_move();
            }
        })
    }
}

/// The account in use, where its menu can be opened: its picture, right of
/// the brand, which opens the menu.
/// The way back over the steps taken, at the band's far left once somebody
/// is signed in: there, and dimmed, when there is no step to go back to, so
/// the status beside it never moves.
fn back(shell: &Shell, look: &Look, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if !shell.has_a_menu() {
        return None;
    }
    let palette = look.palette;
    let can = shell.can_go_back();
    let label = look.tr("back");
    let tip = label.clone();
    Some(
        Button::new("band-back")
            .accessibility_label(label)
            .disabled(!can)
            .occlude()
            .flex_none()
            .size(px(shape::MIN_TARGET + 6.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(shape::CONTROL_RADIUS))
            .focus_visible(parts::focus_ring(&palette))
            .when(can, |button| {
                button.cursor_pointer().child(Lively::tint(&palette, 0.07))
            })
            .aria_keyshortcuts(super::keys::BACK.aria)
            .tooltip(parts::tip_with_keys(tip, super::keys::BACK))
            // The frame's, as the rail's drawings are: not the text's size.
            .child(
                icon(assets::BACK, 16.)
                    .size(px(16.))
                    .text_color(color(if can {
                        palette.text
                    } else {
                        palette.disabled_text
                    })),
            )
            .on_click(cx.listener(|shell, _, window, cx| shell.go_back(window, cx)))
            .into_any_element(),
    )
}

fn account(shell: &mut Shell, look: &Look, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if !shell.has_a_menu() {
        return None;
    }
    let account = shell.active()?;
    let palette = look.palette;
    let size = shape::MIN_TARGET + 6.;
    Some(
        Button::new("account")
            .accessibility_label(look.tr("account-menu"))
            .aria_expanded(shell.menu.is_some())
            .track_focus(&shell.account_button)
            .occlude()
            .flex_none()
            .mr(px(if cfg!(target_os = "macos") {
                frame::SIDE
            } else {
                10.
            }))
            .size(px(size))
            .rounded_full()
            .cursor_pointer()
            .focus_visible(parts::focus_ring(&palette))
            .on_click(cx.listener(|shell, _, window, cx| shell.toggle_the_menu(window, cx)))
            .child(
                div()
                    .id("account-photo")
                    .test_support()
                    .role(Role::Image)
                    .aria_label(parts::photo_label(account, look))
                    .child(parts::avatar(
                        account,
                        size,
                        look,
                        parts::shown_of(shell.pictures_shown(), account),
                    )),
            )
            .into_any_element(),
    )
}

/// One of the window's own buttons, where the app draws it.
fn caption(
    id: &'static str,
    label: String,
    area: WindowControlArea,
    look: &Look,
    system: &Rc<dyn System>,
    act: fn(&dyn System, &mut Window),
) -> ObservedElement<Stateful<Div>> {
    let palette = look.palette;
    let close = area == WindowControlArea::Close;
    // Windows 11's own: a wash of the text's color, and its red under the
    // button that closes.
    let (hover, hover_text) = if close {
        (color(Rgb::hex(0xc42b1c)), color(Rgb::hex(0xffffff)))
    } else {
        (color_at(palette.text, 0.08), color(palette.text))
    };
    div()
        .id(id)
        .test_support()
        .role(Role::Button)
        .aria_label(label)
        .occlude()
        .flex_none()
        .w(px(CAPTION_WIDTH))
        .h(px(frame::BAND))
        .flex()
        .items_center()
        .justify_center()
        .text_color(color(palette.text))
        .hover(move |style| style.bg(hover).text_color(hover_text))
        // Windows acts on a press over one of these areas itself; the click
        // is how a screen reader, and every other system, presses it.
        .window_control_area(area)
        .on_click({
            let system = Rc::clone(system);
            move |_, window, _| act(&*system, window)
        })
}

/// The window's own buttons, on the systems where the app draws them: on
/// macOS they are the system's, at the band's left. **Minimizing and
/// maximizing are asked of the system**, however the button is pressed, so
/// a test build's hidden window stays off the screen.
fn caption_buttons(
    look: &Look,
    system: &Rc<dyn System>,
    window: &mut Window,
) -> Vec<ObservedElement<Stateful<Div>>> {
    if cfg!(target_os = "macos") {
        return Vec::new();
    }
    let maximized = window.is_maximized();
    let (zoom_label, zoom_drawing, zoom_glyph) = if maximized {
        ("window-restore", assets::WINDOW_RESTORE, "\u{e923}")
    } else {
        ("window-maximize", assets::WINDOW_MAXIMIZE, "\u{e922}")
    };
    let button =
        |id, label: &str, area, drawing, glyph: &str, act: fn(&dyn System, &mut Window)| {
            let button = caption(id, look.tr(label), area, look, system, act);
            if cfg!(target_os = "windows") {
                // The system's own glyphs, from the font Windows 11 draws its
                // caption buttons with.
                button
                    .font_family("Segoe Fluent Icons")
                    .text_size(px(10.))
                    .child(glyph.to_string())
            } else {
                button.child(icon(drawing, 16.))
            }
        };
    vec![
        button(
            "window-minimize",
            "window-minimize",
            WindowControlArea::Min,
            assets::WINDOW_MINIMIZE,
            "\u{e921}",
            |system, window| system.minimize(window),
        ),
        button(
            "window-zoom",
            zoom_label,
            WindowControlArea::Max,
            zoom_drawing,
            zoom_glyph,
            |system, window| system.zoom(window),
        ),
        button(
            "window-close",
            "window-close",
            WindowControlArea::Close,
            assets::WINDOW_CLOSE,
            "\u{e8bb}",
            |_, window| window.remove_window(),
        ),
    ]
}

/// The edges a window is resized by where the app is its own decoration (a
/// Linux desktop that draws none over the content): eight strips nobody
/// sees, each with the pointer that says what it does.
fn resize_edges(window: &mut Window) -> Vec<Stateful<Div>> {
    if !matches!(window.window_decorations(), Decorations::Client { .. }) || window.is_maximized() {
        return Vec::new();
    }
    let strip = |id: &'static str, edge: ResizeEdge, cursor: CursorStyle| {
        div()
            .id(id)
            .absolute()
            .occlude()
            .cursor(cursor)
            .on_mouse_down(MouseButton::Left, move |_, window, _| {
                window.start_window_resize(edge);
            })
    };
    let (thin, corner) = (px(RESIZE_EDGE), px(RESIZE_EDGE * 2.));
    vec![
        strip("resize-top", ResizeEdge::Top, CursorStyle::ResizeUpDown)
            .top_0()
            .left(corner)
            .right(corner)
            .h(thin),
        strip(
            "resize-bottom",
            ResizeEdge::Bottom,
            CursorStyle::ResizeUpDown,
        )
        .bottom_0()
        .left(corner)
        .right(corner)
        .h(thin),
        strip(
            "resize-left",
            ResizeEdge::Left,
            CursorStyle::ResizeLeftRight,
        )
        .left_0()
        .top(corner)
        .bottom(corner)
        .w(thin),
        strip(
            "resize-right",
            ResizeEdge::Right,
            CursorStyle::ResizeLeftRight,
        )
        .right_0()
        .top(corner)
        .bottom(corner)
        .w(thin),
        strip(
            "resize-top-left",
            ResizeEdge::TopLeft,
            CursorStyle::ResizeUpLeftDownRight,
        )
        .top_0()
        .left_0()
        .size(corner),
        strip(
            "resize-top-right",
            ResizeEdge::TopRight,
            CursorStyle::ResizeUpRightDownLeft,
        )
        .top_0()
        .right_0()
        .size(corner),
        strip(
            "resize-bottom-left",
            ResizeEdge::BottomLeft,
            CursorStyle::ResizeUpRightDownLeft,
        )
        .bottom_0()
        .left_0()
        .size(corner),
        strip(
            "resize-bottom-right",
            ResizeEdge::BottomRight,
            CursorStyle::ResizeUpLeftDownRight,
        )
        .bottom_0()
        .right_0()
        .size(corner),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Settings;

    #[test]
    fn a_status_is_said_in_words_with_its_numbers() {
        let look = Look::of(
            Settings {
                locale: "es".into(),
                ..Settings::default()
            },
            false,
        );
        let now = snob_core::Epoch::new(1_800_000_000);
        assert_eq!(
            status_line(&Status::Offline, now, &look).1,
            "Sin conexión a Internet" // i18n-allow
        );
        assert_eq!(
            status_line(&Status::Downloading { percent: Some(63) }, now, &look).1,
            "Descargando actualización · 63 %" // i18n-allow
        );
        let paused = status_line(&Status::Paused { until: now }, now, &look).1;
        let time = clock(now);
        assert_eq!(time.len(), 5, "{time}");
        assert!(paused.ends_with(&time), "{paused}");
        let scanning = Status::Scanning {
            side: Some(crate::state::profile::Side::Following),
            percent: Some(37),
            resting_until: None,
            for_the_day: None,
        };
        assert_eq!(
            status_line(&scanning, now, &look).1,
            "Leyendo seguidos, 37 %" // i18n-allow
        );
    }

    /// A test build's clock is in UTC.
    #[cfg(feature = "testing")]
    #[test]
    fn a_scan_s_rest_ending_at_one_o_clock_is_said_in_the_singular_hour() {
        let at = |moment: &str| {
            let at = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", moment).unwrap();
            snob_core::Epoch::new(
                jiff::tz::TimeZone::UTC
                    .to_timestamp(at)
                    .unwrap()
                    .as_second(),
            )
        };
        let resting = Status::Scanning {
            side: Some(crate::state::profile::Side::Followers),
            percent: Some(40),
            resting_until: Some(at("2026-09-22 01:05")),
            for_the_day: None,
        };
        let now = at("2026-09-22 00:55");
        for (locale, said) in [
            ("en", "Scan resting as a person would, until 01:05"),
            (
                "es",
                "Escaneo en descanso, como haría una persona, hasta la 01:05", // i18n-allow
            ),
        ] {
            let look = Look::of(
                Settings {
                    locale: locale.into(),
                    ..Settings::default()
                },
                false,
            );
            let (icon, words) = status_line(&resting, now, &look);
            assert_eq!(words, said);
            assert_eq!(icon, assets::PAUSED);
        }
    }
}
