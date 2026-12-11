//! The system the app runs on, asked through GPUI and each platform's own
//! listeners: theme, accessibility (contrast, motion, transparency, text size),
//! battery saver, sleep and wake, graceful shutdown, OS-only network state,
//! notifications, clipboard, and the file manager.
//!
//! Windows is asked through `windows.rs`, macOS through `macos.rs`, and Linux
//! and the BSDs through `linux.rs`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
#[cfg(not(windows))]
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(not(windows))]
use std::time::{Duration, SystemTime};

use gpui_kit::{App, ClipboardItem, PowerMode, Subscription, SystemNotification, WindowAppearance};
use snob_engine::platform::system::sync::lock;
use tokio::sync::mpsc;

use super::{Event, Notice, Notification, Settings, System};

/// What a notification is told apart by when it is clicked.
fn tag(about: Notice) -> &'static str {
    match about {
        Notice::SessionExpired => "session-expired",
        Notice::UpdateReady => "update-ready",
        Notice::ClientAsking => "client-asking",
    }
}

fn notice(tag: &str) -> Option<Notice> {
    [
        Notice::SessionExpired,
        Notice::UpdateReady,
        Notice::ClientAsking,
    ]
    .into_iter()
    .find(|about| self::tag(*about) == tag)
}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// The language the system is set to, as a BCP 47 tag.
fn locale() -> String {
    sys_locale::get_locale().unwrap_or_else(|| "en".to_string())
}

/// The real system.
pub struct Native {
    settings: Arc<Mutex<Settings>>,
    says: Says,
    /// Whether the window was last reported visible.
    visible: AtomicBool,
    /// What was said before anybody listened, kept for the first who does.
    first: RefCell<Option<mpsc::UnboundedReceiver<Event>>>,
    /// The system tray icon when shown, kept here so display/DPI changes can
    /// refresh it on the window's thread without leaking its handle.
    tray: RefCell<Option<super::tray::Tray>>,
    /// Wakes the background automations scheduler immediately on system wake.
    woke: Arc<tokio::sync::Notify>,
    _listening: Vec<Subscription>,
    /// What is told whether somebody waits on the app.
    engine: snob_engine::Engine,
    #[cfg(windows)]
    windows: super::windows::Windows,
    #[cfg(target_os = "macos")]
    macos: super::macos::Macos,
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd"
    ))]
    linux: super::linux::Linux,
}

/// What says an event to whoever listens now, from any thread: the system's
/// own callbacks, and a second start of the app handing over. **One listener
/// at a time**: a window opened again takes over from the one that closed.
/// The end of a session and a notification clicked are also said to the
/// app itself, window or not.
#[derive(Clone)]
pub struct Says {
    window: Arc<Mutex<mpsc::UnboundedSender<Event>>>,
    app: Arc<Mutex<Option<mpsc::UnboundedSender<()>>>>,
    opened: Arc<Mutex<Option<mpsc::UnboundedSender<Notice>>>>,
}

impl Says {
    fn new(window: mpsc::UnboundedSender<Event>) -> Self {
        Self {
            window: Arc::new(Mutex::new(window)),
            app: Arc::default(),
            opened: Arc::default(),
        }
    }

    pub fn say(&self, event: Event) {
        if event == Event::ShuttingDown
            && let Some(app) = &*lock(&self.app)
        {
            let _ = app.send(());
        }
        if let Event::Opened(about) = event
            && let Some(opened) = &*lock(&self.opened)
        {
            let _ = opened.send(about);
        }
        // Nobody listening is a window closed, or the app on its way out.
        let _ = lock(&self.window).send(event);
    }

    /// A listener of its own, in place of whoever listened before.
    fn listen(&self) -> mpsc::UnboundedReceiver<Event> {
        let (said, heard) = mpsc::unbounded_channel();
        *lock(&self.window) = said;
        heard
    }

    /// The app's own listener to the end of a session.
    fn listen_for_the_end(&self) -> mpsc::UnboundedReceiver<()> {
        let (said, heard) = mpsc::unbounded_channel();
        *lock(&self.app) = Some(said);
        heard
    }

    /// The app's own listener to notifications clicked.
    fn listen_for_notices(&self) -> mpsc::UnboundedReceiver<Notice> {
        let (said, heard) = mpsc::unbounded_channel();
        *lock(&self.opened) = Some(said);
        heard
    }
}

