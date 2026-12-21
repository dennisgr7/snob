use std::rc::Rc;

use gpui_kit::base::{Button, ObservedElement, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Canvas, Context, CursorStyle, Decorations, Div, FontWeight, Hsla, MouseButton,
    NavigationDirection, PathBuilder, ResizeEdge, Role, Stateful, Window, WindowControlArea,
    accesskit, canvas, div, point, px,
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
use crate::theme::tokens::{Rgb, frame, shape};
use snob_core::telemetry::How;

pub const CAPTION_WIDTH: f32 = 46.0;

const TRAFFIC_LIGHTS: f32 = 78.0;

pub const BACK_FROM_THE_EDGE: f32 = 8.0;

const RESIZE_EDGE: f32 = 6.0;

pub fn clock(at: snob_core::Epoch) -> String {
    super::now::on_the_clock(at).strftime("%H:%M").to_string()
}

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
        Status::LoadingReels => (assets::RESUMING, look.tr("reels-loading")),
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

pub fn render(
    shell: &mut Shell,
    screen: AnyElement,
    settings: Option<AnyElement>,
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
    let on_the_material = backdrop == Backdrop::Mica;
    let band = band(shell, &look, window, cx);
    let mut over: Vec<AnyElement> = Vec::new();
    over.extend(super::offer::render(shell, &look, window, cx));
    over.extend(super::start_offer::render(shell, &look, window, cx));
    over.extend(super::overlays::render(shell, &look, window, cx));
    over.extend(settings);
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
    over.extend(super::screens::settings::allow_question(
        shell, &look, window, cx,
    ));
    over.extend(super::menu::render(shell, &look, window, cx));
    over.extend(super::menu::sign_out_question(shell, &look, window, cx));
    over.extend(super::palette::render(shell, &look, window, cx));
    let lifting = super::arrive::lifting(&look, window);

    div()
        .id("window")
        .role(Role::Group)
        .aria_label(look.tr("window-title"))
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
        .on_action(cx.listener(|shell, _: &super::GoForward, window, cx| {
            shell.go_forward(window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::Find, window, cx| {
            shell.find(window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::Reload, window, cx| {
            shell.reload(window, cx);
        }))
        .on_action(cx.listener(|_, _: &super::CloseWindow, window, _| {
            window.remove_window();
        }))
        .on_action(cx.listener(|shell, _: &super::GoFirst, window, cx| {
            shell.go_to_section(0, window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::GoSecond, window, cx| {
            shell.go_to_section(1, window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::GoThird, window, cx| {
            shell.go_to_section(2, window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::GoFourth, window, cx| {
            shell.go_to_section(3, window, cx);
        }))
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Back),
            cx.listener(|shell, _, window, cx| shell.go_back(window, cx)),
        )
        .on_mouse_down(
            MouseButton::Navigate(NavigationDirection::Forward),
            cx.listener(|shell, _, window, cx| shell.go_forward(window, cx)),
        )
        .relative()
        .size_full()
        .bg(ground(&look))
        .font_family(SANS)
        .text_size(sp(15.))
        .text_color(color(palette.text))
        .child(super::input::heard(How::Click, true))
        .children(super::rail::render(&now, &look, cx))
        .child(
            div()
                .id("content")
                .absolute()
                .map(|content| {
                    if on_the_material {
                        content
                            .top(px(frame::BAND))
                            .left(px(geometry.left))
                            .right(px(geometry.right))
                            .bottom(px(geometry.bottom))
                            .bg(color(palette.panel))
                            .rounded_tl(px(top_left))
                            .rounded_tr(px(top_right))
                            .rounded_br(px(bottom_right))
                            .rounded_bl(px(bottom_left))
                    } else {
                        content.inset_0()
                    }
                })
                .when(!itself, |content| {
                    content.overflow_y_scroll().track_scroll(&shell.scroll)
                })
                .when(itself, |content| content.overflow_hidden())
                .child(
                    div()
                        .when(itself, |inside| inside.h_full())
                        .when(!itself, |inside| inside.min_h_full())
                        .flex()
                        .flex_col()
                        .when(!on_the_material, |inside| {
                            inside
                                .pt(px(frame::BAND))
                                .pl(px(geometry.left))
                                .pr(px(geometry.right))
                                .pb(px(geometry.bottom))
                        })
                        .child(
                            div()
                                .id("panel")
                                .test_support()
                                .role(Role::Main)
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .when(!on_the_material, |panel| {
                                    panel
                                        .bg(color(palette.panel))
                                        .rounded_tl(px(top_left))
                                        .rounded_tr(px(top_right))
                                        .rounded_br(px(bottom_right))
                                        .rounded_bl(px(bottom_left))
                                })
                                .overflow_hidden()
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
        .when(!on_the_material, |frame| {
            frame.child(corners(&geometry, &look))
        })
        .child(band)
        .children(lifting)
        .children(over)
        .children(super::toast::render(shell, &look, window, cx))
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

fn ground(look: &Look) -> Hsla {
    match look.backdrop() {
        Backdrop::Opaque => color(look.palette.frame),
        Backdrop::Mica => color_at(look.palette.backdrop.color, look.palette.backdrop.alpha()),
    }
}

fn corners(geometry: &frame_shape::Geometry, look: &Look) -> Canvas<()> {
    let color = look.palette.frame;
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

fn band(
    shell: &mut Shell,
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
        .text_size(sp(13.))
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
                    .rounded(px(shape::KEY_RADIUS))
                    .border_1()
                    .border_color(color(palette.control_line))
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(11.))
                    .text_color(color(palette.text))
                    .child(look.tr("test-badge")),
            )
        })
        .children(account(shell, look, cx))
        .children(settings_before_signing_in(shell, look, cx))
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
                if look.translucent() && !cfg!(target_os = "macos") {
                    frame::VEIL
                } else {
                    1.0
                },
            ))
        })
        .when(look.settings.more_contrast, |band| {
            band.border_b_1().border_color(color(palette.line))
        })
        .flex()
        .items_center()
        .children(shell.glow.band())
        .child(drag_area())
        .child(left)
        .child(brand)
        .child(right)
}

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
                button
                    .cursor_pointer()
                    .child(Lively::tint(&palette, shape::TINT))
            })
            .aria_keyshortcuts(super::keys::BACK.aria)
            .tooltip(parts::tip_with_keys(tip, super::keys::BACK))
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

fn settings_before_signing_in(
    shell: &Shell,
    look: &Look,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    if shell.has_a_menu() || !shell.settings_reachable() {
        return None;
    }
    let palette = look.palette;
    let label = look.tr("account-settings");
    Some(
        Button::new("band-settings")
            .accessibility_label(label.clone())
            .aria_keyshortcuts(super::keys::SETTINGS.aria)
            .occlude()
            .flex_none()
            .mr(px(if cfg!(target_os = "macos") {
                frame::SIDE
            } else {
                10.
            }))
            .size(px(shape::MIN_TARGET + 6.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(shape::CONTROL_RADIUS))
            .cursor_pointer()
            .focus_visible(parts::focus_ring(&palette))
            .child(Lively::tint(&palette, shape::TINT))
            .tooltip(parts::tip_with_keys(label, super::keys::SETTINGS))
            .child(
                icon(assets::SETTINGS, 16.)
                    .size(px(16.))
                    .text_color(color(palette.text)),
            )
            .on_click(cx.listener(|shell, _, window, cx| shell.open_settings(window, cx)))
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
        .window_control_area(area)
        .on_click({
            let system = Rc::clone(system);
            move |_, window, _| act(&*system, window)
        })
}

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
            |system, window| system.close(window),
        ),
    ]
}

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
            ("en", "Scan waiting to keep a safe pace, until 01:05"),
            (
                "es",
                "Escaneo esperando para mantener un ritmo seguro, hasta la 01:05", // i18n-allow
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
