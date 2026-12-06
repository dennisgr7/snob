//! How long things move, and how: short, ending slowly, and replaced by a
//! brief fade where the system asks for less motion. **Every animation ends
//! in a fixed state**; nothing loops but the loading ring, which says that
//! something is going on and keeps turning either way, and the grid behind
//! the automations' introduction, which is decoration: it drifts only while
//! the window is looked at, and never under "reduce motion". **One curve
//! for every move** ([`STANDARD`]) but the frame's, which starts and ends
//! slowly ([`ease_in_out`]), and what lands on something ([`spring`]): a
//! dialog over the screen, a switch's thumb. A dialog leaves faster than it
//! came ([`MODAL_EXIT`]).

use std::time::Duration;

/// A change that answers a pointer or a key: a hover, a press, a focus.
pub const INTERACTION: Duration = Duration::from_millis(180);

/// A press, from the pointer going down to the control back as it was:
/// in quickly, back slowly (`state::touch::press`).
pub const PRESS: Duration = Duration::from_millis(280);

/// The pop of a drawing that turns on, as a reel's heart: up past its size
/// and back (`state::touch::pop`).
pub const POP: Duration = Duration::from_millis(420);

/// One reel giving way to the next in the Reels column.
pub const REEL_STEP: Duration = Duration::from_millis(340);

/// Something coming into view.
pub const ENTER: Duration = Duration::from_millis(300);

/// How much of a screen is still seen as it leaves, and already seen in the
/// first frame of the next: **the panel is never left blank between two
/// screens**, however long the next one's first frame takes to draw (new
/// text and drawings to lay out, a slow renderer).
pub const THROUGH: f32 = 0.3;

/// Something leaving it.
pub const EXIT: Duration = Duration::from_millis(250);

/// A dialog or the palette coming in over the screen, landing on a
/// [`spring`]: its time holds the spring's settling, so it is longer than
/// an [`ENTER`] that brakes.
pub const MODAL_ENTER: Duration = Duration::from_millis(380);

/// A menu or a list of choices opening from what was pressed.
pub const MENU_ENTER: Duration = Duration::from_millis(220);

/// The veil behind a dialog lifting once the dialog is gone, so what was
/// under it is not back at full strength in one frame.
pub const VEIL_LIFTS: Duration = Duration::from_millis(200);

/// The glass of a dialog gone, fading and sinking while its veil lifts:
/// under [`VEIL_LIFTS`], so it is gone first, and about as long as a
/// system's own dialog takes to close.
pub const MODAL_EXIT: Duration = Duration::from_millis(140);

/// A switch's thumb crossing its track, or a box's tick growing into it,
/// landing on a [`spring`].
pub const SLIDE: Duration = Duration::from_millis(320);

/// The fade that stands in for any of them under "reduce motion".
pub const FADE: Duration = Duration::from_millis(120);

/// The least the splash stays, so a start that takes no time does not flash.
pub const SPLASH_AT_LEAST: Duration = Duration::from_millis(400);

/// How the welcome comes in: slower than another screen, since it is
/// looked at rather than used. A [`FADE`] under "reduce motion", like any
/// other move.
pub const WELCOME_ENTER: Duration = Duration::from_millis(600);

/// How long the welcome stays, from when it starts coming in, before the
/// home screen takes its place. **The same under "reduce motion"**: it is
/// time to read the name, not a move. 1.2 s was reported as too short.
pub const WELCOME_STAYS: Duration = Duration::from_millis(2800);

/// How long a picture takes to come in once it is read, when it was not
/// there at once: a fade and a small growth into its circle.
pub const PICTURE_ARRIVES: Duration = Duration::from_millis(260);

/// One turn of the loading ring.
pub const RING_TURN: Duration = Duration::from_millis(1100);

/// The frame opening once somebody is signed in: the screen before it
/// leaves and home comes in inside it, which hides the panel's reflow.
pub const FRAME_OPEN: Duration = Duration::from_millis(520);

/// The frame closing, on signing out or adding an account: shorter, as
/// leaving is.
pub const FRAME_CLOSE: Duration = Duration::from_millis(380);

/// When the rail's first icon starts coming in, after the frame began to
/// open: once the rail has room for it.
pub const RAIL_ICON_DELAY: Duration = Duration::from_millis(220);

/// How long each of the rail's icons takes to come in.
pub const RAIL_ICON_ENTER: Duration = Duration::from_millis(260);

/// How long after one icon the next starts.
pub const RAIL_ICON_STAGGER: Duration = Duration::from_millis(70);

/// How long the icons take to leave, all together, as the frame closes.
pub const RAIL_ICON_LEAVE: Duration = Duration::from_millis(150);

