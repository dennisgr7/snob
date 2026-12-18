//! The app's icon next to the clock: the notification area on Windows, the
//! menu bar on macOS, a StatusNotifierItem on Linux and the BSDs. It is
//! where the app is while its window is closed and the automations go on:
//! a click opens the window, its menu opens it or quits.
//!
//! **Through `tray-icon`**, which speaks each system's own interface
//! (`Shell_NotifyIconW`, `NSStatusItem`, and on Linux D-Bus through `ksni`,
//! with no GTK). What it hears is handed over as [`Asked`] on a channel the
//! window's thread reads, whatever thread the system said it on.
//!
//! **A test build shows none** (a simulated system has no tray): an icon
//! on the desktop is a window of the desktop's, which no test opens.

use tokio::sync::mpsc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// What the person asked for, from the icon or from another start of the
/// app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// The window, opened again or brought forward.
    Open,
    /// Leaving altogether.
    Quit,
}

/// The words the icon shows, in the interface's language.
pub struct Words {
    pub tooltip: String,
    pub open: String,
    pub quit: String,
}

const OPEN: &str = "open";
const QUIT: &str = "quit";

/// The icon, there until dropped.
pub struct Tray {
    icon: TrayIcon,
}

/// The picture: the brand's square, the letters alone as a template on
/// macOS, which tints it for a light or a dark menu bar. On Windows it is
/// the executable's own icon (`build.rs`) at the primary display's live DPI
/// (16 pixels at 100%, 20 at 125%, 24 at 150%, 32 at 200%), each drawn for
/// its size, where one picture scaled by the shell goes soft.
fn picture() -> anyhow::Result<Icon> {
    #[cfg(windows)]
    {
        if let Ok(icon) = Icon::from_resource(1, windows_tray_icon_size()) {
            return Ok(icon);
        }
    }
    let png: &[u8] = if cfg!(target_os = "macos") {
        include_bytes!("../../assets/tray/template-64.png")
    } else {
        include_bytes!("../../assets/tray/color-64.png")
    };
    let decoded = image::load_from_memory_with_format(png, image::ImageFormat::Png)?.into_rgba8();
    let (width, height) = decoded.dimensions();
    Ok(Icon::from_rgba(decoded.into_raw(), width, height)?)
}

/// Queries the notification area's small icon size at the primary monitor's
/// current DPI (`GetDpiForMonitor` + `GetSystemMetricsForDpi`), falling back
/// to `GetSystemMetrics`.
#[cfg(windows)]
fn windows_tray_icon_size() -> Option<(u32, u32)> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForMonitor, GetSystemMetricsForDpi, MDT_EFFECTIVE_DPI,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON, SM_CYSMICON};

    // SAFETY: `(0, 0)` with `MONITOR_DEFAULTTOPRIMARY` returns the primary
    // monitor handle where the Windows notification area sits.
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut dpi_x = 0u32;
    let mut dpi_y = 0u32;
    let (width, height) = if !monitor.is_null()
        // SAFETY: `monitor` is valid and both output pointers are local `u32`s.
        && unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &raw mut dpi_x, &raw mut dpi_y) }
            == 0
        && dpi_x > 0
    {
        // SAFETY: `GetSystemMetricsForDpi` takes constants and a positive DPI.
        unsafe {
            (
                GetSystemMetricsForDpi(SM_CXSMICON, dpi_x),
                GetSystemMetricsForDpi(SM_CYSMICON, dpi_x),
            )
        }
    } else {
        // SAFETY: `GetSystemMetrics` takes a constant and reads nothing of ours.
        unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) }
    };
    (width > 0 && height > 0).then_some((width as u32, height as u32))
}

