use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use tokio::sync::Notify;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GWLP_USERDATA, GetMessageW,
    GetWindowLongPtrW, MSG, RegisterClassW, SetWindowLongPtrW, WM_ENDSESSION, WM_QUERYENDSESSION,
    WNDCLASSW, WS_OVERLAPPED,
};

use crate::platform::system::pipe::wide;
use crate::platform::system::sync::lock;

const PATIENCE: Duration = Duration::from_millis(4_500);

const CLASS: &str = "snob-browser-owner";

#[derive(Default)]
pub(super) struct Ending {
    heard: Notify,
    closed: Mutex<bool>,
    said: Condvar,
}

impl Ending {
    pub(super) async fn heard(&self) {
        self.heard.notified().await;
    }

    fn closed(&self) {
        *lock(&self.closed) = true;
        self.said.notify_all();
    }
}

static OWNERS: OnceLock<Option<Arc<Ending>>> = OnceLock::new();

pub(super) fn listen() -> Option<Arc<Ending>> {
    OWNERS
        .get_or_init(|| window().map(|(_, ending)| ending))
        .clone()
}

pub(super) fn closed() {
    if let Some(Some(ending)) = OWNERS.get() {
        ending.closed();
    }
}

fn window() -> Option<(isize, Arc<Ending>)> {
    let ending = Arc::new(Ending::default());
    let shared = Arc::clone(&ending);
    let (made, window) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("end-of-session".into())
        .spawn(move || {
            let made_one = make_window(shared);
            let _ = made.send(made_one);
            if made_one.is_some() {
                pump();
            }
        });
    let Some(handle) = spawned.ok().and_then(|_| window.recv().ok().flatten()) else {
        tracing::debug!("no window to hear the end of the session in");
        return None;
    };
    Some((handle, ending))
}

fn class(instance: windows_sys::Win32::Foundation::HINSTANCE) -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let class = wide(CLASS);
        let registered = WNDCLASSW {
            lpfnWndProc: Some(answer),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..WNDCLASSW::default()
        };
        // SAFETY: the structure is complete, and its class name,
        // NUL-terminated, outlives the call, which copies it.
        let atom = unsafe { RegisterClassW(&raw const registered) };
        if atom == 0 {
            tracing::debug!(error = %std::io::Error::last_os_error(), "could not register the window class");
        }
        atom != 0
    })
}

fn make_window(ending: Arc<Ending>) -> Option<isize> {
    // SAFETY: a null name asks for this executable's own module handle.
    let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
    if !class(instance) {
        return None;
    }
    let class = wide(CLASS);
    // SAFETY: the class is registered; every other argument is a plain value
    // or null, and the window is never shown.
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        tracing::debug!(error = %std::io::Error::last_os_error(), "could not make the window");
        return None;
    }
    let kept = Arc::into_raw(ending);
    // SAFETY: `window` was made above, and the value stored is a pointer the
    // procedure reads back as what it is.
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, kept as isize) };
    Some(window as isize)
}

fn pump() {
    // SAFETY: all-zero is a valid `MSG` to be filled.
    let mut message: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: `message` is valid for the call to write; a null window reads
    // every message of this thread, whose only window is the one above.
    while unsafe { GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) } > 0 {
        // SAFETY: a message `GetMessageW` just filled.
        unsafe { DispatchMessageW(&raw const message) };
    }
}

unsafe extern "system" fn answer(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            // SAFETY: reads back what `make_window` stored on this window.
            let kept = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } as *const Ending;
            if wparam != 0 && !kept.is_null() {
                // SAFETY: the pointer is an `Arc`'s, kept alive for the life
                // of the process by the reference the window holds.
                let ending = unsafe { &*kept };
                tracing::info!("the session is ending; closing the browsers");
                ending.heard.notify_one();
                let done = lock(&ending.closed);
                let _ = ending
                    .said
                    .wait_timeout_while(done, PATIENCE, |done| !*done);
            }
            0
        }
        // SAFETY: every other message is the default procedure's, with the
        // arguments it was sent.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

    use super::*;

    #[tokio::test]
    async fn the_end_of_the_session_is_heard_and_waited_for() {
        let (found, ending) = window().expect("a window");

        let asked = tokio::task::spawn_blocking(move || {
            // SAFETY: a window of this process, sent a message it answers.
            unsafe { SendMessageW(found as HWND, WM_QUERYENDSESSION, 0, 0) }
        })
        .await
        .unwrap();
        assert_eq!(asked, 1, "the session may end");

        let ended = tokio::task::spawn_blocking(move || {
            let started = std::time::Instant::now();
            // SAFETY: as above.
            unsafe { SendMessageW(found as HWND, WM_ENDSESSION, 1, 0) };
            started.elapsed()
        });
        tokio::time::timeout(Duration::from_secs(5), ending.heard())
            .await
            .expect("what waits on it is woken");
        ending.closed();
        let held = ended.await.unwrap();
        assert!(
            held < PATIENCE,
            "held only until the browsers closed: {held:?}"
        );
    }
}
