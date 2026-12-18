//! The one window: where it opens, what it is made of and laid on before
//! anything is drawn in it, and what it remembers of where it was.
//!
//! **It opens hidden and is shown once its first frame is drawn**, so
//! it is never a white rectangle on a dark desktop, and it opens where it
//! was last, when that place is still on a display. The system shows it
//! (`System::put`): a test build's hidden run keeps it off the screen.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyWindowHandle, App, Bounds, Entity, Global, Result, TitlebarOptions, Window, WindowBounds,
    WindowDecorations, WindowOptions, point, px, size,
};

use super::look::Look;
use super::shell::Shell;
use crate::backend::Backend;
use crate::state::prefs::{
    Appearance, FIRST_HEIGHT, FIRST_WIDTH, MIN_HEIGHT, MIN_WIDTH, Placement,
};
use crate::system::System;
use crate::theme::fonts;

/// What the system's taskbar or dock groups the app's windows by.
///
/// On Wayland this is the surface's `app_id`, and on X11 its `WM_CLASS`.
/// The desktop entry in the Linux archive is named the same, which is how
/// those desktops find the icon (docs/icons.md). Windows takes the icon
/// from the executable instead (`build.rs`).
pub const APP_ID: &str = "dev.dennisgr7.snob";

/// Everything the window needs before it opens: the toolkit, the fonts, the
/// keys, and how the app looks on this system with what was `chosen` over
/// it, so its first frame is in the theme it stays in. Once, at the start.
pub fn init(system: &dyn System, chosen: Appearance, testing: bool, cx: &mut App) {
    gpui_kit::init(cx);
    if let Err(e) = cx.text_system().add_fonts(fonts::all()) {
        tracing::error!(error = %e, "the app's fonts could not be loaded");
    }
    super::bind_keys(cx);
    super::look::wear(Look::chosen(system.settings(), chosen, testing), cx);
}

/// Whether this process runs under a Linux Wayland compositor, where the
/// compositor owns global window coordinates.
fn is_wayland() -> bool {
    cfg!(target_os = "linux")
        && (std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
            || std::env::var("XDG_SESSION_TYPE")
                .is_ok_and(|kind| kind.eq_ignore_ascii_case("wayland")))
}

/// Where the window opens: where it was, when that is still on a display's
/// visible work area (excluding taskbar, menu bar, and Dock), and otherwise in
/// the middle of the main one.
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

/// Shrinks a windowed window if its display's visible area became smaller than
/// it after a resolution, scaling, or monitor change.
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

/// Where the window is now, to open there the next time.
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

/// The window [`open`] opened last.
struct Opened(AnyWindowHandle);

impl Global for Opened {}

/// Where the window is now, when one is open: asked with no view to ask.
pub fn placement_now(cx: &mut App) -> Option<Placement> {
    let opened = cx.try_global::<Opened>()?.0;
    opened.update(cx, |_, window, _| placement(window)).ok()
}

/// Opens the window on the app.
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
            // The band is the title bar: the system draws none over it.
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(13.))),
        }),
        show: false,
        window_min_size: Some(size(px(MIN_WIDTH), px(MIN_HEIGHT))),
        // Where a Linux desktop would draw a title bar of its own, the band
        // is the decoration.
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(APP_ID.to_string()),
        // GPUI's default 33.3 ms inactive cap pushed A/V sync to +8.17 ms
        // median (+31.3 ms worst) against +1.65 ms without it (2026-11-22);
        // low-power and thermal limits stay GPUI's.
        inactive_frame_interval: None,
        // Its first frame is drawn on what it was made for; the frame's
        // render follows every change after (`frame::render`).
        window_background: Look::now(cx).backdrop().appearance(),
        ..Default::default()
    };
    let shows = Rc::clone(&system);
    let (handle, shell) = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| Shell::new(backend, system, window, cx))
    })?;
    // Its first frame is drawn by now: showing it is what activating does.
    handle.update(cx, |_, window, cx| shows.put(window, at, cx))?;
    cx.set_global(Opened(handle));
    Ok((handle, shell))
}
