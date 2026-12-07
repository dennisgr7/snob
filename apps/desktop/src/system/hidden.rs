//! A test build's window that nobody sees: opened, placed and drawn as a
//! shown one is, and never put on the screen, so a run of the harness takes
//! nothing of the desktop and never the focus. **Only a `testing` build on
//! Windows has it**, asked for with `--hidden-window` beside
//! `--simulate-system`; the pictures are the same, since GPUI draws one into
//! the same target whether the window is shown or not, and a simulated
//! system's windows are always at 100%, shown or hidden ([`at_one_scale`]).
//!
//! GPUI places a window it opened hidden only when it activates it, which
//! shows it; draws only on `WM_PAINT`, which Windows sends a hidden window
//! none of; and is told it is looked at only by `WM_ACTIVATE`. So this module
//! places the window itself, posts it a `WM_PAINT` at a display's pace, and
//! posts it the activation a window looked at gets, which a screen reader
//! attached to the test build hears too. **One window is looked at at a
//! time**, as on a desktop: the one before is told it is not ([`Looked`]).
//! **A call that sends the window a
//! message at once runs in a task of its own**, never inside an update of the
//! window, which it would borrow a second time.
//!
//! A shown test window is resized here as well ([`resize`]): GPUI's own
//! resize activates the window and raises it over the person's, at every
//! picture. **A test window is the size it is asked, whatever the display**
//! ([`any_size`]): Windows holds a window to the desktop's size, so on a
//! runner's 1024 by 768 a window asked 1100 across came out 1028.

use std::cell::RefCell;
use std::time::Duration;

use gpui_kit::{App, Pixels, Size, Window, WindowBounds};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_UNAWARE, SetThreadDpiAwarenessContext};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetClientRect, GetWindowLongPtrW, GetWindowRect, IsWindow, MINMAXINFO,
    PostMessageW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowLongPtrW,
    SetWindowPos, WA_ACTIVE, WA_INACTIVE, WM_ACTIVATE, WM_GETMINMAXINFO, WM_PAINT,
    WS_EX_NOACTIVATE,
};

/// How often a hidden window is offered a frame: a 60 Hz display's pace.
const FRAME: Duration = Duration::from_millis(16);

/// Moved or sized, the window is neither activated nor raised.
const QUIETLY: u32 = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER;

/// The largest side a test window may have, in device pixels: the most a
/// Direct3D 11 texture holds, past any size a test asks for.
const LARGEST: i32 = 16_384;

/// Has every window this thread opens drawn at 100%, whatever the display
/// is set to: the scale the approved pictures are taken at, so a run on a
/// simulated system, hidden or shown, pictures the same on a display at
/// 225% as on one at 100%. Once, on the window's thread, before the toolkit
/// starts: the thread's windows, its displays and its coordinates are then
/// all at 96 dots an inch, and a shown window is stretched by the system.
/// **So no run of the harness draws the app at a display's own scale.**
#[cfg(feature = "testing")]
pub fn at_one_scale() {
    // SAFETY: it takes a constant the system defines and changes this
    // thread's awareness alone; what it answers, the one before, is unused.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE) };
}

/// The window's handle, as a number a task can carry.
fn handle_of(window: &Window) -> Option<isize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// A length in the window's device pixels.
fn device(length: Pixels, scale: f32) -> i32 {
    (f32::from(length) * scale).round() as i32
}

/// What the window's frame adds to its client area, as GPUI reckons it: to
/// the left and the top, and in all, across and down.
fn frame_of(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    let (mut outer, mut inner) = (RECT::default(), RECT::default());
    // SAFETY: both point at a `RECT` of this frame, which the calls fill; a
    // handle that is no window's makes them fail, and nothing is read then.
    let read =
        unsafe { GetWindowRect(hwnd, &mut outer) != 0 && GetClientRect(hwnd, &mut inner) != 0 };
    if !read {
        return None;
    }
    let across = (outer.right - outer.left) - (inner.right - inner.left);
    let down = (outer.bottom - outer.top) - (inner.bottom - inner.top);
    Some((across / 2, down / 2, across, down))
}

