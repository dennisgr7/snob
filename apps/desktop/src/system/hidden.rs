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

const FRAME: Duration = Duration::from_millis(16);

const QUIETLY: u32 = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER;

const LARGEST: i32 = 16_384;

#[cfg(feature = "testing")]
pub fn at_one_scale() {
    // SAFETY: it takes a constant the system defines and changes this
    // thread's awareness alone; what it answers, the one before, is unused.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE) };
}

fn handle_of(window: &Window) -> Option<isize> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

fn device(length: Pixels, scale: f32) -> i32 {
    (f32::from(length) * scale).round() as i32
}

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

fn any_size(hwnd: HWND) {
    // SAFETY: a plain call on a window of this thread, with a procedure
    // that lives as long as the program.
    unsafe { SetWindowSubclass(hwnd, Some(as_asked), 1, 0) };
}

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

pub fn bring_forward(window: &Window) {
    match handle_of(window) {
        Some(hwnd) => looked_at(hwnd),
        None => tracing::warn!("the hidden window has no handle: it is not told it is looked at"),
    }
}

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

fn tell(told: Vec<(isize, bool)>) {
    for (hwnd, active) in told {
        let state = if active { WA_ACTIVE } else { WA_INACTIVE };
        // SAFETY: a message posted, which GPUI handles as the system's own; a
        // handle gone makes the call fail and nothing else.
        unsafe { PostMessageW(hwnd as HWND, WM_ACTIVATE, state as usize, 0) };
    }
}

thread_local! {
    static LOOKED: RefCell<Looked> = RefCell::default();
}

#[derive(Default)]
struct Looked(Vec<isize>);

impl Looked {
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

    fn unlook(&mut self, hwnd: isize) -> Vec<(isize, bool)> {
        self.0.retain(|&other| other != hwnd);
        vec![(hwnd, false)]
    }

    fn gone(&mut self, hwnd: isize) -> Vec<(isize, bool)> {
        let was_looked_at = self.0.last() == Some(&hwnd);
        self.0.retain(|&other| other != hwnd);
        match self.0.last() {
            Some(&next) if was_looked_at => vec![(next, true)],
            _ => Vec::new(),
        }
    }
}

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
