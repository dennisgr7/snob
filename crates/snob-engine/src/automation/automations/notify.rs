//! "Notify me": a notification on this computer with what a run found, sent
//! by the process that runs the automation (`snob watch once`), and only
//! when it found something.
//!
//! **What the system already has, and no dependency**: `notify-send` on
//! Linux and the BSDs, `osascript` on macOS, each started with its words as
//! arguments, never through a shell; on Windows a notification-area icon's
//! balloon (`Shell_NotifyIconW` with `NIF_INFO`), which Windows 10 and 11
//! show as a toast, on a hidden message-only window of this process, the
//! icon taken away again after [`windows::SHOWN_FOR`]. A run with no desktop
//! to show it on (a task run with nobody signed in) says why in its log.
//!
//! **Not while the desktop app is open**: the app tells of every run
//! itself, what it found included, so it says here that it does
//! ([`app_tells`]) and a run leaves it to it ([`left_to_the_app`]). One
//! thing found is told once.

use anyhow::Result;
use snob_core::Epoch;
use snob_core::model::printable;

use crate::store::db::shared::Shared;
use crate::store::paths::AppPaths;

/// How long after the app last said it tells of the runs it is taken to:
/// it says so every minute (`background::LOOKED_EVERY` in the app), so two
/// missed and some are an app that was killed.
const APP_TELLS_FOR_SECS: i64 = 150;

/// The desktop app says it is open at `at` and tells of the runs, or, not
/// `open`, that it leaves and no longer does. Answers with the moment it
/// was last open before this: none for the first time ever, or when
/// nothing could be read.
pub fn app_tells(paths: &AppPaths, at: Epoch, open: bool) -> Option<Epoch> {
    Shared::open(paths)
        .and_then(|shared| shared.app_tells_of_runs(at, open))
        .inspect_err(|e| {
            tracing::debug!(error = %e, "could not write down that the app tells of the runs");
        })
        .ok()
        .flatten()
}

/// Whether what a run found at `now` is left to the desktop app to tell.
/// Reads, never writes.
pub fn left_to_the_app(paths: &AppPaths, now: Epoch) -> bool {
    Shared::read_existing(paths)
        .ok()
        .flatten()
        .and_then(|shared| shared.app_told_of_runs_at().ok().flatten())
        .is_some_and(|told| (0..=APP_TELLS_FOR_SECS).contains(&(now - told)))
}

/// The most characters of a summary a notification shows: what the
/// notification centers of macOS and GNOME show before they cut a body.
const MOST: usize = 300;

/// Whether this computer can show one.
pub fn available() -> bool {
    if cfg!(target_os = "macos") || cfg!(windows) {
        return true;
    }
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| dir.join("notify-send").is_file())
    })
}

/// The words a notification of `automation` shows: its name, and the
/// summary's lines cut to [`MOST`] characters.
pub fn words(automation: &str, lines: &[String]) -> (String, String) {
    let title = format!("snob: {}", printable(automation));
    let mut body: String = lines
        .iter()
        .map(|line| printable(line))
        .collect::<Vec<_>>()
        .join("\n");
    if body.chars().count() > MOST {
        body = body.chars().take(MOST - 1).collect::<String>() + "…";
    }
    (title, body)
}

/// Shows `title` and `body`, waiting for the command that shows it (on
/// Windows, for as long as the toast is up).
pub fn show(title: &str, body: &str) -> Result<()> {
    #[cfg(windows)]
    {
        windows::show(title, body)
    }
    #[cfg(not(windows))]
    {
        use std::process::{Command, Stdio};

        let mut command = if cfg!(target_os = "macos") {
            let mut command = Command::new("osascript");
            command.args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                title,
                body,
            ]);
            command
        } else {
            let mut command = Command::new("notify-send");
            command.args(["--app-name=snob", "--", title, body]);
            command
        };
        let status = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if !status.success() {
            anyhow::bail!("the notification was not shown ({status})");
        }
        Ok(())
    }
}

/// `text` as UTF-16 in `into`, cut to leave room for the terminating NUL and
/// never between the two halves of a surrogate pair.
#[cfg(any(windows, test))]
fn wide_into(text: &str, into: &mut [u16]) {
    let mut units: Vec<u16> = text.encode_utf16().take(into.len() - 1).collect();
    if units
        .last()
        .is_some_and(|unit| (0xD800..0xDC00).contains(unit))
    {
        units.pop();
    }
    into[..units.len()].copy_from_slice(&units);
    into[units.len()] = 0;
}

#[cfg(windows)]
mod windows {
    use std::time::Duration;

