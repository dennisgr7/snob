use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, Context, EntityId, RenderImage, Window};

pub use crate::state::pace::Ambient;
use crate::state::pace::{self, Fired, Paced};

thread_local! {
    static ASKED: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
    static PACED: RefCell<Paced> = RefCell::default();
    static HELD: RefCell<Vec<(u64, Arc<RenderImage>)>> = const { RefCell::new(Vec::new()) };
}

#[cfg(feature = "testing")]
thread_local! {
    static SENT: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    static UNRESTING: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
    static PRESENTED: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

pub fn ask(window: &Window) {
    note(window.window_handle().window_id().as_u64());
    window.request_animation_frame();
}

pub fn pace(window: &Window, cx: &App) {
    ask_in(pace::PACED, window, cx);
}

pub fn ambient(look: &crate::ui::look::Look, resting: bool, window: &Window, cx: &App) -> Ambient {
    let saving = look.settings.saving_battery || cx.power_mode() == gpui_kit::PowerMode::LowPower;
    pace::ambient(
        window.is_window_active() && !resting,
        saving,
        look.settings.plugged_in,
    )
}

pub fn keep(ambient: Ambient, window: &Window, cx: &App) {
    match ambient {
        Ambient::Still => {}
        Ambient::Paced => pace(window, cx),
        Ambient::Full => ask(window),
    }
}

pub fn ask_in(every: Duration, window: &Window, cx: &App) {
    let id = window.window_handle().window_id().as_u64();
    let view = window.current_view();
    let key = id.rotate_left(32) ^ view.as_u64();
    note(id);
    let delay = pace::delay(every, window.refresh_interval(cx));
    let now = cx.background_executor().now();
    if PACED.with_borrow_mut(|paced| paced.ask(key, now)) {
        at_each_refresh(id, key, view, delay, window);
    }
}

fn at_each_refresh(id: u64, key: u64, view: EntityId, delay: Duration, window: &Window) {
    window.on_next_frame(move |window, cx| {
        #[cfg(feature = "testing")]
        counted(&UNRESTING, id);
        let now = cx.background_executor().now();
        match PACED.with_borrow_mut(|paced| paced.fired(key, now, delay)) {
            Fired::Draw => {
                note(id);
                #[cfg(feature = "testing")]
                counted(&SENT, id);
                cx.notify(view);
            }
            Fired::Wait(_) => at_each_refresh(id, key, view, delay, window),
            Fired::Gone => {}
        }
    });
}

#[cfg(feature = "testing")]
pub fn paced(window: &Window) -> u64 {
    count_of(&SENT, window.window_handle().window_id().as_u64())
}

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

pub fn present<T: 'static>(
    window: &mut Window,
    previous: Option<Arc<RenderImage>>,
    cx: &mut Context<T>,
) {
    let id = window.window_handle().window_id().as_u64();
    if let Some(prev) = previous
        && let Some(older) = swap_held(id, prev)
    {
        let _ = window.drop_image(older);
    }
    note(id);
    #[cfg(feature = "testing")]
    counted(&PRESENTED, id);
    cx.notify();
}

pub fn release_held(window: &mut Window) {
    let id = window.window_handle().window_id().as_u64();
    if let Some(held) = take_held(id) {
        let _ = window.drop_image(held);
    }
}

fn swap_held(id: u64, next: Arc<RenderImage>) -> Option<Arc<RenderImage>> {
    HELD.with_borrow_mut(|held| match held.iter_mut().find(|(each, _)| *each == id) {
        Some((_, slot)) => Some(std::mem::replace(slot, next)),
        None => {
            held.push((id, next));
            None
        }
    })
}

fn take_held(id: u64) -> Option<Arc<RenderImage>> {
    HELD.with_borrow_mut(|held| {
        held.iter()
            .position(|(each, _)| *each == id)
            .map(|at| held.swap_remove(at).1)
    })
}

#[cfg(feature = "testing")]
pub fn presented(window: &Window) -> u64 {
    count_of(&PRESENTED, window.window_handle().window_id().as_u64())
}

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

    #[test]
    fn held_retains_the_previous_frame_until_the_following_frame_replaces_it() {
        let f0 = crate::player::render_image(2, 2, vec![0; 16]).unwrap();
        let f1 = crate::player::render_image(2, 2, vec![1; 16]).unwrap();
        let f2 = crate::player::render_image(2, 2, vec![2; 16]).unwrap();
        let other = crate::player::render_image(2, 2, vec![3; 16]).unwrap();

        assert!(swap_held(101, Arc::clone(&f0)).is_none());
        assert!(swap_held(202, Arc::clone(&other)).is_none());

        let dropped_first = swap_held(101, Arc::clone(&f1)).expect("N-2 frame released");
        assert!(Arc::ptr_eq(&dropped_first, &f0));

        let dropped_second = swap_held(101, Arc::clone(&f2)).expect("next N-2 frame released");
        assert!(Arc::ptr_eq(&dropped_second, &f1));

        let released = take_held(101).expect("held frame released on cleanup");
        assert!(Arc::ptr_eq(&released, &f2));
        assert!(take_held(101).is_none());

        let other_released = take_held(202).expect("other window kept its own held frame");
        assert!(Arc::ptr_eq(&other_released, &other));
        assert!(take_held(202).is_none());
    }
}
