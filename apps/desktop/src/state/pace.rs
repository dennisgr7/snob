//! Frames asked for a while ahead rather than at the next refresh: one
//! pending frame a window, pushed back by a frame drawn meanwhile, drawn at
//! the refresh nearest the interval asked. **No window and no clock**:
//! moments are handed in.

use std::time::{Duration, Instant};

/// The interval of decoration that moves slowly: about 30 frames a second.
/// At the grid's 10 px a second, that is a third of a pixel between frames,
/// and lines on whole pixels step once every three frames or so.
pub const PACED: Duration = Duration::from_millis(33);

/// The interval of the loading ring: about 60 frames a second, 6 degrees
/// of its turn between frames. At every refresh a 165 Hz display drew the
/// screen under it 173 to 182 times a second while something loaded
/// (2026-12-18).
pub const RING: Duration = Duration::from_millis(16);

/// How long after a frame the next is due, so that it is drawn at the
/// display's refresh nearest `every` rather than the first after it: half a
/// refresh early. (At 60 Hz, 33 ms would wait for the 3rd refresh, 50 ms.)
pub fn delay(every: Duration, refresh: Option<Duration>) -> Duration {
    match refresh {
        Some(refresh) if !refresh.is_zero() && refresh < every => {
            every.saturating_sub(refresh / 2).max(refresh)
        }
        _ => every,
    }
}

/// A frame pending this long was never looked at again (its window held
/// back or closed, and its id taken by another): it is asked anew.
const LOST: Duration = Duration::from_secs(1);

/// The frames pending, one a window at most.
#[derive(Debug, Default)]
pub struct Paced {
    /// Each window with a frame pending, and when a frame of it last asked.
    pending: Vec<(u64, Instant)>,
}

/// What a refresh does with a window's pending frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fired {
    /// Draw it: it is no longer pending.
    Draw,
    /// Not due for this much more: look again at the next refresh.
    Wait(Duration),
    /// None is pending: it was drawn by another look.
    Gone,
}

impl Paced {
    /// `window` asked at `at`: true when no frame was pending, so its
    /// refreshes have to be looked at.
    pub fn ask(&mut self, window: u64, at: Instant) -> bool {
        match self.pending.iter_mut().find(|(each, _)| *each == window) {
            Some((_, asked)) => {
                let lost = at.saturating_duration_since(*asked) >= LOST;
                *asked = (*asked).max(at);
                lost
            }
            None => {
                self.pending.push((window, at));
                true
            }
        }
    }

    /// A refresh of `window` at `at`, for frames `delay` apart: draw,
    /// forgetting the frame, or wait what is left since the last ask.
    pub fn fired(&mut self, window: u64, at: Instant, delay: Duration) -> Fired {
        let Some(found) = self.pending.iter().position(|(each, _)| *each == window) else {
            return Fired::Gone;
        };
        let due = self.pending[found].1 + delay;
        if at >= due {
            self.pending.swap_remove(found);
            Fired::Draw
        } else {
            Fired::Wait(due - at)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_paced_frame_lands_on_the_refresh_nearest_its_interval() {
        assert_eq!(delay(PACED, None), PACED);
        let at_60 = Duration::from_secs_f64(1.0 / 60.0);
        let wait = delay(PACED, Some(at_60));
        assert!(wait > MS(24) && wait < MS(25), "{wait:?}");
        // The refresh after the wait is the second: 33.3 ms after the frame.
        assert_eq!((wait.as_secs_f64() / at_60.as_secs_f64()).ceil(), 2.0);
        let at_164 = Duration::from_secs_f64(1.0 / 164.0);
        let wait = delay(PACED, Some(at_164));
        assert!(wait > MS(29) && wait < MS(31), "{wait:?}");
        for slow in [Duration::from_secs_f64(1.0 / 30.0), MS(50)] {
            assert_eq!(delay(PACED, Some(slow)), PACED);
        }
        assert_eq!(delay(PACED, Some(Duration::ZERO)), PACED);
    }

    #[test]
    fn a_second_ask_while_one_is_pending_looks_at_no_more_refreshes() {
        let mut paced = Paced::default();
        let start = Instant::now();
        assert!(paced.ask(1, start));
        assert!(!paced.ask(1, start + MS(5)));
        assert_eq!(paced.fired(1, start + MS(40), PACED), Fired::Draw);
        assert_eq!(paced.fired(1, start + MS(41), PACED), Fired::Gone);
        assert!(paced.ask(1, start + MS(41)), "drawn, it is asked anew");
    }

    #[test]
    fn a_frame_never_looked_at_again_is_asked_anew() {
        let mut paced = Paced::default();
        let start = Instant::now();
        assert!(paced.ask(1, start));
        assert!(!paced.ask(1, start + MS(900)));
        assert!(paced.ask(1, start + MS(1900)));
    }

    #[test]
    fn at_60_hz_every_second_refresh_draws() {
        let refresh = Duration::from_secs_f64(1.0 / 60.0);
        let wait = delay(PACED, Some(refresh));
        let mut paced = Paced::default();
        let start = Instant::now();
        let mut drawn = Vec::new();
        paced.ask(1, start);
        for at in 1..=60 {
            let now = start + refresh * at;
            if paced.fired(1, now, wait) == Fired::Draw {
                drawn.push(at);
                paced.ask(1, now);
            }
        }
        assert_eq!(drawn, (1..=30).map(|at| at * 2).collect::<Vec<_>>());
    }

    #[test]
    fn a_frame_drawn_meanwhile_pushes_the_paced_one_back() {
        let mut paced = Paced::default();
        let start = Instant::now();
        paced.ask(1, start);
        paced.ask(1, start + MS(20));
        assert_eq!(paced.fired(1, start + MS(33), PACED), Fired::Wait(MS(20)));
        assert_eq!(paced.fired(1, start + MS(53), PACED), Fired::Draw);
        // An ask read out of order pushes nothing forward.
        paced.ask(1, start + MS(60));
        paced.ask(1, start + MS(55));
        assert_eq!(paced.fired(1, start + MS(93), PACED), Fired::Draw);
    }

    #[test]
    fn each_window_has_its_own_pending_frame() {
        let mut paced = Paced::default();
        let start = Instant::now();
        assert!(paced.ask(1, start));
        assert!(paced.ask(2, start + MS(10)));
        assert_eq!(paced.fired(1, start + MS(33), PACED), Fired::Draw);
        assert_eq!(paced.fired(2, start + MS(33), PACED), Fired::Wait(MS(10)));
        assert!(paced.ask(1, start + MS(34)));
        assert!(!paced.ask(2, start + MS(34)));
    }
}