/// The outline of the settings beside their scrollbar, coming and going as
/// the thumb is held and let go.
pub const OUTLINE_ENTER: Duration = INTERACTION;

/// What a transition does, beside taking time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub lasts: Duration,
    /// How far it travels, in logical pixels: none under "reduce motion".
    pub travels: f32,
    /// The scale it starts or ends at beside 1: 1 under "reduce motion".
    pub scales: f32,
}

/// The move asked for, or the fade that replaces it when `reduce` is on.
pub fn moved(reduce: bool, lasts: Duration, travels: f32, scales: f32) -> Move {
    if reduce {
        Move {
            lasts: FADE,
            travels: 0.0,
            scales: 1.0,
        }
    } else {
        Move {
            lasts,
            travels,
            scales,
        }
    }
}

/// How far through a move time is, from 0 to 1: `elapsed` of `lasts`, and
/// the end once a move that takes no time has begun.
pub fn progress(elapsed: Duration, lasts: Duration) -> f32 {
    if lasts.is_zero() {
        return 1.0;
    }
    (elapsed.as_secs_f32() / lasts.as_secs_f32()).clamp(0.0, 1.0)
}

/// A cubic Bezier from (0, 0) to (1, 1) through two control points, as CSS's
/// `cubic-bezier()` names one: how far a move has gone for how far through
/// its time it is. **The points are held inside the unit square**, so the
/// curve is a function of time, starts at 0, ends at 1 and never goes back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

/// The curve every move takes but the frame's: it leaves at rest, so the
/// first frame does not jump, and brakes long into its end.
pub const STANDARD: Curve = Curve::new(0.2, 0.0, 0.0, 1.0);

impl Curve {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// How far the move has gone at `t` of its time, both from 0 to 1;
    /// before the start (or not a number) is 0, past the end is 1.
    pub fn at(self, t: f32) -> f32 {
        if t.is_nan() || t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        let x = Cubic::through(self.x1, self.x2);
        let y = Cubic::through(self.y1, self.y2);
        let along = x.solve(f64::from(t));
        (y.at(along) as f32).clamp(0.0, 1.0)
    }
}

/// One coordinate of the curve as a polynomial of its parameter `s`:
/// `((a s + b) s + c) s`, in `f64` so the solving is exact to an `f32`.
struct Cubic {
    a: f64,
    b: f64,
    c: f64,
}

impl Cubic {
    fn through(p1: f32, p2: f32) -> Self {
        let unit = |p: f32| {
            if p.is_nan() {
                0.0
            } else {
                f64::from(p.clamp(0.0, 1.0))
            }
        };
        let c = 3.0 * unit(p1);
        let b = 3.0 * (unit(p2) - unit(p1)) - c;
        Self {
            a: 1.0 - c - b,
            b,
            c,
        }
    }

    fn at(&self, s: f64) -> f64 {
        ((self.a * s + self.b) * s + self.c) * s
    }

    fn slope(&self, s: f64) -> f64 {
        (3.0 * self.a * s + 2.0 * self.b) * s + self.c
    }

    /// The `s` where this coordinate is `t`, in `0..=1`: Newton's method
    /// from `t`, and halving the interval where it is slow or leaves it
    /// (a flat start, as `x1 = 0` makes).
    fn solve(&self, t: f64) -> f64 {
        const CLOSE: f64 = 1e-12;
        let mut s = t;
        for _ in 0..8 {
            let off = self.at(s) - t;
            if off.abs() < CLOSE {
                return s;
            }
            let slope = self.slope(s);
            if slope.abs() < 1e-6 {
                break;
            }
            s -= off / slope;
            if !(0.0..=1.0).contains(&s) {
                break;
            }
        }
        let (mut low, mut high) = (0.0, 1.0);
        s = t;
        for _ in 0..64 {
            let off = self.at(s) - t;
            if off.abs() < CLOSE {
                break;
            }
            if off < 0.0 {
                low = s;
            } else {
                high = s;
            }
            s = (low + high) / 2.0;
        }
        s
    }
}

/// A curve that brakes at its end: [`STANDARD`], from 0 to 1.
pub fn ease_out(t: f32) -> f32 {
    STANDARD.at(t)
}

/// A curve that starts and ends slowly: the cubic ease-in-out, from 0 to 1.
/// For what moves from one place to another, the frame's shape.
pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// How much of its speed a [`spring`] loses, of what would stop it without
/// going past (1): at 0.7 it goes past its end once, by about a twentieth,
/// which reads as landing and not as bouncing.
const DAMPING: f64 = 0.7;