/// Lets the window take any size it is given, however small the display:
/// left to itself, Windows answers `WM_GETMINMAXINFO` with the desktop's
/// size and holds every resize to it, which GPUI leaves as it is. Once a
/// window is enough; on a handle gone it fails and changes nothing.
fn any_size(hwnd: HWND) {
    // SAFETY: a plain call on a window of this thread, with a procedure
    // that lives as long as the program.
    unsafe { SetWindowSubclass(hwnd, Some(as_asked), 1, 0) };
}

/// The window's own procedure first, then the largest it may be raised.
unsafe extern "system" fn as_asked(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    // SAFETY: what the system called this subclass with, passed on.
    let answer = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if message == WM_GETMINMAXINFO && lparam != 0 {
        // SAFETY: with this message the system points `lparam` at a
        // `MINMAXINFO` it reads back once this returns.
        let info = unsafe { &mut *(lparam as *mut MINMAXINFO) };
        info.ptMaxTrackSize = POINT {
            x: LARGEST,
            y: LARGEST,
        };
    }
    answer
}

/// Puts the window, opened hidden, where `bounds` say without showing it,
/// tells it it is looked at, and offers it frames until it is gone. Whatever
/// `bounds` say, it is a window of that size: never maximized, which would
/// show it.
pub fn put(window: &mut Window, bounds: WindowBounds, cx: &mut App) {
    let Some(hwnd) = handle_of(window) else {
        tracing::warn!("the hidden window has no handle: it is not placed");
        return;
    };
    let (WindowBounds::Windowed(at) | WindowBounds::Maximized(at) | WindowBounds::Fullscreen(at)) =
        bounds;
    let scale = window.scale_factor();
    let (x, y) = (device(at.origin.x, scale), device(at.origin.y, scale));
    let (width, height) = (device(at.size.width, scale), device(at.size.height, scale));
    let gone = Window::window_handle(window);
    cx.spawn(async move |cx| {
        let hwnd = hwnd as HWND;
        // `WS_EX_NOACTIVATE` keeps a click or the system from bringing the
        // window forward; nothing here calls an activation.
        // SAFETY: plain calls on a window of this thread, by its handle,
        // outside any update; on a handle gone they fail and change nothing.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE as isize);
        }
        any_size(hwnd);
        if let Some((left, top, across, down)) = frame_of(hwnd) {
            // SAFETY: as above; no `SWP_SHOWWINDOW`, so it stays hidden.
            unsafe {
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    x - left,
                    y - top,
                    width + across,
                    height + down,
                    QUIETLY,
                )
            };
        }
        looked_at(hwnd as isize);
        // SAFETY: `IsWindow` takes any value and only answers.
        while unsafe { IsWindow(hwnd) } != 0 && gone.update(cx, |_, _, _| ()).is_ok() {
            // SAFETY: a message posted, not sent: it is handled when the
            // window's thread next reads its queue, outside any update.
            unsafe { PostMessageW(hwnd, WM_PAINT, 0, 0) };
            cx.background_executor().timer(FRAME).await;
        }
        tell(LOOKED.with_borrow_mut(|looked| looked.gone(hwnd as isize)));
    })
    .detach();
}

/// Tells the window it is looked at, as one brought to the front is.
pub fn bring_forward(window: &Window) {
    match handle_of(window) {
        Some(hwnd) => looked_at(hwnd),
        None => tracing::warn!("the hidden window has no handle: it is not told it is looked at"),
    }
}

/// Tells the window whether it is the front window looked at now (`WA_ACTIVE`
/// or `WA_INACTIVE`), through [`tell`]. Used by a test's `Said::Front`.
pub fn set_front(window: &Window, front: bool) {
    match handle_of(window) {
        Some(hwnd) if front => looked_at(hwnd),
        Some(hwnd) => tell(LOOKED.with_borrow_mut(|looked| looked.unlook(hwnd))),
        None => tracing::warn!("the window has no handle: its front state was not changed"),
    }
}

fn looked_at(hwnd: isize) {
    tell(LOOKED.with_borrow_mut(|looked| looked.look(hwnd)));
}

