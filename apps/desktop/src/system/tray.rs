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
    _icon: TrayIcon,
}

/// The picture: the brand's square, the letters alone as a template on
/// macOS, which tints it for a light or a dark menu bar. On Windows it is
/// the executable's own icon (`build.rs`) at the size the notification
/// area draws (16 pixels at 100%, 20 at 125%, 24 at 150%, 32 at 200%), each
/// drawn for its size, where one picture scaled by the shell goes soft.
fn picture() -> anyhow::Result<Icon> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXSMICON, SM_CYSMICON,
        };
        // SAFETY: `GetSystemMetrics` takes a constant and reads nothing of ours.
        let (width, height) =
            unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
        let size = (width > 0 && height > 0).then_some((width as u32, height as u32));
        if let Ok(icon) = Icon::from_resource(1, size) {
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

impl Tray {
    /// Puts the icon up, telling `asked` what is asked of it. **On the
    /// window's thread**: macOS and Windows hear an icon on the thread that
    /// made it, through the loop GPUI runs there.
    pub fn show(words: Words, asked: mpsc::UnboundedSender<Asked>) -> anyhow::Result<Self> {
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
        Ok(Self { _icon: icon })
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

/// Whether an icon put up is seen now. On Linux and the BSDs only when a
/// StatusNotifierItem host runs (KDE, most panels, GNOME with its
/// AppIndicator extension): without one, a window closed into the tray
/// could not be found again, so closing it quits. Asked of D-Bus at the
/// moment it matters, since a panel may start after the app at sign-in.
pub fn is_seen() -> bool {
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    {
        let asked = || -> zbus::Result<bool> {
            let bus = zbus::blocking::Connection::session()?;
            let reply = bus.call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "NameHasOwner",
                &("org.kde.StatusNotifierWatcher",),
            )?;
            reply.body().deserialize::<bool>()
        };
        match asked() {
            Ok(seen) => seen,
            Err(e) => {
                tracing::info!(error = %e, "no notification area could be asked about");
                false
            }
        }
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