impl Tray {
    /// Puts the icon up, telling `asked` what is asked of it. **On the
    /// window's thread**: macOS and Windows hear an icon on the thread that
    /// made it, through the loop GPUI runs there.
    pub fn show(words: Words, asked: mpsc::UnboundedSender<Asked>) -> anyhow::Result<Self> {
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        start_watcher();

        let open = MenuItem::with_id(OPEN, &words.open, true, None);
        let quit = MenuItem::with_id(QUIT, &words.quit, true, None);
        let menu = Menu::new();
        menu.append_items(&[&open, &PredefinedMenuItem::separator(), &quit])?;

        let told = asked.clone();
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
            let ask = match event.id().as_ref() {
                OPEN => Asked::Open,
                QUIT => Asked::Quit,
                _ => return,
            };
            let _ = told.send(ask);
        })));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if opens(&event) {
                let _ = asked.send(Asked::Open);
            }
        }));

        let builder = TrayIconBuilder::new()
            .with_id("snob")
            .with_tooltip(&words.tooltip);
        #[cfg(target_os = "macos")]
        let builder = builder
            .with_icon_templated(picture()?)
            .with_autosave_name("snob");
        // A StatusNotifierItem host may write its title beside it or read
        // it out; a menu bar would show it as text beside the icon.
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(picture()?).with_title(&words.tooltip);
        let icon = builder
            .with_menu(Box::new(menu))
            // A click opens the window, as the person expects of an icon
            // next to the clock on Windows; the menu is on the other
            // button. A menu bar's item opens its menu on either.
            .with_menu_on_left_click(cfg!(target_os = "macos"))
            .build()?;
        Ok(Self { icon })
    }

    /// Reloads the Windows notification area icon at the primary display's
    /// current DPI after a display or scaling change.
    pub fn refresh_icon(&self) {
        #[cfg(windows)]
        if let Ok(icon) = picture()
            && let Err(e) = self.icon.set_icon(Some(icon))
        {
            tracing::debug!(error = %e, "the tray icon could not be refreshed for the new DPI");
        }
        #[cfg(not(windows))]
        let _ = &self.icon;
    }
}

/// Whether a click on the icon opens the window: the main button let go,
/// or a double click.
fn opens(event: &TrayIconEvent) -> bool {
    match event {
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } => !cfg!(target_os = "macos"),
        TrayIconEvent::DoubleClick {
            button: MouseButton::Left,
            ..
        } => true,
        _ => false,
    }
}

/// Live status of `"org.kde.StatusNotifierWatcher"` on the session bus so
/// [`is_seen`] never blocks the UI thread on window close and late-starting
/// panels or extensions are noticed automatically.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
static WATCHER_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd"
))]
fn start_watcher() {
    use std::sync::OnceLock;
    use std::sync::atomic::Ordering;

    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("tray-watcher".into())
            .spawn(|| {
                let Ok(bus) = zbus::blocking::Connection::session() else {
                    tracing::info!("no session bus for notification area watcher");
                    return;
                };
                if let Ok(reply) = bus.call_method(
                    Some("org.freedesktop.DBus"),
                    "/org/freedesktop/DBus",
                    Some("org.freedesktop.DBus"),
                    "NameHasOwner",
                    &("org.kde.StatusNotifierWatcher",),
                ) && let Ok(seen) = reply.body().deserialize::<bool>()
                {
                    WATCHER_SEEN.store(seen, Ordering::Relaxed);
                }
                let Ok(rule) = zbus::MatchRule::builder()
                    .msg_type(zbus::message::Type::Signal)
                    .sender("org.freedesktop.DBus")
                    .and_then(|b| b.interface("org.freedesktop.DBus"))
                    .and_then(|b| b.member("NameOwnerChanged"))
                    .and_then(|b| b.add_arg("org.kde.StatusNotifierWatcher"))
                    .map(|b| b.build())
                else {
                    return;
                };
                let Ok(iter) = zbus::blocking::MessageIterator::for_match_rule(rule, &bus, Some(8))
                else {
                    return;
                };
                for msg in iter.flatten() {
                    if let Ok((name, _old_owner, new_owner)) =
                        msg.body().deserialize::<(String, String, String)>()
                        && name == "org.kde.StatusNotifierWatcher"
                    {
                        WATCHER_SEEN.store(!new_owner.is_empty(), Ordering::Relaxed);
                    }
                }
            });
    });
}

/// Whether an icon put up is seen now. On Linux and the BSDs only when a
/// StatusNotifierItem host runs (KDE, most panels, GNOME with its
/// AppIndicator extension): without one, a window closed into the tray
/// could not be found again, so closing it quits. Kept live by a background
/// D-Bus watcher so closing a window never stalls the UI thread.
pub fn is_seen() -> bool {
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    {
        WATCHER_SEEN.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    )))]
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_pictures_are_made_into_an_icon() {
        for (png, side) in [
            (
                include_bytes!("../../assets/tray/template-64.png").as_slice(),
                64,
            ),
            (
                include_bytes!("../../assets/tray/color-64.png").as_slice(),
                64,
            ),
            (
                include_bytes!("../../assets/tray/template-32.png").as_slice(),
                32,
            ),
            (
                include_bytes!("../../assets/tray/color-32.png").as_slice(),
                32,
            ),
        ] {
            let decoded = image::load_from_memory_with_format(png, image::ImageFormat::Png)
                .unwrap()
                .into_rgba8();
            assert_eq!(decoded.dimensions(), (side, side));
            Icon::from_rgba(decoded.into_raw(), side, side).unwrap();
        }
        picture().unwrap();
    }
}
