//! Every frame a view asks for, asked here ([`ask`], [`spin`], [`pace`]
//! and [`present`]), so the shell can tell the meter (`state::frames`) a frame
//! something moving asked for from one a pointer, a key or an answer drew.
//! **Nothing else in the app calls `request_animation_frame`**: a test reads
//! the sources. Decoration that moves slowly is paced (`state::pace`): a
//! frame every few refreshes, not one each.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Context, EntityId, RenderImage, Window};

use crate::state::pace::{self, Fired, Paced};

thread_local! {
    /// The windows, by id, whose next frame has been asked for.
    static ASKED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    /// The paced frames pending.
    static PACED: RefCell<Paced> = RefCell::default();
}

#[cfg(feature = "testing")]
thread_local! {
    /// The paced frames each window was sent, by id.
    static SENT: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    /// How many of each window's frames came for what never rests: a turn
    /// of [`spin`], or a refresh looked at for [`pace`]. By id.
    static UNRESTING: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    /// The video frames each window was given to show ([`present`]), by id.
    static PRESENTED: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Asks for `window`'s next frame, for something that moves.
pub fn ask(window: &Window) {
    note(window.window_handle().window_id().as_u64());
    window.request_animation_frame();
}

/// Asks for `window`'s next frame for what turns for as long as it is
/// drawn, as the loading ring: a test waiting for the window to rest
/// counts these apart ([`unresting`]), since they never stop.
pub fn spin(window: &Window) {
    let id = window.window_handle().window_id().as_u64();
    note(id);
    let view = window.current_view();
    window.on_next_frame(move |_, cx| {
        #[cfg(feature = "testing")]
        counted(&UNRESTING, id);
        cx.notify(view);
    });
}

/// Asks for a frame of `window` about [`pace::PACED`] from now, while
/// drawing, for decoration that moves slowly: noted as asked when it comes,
/// so the meter counts the run.
pub fn pace(window: &Window, cx: &App) {
    ask_in(pace::PACED, window, cx);
}

/// As [`pace`], about `every` apart: a frame drawn meanwhile pushes it
/// back, so frames drawn for other reasons are shared rather than added.
///
/// **Each refresh looks, and draws nothing until the frame is due**: a
/// next-frame callback that notifies no view costs no frame. A timer was
/// tried and measured worse: Windows' thread pool wakes on its 15.6 ms
/// tick, sometimes one early, and drew 16 frames a second, not 30.
pub fn ask_in(every: Duration, window: &Window, cx: &App) {
    let id = window.window_handle().window_id().as_u64();
    let delay = pace::delay(every, window.refresh_interval(cx));
    let now = cx.background_executor().now();
    if PACED.with_borrow_mut(|paced| paced.ask(id, now)) {
        at_each_refresh(id, window.current_view(), delay, window);
    }
}

/// Looks at `window`'s next refresh whether its paced frame is due, and
/// notifies `view` then, or looks again at the refresh after.
fn at_each_refresh(id: u64, view: EntityId, delay: Duration, window: &Window) {
    window.on_next_frame(move |window, cx| {
        #[cfg(feature = "testing")]
        counted(&UNRESTING, id);
        let now = cx.background_executor().now();
        match PACED.with_borrow_mut(|paced| paced.fired(id, now, delay)) {
            Fired::Draw => {
                note(id);
                #[cfg(feature = "testing")]
                counted(&SENT, id);
                cx.notify(view);
            }
            Fired::Wait(_) => at_each_refresh(id, view, delay, window),
            Fired::Gone => {}
        }
    });
}

/// How many paced frames `window` has been sent.
#[cfg(feature = "testing")]
pub fn paced(window: &Window) -> u64 {
    count_of(&SENT, window.window_handle().window_id().as_u64())
}

/// How many of `window`'s next-frame callbacks so far were for what never
/// rests: a [`spin`], or a refresh looked at for [`pace`].
#[cfg(feature = "testing")]
pub fn unresting(window: &Window) -> u64 {
    count_of(&UNRESTING, window.window_handle().window_id().as_u64())
}

#[cfg(feature = "testing")]
type Counts = std::thread::LocalKey<RefCell<Vec<(u64, u64)>>>;

#[cfg(feature = "testing")]
fn counted(counts: &'static Counts, id: u64) {
    counts.with_borrow_mut(
        |counts| match counts.iter_mut().find(|(each, _)| *each == id) {
            Some((_, count)) => *count += 1,
            None => counts.push((id, 1)),
        },
    );
}

#[cfg(feature = "testing")]
fn count_of(counts: &'static Counts, id: u64) -> u64 {
    counts.with_borrow(|counts| {
        counts
            .iter()
            .find(|(each, _)| *each == id)
            .map_or(0, |(_, count)| *count)
    })
}

/// Presents a new video frame on `window`, dropping `previous` from the
/// atlas when one was shown before, and notes the window as asked so
/// `state::frames::FrameMeter` counts the video's frames as a measured run.
pub fn present<T: 'static>(
    window: &mut Window,
    previous: Option<Arc<RenderImage>>,
    cx: &mut Context<T>,
) {
    if let Some(old) = previous {
        let _ = window.drop_image(old);
    }
    let id = window.window_handle().window_id().as_u64();
    note(id);
    #[cfg(feature = "testing")]
    counted(&PRESENTED, id);
    cx.notify();
}

/// How many video frames `window` has been given to show so far.
#[cfg(feature = "testing")]
pub fn presented(window: &Window) -> u64 {
    count_of(&PRESENTED, window.window_handle().window_id().as_u64())
}

/// Whether `window`'s frame before this one asked for it, forgotten once
/// said: read before anything of this frame asks.
pub fn asked(window: &Window) -> bool {
    taken(window.window_handle().window_id().as_u64())
}

fn note(id: u64) {
    ASKED.with_borrow_mut(|asked| {
        if !asked.contains(&id) {
            asked.push(id);
        }
    });
}

fn taken(id: u64) -> bool {
    ASKED.with_borrow_mut(|asked| match asked.iter().position(|each| *each == id) {
        Some(at) => {
            asked.swap_remove(at);
            true
        }
        None => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_asked_for_is_said_once_and_for_its_own_window_alone() {
        note(7);
        note(7);
        note(9);
        assert!(taken(7));
        assert!(!taken(7), "said once");
        assert!(!taken(8), "another window asked nothing");
        assert!(taken(9));
    }

    #[cfg(feature = "testing")]
    #[test]
    fn what_never_rests_is_counted_for_its_own_window_alone() {
        counted(&UNRESTING, 7);
        counted(&UNRESTING, 7);
        counted(&UNRESTING, 9);
        assert_eq!(count_of(&UNRESTING, 7), 2);
        assert_eq!(count_of(&UNRESTING, 9), 1);
        assert_eq!(count_of(&UNRESTING, 8), 0, "another window asked nothing");
        assert_eq!(
            count_of(&SENT, 7),
            0,
            "the paced frames sent are counted apart"
        );
    }

    #[test]
    fn nothing_but_this_module_asks_for_a_frame() {
        fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|ext| ext == "rs")
                    && !path.ends_with("ui/frames.rs")
                    && std::fs::read_to_string(&path)
                        .unwrap()
                        .contains("request_animation_frame")
                {
                    found.push(path.display().to_string());
                }
            }
        }
        let mut found = Vec::new();
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut found,
        );
        assert!(found.is_empty(), "ask through `ui::frames::ask`: {found:?}");
    }
}
