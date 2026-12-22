use std::time::Duration;

pub const INTERACTION: Duration = Duration::from_millis(180);

pub const PRESS: Duration = Duration::from_millis(280);

pub const POP: Duration = Duration::from_millis(420);

pub const REEL_STEP: Duration = Duration::from_millis(340);

pub const ENTER: Duration = Duration::from_millis(300);

pub const THROUGH: f32 = 0.15;

pub const SCREEN_EXIT: Duration = Duration::from_millis(120);

pub const EXIT: Duration = Duration::from_millis(250);

pub const MODAL_ENTER: Duration = Duration::from_millis(380);

pub const MENU_ENTER: Duration = Duration::from_millis(220);

pub const VEIL_LIFTS: Duration = Duration::from_millis(200);

pub const MODAL_EXIT: Duration = Duration::from_millis(140);

pub const SLIDE: Duration = Duration::from_millis(320);

pub const FADE: Duration = Duration::from_millis(120);

pub const SPLASH_AT_LEAST: Duration = Duration::from_millis(400);

pub const WELCOME_ENTER: Duration = Duration::from_millis(600);

pub const WELCOME_STAYS: Duration = Duration::from_millis(2800);

pub const PICTURE_ARRIVES: Duration = Duration::from_millis(260);

pub const RING_TURN: Duration = Duration::from_millis(1100);

pub const FRAME_OPEN: Duration = Duration::from_millis(520);

pub const FRAME_CLOSE: Duration = Duration::from_millis(380);

pub const RAIL_ICON_DELAY: Duration = Duration::from_millis(220);

pub const RAIL_ICON_ENTER: Duration = Duration::from_millis(260);

pub const RAIL_ICON_STAGGER: Duration = Duration::from_millis(70);

pub const RAIL_ICON_LEAVE: Duration = Duration::from_millis(150);

pub const STAGGER: Duration = Duration::from_millis(30);

pub const STAGGER_MOST: Duration = Duration::from_millis(340);

pub fn stagger(at: usize) -> Duration {
    STAGGER
        .saturating_mul(u32::try_from(at).unwrap_or(u32::MAX))
        .min(STAGGER_MOST)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub lasts: Duration,
    pub travels: f32,
    pub scales: f32,
}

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

pub fn progress(elapsed: Duration, lasts: Duration) -> f32 {
    if lasts.is_zero() {
        return 1.0;
    }
    (elapsed.as_secs_f32() / lasts.as_secs_f32()).clamp(0.0, 1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Curve {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

pub const STANDARD: Curve = Curve::new(0.2, 0.0, 0.0, 1.0);

pub const LEAVING: Curve = Curve::new(0.4, 0.0, 1.0, 1.0);

impl Curve {
    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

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

pub fn ease_out(t: f32) -> f32 {
    STANDARD.at(t)
}

pub fn ease_in(t: f32) -> f32 {
    LEAVING.at(t)
}

pub fn ease_out_quad(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(2)
}

pub fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

pub fn smoothstep_travel(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u.powi(3) - u.powi(4) / 2.0
}

pub fn ease_in_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

const DAMPING: f64 = 0.7;

const STIFFNESS: f64 = 10.0;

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
    fn a_screen_gives_way_quickly_and_speeding_up_and_the_next_takes_its_time() {
        assert!(SCREEN_EXIT < ENTER);
        let whole = (SCREEN_EXIT + ENTER).as_millis();
        assert!(
            (400..=450).contains(&whole),
            "{whole} ms from one screen to the next"
        );
        const { assert!(THROUGH > 0.0 && THROUGH <= 0.2) };
        let step = 0.01;
        let early = ease_in(step) / step;
        let late = (1.0 - ease_in(1.0 - step)) / step;
        assert!(
            late > early,
            "it leaves without braking: {early} then {late}"
        );
        assert_eq!((ease_in(0.0), ease_in(1.0)), (0.0, 1.0));
    }

    #[test]
    fn one_after_the_other_waits_the_same_step_up_to_a_ceiling() {
        assert_eq!(stagger(0), Duration::ZERO);
        assert_eq!(stagger(2), STAGGER * 2);
        assert_eq!(stagger(10_000), STAGGER_MOST);
        assert_eq!(stagger(usize::MAX), STAGGER_MOST);
    }

    #[test]
    fn the_shared_curves_start_at_rest_and_end_at_one() {
        assert_eq!(ease_out_quad(0.0), 0.0);
        assert_eq!(ease_out_quad(1.0), 1.0);
        assert!(ease_out_quad(0.5) > 0.5, "it brakes");
        assert_eq!(smoothstep(0.0), 0.0);
        assert_eq!(smoothstep(1.0), 1.0);
        assert_eq!(smoothstep_travel(1.0), 0.5);
        let step = 1e-4;
        let slope = (smoothstep_travel(0.5 + step) - smoothstep_travel(0.5)) / step;
        assert!(
            (slope - smoothstep(0.5)).abs() < 1e-3,
            "the travel is the speed's integral"
        );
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