    use anyhow::{Result, bail};
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, IDI_INFORMATION, LoadIconW,
    };

    /// How long the icon stays, and its toast with it: removing the icon
    /// takes its toast away. Windows shows one for 5 seconds unless the
    /// person set longer (Settings, Accessibility, "Dismiss notifications
    /// after"), and a run waits this long before it ends.
    pub(super) const SHOWN_FOR: Duration = Duration::from_secs(8);

    /// The icon's id on its window; one icon a window. An id and a window,
    /// not a `guidItem`: Windows ties a GUID to the path of the program that
    /// first used it, and refuses it from a binary moved by an upgrade.
    const ICON_ID: u32 = 1;

    pub(super) fn show(title: &str, body: &str) -> Result<()> {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: `class` is a NUL-terminated UTF-16 string alive for the
        // call; the predefined STATIC class needs no registering, a null
        // name, menu, instance and parameter are allowed, and `HWND_MESSAGE`
        // makes a message-only window, which is never shown.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            bail!(
                "no window to show a notification from: {}",
                std::io::Error::last_os_error()
            );
        }
        let mut data = NOTIFYICONDATAW {
            cbSize: u32::try_from(std::mem::size_of::<NOTIFYICONDATAW>())
                .expect("the structure's size fits"),
            hWnd: window,
            uID: ICON_ID,
            uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        // SAFETY: a null instance with a system icon's id loads a shared
        // icon, which is never destroyed.
        data.hIcon = unsafe { LoadIconW(std::ptr::null_mut(), IDI_INFORMATION) };
        super::wide_into("snob", &mut data.szTip);
        super::wide_into(title, &mut data.szInfoTitle);
        super::wide_into(body, &mut data.szInfo);

        // SAFETY: `data` is a whole `NOTIFYICONDATAW` with its `cbSize`,
        // alive for each call, naming the window made above.
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0;
        // No `NIM_SETVERSION`: the version changes how the icon's callback
        // messages and tooltip behave, and this icon takes no message and
        // shows its balloon on `NIM_ADD`, in every version.
        let shown = if added {
            std::thread::sleep(SHOWN_FOR);
            // SAFETY: as above; the icon is named by its window and id.
            unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
            Ok(())
        } else {
            Err(anyhow::anyhow!(
                "the notification area took no icon; is anybody signed in to this desktop?"
            ))
        };
        // SAFETY: the window was made by this thread above and is destroyed
        // once, after its icon is gone.
        unsafe { DestroyWindow(window) };
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_summary_is_cut_and_another_person_s_words_are_made_printable() {
        let lines = vec!["x".repeat(400), "evil\u{202e}name".to_string()];
        let (title, body) = words("Mine\u{200b}", &lines);
        assert_eq!(title, "snob: Mine");
        assert_eq!(body.chars().count(), MOST);
        assert!(body.ends_with('…'));
        let (_, short) = words("Mine", &lines[1..]);
        assert_eq!(short, "evilname");
    }

    /// Windows' fields are fixed arrays: what does not fit is cut, the NUL
    /// kept, and an emoji is never cut in half.
    #[test]
    fn words_cut_to_a_windows_field_end_in_a_nul_and_keep_whole_characters() {
        let mut field = [0xFFFFu16; 4];
        wide_into("ab😀", &mut field);
        assert_eq!(field, [u16::from(b'a'), u16::from(b'b'), 0, 0xFFFF]);
        let mut field = [0xFFFFu16; 8];
        wide_into("snob", &mut field);
        assert_eq!(&field[..5], &[115, 110, 111, 98, 0]);
    }

    #[test]
    fn what_a_run_found_is_left_to_the_app_only_while_it_says_it_is_open() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let at = Epoch::new(1_790_000_000);
        assert!(!left_to_the_app(&paths, at), "no app ever said so");
        assert_eq!(app_tells(&paths, at, true), None, "never open before");
        assert!(left_to_the_app(&paths, at));
        assert!(left_to_the_app(&paths, Epoch::new(at.get() + 120)));
        assert!(
            !left_to_the_app(&paths, Epoch::new(at.get() + 600)),
            "an app killed says nothing more"
        );
        assert!(
            !left_to_the_app(&paths, Epoch::new(at.get() - 60)),
            "a clock set back"
        );
        let left = Epoch::new(at.get() + 30);
        assert_eq!(app_tells(&paths, left, false), Some(at));
        assert!(!left_to_the_app(&paths, left), "the app left");
        assert_eq!(
            app_tells(&paths, Epoch::new(at.get() + 900), true),
            Some(left),
            "what ended since it left is what it missed"
        );
    }

    #[test]
    fn this_system_can_be_asked_whether_it_shows_one() {
        if cfg!(windows) || cfg!(target_os = "macos") {
            assert!(available());
        }
    }
}
