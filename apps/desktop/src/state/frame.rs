use std::time::Duration;

use super::flow::{Place, Screen};
use crate::theme::motion;
use crate::theme::tokens::frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Closed,
    Open,
}

impl Shape {
    pub fn openness(self) -> f32 {
        match self {
            Self::Closed => 0.0,
            Self::Open => 1.0,
        }
    }
}

pub fn shape_of(screen: &Screen) -> Shape {
    if screen.signed_in() {
        Shape::Open
    } else {
        Shape::Closed
    }
}

pub const SECTIONS: usize = Place::ALL.len();

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Icon {
    pub presence: f32,
    pub shift: f32,
    pub scale: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Morph {
    from: f32,
    to: f32,
    icons_from: [f32; SECTIONS],
    lasts: Duration,
    reduce: bool,
}

impl Morph {
    pub fn still(shape: Shape) -> Self {
        let at = shape.openness();
        Self {
            from: at,
            to: at,
            icons_from: [at; SECTIONS],
            lasts: Duration::ZERO,
            reduce: false,
        }
    }

    pub fn to(&self) -> Shape {
        if self.to > 0.5 {
            Shape::Open
        } else {
            Shape::Closed
        }
    }

    #[must_use]
    pub fn toward(&self, shape: Shape, elapsed: Duration, reduce: bool) -> Self {
        let from = if reduce {
            shape.openness()
        } else {
            self.openness(elapsed)
        };
        let to = shape.openness();
        let whole = match shape {
            Shape::Open => motion::FRAME_OPEN,
            Shape::Closed => motion::FRAME_CLOSE,
        };
        Self {
            from,
            to,
            icons_from: std::array::from_fn(|at| self.icon(at, elapsed).presence),
            lasts: whole.mul_f32((to - from).abs()),
            reduce,
        }
    }

    pub fn openness(&self, elapsed: Duration) -> f32 {
        if self.lasts.is_zero() {
            return self.to;
        }
        let at = elapsed.as_secs_f32() / self.lasts.as_secs_f32();
        self.from + (self.to - self.from) * motion::ease_in_out(at)
    }

    pub fn icon(&self, at: usize, elapsed: Duration) -> Icon {
        let carried = self.icons_from.get(at).copied().unwrap_or(self.to);
        let presence = match (self.to() == Shape::Open, self.reduce) {
            (true, true) => carried.max(share(elapsed, Duration::ZERO, motion::FADE)),
            (true, false) => {
                let starts = motion::RAIL_ICON_DELAY + motion::RAIL_ICON_STAGGER * at as u32;
                let coming = motion::ease_out(share(elapsed, starts, motion::RAIL_ICON_ENTER));
                carried.max(coming)
            }
            (false, true) => carried * (1.0 - share(elapsed, Duration::ZERO, motion::FADE)),
            (false, false) => {
                carried
                    * (1.0
                        - motion::ease_in(share(elapsed, Duration::ZERO, motion::RAIL_ICON_LEAVE)))
            }
        };
        if self.reduce {
            Icon {
                presence,
                shift: 0.0,
                scale: 1.0,
            }
        } else {
            Icon {
                presence,
                shift: -6.0 * (1.0 - presence),
                scale: 0.85 + 0.15 * presence,
            }
        }
    }

    pub fn moving(&self, elapsed: Duration, sections: usize) -> bool {
        let icons = match (self.to() == Shape::Open, self.reduce) {
            (true, true) => motion::FADE,
            (true, false) => {
                motion::RAIL_ICON_DELAY
                    + motion::RAIL_ICON_STAGGER * (sections.max(1) as u32 - 1)
                    + motion::RAIL_ICON_ENTER
            }
            (false, true) => motion::FADE,
            (false, false) => motion::RAIL_ICON_LEAVE,
        };
        let settled = self.icons_from.iter().all(|carried| *carried == self.to);
        elapsed < self.lasts || (!settled && elapsed < icons)
    }
}

fn share(elapsed: Duration, starts: Duration, lasts: Duration) -> f32 {
    let into = elapsed.saturating_sub(starts);
    if lasts.is_zero() {
        return 1.0;
    }
    (into.as_secs_f32() / lasts.as_secs_f32()).min(1.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub left: f32,
    pub right: f32,
    pub bottom: f32,
    pub radii: [f32; 4],
}

pub fn geometry(openness: f32) -> Geometry {
    let open = openness.clamp(0.0, 1.0);
    let closed = 1.0 - open;
    let round = frame::PANEL_RADIUS * closed;
    Geometry {
        left: frame::SIDE + (frame::RAIL - frame::SIDE) * open,
        right: frame::SIDE * closed,
        bottom: frame::SIDE * closed,
        radii: [frame::PANEL_RADIUS, round, round, round],
    }
}

pub const SET_APART: Place = Place::Automations;

fn apart(shown: &[Place]) -> f32 {
    shown
        .iter()
        .position(|place| *place == SET_APART)
        .unwrap_or(shown.len()) as f32
}

pub fn rail_top(row: f32, shown: &[Place]) -> f32 {
    let apart = apart(shown);
    frame::RAIL_GAP
        + row * (frame::RAIL_BUTTON + frame::RAIL_GAP)
        + frame::RAIL_APART * (row - (apart - 1.0)).clamp(0.0, 1.0)
}

pub fn rail_line_top(shown: &[Place]) -> f32 {
    let apart = apart(shown);
    let above = rail_top(apart - 1.0, shown) + frame::RAIL_BUTTON;
    above + (rail_top(apart, shown) - above - 1.0) / 2.0
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pill {
    pub row: f32,
    pub presence: f32,
}

pub fn pill(
    from: Option<usize>,
    to: Option<usize>,
    elapsed: Duration,
    reduce: bool,
) -> Option<Pill> {
    let lasts = if reduce {
        motion::FADE
    } else {
        motion::INTERACTION
    };
    let at = motion::ease_out(share(elapsed, Duration::ZERO, lasts));
    match (from, to) {
        (Some(from), Some(to)) if !reduce => Some(Pill {
            row: from as f32 + (to as f32 - from as f32) * at,
            presence: 1.0,
        }),
        (_, Some(to)) if from == Some(to) => Some(Pill {
            row: to as f32,
            presence: 1.0,
        }),
        (_, Some(to)) => Some(Pill {
            row: to as f32,
            presence: at,
        }),
        (Some(from), None) if at < 1.0 => Some(Pill {
            row: from as f32,
            presence: 1.0 - at,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::flow::Method;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn the_frame_is_open_where_somebody_is_signed_in_and_closed_on_the_way_in() {
        for screen in [
            Screen::Home,
            Screen::Search,
            Screen::Reels,
            Screen::Automations,
        ] {
            assert_eq!(shape_of(&screen), Shape::Open, "{screen:?}");
        }
        for screen in [
            Screen::Splash,
            Screen::Start {
                expired: None,
                back: false,
            },
            Screen::Start {
                expired: None,
                back: true,
            },
            Screen::Browser,
            Screen::Paste,
            Screen::Updating {
                then: Method::Paste,
                at: crate::state::flow::Updating::Checking,
            },
        ] {
            assert_eq!(shape_of(&screen), Shape::Closed, "{screen:?}");
        }
    }

    #[test]
    fn the_frame_opens_only_forward_and_ends_open() {
        let morph = Morph::still(Shape::Closed).toward(Shape::Open, Duration::ZERO, false);
        let mut before = 0.0;
        for step in 0..=60 {
            let now = morph.openness(MS(step * 10));
            assert!(now >= before, "never backward: {now} after {before}");
            before = now;
        }
        assert_eq!(morph.openness(motion::FRAME_OPEN), 1.0);
        assert_eq!(morph.openness(MS(10_000)), 1.0);
        assert!(morph.moving(MS(500), SECTIONS));
        assert!(
            !morph.moving(MS(2_000), SECTIONS),
            "and then asks for nothing"
        );
    }

    #[test]
    fn a_move_interrupted_half_way_goes_back_from_where_it_was() {
        let opening = Morph::still(Shape::Closed).toward(Shape::Open, Duration::ZERO, false);
        let half = opening.openness(motion::FRAME_OPEN / 2);
        assert!((0.3..0.7).contains(&half), "{half}");

        let closing = opening.toward(Shape::Closed, motion::FRAME_OPEN / 2, false);
        assert!(
            (closing.openness(Duration::ZERO) - half).abs() < 1e-6,
            "no cut"
        );
        assert!(
            closing.lasts < motion::FRAME_CLOSE,
            "a shorter way takes less time"
        );
        assert_eq!(closing.openness(motion::FRAME_CLOSE), 0.0);
        assert_eq!(closing.to(), Shape::Closed);
    }

    #[test]
    fn the_icons_come_in_one_after_the_other_and_leave_together() {
        let opening = Morph::still(Shape::Closed).toward(Shape::Open, Duration::ZERO, false);
        let at = |elapsed| {
            let icons: Vec<f32> = (0..SECTIONS)
                .map(|at| opening.icon(at, elapsed).presence)
                .collect();
            icons
        };
        assert_eq!(at(MS(100)), [0.0; SECTIONS], "not before the frame moved");
        let staggered = at(MS(400));
        assert!(staggered.windows(2).all(|pair| pair[0] > pair[1]));
        assert_eq!(at(MS(700)), [1.0; SECTIONS]);
        let first = opening.icon(0, MS(250));
        assert!(first.shift < 0.0 && first.scale < 1.0, "{first:?}");
        assert_eq!(
            opening.icon(0, MS(700)),
            Icon {
                presence: 1.0,
                shift: 0.0,
                scale: 1.0
            }
        );

        let closing = Morph::still(Shape::Open).toward(Shape::Closed, Duration::ZERO, false);
        let leaving: Vec<f32> = (0..SECTIONS)
            .map(|at| closing.icon(at, motion::RAIL_ICON_LEAVE / 2).presence)
            .collect();
        assert!(
            leaving
                .iter()
                .all(|presence| *presence == leaving[0] && *presence > 0.5),
            "together, gathering speed as they go: {leaving:?}"
        );
        assert_eq!(closing.icon(3, motion::RAIL_ICON_LEAVE).presence, 0.0);
    }

    #[test]
    fn with_less_motion_the_frame_changes_at_once_and_the_icons_only_fade() {
        let opening = Morph::still(Shape::Closed).toward(Shape::Open, Duration::ZERO, true);
        assert_eq!(opening.openness(Duration::ZERO), 1.0);
        let icon = opening.icon(2, motion::FADE / 2);
        assert!((icon.presence - 0.5).abs() < 1e-3);
        assert_eq!((icon.shift, icon.scale), (0.0, 1.0));
        assert!(!opening.moving(motion::FADE, SECTIONS));

        let closing = Morph::still(Shape::Open).toward(Shape::Closed, Duration::ZERO, true);
        assert_eq!(closing.openness(Duration::ZERO), 0.0);
        assert_eq!(closing.icon(0, Duration::ZERO).presence, 1.0);
        let fading = closing.icon(0, motion::FADE / 2);
        assert!((fading.presence - 0.5).abs() < 1e-3);
        assert_eq!((fading.shift, fading.scale), (0.0, 1.0));
        assert_eq!(closing.icon(0, motion::FADE).presence, 0.0);
        assert!(!closing.moving(motion::FADE, SECTIONS));
    }

    #[test]
    fn a_frame_at_rest_asks_for_nothing() {
        for shape in [Shape::Closed, Shape::Open] {
            let still = Morph::still(shape);
            assert!(!still.moving(Duration::ZERO, SECTIONS));
            assert_eq!(still.openness(Duration::ZERO), shape.openness());
            assert_eq!(
                still.toward(shape, Duration::ZERO, false).lasts,
                Duration::ZERO
            );
        }
    }

    #[test]
    fn open_the_panel_meets_the_window_and_leaves_the_rail_its_width() {
        let closed = geometry(0.0);
        assert_eq!(
            (closed.left, closed.right, closed.bottom),
            (frame::SIDE, frame::SIDE, frame::SIDE)
        );
        assert_eq!(closed.radii, [frame::PANEL_RADIUS; 4]);
        let open = geometry(1.0);
        assert_eq!(
            (open.left, open.right, open.bottom),
            (frame::RAIL, 0.0, 0.0)
        );
        let half = geometry(0.5);
        assert!(half.left > frame::SIDE && half.left < frame::RAIL);
        assert_eq!(open.radii, [frame::PANEL_RADIUS, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_line_sets_automations_apart_and_the_selection_still_moves_one_way() {
        let step = frame::RAIL_BUTTON + frame::RAIL_GAP;
        let without_search = [Place::Home, Place::Reels, Place::Automations];
        for shown in [&without_search[..], &Place::ALL[..]] {
            let tops: Vec<f32> = (0..shown.len())
                .map(|at| rail_top(at as f32, shown))
                .collect();
            let apart = shown.len() - 1;
            assert_eq!(shown[apart], SET_APART);
            assert_eq!(tops[0], frame::RAIL_GAP);
            for at in 1..shown.len() {
                let set = if at == apart { frame::RAIL_APART } else { 0.0 };
                assert_eq!(tops[at] - tops[at - 1], step + set, "{shown:?} at {at}");
            }
            let line = rail_line_top(shown);
            let before = tops[apart - 1] + frame::RAIL_BUTTON;
            assert!(line > before && line + 1.0 < tops[apart]);
            let above = line - before;
            let below = tops[apart] - (line + 1.0);
            assert!((above - below).abs() < 1e-3, "{above} above, {below} below");
            let mut before = rail_top(0.0, shown);
            for step in 1..=100 * shown.len() {
                let now = rail_top(step as f32 / 100.0, shown);
                assert!(now > before, "never back: {now} after {before}");
                before = now;
            }
        }
    }

    #[test]
    fn the_selection_slides_between_sections_and_comes_where_there_was_none() {
        let half = motion::INTERACTION / 2;
        let sliding = pill(Some(0), Some(2), half, false).unwrap();
        assert!(sliding.row > 0.0 && sliding.row < 2.0 && sliding.presence == 1.0);
        assert_eq!(
            pill(Some(0), Some(2), motion::INTERACTION, false),
            Some(Pill {
                row: 2.0,
                presence: 1.0
            })
        );
        assert_eq!(
            pill(Some(0), Some(2), Duration::ZERO, true),
            Some(Pill {
                row: 2.0,
                presence: 0.0
            }),
            "with less motion it does not slide"
        );
        assert_eq!(
            pill(Some(0), Some(2), motion::FADE, true),
            Some(Pill {
                row: 2.0,
                presence: 1.0
            }),
            "it fades in where it goes"
        );
        let coming = pill(None, Some(1), half, false).unwrap();
        assert!(coming.presence > 0.0 && coming.presence < 1.0);
        assert_eq!(pill(Some(1), None, motion::INTERACTION, false), None);
        assert_eq!(pill(None, None, Duration::ZERO, false), None);
    }
}