/// How fast a [`spring`] swings, in radians over its whole time: at 10 it
/// is within a thousandth of its end when its time is up, so holding the
/// end from there is no jump.
const STIFFNESS: f64 = 10.0;

/// A curve that lands: it leaves at rest, goes a little past its end and
/// comes back to it, as something with weight on a spring does. From 0 to
/// 1 and **once above 1**, so it is for a place or a size, never for how
/// much of something shows.
pub fn spring(t: f32) -> f32 {
    if t.is_nan() || t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let t = f64::from(t);
    let decay = DAMPING * STIFFNESS;
    let swing = STIFFNESS * (1.0 - DAMPING * DAMPING).sqrt();
    let left = (-decay * t).exp() * ((swing * t).cos() + decay / swing * (swing * t).sin());
    (1.0 - left) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_leaves_at_rest_goes_past_its_end_once_and_lands_on_it() {
        assert_eq!(spring(0.0), 0.0);
        assert_eq!(spring(1.0), 1.0);
        assert_eq!(spring(-1.0), 0.0);
        assert_eq!(spring(3.0), 1.0);
        assert_eq!(spring(f32::NAN), 0.0);
        assert!(spring(0.02) < 0.02, "no jump on the first frame");
        let steps: Vec<f32> = (0..=200).map(|step| spring(step as f32 / 200.0)).collect();
        let top = steps.iter().copied().fold(0.0, f32::max);
        assert!(top > 1.02 && top < 1.06, "{top} at its furthest");
        // Up to its furthest, then back to its end and not past it again.
        let at_top = steps.iter().position(|at| *at == top).unwrap();
        assert!(steps[..=at_top].windows(2).all(|two| two[1] >= two[0]));
        let back = at_top + steps[at_top..].iter().position(|at| *at <= 1.0).unwrap();
        for at in &steps[back..] {
            assert!(*at <= 1.0 && (*at - 1.0).abs() < 3e-3, "{at} once back");
        }
        let near_the_end = spring(0.995);
        assert!((near_the_end - 1.0).abs() < 2e-3, "{near_the_end}");
    }

    #[test]
    fn what_opens_over_the_screen_is_quick_and_a_dialog_has_time_to_land() {
        assert!(MENU_ENTER < ENTER && MENU_ENTER > INTERACTION);
        assert!(MODAL_ENTER > ENTER && MODAL_ENTER <= Duration::from_millis(400));
        assert!(VEIL_LIFTS <= EXIT);
    }

    #[test]
    fn the_durations_are_inside_what_the_design_allows() {
        assert!((150..=200).contains(&INTERACTION.as_millis()));
        for lasts in [ENTER, EXIT] {
            assert!((250..=350).contains(&lasts.as_millis()));
        }
        assert!(FADE < INTERACTION);
    }

    #[test]
    fn the_welcome_is_on_screen_long_enough_to_read_once_it_has_come_in() {
        assert!(WELCOME_ENTER > ENTER);
        let read = WELCOME_STAYS - WELCOME_ENTER;
        assert!(read >= Duration::from_secs(2), "{read:?} to read the name");
    }

    #[test]
    fn the_curve_starts_at_rest_and_brakes_long_at_its_end() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert!(ease_out(0.05) < 0.05, "no jump on the first frame");
        let first_half = ease_out(0.5);
        assert!(first_half > 0.8, "most of the way in half the time");
        let mut before = 0.0;
        for step in 1..=20 {
            let now = ease_out(step as f32 / 20.0);
            assert!(now > before, "never backward");
            before = now;
        }
    }

    /// Where the curve is at `t`, found by halving alone, to compare with.
    fn halved(curve: Curve, t: f64) -> f64 {
        let x = Cubic::through(curve.x1, curve.x2);
        let y = Cubic::through(curve.y1, curve.y2);
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..80 {
            let middle = (low + high) / 2.0;
            if x.at(middle) < t {
                low = middle;
            } else {
                high = middle;
            }
        }
        y.at((low + high) / 2.0)
    }

    #[test]
    fn the_standard_curve_is_the_one_its_points_describe() {
        // Worked out apart, by halving in f64 on (0.2, 0, 0, 1).
        for (t, expected) in [
            (0.05, 0.02853),
            (0.25, 0.60722),
            (0.5, 0.87783),
            (0.75, 0.97548),
            (0.9, 0.99646),
        ] {
            let at = STANDARD.at(t);
            assert!((at - expected).abs() < 1e-4, "{at} at {t}");
        }
        for step in 0..=100 {
            let t = step as f64 / 100.0;
            let at = f64::from(STANDARD.at(t as f32));
            assert!((at - halved(STANDARD, t)).abs() < 1e-3, "{at} at {t}");
        }
    }

    #[test]
    fn a_curve_meets_its_ends_and_holds_them_outside_its_time() {
        for curve in [
            STANDARD,
            Curve::new(0.0, 0.0, 1.0, 1.0),
            Curve::new(0.0, 0.0, 0.0, 0.0),
            Curve::new(1.0, 1.0, 1.0, 1.0),
            Curve::new(0.42, 0.0, 0.58, 1.0),
        ] {
            assert_eq!(curve.at(0.0), 0.0, "{curve:?}");
            assert_eq!(curve.at(1.0), 1.0, "{curve:?}");
            assert_eq!(curve.at(-3.0), 0.0, "{curve:?}");
            assert_eq!(curve.at(7.0), 1.0, "{curve:?}");
            assert_eq!(curve.at(f32::NAN), 0.0, "{curve:?}");
        }
        let straight = Curve::new(0.0, 0.0, 1.0, 1.0);
        assert!((straight.at(0.3) - 0.3).abs() < 1e-5);
    }

    #[test]
    fn progress_is_the_share_of_the_time_gone_and_a_move_of_no_time_is_over() {
        let lasts = Duration::from_millis(200);
        assert_eq!(progress(Duration::ZERO, lasts), 0.0);
        assert!((progress(Duration::from_millis(50), lasts) - 0.25).abs() < 1e-6);
        assert_eq!(progress(Duration::from_secs(9), lasts), 1.0);
        assert_eq!(progress(Duration::ZERO, Duration::ZERO), 1.0);
    }

    proptest::proptest! {
        #[test]
        fn a_curve_never_goes_back_never_leaves_its_square_and_is_always_a_number(
            x1 in proptest::num::f32::ANY,
            y1 in proptest::num::f32::ANY,
            x2 in proptest::num::f32::ANY,
            y2 in proptest::num::f32::ANY,
            t in -0.5f32..1.5,
            later in 0.0f32..0.5,
        ) {
            let curve = Curve::new(x1, y1, x2, y2);
            let now = curve.at(t);
            let then = curve.at(t + later);
            proptest::prop_assert!((0.0..=1.0).contains(&now), "{now}");
            proptest::prop_assert!((0.0..=1.0).contains(&then), "{then}");
            proptest::prop_assert!(then >= now - 1e-5, "{now} then {then}");
        }

        #[test]
        fn a_curve_inside_its_square_is_where_halving_finds_it(
            x1 in 0.0f32..=1.0,
            y1 in 0.0f32..=1.0,
            x2 in 0.0f32..=1.0,
            y2 in 0.0f32..=1.0,
            t in 0.0f32..=1.0,
        ) {
            let curve = Curve::new(x1, y1, x2, y2);
            let at = f64::from(curve.at(t));
            let expected = halved(curve, f64::from(t));
            proptest::prop_assert!((at - expected).abs() < 1e-3, "{at} against {expected}");
        }
    }

    #[test]
    fn the_frame_and_its_icons_move_within_what_the_design_allows() {
        assert!(FRAME_CLOSE < FRAME_OPEN);
        // The screen before leaves while the frame opens, and home comes
        // in before it has.
        assert!(EXIT < FRAME_OPEN && FRAME_OPEN < EXIT + ENTER);
        let icons = RAIL_ICON_DELAY + RAIL_ICON_STAGGER * 3 + RAIL_ICON_ENTER;
        assert!(
            icons <= Duration::from_millis(700),
            "{icons:?} for the icons"
        );
        assert!(RAIL_ICON_LEAVE < FRAME_CLOSE);
    }

    #[test]
    fn the_curve_of_a_move_is_slow_at_both_ends_and_symmetric() {
        assert_eq!(ease_in_out(0.0), 0.0);
        assert_eq!(ease_in_out(1.0), 1.0);
        assert_eq!(ease_in_out(-1.0), 0.0);
        assert!((ease_in_out(0.5) - 0.5).abs() < 1e-6);
        assert!(ease_in_out(0.1) < 0.1 && ease_in_out(0.9) > 0.9);
        for step in 1..10 {
            let t = step as f32 / 10.0;
            assert!((ease_in_out(t) + ease_in_out(1.0 - t) - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn less_motion_is_a_short_fade_that_goes_nowhere() {
        let usual = moved(false, ENTER, 16.0, 0.96);
        assert_eq!(
            (usual.lasts, usual.travels, usual.scales),
            (ENTER, 16.0, 0.96)
        );
        let reduced = moved(true, ENTER, 16.0, 0.96);
        assert_eq!(
            (reduced.lasts, reduced.travels, reduced.scales),
            (FADE, 0.0, 1.0)
        );
    }
}