impl Native {
    pub fn new(engine: snob_engine::Engine, cx: &mut App) -> Self {
        let low_power = cx.power_mode() == PowerMode::LowPower;
        let settings = Arc::new(Mutex::new(Settings {
            dark: is_dark(cx.window_appearance()),
            saving_battery: low_power,
            reduce_transparency: low_power,
            locale: locale(),
            ..Settings::default()
        }));
        let (said, heard) = mpsc::unbounded_channel();
        let says = Says::new(said);
        let woke = Arc::new(tokio::sync::Notify::new());
        #[cfg(windows)]
        let windows = {
            let (says, woke) = (says.clone(), Arc::clone(&woke));
            super::windows::Windows::listen(Arc::clone(&settings), move |event| {
                if matches!(event, Event::Woke { .. }) {
                    woke.notify_one();
                }
                says.say(event);
            })
        };
        #[cfg(target_os = "macos")]
        let macos = {
            let says = says.clone();
            super::macos::Macos::listen(Arc::clone(&settings), move |event| says.say(event))
        };
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        let linux = {
            let says = says.clone();
            super::linux::Linux::listen(Arc::clone(&settings), move |event| says.say(event))
        };

        #[cfg_attr(windows, allow(unused_mut))]
        let mut listening = Vec::new();
        // On Windows, `windows.rs` listens directly to `PBT_APMSUSPEND` and
        // `PBT_APMRESUMESUSPEND` so unattended Modern Standby wakes
        // (`PBT_APMRESUMEAUTOMATIC` alone) do not trigger user-wake recovery.
        #[cfg(not(windows))]
        {
            let slept_at = Rc::new(RefCell::new(None::<SystemTime>));
            let sleeping = {
                let (says, slept_at) = (says.clone(), Rc::clone(&slept_at));
                cx.on_system_sleep(move |_| {
                    *slept_at.borrow_mut() = Some(SystemTime::now());
                    says.say(Event::Sleeping);
                })
            };
            let waking = {
                let (says, woke) = (says.clone(), Arc::clone(&woke));
                cx.on_system_wake(move |_| {
                    // By the wall clock: the one that went on while the machine
                    // did not.
                    let slept = slept_at
                        .borrow_mut()
                        .take()
                        .and_then(|at| at.elapsed().ok())
                        .unwrap_or(Duration::ZERO);
                    woke.notify_one();
                    says.say(Event::Woke { slept });
                })
            };
            listening.extend([sleeping, waking]);
        }
        {
            let says = says.clone();
            cx.on_system_notification_response(move |response, _| {
                if let Some(about) = notice(&response.tag) {
                    says.say(Event::Opened(about));
                }
            });
        }

        Self {
            settings,
            says,
            visible: AtomicBool::new(true),
            first: RefCell::new(Some(heard)),
            tray: RefCell::new(None),
            woke,
            _listening: listening,
            engine,
            #[cfg(windows)]
            windows,
            #[cfg(target_os = "macos")]
            macos,
            #[cfg(any(
                target_os = "linux",
                target_os = "dragonfly",
                target_os = "freebsd",
                target_os = "netbsd",
                target_os = "openbsd"
            ))]
            linux,
        }
    }

    /// Keeps the tray icon alive on the window's thread so display changes can
    /// refresh it.
    pub fn set_tray(&self, tray: super::tray::Tray) {
        *self.tray.borrow_mut() = Some(tray);
    }

    /// Signaled whenever the system wakes from sleep so background schedule
    /// checks re-evaluate immediately without waiting out `LOOKED_EVERY`.
    pub fn woke(&self) -> Arc<tokio::sync::Notify> {
        Arc::clone(&self.woke)
    }

    /// What says an event from another thread.
    pub fn says(&self) -> Says {
        self.says.clone()
    }

    /// The window's appearance changed: the system's theme did.
    pub fn appearance_changed(&self, appearance: WindowAppearance) {
        let dark = is_dark(appearance);
        let changed = {
            let mut settings = lock(&self.settings);
            let changed = settings.dark != dark;
            settings.dark = dark;
            changed.then(|| settings.clone())
        };
        if let Some(settings) = changed {
            self.says.say(Event::Settings(settings));
        }
    }

    /// The window's visibility changed (minimized, occluded, or restored).
    pub fn visibility_changed(&self, visible: bool) {
        if self.visible.swap(visible, Ordering::SeqCst) != visible {
            self.says.say(Event::Visible(visible));
        }
    }
}

impl System for Native {
    fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    fn online(&self) -> Option<bool> {
        #[cfg(windows)]
        {
            self.windows.online()
        }
        #[cfg(target_os = "macos")]
        {
            self.macos.online()
        }
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        {
            self.linux.online()
        }
        #[cfg(not(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )))]
        {
            None
        }
    }