/// Posts each window whether it is looked at now.
fn tell(told: Vec<(isize, bool)>) {
    for (hwnd, active) in told {
        let state = if active { WA_ACTIVE } else { WA_INACTIVE };
        // SAFETY: a message posted, which GPUI handles as the system's own; a
        // handle gone makes the call fail and nothing else.
        unsafe { PostMessageW(hwnd as HWND, WM_ACTIVATE, state as usize, 0) };
    }
}

thread_local! {
    /// The hidden windows of this thread, the one looked at last.
    static LOOKED: RefCell<Looked> = RefCell::default();
}

/// Which hidden window is looked at: the last one brought forward, as a
/// desktop has one active window. Each change is what to tell whom.
#[derive(Default)]
struct Looked(Vec<isize>);

impl Looked {
    /// `hwnd` is brought forward: it is told so, every time, and the one
    /// looked at before it is told it no longer is.
    fn look(&mut self, hwnd: isize) -> Vec<(isize, bool)> {
        let before = self.0.last().copied().filter(|&before| before != hwnd);
        self.0.retain(|&other| other != hwnd);
        self.0.push(hwnd);
        before
            .map(|before| (before, false))
            .into_iter()
            .chain([(hwnd, true)])
            .collect()
    }

    /// `hwnd` is no longer looked at (the person moved to another app): it is
    /// told it is inactive, and no other window of ours is brought forward.
    fn unlook(&mut self, hwnd: isize) -> Vec<(isize, bool)> {
        self.0.retain(|&other| other != hwnd);
        vec![(hwnd, false)]
    }

    /// `hwnd` is gone: when it was the one looked at, the one before it is
    /// looked at again, as the system hands the front to the next window.
    fn gone(&mut self, hwnd: isize) -> Vec<(isize, bool)> {
        let was_looked_at = self.0.last() == Some(&hwnd);
        self.0.retain(|&other| other != hwnd);
        match self.0.last() {
            Some(&next) if was_looked_at => vec![(next, true)],
            _ => Vec::new(),
        }
    }
}

/// Makes the window's client area `size`, in logical pixels, where it is,
/// without activating or raising it: shown or hidden.
pub fn resize(window: &mut Window, size: Size<Pixels>, cx: &mut App) {
    let Some(hwnd) = handle_of(window) else {
        tracing::warn!("the window has no handle: it is not resized");
        return;
    };
    let scale = window.scale_factor();
    let (width, height) = (device(size.width, scale), device(size.height, scale));
    cx.spawn(async move |_| {
        let hwnd = hwnd as HWND;
        any_size(hwnd);
        if let Some((_, _, across, down)) = frame_of(hwnd) {
            // SAFETY: a plain call on a window of this thread, outside any
            // update, so the `WM_SIZE` it sends at once finds GPUI free.
            unsafe {
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    width + across,
                    height + down,
                    QUIETLY | SWP_NOMOVE,
                )
            };
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::Looked;

    #[test]
    fn one_hidden_window_is_looked_at_at_a_time_and_the_one_before_is_told_it_is_not() {
        let (main, list) = (1, 2);
        let mut looked = Looked::default();

        assert_eq!(looked.look(main), [(main, true)]);
        assert_eq!(looked.look(main), [(main, true)], "told again, as asked");
        assert_eq!(looked.look(list), [(main, false), (list, true)]);
        assert_eq!(looked.look(main), [(list, false), (main, true)]);
    }

    #[test]
    fn a_hidden_window_gone_hands_the_front_back_to_the_one_looked_at_before() {
        let (main, list) = (1, 2);
        let mut looked = Looked::default();
        looked.look(main);
        looked.look(list);

        assert_eq!(looked.gone(list), [(main, true)]);
        looked.look(list);
        looked.look(main);
        assert!(
            looked.gone(list).is_empty(),
            "the one gone was not looked at"
        );
    }

    #[test]
    fn leaving_the_front_tells_the_window_it_is_inactive() {
        let main = 1;
        let mut looked = Looked::default();
        looked.look(main);
        assert_eq!(looked.unlook(main), [(main, false)]);
        assert_eq!(looked.look(main), [(main, true)]);
    }
}
