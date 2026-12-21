use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Entity, Global, Result, TitlebarOptions, WeakEntity, Window,
    WindowBounds, WindowDecorations, WindowOptions, point, px, size,
};

use super::look::Look;
use super::shell::{Left, Shell};
use crate::backend::Backend;
use crate::state::prefs::{
    Appearance, FIRST_HEIGHT, FIRST_WIDTH, MIN_HEIGHT, MIN_WIDTH, Placement,
};
use crate::system::System;
use crate::theme::fonts;

pub const APP_ID: &str = "dev.dennisgr7.snob";

pub fn init(system: &dyn System, chosen: Appearance, testing: bool, cx: &mut App) {
    gpui_kit::init(cx);
    if let Err(e) = cx.text_system().add_fonts(fonts::all()) {
        tracing::error!(error = %e, "the app's fonts could not be loaded");
    }
    super::bind_keys(cx);
    super::look::wear(Look::chosen(system.settings(), chosen, testing), cx);
}

fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
            || std::env::var("XDG_SESSION_TYPE")
                .is_ok_and(|kind| kind.eq_ignore_ascii_case("wayland")))
}

fn bounds(placement: Option<Placement>, cx: &App) -> WindowBounds {
    let screens: Vec<(f32, f32, f32, f32)> = cx
        .displays()
        .iter()
        .map(|display| {
            let bounds = display.visible_bounds();
            (
                bounds.origin.x.into(),
                bounds.origin.y.into(),
                bounds.size.width.into(),
                bounds.size.height.into(),
            )
        })
        .collect();
    let wayland = is_wayland();
    let usable = placement.and_then(|placement| {
        if wayland {
            placement.usable_on_wayland(&screens)
        } else {
            placement.usable_on(&screens)
        }
    });
    match usable {
        Some(placement) => {
            let bounds = Bounds {
                origin: point(px(placement.x), px(placement.y)),
                size: size(px(placement.width), px(placement.height)),
            };
            if placement.maximized {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            }
        }
        None => WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(FIRST_WIDTH), px(FIRST_HEIGHT)),
            cx,
        )),
    }
}

pub fn clamp_to_display(window: &mut Window, cx: &App) {
    if window.is_maximized() || window.is_fullscreen() {
        return;
    }
    let Some(display) = window.display(cx) else {
        return;
    };
    let visible = display.visible_bounds();
    let current = window.viewport_size();
    if let Some((w, h)) = crate::state::prefs::clamped_size_for_display(
        current.width.into(),
        current.height.into(),
        visible.size.width.into(),
        visible.size.height.into(),
    ) {
        window.resize(size(px(w), px(h)));
    }
}

pub fn placement(window: &Window) -> Placement {
    let (bounds, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
    };
    Placement {
        x: bounds.origin.x.into(),
        y: bounds.origin.y.into(),
        width: bounds.size.width.into(),
        height: bounds.size.height.into(),
        maximized,
    }
}

struct Opened(AnyWindowHandle, WeakEntity<Shell>);

impl Global for Opened {}

pub fn placement_now(cx: &mut App) -> Option<Placement> {
    let opened = cx.try_global::<Opened>()?.0;
    opened.update(cx, |_, window, _| placement(window)).ok()
}

struct Reopens(Rc<dyn Fn(&mut App)>);

impl Global for Reopens {}

pub fn opens_again_with(open: impl Fn(&mut App) + 'static, cx: &mut App) {
    cx.set_global(Reopens(Rc::new(open)));
}

pub fn open_settings(cx: &mut App) {
    if !settings_in_the_window(cx)
        && let Some(open) = cx.try_global::<Reopens>().map(|kept| Rc::clone(&kept.0))
    {
        open(cx);
        settings_in_the_window(cx);
    }
}

fn settings_in_the_window(cx: &mut App) -> bool {
    let Some((handle, shell)) = cx
        .try_global::<Opened>()
        .and_then(|opened| Some((opened.0, opened.1.upgrade()?)))
    else {
        return false;
    };
    handle
        .update(cx, |_, window, cx| {
            shell.update(cx, |shell, cx| {
                shell.system.bring_forward(window, cx);
                shell.settings_once_shown(window, cx);
            });
        })
        .is_ok()
}

struct LeftAt(Left);

impl Global for LeftAt {}

pub fn come_back_to_what_was_left(shell: &Entity<Shell>, cx: &mut App) {
    if cx.has_global::<LeftAt>() {
        let LeftAt(left) = cx.remove_global::<LeftAt>();
        shell.update(cx, |shell, _| shell.comes_back_to(left));
    }
}

pub fn open(
    backend: Arc<dyn Backend>,
    system: Rc<dyn System>,
    placement: Option<Placement>,
    cx: &mut App,
) -> Result<(AnyWindowHandle, Entity<Shell>)> {
    let title = Look::now(cx).tr("window-title");
    let at = bounds(placement, cx);
    let options = WindowOptions {
        window_bounds: Some(at),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(13.))),
        }),
        show: false,
        window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(APP_ID.to_string()),
        inactive_frame_interval: None,
        window_background: Look::now(cx).backdrop().appearance(),
        ..Default::default()
    };
    let shows = Rc::clone(&system);
    let (handle, shell) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| Shell::new(backend, system, window, cx))
    })?;
    handle.update(cx, |_, window, cx| shows.put(window, at, cx))?;
    cx.set_global(Opened(handle, shell.downgrade()));
    if cfg!(target_os = "macos") {
        come_back_to_what_was_left(&shell, cx);
    }
    cx.observe_release(&shell, |shell, cx| {
        if let Some(left) = shell.left() {
            cx.set_global(LeftAt(left));
        }
    })
    .detach();
    Ok((handle, shell))
}
