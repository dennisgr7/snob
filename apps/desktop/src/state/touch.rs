//! How a control answers the pointer: the wash that comes under it and
//! goes, the dip of its drawing as it is pressed, and the pop of a drawing
//! that turns on. **Each is a number for a time gone**, so a control's
//! look is the same for the same moment; under "reduce motion" the wash
//! is a short fade and nothing dips or pops.

use std::time::Duration;

use crate::theme::motion::{self, FADE, INTERACTION, POP, PRESS, SLIDE};

/// How much of its wash a control shows `elapsed` after the pointer came
/// (`over`) or left, having shown `from` of it then: from 0 to 1.
pub fn wash(from: f32, over: bool, elapsed: Duration, reduce: bool) -> f32 {
    let to = if over { 1.0 } else { 0.0 };
    let lasts = if reduce { FADE } else { INTERACTION };
    let through = motion::ease_out(motion::progress(elapsed, lasts));
    (from + (to - from) * through).clamp(0.0, 1.0)
}

/// Whether a wash that showed `from` is still on its way `elapsed` later.
pub fn wash_moves(from: f32, over: bool, elapsed: Duration, reduce: bool) -> bool {
    let to = if over { 1.0 } else { 0.0 };
    let lasts = if reduce { FADE } else { INTERACTION };
    from != to && elapsed < lasts
}

/// How far on a control that slides between off (0) and on (1) is,
/// `elapsed` after it was turned, having been at `from` then: it lands on
/// a spring, **a little past its end once**, so this is a place or a size
/// and is held to 0 and 1 by whoever shows a share with it. At its end at
/// once under "reduce motion".
pub fn slide(from: f32, on: bool, elapsed: Duration, reduce: bool) -> f32 {
    let to = if on { 1.0 } else { 0.0 };
    if reduce {
        return to;
    }
    from + (to - from) * motion::spring(motion::progress(elapsed, SLIDE))
}

/// Whether a slide that was at `from` is still on its way `elapsed` later.
pub fn slide_moves(from: f32, on: bool, elapsed: Duration, reduce: bool) -> bool {
    let to = if on { 1.0 } else { 0.0 };
    !reduce && from != to && elapsed < SLIDE
}

/// The share of a press's time it takes to go in; the rest it comes back.
const IN: f32 = 0.3;

/// How far in a control is `elapsed` after it was pressed, from 0 to 1 and
/// back to 0: quickly in, slowly back. Over once [`PRESS`] has gone.
pub fn press(elapsed: Duration) -> Option<f32> {
    if elapsed >= PRESS {
        return None;
    }
    let at = motion::progress(elapsed, PRESS);
    Some(if at < IN {
        motion::ease_out(at / IN)
    } else {
        1.0 - motion::ease_in_out((at - IN) / (1.0 - IN))
    })
}

/// How much smaller a drawing is at the bottom of a press.
pub const DIP: f32 = 0.14;

/// The scale of a pressed control's drawing: 1 under "reduce motion".
pub fn dip(pressed: f32, reduce: bool) -> f32 {
    if reduce {
        1.0
    } else {
        1.0 - DIP * pressed.clamp(0.0, 1.0)
    }
}

/// How much larger a drawing grows at the top of its pop.
pub const GROWS: f32 = 0.32;

/// The scale of a drawing `elapsed` after it turned on: up past its size
/// and back, once. Over once [`POP`] has gone, and never under "reduce
/// motion".
pub fn pop(elapsed: Duration, reduce: bool) -> Option<f32> {
    if reduce || elapsed >= POP {
        return None;
    }
    let at = motion::progress(elapsed, POP);
    // Up in the first third, back over the rest, braking into its size.
    let grown = if at < 1.0 / 3.0 {
        motion::ease_out(at * 3.0)
    } else {
        1.0 - motion::ease_in_out((at - 1.0 / 3.0) * 1.5)
    };
    Some(1.0 + GROWS * grown)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_wash_comes_in_and_goes_from_where_it_was() {
        assert_eq!(wash(0.0, true, Duration::ZERO, false), 0.0);
        assert_eq!(wash(0.0, true, INTERACTION, false), 1.0);
        assert_eq!(wash(1.0, false, INTERACTION, false), 0.0);
        // Left half-way in, it goes back from there and never jumps.
        let half = wash(0.0, true, MS(40), false);
        assert!(half > 0.0 && half < 1.0);
        assert_eq!(wash(half, false, Duration::ZERO, false), half);
        assert!(wash(half, false, MS(40), false) < half);
        assert!(wash_moves(0.0, true, MS(40), false));
        assert!(!wash_moves(0.0, true, INTERACTION, false));
        assert!(!wash_moves(1.0, true, Duration::ZERO, false));
    }

    #[test]
    fn with_less_motion_a_wash_is_the_short_fade() {
        assert_eq!(wash(0.0, true, FADE, true), 1.0);
        assert!(wash_moves(0.0, true, FADE / 2, true));
        assert!(!wash_moves(0.0, true, FADE, true));
    }

    #[test]
    fn a_slide_lands_a_little_past_its_end_from_where_it_was() {
        assert_eq!(slide(0.0, true, Duration::ZERO, false), 0.0);
        assert_eq!(slide(0.0, true, SLIDE, false), 1.0);
        assert_eq!(slide(1.0, false, SLIDE, false), 0.0);
        let furthest = (0..=64)
            .map(|step| slide(0.0, true, SLIDE.mul_f32(step as f32 / 64.0), false))
            .fold(0.0, f32::max);
        assert!(furthest > 1.0 && furthest < 1.06, "{furthest}");
        // Turned back half-way, it goes on from there.
        let half = slide(0.0, true, MS(60), false);
        assert_eq!(slide(half, false, Duration::ZERO, false), half);
        assert!(slide(half, false, MS(60), false) < half);
        assert!(slide_moves(0.0, true, MS(60), false));
        assert!(!slide_moves(0.0, true, SLIDE, false));
        assert!(!slide_moves(1.0, true, Duration::ZERO, false));
        // Under reduce motion it is there at once.
        assert_eq!(slide(0.0, true, Duration::ZERO, true), 1.0);
        assert!(!slide_moves(0.0, true, Duration::ZERO, true));
    }

    #[test]
    fn a_press_goes_in_and_comes_back_and_ends() {
        assert_eq!(press(Duration::ZERO), Some(0.0));
        let deepest = press(PRESS.mul_f32(IN)).unwrap();
        assert!((deepest - 1.0).abs() < 1e-3, "{deepest}");
        let mut before = 1.0;
        for step in 4..10 {
            let now = press(PRESS.mul_f32(step as f32 / 10.0)).unwrap();
            assert!(now <= before, "it only comes back after its deepest");
            before = now;
        }
        assert_eq!(press(PRESS), None);
        assert_eq!(dip(1.0, false), 1.0 - DIP);
        assert_eq!(dip(1.0, true), 1.0, "nothing dips under reduce motion");
        assert_eq!(dip(0.0, false), 1.0);
    }

    #[test]
    fn a_pop_grows_past_its_size_and_ends_at_it() {
        assert_eq!(pop(Duration::ZERO, false), Some(1.0));
        let top = pop(POP / 3, false).unwrap();
        assert!((top - (1.0 + GROWS)).abs() < 1e-3, "{top}");
        let late = pop(POP.mul_f32(0.95), false).unwrap();
        assert!(late < 1.02, "{late}");
        assert_eq!(pop(POP, false), None);
        assert_eq!(pop(MS(10), true), None, "nothing pops under reduce motion");
    }
}