    fn notify(&self, notification: Notification, cx: &mut App) {
        cx.show_system_notification(SystemNotification {
            tag: tag(notification.about).into(),
            title: notification.title.into(),
            body: notification.body.into(),
            actions: Vec::new(),
        });
    }

    fn open_folder(&self, folder: &Path, cx: &mut App) {
        cx.open_with_system(folder);
    }

    fn copy(&self, text: &str, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
    }

    fn pasted(&self, cx: &mut App) -> Option<String> {
        cx.read_from_clipboard().and_then(|item| item.text())
    }

    fn hold_shutdown(&self, why: &str) -> Box<dyn Send> {
        #[cfg(windows)]
        {
            self.windows.hold_shutdown(why)
        }
        #[cfg(target_os = "macos")]
        {
            self.macos.hold_shutdown(why)
        }
        #[cfg(any(
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        {
            self.linux.hold_shutdown(why)
        }
        #[cfg(not(any(
            windows,
            target_os = "macos",
            target_os = "linux",
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        )))]
        {
            let _ = why;
            Box::new(())
        }
    }

    fn attended(&self, attended: bool) {
        self.engine.set_attended(attended);
    }

    fn rest(&self, resting: bool) {
        use snob_engine::platform::system::power::qos::{Mode, this_program};
        tracing::debug!(resting, "the app rests");
        this_program(if resting { Mode::Eco } else { Mode::Normal });
    }

    fn restart(&self, cx: &mut App) {
        cx.restart();
    }

    fn events(&self) -> mpsc::UnboundedReceiver<Event> {
        // Asked again by a window opened again: it takes over.
        self.first
            .borrow_mut()
            .take()
            .unwrap_or_else(|| self.says.listen())
    }

    fn sessions_ending(&self) -> mpsc::UnboundedReceiver<()> {
        self.says.listen_for_the_end()
    }

    fn notices_opened(&self) -> mpsc::UnboundedReceiver<Notice> {
        self.says.listen_for_notices()
    }

    fn copy_image(&self, bytes: Vec<u8>, cx: &mut App) {
        use gpui_kit::{Image, ImageFormat};
        let format = match snob_engine::actions::media::picture_type(&bytes) {
            Some("image/png") => ImageFormat::Png,
            Some("image/webp") => ImageFormat::Webp,
            _ => ImageFormat::Jpeg,
        };
        cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(format, bytes)));
    }

    fn downloads(&self) -> Option<PathBuf> {
        directories::UserDirs::new()?
            .download_dir()
            .map(Path::to_path_buf)
    }

    fn choose_folder(&self, cx: &mut App) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
        let (answer, answered) = tokio::sync::oneshot::channel();
        let asked = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.background_executor()
            .spawn(async move {
                let chosen = match asked.await {
                    Ok(Ok(Some(mut paths))) => paths.pop(),
                    _ => None,
                };
                let _ = answer.send(chosen);
            })
            .detach();
        answered
    }

    fn open_url(&self, url: &str, cx: &mut App) {
        if !super::opens(url) {
            // Not the address itself: it may hold what another person wrote.
            tracing::warn!("an address that is not an account's on Instagram was not opened");
            return;
        }
        cx.open_url(url);
    }

    fn audio(&self) -> Arc<dyn super::audio::Audio> {
        Arc::new(super::audio::NativeAudio)
    }

    fn displays_changed(&self) {
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.refresh_icon();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_goes_to_whoever_listens_now() {
        let (said, mut first) = mpsc::unbounded_channel();
        let says = Says::new(said);
        says.say(Event::Sleeping);
        assert_eq!(first.try_recv().ok(), Some(Event::Sleeping));

        let mut second = says.listen();
        says.say(Event::Activate);
        assert_eq!(second.try_recv().ok(), Some(Event::Activate));
        assert!(first.try_recv().is_err(), "the one before hears no more");
    }

    #[test]
    fn the_end_of_a_session_is_also_said_to_the_app_with_no_window_listening() {
        let (said, window) = mpsc::unbounded_channel();
        let says = Says::new(said);
        let mut app = says.listen_for_the_end();
        drop(window);

        says.say(Event::Sleeping);
        says.say(Event::ShuttingDown);
        assert_eq!(app.try_recv().ok(), Some(()));
        assert!(app.try_recv().is_err(), "said once, and nothing else");
    }

    #[test]
    fn a_notification_clicked_is_told_apart_by_its_tag() {
        for about in [Notice::SessionExpired, Notice::UpdateReady] {
            assert_eq!(notice(tag(about)), Some(about));
        }
        assert_eq!(notice("something else"), None);
    }
}
