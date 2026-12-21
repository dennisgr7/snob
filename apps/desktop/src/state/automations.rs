use std::f64::consts::TAU;
use std::time::Duration;

use snob_core::Pk;
use snob_core::automation::{Automation, Node, NodeId, Stage as StepStage, Step, can_join};
use snob_core::watch::schedule::Spec;

use super::settings::fold;
use crate::theme::motion;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Introduced(Vec<Pk>);

impl Introduced {
    pub fn new(pks: Vec<Pk>) -> Self {
        let mut introduced = Self::default();
        introduced.merge(&pks);
        introduced
    }

    pub fn owed_to(&self, pk: Option<Pk>) -> bool {
        pk.is_some_and(|pk| !self.0.contains(&pk))
    }

    pub fn begun(&mut self, pk: Pk) -> bool {
        if self.0.contains(&pk) {
            return false;
        }
        self.0.push(pk);
        true
    }

    pub fn merge(&mut self, pks: &[Pk]) {
        for pk in pks {
            self.begun(*pk);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Intro,
    List,
    Page,
    Editor,
}

pub fn stage(owed: bool, open: bool, editing: bool) -> Stage {
    match (owed, open, editing) {
        (_, _, true) => Stage::Editor,
        (_, true, false) => Stage::Page,
        (true, false, false) => Stage::Intro,
        (false, false, false) => Stage::List,
    }
}

pub const UNNAMED: &str = "New automation";

pub fn shown<'a>(
    all: &'a [Automation],
    typed: &str,
    named: impl Fn(&Automation) -> String,
) -> Vec<&'a Automation> {
    let wanted = fold(typed);
    all.iter()
        .filter(|automation| super::commands::matches(&fold(&named(automation)), &wanted))
        .collect()
}

pub fn card_steps(automation: &Automation) -> Vec<&Node> {
    automation
        .columns()
        .into_iter()
        .flatten()
        .filter_map(|id| automation.node(id))
        .filter(|node| node.enabled && node.step.stage() != StepStage::Trigger)
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Runs<'a> {
    On(Vec<&'a Spec>),
    ByHand,
    Never,
}

pub fn card_runs(automation: &Automation) -> Runs<'_> {
    let enabled = || automation.nodes.iter().filter(|node| node.enabled);
    let schedules: Vec<&Spec> = enabled()
        .filter_map(|node| match &node.step {
            Step::Schedule { when } => Some(when),
            _ => None,
        })
        .collect();
    if !schedules.is_empty() {
        Runs::On(schedules)
    } else if enabled().any(|node| matches!(node.step, Step::Manual {})) {
        Runs::ByHand
    } else {
        Runs::Never
    }
}

pub fn card_step(automation: &Automation) -> Option<&Step> {
    card_steps(automation)
        .into_iter()
        .map(|node| &node.step)
        .find(|step| step.stage() == StepStage::Action)
}

pub const MOST_CARD_COLUMNS: usize = 3;

pub fn card_columns(room: f32, card: f32, gap: f32) -> usize {
    if !(room > 0.0 && card > 0.0) {
        return 1;
    }
    let fit = ((room + gap) / (card + gap)).floor();
    (fit as usize).clamp(1, MOST_CARD_COLUMNS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Live {
    pub running: bool,
    pub waiting: bool,
    pub shown: bool,
    pub resting: bool,
    pub pinned: bool,
}

pub fn reads_again(live: Live) -> bool {
    (live.running || live.waiting) && live.shown && !live.resting && !live.pinned
}

pub const ZOOM_MIN: f32 = 0.25;
pub const ZOOM_MAX: f32 = 2.0;

const ZOOM_STEPS: [f32; 12] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0,
];

const WHEEL_ZOOMS: f32 = 0.002;

pub const NODE_W: f32 = 210.0;
pub const NODE_H: f32 = 72.0;

pub use super::panel::{PANEL_SHARE, PANEL_WIDTH, panel_width};

pub const PANEL_INSET: f32 = 16.0;

pub fn panel_reserve(width: f32, scale: f32) -> f32 {
    panel_width(width, scale) + 2.0 * PANEL_INSET
}

pub const BAR_RESERVE: f32 = 72.0;

const FIT_MARGIN: f32 = 40.0;

pub const GRID: f32 = 24.0;

const LEAST_GAP: f32 = 12.0;

pub const ARROW_PANS: f32 = 48.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Canvas {
    pan: (f32, f32),
    zoom: f32,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            pan: (0.0, 0.0),
            zoom: 1.0,
        }
    }
}

impl Canvas {
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    pub fn pan(&self) -> (f32, f32) {
        self.pan
    }

    pub fn percent(&self) -> u32 {
        (self.zoom * 100.0).round() as u32
    }

    #[must_use]
    pub fn panned(self, by: (f32, f32)) -> Self {
        if !(by.0.is_finite() && by.1.is_finite()) {
            return self;
        }
        Self {
            pan: (self.pan.0 + by.0, self.pan.1 + by.1),
            ..self
        }
    }

    #[must_use]
    pub fn zoomed_at(self, factor: f32, at: (f32, f32)) -> Self {
        if !(factor.is_finite() && factor > 0.0 && at.0.is_finite() && at.1.is_finite()) {
            return self;
        }
        self.zoomed_to(self.zoom * factor, at)
    }

    #[must_use]
    pub fn zoomed_to(self, zoom: f32, at: (f32, f32)) -> Self {
        let zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        let kept = zoom / self.zoom;
        Self {
            pan: (
                at.0 - (at.0 - self.pan.0) * kept,
                at.1 - (at.1 - self.pan.1) * kept,
            ),
            zoom,
        }
    }

    #[must_use]
    pub fn zoomed_in(self) -> Self {
        let next = ZOOM_STEPS
            .iter()
            .copied()
            .find(|step| *step > self.zoom + 0.005)
            .unwrap_or(ZOOM_MAX);
        self.zoomed_to(next, (0.0, 0.0))
    }

    #[must_use]
    pub fn zoomed_out(self) -> Self {
        let next = ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|step| *step < self.zoom - 0.005)
            .unwrap_or(ZOOM_MIN);
        self.zoomed_to(next, (0.0, 0.0))
    }

    #[must_use]
    pub fn at_its_size(self) -> Self {
        self.zoomed_to(1.0, (0.0, 0.0))
    }

    pub fn can_zoom_in(&self) -> bool {
        self.zoom < ZOOM_MAX
    }

    pub fn can_zoom_out(&self) -> bool {
        self.zoom > ZOOM_MIN
    }

    pub fn on_screen(&self, world: (f32, f32)) -> (f32, f32) {
        (
            self.pan.0 + world.0 * self.zoom,
            self.pan.1 + world.1 * self.zoom,
        )
    }

    pub fn in_the_canvas(&self, screen: (f32, f32)) -> (f32, f32) {
        (
            (screen.0 - self.pan.0) / self.zoom,
            (screen.1 - self.pan.1) / self.zoom,
        )
    }

    pub fn grid(&self, size: (f32, f32)) -> Grid {
        let mut gap = GRID * self.zoom;
        while gap < LEAST_GAP {
            gap *= 2.0;
        }
        let origin = (size.0 / 2.0 + self.pan.0, size.1 / 2.0 + self.pan.1);
        Grid {
            gap,
            first: (origin.0.rem_euclid(gap), origin.1.rem_euclid(gap)),
        }
    }

    #[must_use]
    pub fn toward(self, to: Self, through: f32) -> Self {
        let at = through.clamp(0.0, 1.0);
        Self {
            pan: (
                self.pan.0 + (to.pan.0 - self.pan.0) * at,
                self.pan.1 + (to.pan.1 - self.pan.1) * at,
            ),
            zoom: self.zoom * (to.zoom / self.zoom).powf(at),
        }
    }
}

pub fn wheel_factor(by: f32) -> f32 {
    if by.is_finite() {
        (by * WHEEL_ZOOMS).exp()
    } else {
        1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    pub gap: f32,
    pub first: (f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    pub from: Canvas,
    pub to: Canvas,
}

impl Glide {
    pub fn still(canvas: Canvas) -> Self {
        Self {
            from: canvas,
            to: canvas,
        }
    }

    pub fn at(&self, elapsed: Duration, reduce: bool) -> Canvas {
        if reduce || self.from == self.to {
            return self.to;
        }
        let through = elapsed.as_secs_f32() / motion::INTERACTION.as_secs_f32();
        self.from.toward(self.to, motion::ease_out(through))
    }

    pub fn moving(&self, elapsed: Duration, reduce: bool) -> bool {
        !reduce && self.from != self.to && elapsed < motion::INTERACTION
    }
}

pub fn step_at(automation: &Automation, at: (f32, f32), except: Option<NodeId>) -> Option<NodeId> {
    automation
        .nodes
        .iter()
        .rev()
        .filter(|node| Some(node.id) != except)
        .find(|node| {
            let (x, y) = (node.at.0 as f32, node.at.1 as f32);
            at.0 >= x && at.0 <= x + NODE_W && at.1 >= y && at.1 <= y + NODE_H
        })
        .map(|node| node.id)
}

pub fn leaves_at(at: (i32, i32)) -> (f32, f32) {
    (at.0 as f32 + NODE_W, at.1 as f32 + NODE_H / 2.0)
}

pub fn comes_in_at(at: (i32, i32)) -> (f32, f32) {
    (at.0 as f32, at.1 as f32 + NODE_H / 2.0)
}

pub const SNAP_IN: f32 = 28.0;

pub const SNAP_OUT: f32 = 56.0;

pub fn inputs_for(automation: &Automation, from: NodeId) -> Vec<(NodeId, (f32, f32))> {
    let Some(stage) = automation.node(from).map(|node| node.step.stage()) else {
        return Vec::new();
    };
    let mut probe = automation.clone();
    automation
        .nodes
        .iter()
        .filter(|node| node.id != from && can_join(stage, node.step.stage()))
        .filter(|node| {
            let joins = probe.connect(from, node.id).is_ok();
            if joins {
                probe.disconnect(from, node.id);
            }
            joins
        })
        .map(|node| (node.id, comes_in_at(node.at)))
        .collect()
}

pub fn snapped(
    at: (f32, f32),
    inputs: &[(NodeId, (f32, f32))],
    held: Option<NodeId>,
    zoom: f32,
) -> Option<NodeId> {
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    let away = |input: (f32, f32)| (input.0 - at.0).hypot(input.1 - at.1) * zoom;
    let kept = held
        .and_then(|held| inputs.iter().find(|(id, _)| *id == held))
        .map(|(id, input)| (*id, away(*input)))
        .filter(|(_, away)| *away <= SNAP_OUT);
    let nearest = inputs
        .iter()
        .map(|(id, input)| (*id, away(*input)))
        .filter(|(_, away)| *away <= SNAP_IN)
        .min_by(|one, other| one.1.total_cmp(&other.1));
    match (kept, nearest) {
        (Some(kept), Some(nearest)) if nearest.1 < kept.1 => Some(nearest.0),
        (Some(kept), _) => Some(kept.0),
        (None, nearest) => nearest.map(|(id, _)| id),
    }
}

const REACH_MIN: f32 = 50.0;

const ROUND_BY: f32 = 24.0;

pub type Bend = [(f32, f32); 4];

pub fn route(from: (f32, f32), to: (f32, f32), loose: bool) -> Vec<Bend> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if loose {
        let reach = (dx.abs() * 0.5).max(REACH_MIN);
        let ca = (from.0 + reach, from.1);
        let cb = ((ca.0 + to.0) / 2.0, (ca.1 + to.1) / 2.0);
        return vec![[from, ca, cb, to]];
    }
    if dx >= 0.0 {
        let reach = (dx * 0.5).max(REACH_MIN);
        return vec![[from, (from.0 + reach, from.1), (to.0 - reach, to.1), to]];
    }
    let half = NODE_H / 2.0;
    let gap = dy.abs() - NODE_H;
    let across = if gap >= ROUND_BY {
        (from.1 + to.1) / 2.0
    } else if dy >= 0.0 {
        from.1.max(to.1) + half + ROUND_BY
    } else {
        from.1.min(to.1) - half - ROUND_BY
    };
    let reach = REACH_MIN;
    let (turn, back) = ((from.0, across), (to.0, across));
    let third = |one: f32, other: f32| (one + (other - one) / 3.0, one + (other - one) * 2.0 / 3.0);
    let (first, second) = third(turn.0, back.0);
    vec![
        [
            from,
            (from.0 + reach, from.1),
            (from.0 + reach, across),
            turn,
        ],
        [turn, (first, across), (second, across), back],
        [back, (to.0 - reach, across), (to.0 - reach, to.1), to],
    ]
}

pub fn heading(route: &[Bend]) -> (f32, f32) {
    let Some([a, ca, cb, b]) = route.last() else {
        return (1.0, 0.0);
    };
    [cb, ca, a]
        .into_iter()
        .map(|before| (b.0 - before.0, b.1 - before.1))
        .find_map(|(x, y)| {
            let length = x.hypot(y);
            (length > 1e-3 && length.is_finite()).then(|| (x / length, y / length))
        })
        .unwrap_or((1.0, 0.0))
}

pub fn head(tip: (f32, f32), heading: (f32, f32), size: f32) -> [(f32, f32); 3] {
    let (x, y) = heading;
    let base = (tip.0 - x * size * 1.5, tip.1 - y * size * 1.5);
    let side = (-y * size * 0.8, x * size * 0.8);
    [
        tip,
        (base.0 + side.0, base.1 + side.1),
        (base.0 - side.0, base.1 - side.1),
    ]
}

pub fn content_of(automation: &Automation) -> Option<(f32, f32, f32, f32)> {
    automation.nodes.iter().fold(None, |held, node| {
        let (x, y) = (node.at.0 as f32, node.at.1 as f32);
        let (right, bottom) = (x + NODE_W, y + NODE_H);
        Some(match held {
            None => (x, y, right, bottom),
            Some((l, t, r, b)) => (l.min(x), t.min(y), r.max(right), b.max(bottom)),
        })
    })
}

pub const FIT_LEAST: f32 = 0.75;

pub fn fitting(content: Option<(f32, f32, f32, f32)>, size: (f32, f32), scale: f32) -> Canvas {
    let reserve = panel_reserve(size.0, scale);
    let bars = BAR_RESERVE * scale;
    let middle_x = -reserve / 2.0;
    let Some((left, top, right, bottom)) = content else {
        return Canvas::default().panned((middle_x, 0.0));
    };
    let free = (
        (size.0 - reserve).max(100.0),
        (size.1 - 2.0 * bars).max(100.0),
    );
    let whole = (
        right - left + 2.0 * FIT_MARGIN,
        bottom - top + 2.0 * FIT_MARGIN,
    );
    let least = (FIT_LEAST * scale)
        .min(1.0)
        .min(size.0 / whole.0)
        .min(free.1 / whole.1);
    let zoom = (free.0 / whole.0)
        .min(free.1 / whole.1)
        .max(least)
        .clamp(ZOOM_MIN, 1.0);
    let across = |low: f32, high: f32, whole: f32, free: f32, room_from: f32, middle: f32| {
        if whole * zoom <= free + 0.5 {
            middle - (low + high) / 2.0 * zoom
        } else {
            room_from + (FIT_MARGIN - low) * zoom
        }
    };
    Canvas {
        pan: (
            across(left, right, whole.0, free.0, -size.0 / 2.0, middle_x),
            across(top, bottom, whole.1, free.1, -size.1 / 2.0 + bars, 0.0),
        ),
        zoom,
    }
}

pub fn showing(canvas: Canvas, at: (i32, i32), size: (f32, f32), scale: f32) -> Canvas {
    let reserve = panel_reserve(size.0, scale);
    let bars = BAR_RESERVE * scale;
    let margin = FIT_MARGIN * canvas.zoom;
    let (left, top) = canvas.on_screen((at.0 as f32, at.1 as f32));
    let (right, bottom) = canvas.on_screen((at.0 as f32 + NODE_W, at.1 as f32 + NODE_H));
    let by = |low: f32, high: f32, from: f32, to: f32| {
        if low < from {
            from - low
        } else if high > to {
            (to - high).max(from - low)
        } else {
            0.0
        }
    };
    canvas.panned((
        by(
            left - margin,
            right + margin,
            -size.0 / 2.0,
            size.0 / 2.0 - reserve,
        ),
        by(
            top - margin,
            bottom + margin,
            -size.1 / 2.0 + bars,
            size.1 / 2.0 - bars,
        ),
    ))
}

pub const CELL: f32 = 44.0;

const DRIFT: (f64, f64) = (10.0, 5.0);

const WAVE_EVERY: f64 = 7.0;
const WAVE_LENGTH: f64 = 420.0;

pub const RAMP: Duration = Duration::from_millis(600);

const BREATH: (f64, f64) = (0.2, 17.0);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Drift {
    travel: f64,
    turned: f64,
    from: f64,
    running: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drifted {
    pub travel: Duration,
    pub speed: f32,
    running: bool,
}

impl Drifted {
    pub fn moving(&self) -> bool {
        self.running || self.speed > 0.0
    }
}

impl Drift {
    pub fn at(&mut self, now: Duration, running: bool) -> Drifted {
        let now = now.as_secs_f64().max(self.turned);
        if running != self.running {
            let (travel, speed) = self.reading(now);
            *self = Self {
                travel,
                turned: now,
                from: speed,
                running,
            };
        }
        self.drifted(now)
    }

    pub fn halt(&mut self, now: Duration) -> Drifted {
        let now = now.as_secs_f64().max(self.turned);
        let (travel, _) = self.reading(now);
        *self = Self {
            travel,
            turned: now,
            from: 0.0,
            running: false,
        };
        self.drifted(now)
    }

    fn drifted(&self, now: f64) -> Drifted {
        let (travel, speed) = self.reading(now);
        Drifted {
            travel: Duration::from_secs_f64(travel.max(0.0)),
            speed: speed as f32,
            running: self.running,
        }
    }

    fn reading(&self, now: f64) -> (f64, f64) {
        let ramp = RAMP.as_secs_f64();
        let goal = if self.running { 1.0 } else { 0.0 };
        let gone = (now - self.turned).max(0.0);
        let u = gone / ramp;
        let (eased, integral) = if u < 1.0 {
            (u * u * (3.0 - 2.0 * u), u.powi(3) - u.powi(4) / 2.0)
        } else {
            (1.0, 0.5 + (u - 1.0))
        };
        let speed = self.from + (goal - self.from) * eased;
        let travel = self.travel + self.from * gone + (goal - self.from) * ramp * integral;
        (travel, speed)
    }
}

fn distance(travel: f64) -> f64 {
    let (depth, every) = BREATH;
    travel + depth * every / TAU * (1.0 - (TAU * travel / every).cos())
}

pub fn snap(at: f32, scale: f32) -> f32 {
    (at * scale).round() / scale
}

pub fn hairline(scale: f32) -> f32 {
    scale.round().max(1.0) / scale
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub ink: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spark {
    pub x: f32,
    pub y: f32,
    pub ink: f32,
    pub tail: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub size: (f32, f32),
    pub middle: (f32, f32),
    pub origin: (f32, f32),
    pub scale: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct Drawn<'a> {
    pub strokes: &'a [Stroke],
    pub sparks: &'a [Spark],
    pub trails: &'a [Stroke],
}

const SPARKING: f32 = 0.55;

const STRAY: f32 = 0.6;

const RISES: f32 = 0.35;
const FADES: f32 = 1.1;

const TRAIL_STEP: f32 = 3.0;
const TRAIL: [f32; 3] = [0.5, 0.28, 0.12];

#[derive(Debug, Clone, Copy, Default)]
struct Line {
    at: f32,
    world: i64,
    phase: f32,
    turn: (f32, f32),
    turn_half: (f32, f32),
    far: f32,
    far_half: f32,
}

#[derive(Debug, Default)]
pub struct DriftingGrid {
    columns: Vec<Line>,
    rows: Vec<Line>,
    strokes: Vec<Stroke>,
    sparks: Vec<Spark>,
    trails: Vec<Stroke>,
}

impl DriftingGrid {
    pub fn draw(&mut self, placed: Placement, travel: Duration) -> Drawn<'_> {
        self.strokes.clear();
        self.sparks.clear();
        self.trails.clear();
        self.columns.clear();
        self.rows.clear();
        let (width, height) = placed.size;
        if width > 0.0 && height > 0.0 && width.is_finite() && height.is_finite() {
            self.lay(placed, travel);
        }
        Drawn {
            strokes: &self.strokes,
            sparks: &self.sparks,
            trails: &self.trails,
        }
    }

    fn lay(&mut self, placed: Placement, travel: Duration) {
        let scale = if placed.scale.is_finite() && placed.scale > 0.0 {
            placed.scale
        } else {
            1.0
        };
        let (width, height) = placed.size;
        let seconds = travel.as_secs_f64();
        let moved = distance(seconds);
        let wave = (seconds % WAVE_EVERY) / WAVE_EVERY * TAU;
        let reach = (width.max(1.0) * 0.62, height.max(1.0) * 0.62);
        let columns = (width / CELL).ceil() as usize + 2;
        let rows = (height / CELL).ceil() as usize + 2;
        lines(
            &mut self.columns,
            columns,
            moved * DRIFT.0,
            0.8,
            wave,
            (placed.middle.0, reach.0),
        );
        lines(
            &mut self.rows,
            rows,
            moved * DRIFT.1,
            0.6,
            0.0,
            (placed.middle.1, reach.1),
        );

        let hair = hairline(scale);
        let on = |at: f32, origin: f32| snap(origin + at, scale) - origin;
        let (ox, oy) = placed.origin;
        for column in &self.columns {
            let left = on(column.at - hair / 2.0, ox);
            let (x0, x1) = (on(column.at, ox), on(column.at + CELL, ox));
            for row in &self.rows {
                let top = on(row.at - hair / 2.0, oy);
                let (y0, y1) = (on(row.at, oy), on(row.at + CELL, oy));
                let (down, across) = inks(column, row);
                if down > 0.01 {
                    self.strokes.push(Stroke {
                        x: left,
                        y: y0,
                        width: hair,
                        height: y1 - y0,
                        ink: down,
                    });
                }
                if across > 0.01 {
                    self.strokes.push(Stroke {
                        x: x0,
                        y: top,
                        width: x1 - x0,
                        height: hair,
                        ink: across,
                    });
                }
                if let Some(spark) = spark(column, row) {
                    let spark = Spark {
                        x: on(column.at, ox),
                        y: on(row.at, oy),
                        ..spark
                    };
                    self.sparks.push(spark);
                    trail(
                        &mut self.trails,
                        spark,
                        (left, top),
                        hair,
                        &on,
                        placed.origin,
                    );
                }
            }
        }
    }
}

fn lines(
    into: &mut Vec<Line>,
    count: usize,
    moved: f64,
    slant: f64,
    wave: f64,
    (middle, reach): (f32, f32),
) {
    let cell = f64::from(CELL);
    let shift = (moved % cell) as f32;
    let first = (moved / cell).floor() as i64;
    let phase = |at: f32| ((f64::from(at) * slant / WAVE_LENGTH * TAU - wave) % TAU) as f32;
    let far = |at: f32| ((at - middle) / reach).powi(2);
    into.extend((0..count).map(|index| {
        let at = shift - CELL + index as f32 * CELL;
        let (phase, phase_half) = (phase(at), phase(at + CELL / 2.0));
        Line {
            at,
            world: index as i64 - 1 - first,
            phase,
            turn: (phase.cos(), phase.sin()),
            turn_half: (phase_half.cos(), phase_half.sin()),
            far: far(at),
            far_half: far(at + CELL / 2.0),
        }
    }));
}

fn light((cos_x, sin_x): (f32, f32), (cos_y, sin_y): (f32, f32)) -> f32 {
    0.5 + 0.5 * (cos_x * cos_y - sin_x * sin_y)
}

fn seen(far: f32) -> f32 {
    let from = far.sqrt();
    let edge = 1.0 - smoothstep(0.45, 1.0, from);
    let words = 0.45 + 0.55 * smoothstep(0.05, 0.4, from);
    edge * words
}

fn inks(column: &Line, row: &Line) -> (f32, f32) {
    let down = seen(column.far + row.far_half) * (0.35 + 0.65 * light(column.turn, row.turn_half));
    let across =
        seen(column.far_half + row.far) * (0.35 + 0.65 * light(column.turn_half, row.turn));
    (down, across)
}

fn spark(column: &Line, row: &Line) -> Option<Spark> {
    let (sparks, stray) = scatter(column.world, row.world);
    if sparks >= SPARKING {
        return None;
    }
    let phase = wrapped(column.phase + row.phase + (stray - 0.5) * 2.0 * STRAY);
    let lit = if (0.0..=RISES).contains(&phase) {
        smoothstep(RISES, 0.0, phase)
    } else if (-FADES..0.0).contains(&phase) {
        (1.0 + phase / FADES).powi(2)
    } else {
        0.0
    };
    let ink = lit * seen(column.far + row.far);
    (ink > 0.02).then(|| Spark {
        x: column.at,
        y: row.at,
        ink,
        tail: (-phase / FADES).clamp(0.0, 1.0),
    })
}

fn trail(
    into: &mut Vec<Stroke>,
    spark: Spark,
    cross: (f32, f32),
    hair: f32,
    on: &impl Fn(f32, f32) -> f32,
    origin: (f32, f32),
) {
    let step = TRAIL_STEP * (1.0 - spark.tail) * spark.ink;
    if step < 0.25 {
        return;
    }
    for (index, share) in TRAIL.iter().enumerate() {
        let near = 1.5 + index as f32 * step;
        let (from_x, to_x) = (
            on(spark.x - near - step, origin.0),
            on(spark.x - near, origin.0),
        );
        let (from_y, to_y) = (
            on(spark.y - near - step, origin.1),
            on(spark.y - near, origin.1),
        );
        let ink = share * spark.ink;
        if to_x > from_x {
            into.push(Stroke {
                x: from_x,
                y: cross.1,
                width: to_x - from_x,
                height: hair,
                ink,
            });
        }
        if to_y > from_y {
            into.push(Stroke {
                x: cross.0,
                y: from_y,
                width: hair,
                height: to_y - from_y,
                ink,
            });
        }
    }
}

fn wrapped(phase: f32) -> f32 {
    use std::f32::consts::TAU;
    phase - TAU * (phase / TAU).round()
}

fn scatter(column: i64, row: i64) -> (f32, f32) {
    let mut mixed = (column as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (row as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    mixed ^= mixed >> 30;
    mixed = mixed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed ^= mixed >> 27;
    mixed = mixed.wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^= mixed >> 31;
    let share = |bits: u64| (bits & 0xFF_FFFF) as f32 / (1 << 24) as f32;
    (share(mixed >> 40), share(mixed >> 8))
}

fn smoothstep(from: f32, to: f32, at: f32) -> f32 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECS: fn(u64) -> Duration = Duration::from_secs;

    fn near(one: f32, other: f32) -> bool {
        (one - other).abs() < 1e-3
    }

    #[test]
    fn the_introduction_is_owed_once_to_each_account_and_to_nobody_signed_out() {
        let (me, other) = (Pk::new(42), Pk::new(9001));
        let mut introduced = Introduced::default();
        assert!(introduced.owed_to(Some(me)));
        assert!(!introduced.owed_to(None), "nobody is owed anything");

        assert!(introduced.begun(me), "new: to be remembered");
        assert!(!introduced.owed_to(Some(me)));
        assert!(!introduced.begun(me), "and only once");
        assert!(introduced.owed_to(Some(other)), "each account its own");

        introduced.merge(&[other]);
        assert!(!introduced.owed_to(Some(me)) && !introduced.owed_to(Some(other)));
        assert_eq!(Introduced::new(vec![me, me]), {
            let mut once = Introduced::default();
            once.begun(me);
            once
        });
    }

    #[test]
    fn the_introduction_comes_before_the_list_but_never_over_an_automation_opened() {
        assert_eq!(stage(true, false, false), Stage::Intro);
        assert_eq!(stage(true, true, false), Stage::Page);
        assert_eq!(stage(true, true, true), Stage::Editor);
        assert_eq!(stage(true, false, true), Stage::Editor);
        assert_eq!(stage(false, false, false), Stage::List);
        assert_eq!(stage(false, true, false), Stage::Page);
        assert_eq!(stage(false, true, true), Stage::Editor);
        assert_eq!(stage(false, false, true), Stage::Editor);
    }

    #[test]
    fn the_step_under_a_point_is_the_topmost_one_and_arrows_meet_its_sides() {
        use snob_core::automation::Step;
        use snob_core::watch::schedule::Spec;
        let mut automation = Automation::new("a1", "Daily");
        let step = || Step::Schedule {
            when: Spec::default(),
        };
        let below = automation.insert(step(), (0, 0));
        let above = automation.insert(step(), (100, 20));
        assert_eq!(step_at(&automation, (10.0, 10.0), None), Some(below));
        assert_eq!(step_at(&automation, (150.0, 40.0), None), Some(above));
        assert_eq!(
            step_at(&automation, (150.0, 40.0), Some(above)),
            Some(below)
        );
        assert_eq!(step_at(&automation, (-5.0, 10.0), None), None);
        assert_eq!(leaves_at((0, 0)), (NODE_W, NODE_H / 2.0));
        assert_eq!(comes_in_at((0, 0)), (0.0, NODE_H / 2.0));
        let canvas = Canvas::default()
            .panned((30.0, -12.0))
            .zoomed_to(1.5, (0.0, 0.0));
        let there = canvas.on_screen((40.0, 8.0));
        let back = canvas.in_the_canvas(there);
        assert!(near(back.0, 40.0) && near(back.1, 8.0));
    }

    #[test]
    fn a_search_finds_automations_by_every_word_of_their_name() {
        let all: Vec<Automation> = [
            "Watch new followers",
            "Daily report",
            "Unfollowers to Slack",
        ]
        .into_iter()
        .enumerate()
        .map(|(at, name)| Automation::new(format!("a{at}"), name))
        .collect();
        let names = |typed: &str| -> Vec<&str> {
            shown(&all, typed, |automation| automation.name.clone())
                .into_iter()
                .map(|automation| automation.name.as_str())
                .collect()
        };
        assert_eq!(names("").len(), 3, "nothing typed shows every one");
        assert_eq!(names("  ").len(), 3);
        assert_eq!(
            names("FOLLOW"),
            ["Watch new followers", "Unfollowers to Slack"]
        );
        assert_eq!(
            names("slack unfollow"),
            ["Unfollowers to Slack"],
            "in any order"
        );
        assert_eq!(
            names("r\u{e9}port"),
            ["Daily report"],
            "with or without accents"
        );
        assert!(names("weekly").is_empty());
    }

    #[test]
    fn a_step_put_out_of_sight_is_brought_in_by_the_least_move() {
        let size = (780.0, 560.0);
        let room = (
            -size.0 / 2.0,
            size.0 / 2.0 - panel_reserve(size.0, 1.0),
            -size.1 / 2.0 + BAR_RESERVE,
            size.1 / 2.0 - BAR_RESERVE,
        );
        let whole = |canvas: Canvas, at: (i32, i32)| {
            let (left, top) = canvas.on_screen((at.0 as f32, at.1 as f32));
            let (right, bottom) = canvas.on_screen((at.0 as f32 + NODE_W, at.1 as f32 + NODE_H));
            left >= room.0 && right <= room.1 && top >= room.2 && bottom <= room.3
        };
        let empty = fitting(None, size, 1.0);
        let first = crate::state::editing::suggested_place(
            &Automation::new("a1", "Daily"),
            StepStage::Trigger,
        );
        assert!(!whole(empty, first), "the first step showed already");
        let shown = showing(empty, first, size, 1.0);
        assert!(whole(shown, first), "{shown:?}");
        assert_eq!(shown.zoom(), empty.zoom());
        assert_eq!(
            shown.pan().1,
            empty.pan().1,
            "moved where it did not need to"
        );
        assert_eq!(showing(shown, first, size, 1.0), shown);

        let far = (2_000, 900);
        let zoomed = shown.zoomed_to(0.5, (0.0, 0.0));
        assert!(!whole(zoomed, far));
        assert!(whole(showing(zoomed, far, size, 1.0), far));
    }

    #[test]
    fn fitting_shows_every_step_in_what_the_panel_leaves_and_never_zooms_past_its_own_size() {
        use snob_core::automation::Step;
        use snob_core::watch::schedule::Spec;
        let mut automation = Automation::new("a1", "Daily");
        assert_eq!(content_of(&automation), None);
        let step = || Step::Schedule {
            when: Spec::default(),
        };
        automation.insert(step(), (-245, -40));
        automation.insert(step(), (245, 120));
        let content = content_of(&automation).unwrap();
        assert_eq!(content, (-245.0, -40.0, 245.0 + NODE_W, 120.0 + NODE_H));

        for (size, scale) in [
            ((1028.0, 700.0), 1.0),
            ((3000.0, 2000.0), 1.0),
            ((2400.0, 1400.0), 2.0),
        ] {
            let canvas = fitting(Some(content), size, scale);
            assert!(canvas.zoom() <= 1.0 && canvas.zoom() >= ZOOM_MIN);
            let corners = [(content.0, content.1), (content.2, content.3)];
            let room = (
                (-size.0 / 2.0, size.0 / 2.0 - panel_reserve(size.0, scale)),
                (
                    -size.1 / 2.0 + BAR_RESERVE * scale,
                    size.1 / 2.0 - BAR_RESERVE * scale,
                ),
            );
            for corner in corners {
                let at = canvas.on_screen(corner);
                assert!(
                    at.0 >= room.0.0 - 1.0 && at.0 <= room.0.1 + 1.0,
                    "{size:?} {at:?}"
                );
                assert!(
                    at.1 >= room.1.0 - 1.0 && at.1 <= room.1.1 + 1.0,
                    "{size:?} {at:?}"
                );
            }
        }
        assert_eq!(fitting(Some(content), (3000.0, 2000.0), 1.0).zoom(), 1.0);
        let empty = fitting(None, (1028.0, 700.0), 1.0);
        assert_eq!((empty.zoom(), empty.pan().1), (1.0, 0.0));
        assert!(empty.pan().0 < 0.0, "toward the room the panel leaves");
    }

    #[test]
    fn a_flow_too_wide_to_read_whole_is_fitted_from_its_start_at_a_zoom_its_words_are_read() {
        use snob_core::automation::Step;
        use snob_core::watch::schedule::Spec;
        let mut automation = Automation::new("a1", "Daily");
        let step = || Step::Schedule {
            when: Spec::default(),
        };
        for at in 0..4 {
            automation.insert(step(), (at * 280 - 420, 0));
        }
        let content = content_of(&automation).unwrap();
        let whole = content.2 - content.0 + 2.0 * FIT_MARGIN;
        for (size, scale, least) in [
            ((1028.0, 700.0), 1.0, FIT_LEAST),
            ((728.0, 520.0), 1.0, 728.0 / whole),
            ((1028.0, 700.0), 2.0, 1028.0 / whole),
        ] {
            let canvas = fitting(Some(content), size, scale);
            assert!(
                (canvas.zoom() - least).abs() < 1e-4,
                "{size:?} at {scale}: {}",
                canvas.zoom()
            );
            let first = canvas.on_screen((content.0, content.1));
            assert!(
                (first.0 - (-size.0 / 2.0 + FIT_MARGIN * least)).abs() < 0.5,
                "{first:?}"
            );
            let last = canvas.on_screen((content.2, content.3));
            assert!(last.0 <= size.0 / 2.0 + 0.5, "{last:?} in {size:?}");
            let middle = canvas.on_screen((0.0, (content.1 + content.3) / 2.0));
            assert!(middle.1.abs() < 0.5, "{middle:?}");
        }
    }

    #[test]
    fn the_wheel_zooms_around_the_pointer_and_keeps_what_is_under_it() {
        let canvas = Canvas::default().panned((30.0, -12.0));
        let pointer = (120.0, 80.0);
        let under = |canvas: &Canvas| {
            (
                (pointer.0 - canvas.pan().0) / canvas.zoom(),
                (pointer.1 - canvas.pan().1) / canvas.zoom(),
            )
        };
        let before = under(&canvas);
        let zoomed = canvas.zoomed_at(wheel_factor(120.0), pointer);
        assert!(zoomed.zoom() > 1.0, "turned up, it zooms in");
        let after = under(&zoomed);
        assert!(
            near(before.0, after.0) && near(before.1, after.1),
            "{before:?} {after:?}"
        );
        assert!(canvas.zoomed_at(wheel_factor(-120.0), pointer).zoom() < 1.0);
        assert!(
            near(wheel_factor(60.0) * wheel_factor(-60.0), 1.0),
            "in and out by as much"
        );
    }

    #[test]
    fn the_zoom_stays_inside_its_bounds_and_the_buttons_land_on_round_numbers() {
        let mut canvas = Canvas::default();
        for _ in 0..50 {
            canvas = canvas.zoomed_at(wheel_factor(500.0), (10.0, 10.0));
        }
        assert_eq!(canvas.zoom(), ZOOM_MAX);
        assert!(!canvas.can_zoom_in());
        for _ in 0..50 {
            canvas = canvas.zoomed_at(wheel_factor(-500.0), (10.0, 10.0));
        }
        assert_eq!(canvas.zoom(), ZOOM_MIN);
        assert!(!canvas.can_zoom_out() && canvas.can_zoom_in());

        let at_its_size = Canvas::default();
        assert_eq!(at_its_size.zoomed_in().percent(), 110);
        assert_eq!(at_its_size.zoomed_out().percent(), 90);
        let odd = at_its_size.zoomed_at(1.37, (0.0, 0.0));
        assert_eq!(odd.zoomed_in().percent(), 150);
        assert_eq!(odd.zoomed_out().percent(), 125);
        assert_eq!(odd.at_its_size().percent(), 100);
        assert_eq!(
            Canvas::default().zoomed_to(9.0, (0.0, 0.0)).zoom(),
            ZOOM_MAX
        );
        assert_eq!(at_its_size.zoomed_at(f32::NAN, (0.0, 0.0)), at_its_size);
        assert_eq!(at_its_size.zoomed_at(0.0, (0.0, 0.0)), at_its_size);
        assert_eq!(at_its_size.panned((f32::INFINITY, 0.0)), at_its_size);
    }

    #[test]
    fn the_canvas_moves_as_far_as_the_pointer_and_has_no_edge() {
        let mut canvas = Canvas::default();
        for _ in 0..1000 {
            canvas = canvas.panned((500.0, -500.0));
        }
        assert_eq!(canvas.pan(), (500_000.0, -500_000.0));
        assert_eq!(canvas.on_screen((0.0, 0.0)), canvas.pan());
        let zoomed = Canvas::default().zoomed_to(2.0, (0.0, 0.0));
        assert_eq!(zoomed.on_screen((10.0, -5.0)), (20.0, -10.0));
    }

    #[test]
    fn the_grid_follows_the_canvas_and_never_crowds() {
        let size = (800.0, 600.0);
        let grid = Canvas::default().grid(size);
        assert_eq!(grid.gap, GRID);
        assert!(near((400.0 - grid.first.0) % grid.gap, 0.0));
        let moved = Canvas::default().panned((5.0, 0.0)).grid(size);
        assert!(near(moved.first.0, (grid.first.0 + 5.0) % grid.gap));
        for zoom in [ZOOM_MIN, 0.3, 0.5, 0.7, 1.0, 1.6, ZOOM_MAX] {
            let grid = Canvas::default().zoomed_to(zoom, (0.0, 0.0)).grid(size);
            assert!(grid.gap >= LEAST_GAP, "{zoom}: {}", grid.gap);
            assert!(grid.first.0 >= 0.0 && grid.first.0 < grid.gap);
            assert!(grid.first.1 >= 0.0 && grid.first.1 < grid.gap);
        }
    }

    #[test]
    fn a_button_glides_the_canvas_and_ends_where_it_was_sent() {
        let from = Canvas::default();
        let to = from.zoomed_in();
        let glide = Glide { from, to };
        assert_eq!(glide.at(Duration::ZERO, false), from);
        let half = glide.at(motion::INTERACTION / 2, false).zoom();
        assert!(half > 1.0 && half < to.zoom(), "{half}");
        assert_eq!(glide.at(motion::INTERACTION, false), to);
        assert!(glide.moving(motion::INTERACTION / 2, false));
        assert!(!glide.moving(motion::INTERACTION, false));
        assert_eq!(
            glide.at(Duration::ZERO, true),
            to,
            "at once with less motion"
        );
        assert!(!glide.moving(Duration::ZERO, true));
        assert!(!Glide::still(to).moving(Duration::ZERO, false));
    }

    fn secs(drifted: Drifted) -> f64 {
        drifted.travel.as_secs_f64()
    }

    fn close(one: f64, other: f64) -> bool {
        (one - other).abs() < 1e-6
    }

    #[test]
    fn the_drift_holds_still_while_not_looked_at_and_takes_up_where_it_stopped() {
        let mut drift = Drift::default();
        assert_eq!(drift.at(SECS(100), true).travel, Duration::ZERO);
        assert!(close(secs(drift.at(SECS(103), true)), 2.7));
        assert!(close(secs(drift.at(SECS(105), false)), 4.7));
        let stopped = drift.at(SECS(140), false);
        assert!(close(secs(stopped), 5.0), "it eased to a stop: {stopped:?}");
        assert!(!stopped.moving(), "nothing moves meanwhile");
        assert!(close(secs(drift.at(SECS(160), true)), 5.0), "no jump");
        assert!(close(secs(drift.at(SECS(162), true)), 6.7));
        assert!(close(secs(drift.at(SECS(150), true)), 5.0));
    }

    #[test]
    fn the_drift_eases_up_to_speed_and_down_to_a_stop() {
        let ms = Duration::from_millis;
        let mut drift = Drift::default();
        let start = drift.at(Duration::ZERO, true);
        assert_eq!(start.speed, 0.0);
        assert!(start.moving(), "about to move");
        assert!((drift.at(ms(300), true).speed - 0.5).abs() < 1e-6);
        let up = drift.at(ms(600), true);
        assert_eq!(up.speed, 1.0);
        assert!(close(secs(up), 0.3));
        assert_eq!(drift.at(ms(5000), true).speed, 1.0);
        let before = secs(drift.at(ms(5000), false));
        let down = drift.at(ms(5600), false);
        assert!(close(secs(down) - before, 0.3), "half the ramp to stop");
        assert_eq!(down.speed, 0.0);
        assert!(!down.moving());
        assert!(
            close(secs(drift.at(ms(9000), false)), secs(down)),
            "and holds"
        );
    }

    #[test]
    fn a_turn_mid_ramp_keeps_the_speed_with_no_jump() {
        let ms = Duration::from_millis;
        let mut drift = Drift::default();
        drift.at(Duration::ZERO, true);
        let before = drift.at(ms(199), true);
        let turned = drift.at(ms(200), false);
        let after = drift.at(ms(201), false);
        assert!((before.speed - turned.speed).abs() < 0.01);
        assert!((turned.speed - after.speed).abs() < 0.01);
        let mut last = 0.0;
        for at in (0..2000).step_by(10) {
            let now = secs(drift.at(ms(at), at < 900));
            assert!(now >= last, "{now} after {last}");
            last = now;
        }
    }

    #[test]
    fn reduce_motion_halts_the_drift_at_once() {
        let mut drift = Drift::default();
        drift.at(Duration::ZERO, true);
        let going = secs(drift.at(SECS(3), true));
        let halted = drift.halt(SECS(3));
        assert!(close(secs(halted), going));
        assert_eq!(halted.speed, 0.0);
        assert!(!halted.moving());
        assert!(close(secs(drift.halt(SECS(9))), going));
    }

    #[test]
    fn the_breath_keeps_the_speed_within_a_fifth() {
        assert_eq!(distance(0.0), 0.0);
        let step = 0.01;
        let mut last = distance(0.0);
        for at in 1..6000 {
            let now = distance(f64::from(at) * step);
            let speed = (now - last) / step;
            assert!((0.799..=1.201).contains(&speed), "{speed} at {at}");
            last = now;
        }
    }

    fn placed(size: (f32, f32), scale: f32) -> Placement {
        Placement {
            size,
            middle: (size.0 / 2.0, size.1 / 2.0),
            origin: (0.0, 0.0),
            scale,
        }
    }

    #[test]
    fn the_light_worked_out_per_axis_is_the_direct_one() {
        for (size, at) in [
            ((1000.0, 700.0), 0.0),
            ((640.0, 480.0), 3.3),
            ((1600.0, 1000.0), 86_400.7),
        ] {
            let travel = Duration::from_secs_f64(at);
            let mut grid = DriftingGrid::default();
            grid.draw(placed(size, 1.0), travel);
            let wave = ((at % WAVE_EVERY) / WAVE_EVERY * TAU) as f32;
            let reach = (size.0 * 0.62, size.1 * 0.62);
            let middle = (size.0 / 2.0, size.1 / 2.0);
            let direct = |x: f32, y: f32| {
                let along = (f64::from(x) * 0.8 + f64::from(y) * 0.6) / WAVE_LENGTH * TAU;
                let light = 0.5 + 0.5 * ((along as f32) - wave).cos();
                let far = ((x - middle.0) / reach.0).powi(2) + ((y - middle.1) / reach.1).powi(2);
                seen(far) * (0.35 + 0.65 * light)
            };
            for column in &grid.columns {
                for row in &grid.rows {
                    let (down, across) = inks(column, row);
                    let (x, y) = (column.at, row.at);
                    assert!((down - direct(x, y + CELL / 2.0)).abs() < 1e-4);
                    assert!((across - direct(x + CELL / 2.0, y)).abs() < 1e-4);
                }
            }
        }
    }

    #[test]
    fn sparks_light_one_by_one_not_as_a_band() {
        let size = (1400.0, 900.0);
        let mut grid = DriftingGrid::default();
        let mut lit_at: std::collections::HashMap<(i64, i64), Vec<f64>> = Default::default();
        for frame in 0..70 {
            let at = 20.0 + f64::from(frame) * 0.1;
            grid.draw(placed(size, 1.0), Duration::from_secs_f64(at));
            let (mut band, mut lit) = (0, 0);
            for column in &grid.columns {
                for row in &grid.rows {
                    if wrapped(column.phase + row.phase).abs() < 0.3 {
                        band += 1;
                        if spark(column, row).is_some() {
                            lit += 1;
                        }
                    }
                    if let Some(spark) = spark(column, row)
                        && spark.tail == 0.0
                        && spark.ink > 0.0
                    {
                        lit_at
                            .entry((column.world, row.world))
                            .or_default()
                            .push(at);
                    }
                }
            }
            assert!(lit * 100 <= band * 55, "{lit} of {band} lit at {at}");
        }
        assert!(!lit_at.is_empty());
        assert_eq!(scatter(3, -7), scatter(3, -7));
        assert_ne!(scatter(3, -7), scatter(4, -7));
    }

    #[test]
    fn a_crossing_keeps_its_place_on_the_grid_as_it_drifts() {
        let size = (1000.0, 700.0);
        let mut grid = DriftingGrid::default();
        grid.draw(placed(size, 1.0), SECS(10));
        let before: Vec<(i64, f32)> = grid.columns.iter().map(|c| (c.world, c.at)).collect();
        grid.draw(placed(size, 1.0), SECS(13));
        let moved = distance(13.0) - distance(10.0);
        for (world, at) in before {
            if let Some(now) = grid.columns.iter().find(|c| c.world == world) {
                let shift = f64::from(now.at - at);
                assert!((shift - moved * DRIFT.0).abs() < 1e-2, "{shift}");
            }
        }
    }

    #[test]
    fn a_spark_rises_quickly_and_fades_slowly() {
        const { assert!(RISES < FADES) };
        let crossing = |phase: f32| {
            let line = |phase: f32, world: i64| Line {
                phase,
                world,
                far: 0.09,
                ..Line::default()
            };
            let (column, row) = (0..)
                .map(|world| (line(0.0, world), line(0.0, 0)))
                .find(|(column, row)| scatter(column.world, row.world).0 < SPARKING)
                .unwrap();
            let stray = (scatter(column.world, row.world).1 - 0.5) * 2.0 * STRAY;
            spark(&line(phase - stray, column.world), &row)
        };
        assert_eq!(crossing(RISES + 0.01), None, "not yet");
        assert!(crossing(0.0).unwrap().ink > 0.9);
        assert_eq!(crossing(0.0).unwrap().tail, 0.0);
        assert_eq!(crossing(0.1).unwrap().tail, 0.0, "rising, no tail");
        let fading = crossing(-FADES / 2.0).unwrap();
        assert!((fading.tail - 0.5).abs() < 1e-3);
        assert!(fading.ink < crossing(0.0).unwrap().ink);
        assert_eq!(crossing(-FADES - 0.01), None, "gone");
    }

    #[test]
    fn strokes_sit_on_whole_device_pixels() {
        let whole = |at: f32, scale: f32| ((at * scale) - (at * scale).round()).abs() < 1e-3;
        for scale in [1.0, 1.25, 1.5, 2.0] {
            assert!(hairline(scale) * scale >= 1.0 - 1e-6);
            for origin in [(0.0, 0.0), (72.4, 33.6)] {
                let mut grid = DriftingGrid::default();
                let placed = Placement {
                    origin,
                    ..placed((1000.0, 700.0), scale)
                };
                let drawn = grid.draw(placed, Duration::from_secs_f64(12.345));
                assert!(!drawn.sparks.is_empty() && !drawn.trails.is_empty());
                for stroke in drawn.strokes.iter().chain(drawn.trails) {
                    let (x, y) = (origin.0 + stroke.x, origin.1 + stroke.y);
                    assert!(whole(x, scale) && whole(y, scale), "{stroke:?} at {scale}");
                    assert!(whole(stroke.width, scale) && whole(stroke.height, scale));
                }
                for spark in drawn.sparks {
                    assert!(whole(origin.0 + spark.x, scale) && whole(origin.1 + spark.y, scale));
                }
            }
        }
    }

    #[test]
    fn the_grid_drifts_slowly_and_fades_toward_the_edges() {
        let size = (1000.0, 700.0);
        let mut grid = DriftingGrid::default();
        let drawn = grid.draw(placed(size, 1.0), Duration::ZERO);
        let still = drawn.strokes.to_vec();
        assert!(!still.is_empty());
        for stroke in &still {
            assert!((0.0..=1.0).contains(&stroke.ink), "{stroke:?}");
        }
        for spark in drawn.sparks {
            assert!((0.0..=1.0).contains(&spark.ink), "{spark:?}");
        }
        let ink_near = |strokes: &[Stroke], x: f32, y: f32| {
            strokes
                .iter()
                .filter(|stroke| (stroke.x - x).abs() < CELL && (stroke.y - y).abs() < CELL)
                .map(|stroke| stroke.ink)
                .fold(0.0, f32::max)
        };
        assert!(ink_near(&still, 5.0, 5.0) < 0.05);
        assert!(ink_near(&still, 230.0, 350.0) > ink_near(&still, 5.0, 5.0));

        for at in [0, 86_400] {
            let x = |strokes: &[Stroke]| {
                strokes
                    .iter()
                    .find(|stroke| stroke.width == hairline(1.0))
                    .map(|stroke| stroke.x.rem_euclid(CELL))
                    .unwrap()
            };
            let one = x(grid.draw(placed(size, 1.0), SECS(at)).strokes);
            let next = x(grid.draw(placed(size, 1.0), SECS(at) + SECS(1)).strokes);
            let moved = (next - one).rem_euclid(CELL);
            assert!(
                moved > 0.0 && f64::from(moved) <= DRIFT.0 * 1.2 + 1.0,
                "{moved} after {at} s"
            );
        }
        assert!(
            grid.draw(placed((0.0, 0.0), 1.0), SECS(1))
                .strokes
                .is_empty()
        );
    }

    #[test]
    fn the_grid_reuses_its_buffers() {
        let size = (1000.0, 700.0);
        let mut grid = DriftingGrid::default();
        grid.draw(placed(size, 1.0), SECS(5));
        let (capacity, at) = (grid.strokes.capacity(), grid.strokes.as_ptr());
        grid.draw(placed(size, 1.0), SECS(6));
        assert_eq!(grid.strokes.capacity(), capacity);
        assert_eq!(grid.strokes.as_ptr(), at);
    }

    fn a_flow() -> Automation {
        use snob_core::automation::{Account, Only, Read, Webhook};
        let mut automation = Automation::new("a1", "Daily");
        let every = Spec {
            every: Some(SECS(6 * 3600)),
            ..Spec::default()
        };
        let trigger = automation.insert(Step::Schedule { when: every }, (0, 0));
        let hook = automation.insert(Step::Webhook(Webhook::default()), (600, 0));
        let filter = automation.insert(
            Step::Filter {
                only: Only::Changes,
            },
            (400, 0),
        );
        let read = automation.insert(
            Step::Read {
                account: Some(Account::own(None)),
                what: Read::Fans,
                changes: None,
            },
            (200, 0),
        );
        for (from, to) in [(trigger, read), (read, filter), (filter, hook)] {
            automation.connect(from, to).unwrap();
        }
        automation
    }

    #[test]
    fn a_card_lists_the_enabled_steps_after_the_triggers_in_the_order_a_run_takes_them() {
        let mut automation = a_flow();
        let stages = |automation: &Automation| {
            card_steps(automation)
                .iter()
                .map(|node| node.step.stage())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            stages(&automation),
            [StepStage::Action, StepStage::Filter, StepStage::Output],
            "in the order of the arrows, not of the canvas"
        );
        assert!(matches!(card_step(&automation), Some(Step::Read { .. })));
        automation.nodes[3].enabled = false;
        assert_eq!(stages(&automation), [StepStage::Filter, StepStage::Output]);
        assert_eq!(card_step(&automation), None, "a disabled read is not drawn");
        assert!(card_steps(&Automation::new("a2", "Empty")).is_empty());
    }

    #[test]
    fn a_card_runs_on_its_schedules_else_by_hand_else_never() {
        let mut automation = a_flow();
        assert!(matches!(card_runs(&automation), Runs::On(specs) if specs.len() == 1));
        automation.insert(Step::Manual {}, (0, 100));
        assert!(
            matches!(card_runs(&automation), Runs::On(_)),
            "a schedule is said over a manual trigger"
        );
        automation.nodes[0].enabled = false;
        assert_eq!(card_runs(&automation), Runs::ByHand);
        automation.nodes.retain(|node| node.step != Step::Manual {});
        assert_eq!(card_runs(&automation), Runs::Never);
    }

    #[test]
    fn as_many_cards_sit_side_by_side_as_fit_from_one_to_three() {
        assert_eq!(card_columns(900.0, 280.0, 12.0), 3);
        assert_eq!(card_columns(572.0, 280.0, 12.0), 2, "two exactly");
        assert_eq!(card_columns(571.0, 280.0, 12.0), 1);
        assert_eq!(card_columns(5000.0, 280.0, 12.0), MOST_CARD_COLUMNS);
        assert_eq!(card_columns(100.0, 280.0, 12.0), 1, "one, however narrow");
        assert_eq!(card_columns(0.0, 280.0, 12.0), 1);
        assert_eq!(card_columns(f32::NAN, 280.0, 12.0), 1);
    }

    #[test]
    fn an_arrow_sticks_to_an_input_it_comes_near_and_lets_go_only_far_from_it() {
        let input = (100.0, 0.0);
        let inputs = [(7, input)];
        let at = |x: f32| (input.0 - x, input.1);
        assert_eq!(snapped(at(40.0), &inputs, None, 1.0), None, "too far");
        assert_eq!(snapped(at(20.0), &inputs, None, 1.0), Some(7), "comes near");
        assert_eq!(
            snapped(at(50.0), &inputs, Some(7), 1.0),
            Some(7),
            "held between the two distances"
        );
        assert_eq!(
            snapped(at(50.0), &inputs, None, 1.0),
            None,
            "but not taken there"
        );
        assert_eq!(snapped(at(60.0), &inputs, Some(7), 1.0), None, "let go");
        assert_eq!(snapped(at(40.0), &inputs, None, 0.5), Some(7));
        assert_eq!(snapped(at(100.0), &inputs, Some(7), 0.5), Some(7));
        assert_eq!(snapped(at(120.0), &inputs, Some(7), 0.5), None);
    }

    #[test]
    fn an_arrow_sticks_to_the_nearest_of_two_inputs() {
        let inputs = [(1, (0.0, 0.0)), (2, (30.0, 0.0))];
        assert_eq!(snapped((20.0, 0.0), &inputs, None, 1.0), Some(2));
        assert_eq!(snapped((10.0, 0.0), &inputs, None, 1.0), Some(1));
        assert_eq!(
            snapped((15.0, 0.0), &inputs, Some(1), 1.0),
            Some(1),
            "what it holds, it keeps against one as near"
        );
        assert_eq!(
            snapped((-40.0, 0.0), &inputs, Some(1), 1.0),
            Some(1),
            "and while near enough"
        );
        assert_eq!(
            snapped((20.0, 0.0), &inputs, Some(1), 1.0),
            Some(2),
            "a nearer input within reach takes it"
        );
    }

    #[test]
    fn zoomed_out_an_arrow_held_by_one_input_moves_to_the_next_one_under_the_pointer() {
        let (one, other) = (comes_in_at((260, 0)), comes_in_at((260, 92)));
        let inputs = [(1, one), (2, other)];
        assert_eq!(snapped(other, &inputs, Some(1), 0.5), Some(2));
        assert_eq!(snapped(one, &inputs, Some(2), 0.5), Some(1));
        let between = (one.0, (one.1 + other.1) / 2.0 - 4.0);
        assert_eq!(snapped(between, &inputs, Some(1), 0.5), Some(1));
    }

    #[test]
    fn an_arrow_sticks_only_to_a_step_it_can_lead_to() {
        use snob_core::automation::{Only, Webhook};
        let mut automation = Automation::new("a1", "Daily");
        let trigger = automation.insert(
            Step::Schedule {
                when: Spec::default(),
            },
            (0, 0),
        );
        let other = automation.insert(Step::Manual {}, (260, 0));
        let filter = automation.insert(
            Step::Filter {
                only: Only::Changes,
            },
            (260, 120),
        );
        let hook = automation.insert(Step::Webhook(Webhook::default()), (520, 0));
        let from_filter: Vec<NodeId> = inputs_for(&automation, filter)
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        assert_eq!(from_filter, [hook], "a filter leads to an output only");
        assert_eq!(
            inputs_for(&automation, filter)[0].1,
            comes_in_at((520, 0)),
            "at its input"
        );
        let from_trigger = inputs_for(&automation, trigger);
        assert!(from_trigger.is_empty(), "{from_trigger:?}");
        let on_the_other = comes_in_at((260, 0));
        assert_eq!(snapped(on_the_other, &from_trigger, None, 1.0), None);
        assert!(inputs_for(&automation, other).is_empty());
        assert!(inputs_for(&automation, 99).is_empty(), "no such step");
    }

    #[test]
    fn an_arrow_sticks_to_no_step_it_already_leads_to_nor_to_one_that_would_close_a_circle() {
        use snob_core::automation::Only;
        let mut automation = Automation::new("a1", "Daily");
        let filter = |automation: &mut Automation, y| {
            automation.insert(
                Step::Filter {
                    only: Only::Changes,
                },
                (260, y),
            )
        };
        let (first, second, third) = (
            filter(&mut automation, 0),
            filter(&mut automation, 120),
            filter(&mut automation, 240),
        );
        automation.connect(first, second).unwrap();
        let ids = |from| -> Vec<NodeId> {
            inputs_for(&automation, from)
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        };
        assert_eq!(ids(first), [third], "already led to: the second");
        assert_eq!(ids(second), [third], "back to the first: a circle");
        assert_eq!(ids(third), [first, second]);
        assert_eq!(
            snapped(
                comes_in_at((260, 120)),
                &inputs_for(&automation, first),
                None,
                1.0
            ),
            None
        );
    }

    fn angle(route: &[Bend]) -> f32 {
        let (x, y) = heading(route);
        y.atan2(x)
    }

    #[test]
    fn the_head_of_an_arrow_points_along_the_end_of_its_curve() {
        let from = leaves_at((0, 0));
        for to in [(400, 0), (400, 300), (-300, 0), (-300, 300), (-300, -300)] {
            let route = route(from, comes_in_at(to), false);
            assert!(angle(&route).abs() < 1e-3, "{to:?}: {}", angle(&route));
            assert_eq!(route.last().unwrap()[3], comes_in_at(to), "it ends there");
        }
        let right = angle(&route(from, (from.0 + 300.0, from.1), true));
        assert!(right.abs() < 1e-3, "{right}");
        let below = angle(&route(from, (from.0 + 100.0, from.1 + 300.0), true));
        assert!(
            below > 0.5 && below < std::f32::consts::FRAC_PI_2 + 1e-3,
            "{below}"
        );
        let behind = angle(&route(from, (from.0 - 300.0, from.1), true));
        assert!(behind.abs() > std::f32::consts::FRAC_PI_2, "{behind}");

        let [tip, one, other] = head((10.0, 10.0), (0.0, 1.0), 4.0);
        assert_eq!(tip, (10.0, 10.0));
        assert!(near(one.1, 4.0) && near(other.1, 4.0), "{one:?} {other:?}");
        assert!(near((one.0 - other.0).abs(), 6.4));
        assert_eq!(heading(&[]), (1.0, 0.0));
        let still = [(5.0, 5.0); 4];
        assert_eq!(heading(&[still]), (1.0, 0.0), "no length: rightward");
    }

    #[test]
    fn a_curve_to_a_step_behind_its_start_goes_round_it() {
        let along = |route: &[Bend]| -> Vec<(f32, f32)> {
            route
                .iter()
                .flat_map(|[a, b, c, d]| {
                    (0..=40).map(move |at| {
                        let t = at as f32 / 40.0;
                        let u = 1.0 - t;
                        let mix = |p: f32, q: f32, r: f32, s: f32| {
                            u * u * u * p
                                + 3.0 * u * u * t * q
                                + 3.0 * u * t * t * r
                                + t * t * t * s
                        };
                        (mix(a.0, b.0, c.0, d.0), mix(a.1, b.1, c.1, d.1))
                    })
                })
                .collect()
        };
        let inside = |at: (f32, f32), step: (i32, i32)| {
            let (x, y) = (step.0 as f32, step.1 as f32);
            at.0 > x + 1.0 && at.0 < x + NODE_W - 1.0 && at.1 > y + 1.0 && at.1 < y + NODE_H - 1.0
        };
        let source = (0, 0);
        for target in [(-260, 0), (-230, 20), (-260, 200), (-100, -160), (100, 100)] {
            let way = route(leaves_at(source), comes_in_at(target), false);
            for at in along(&way) {
                assert!(
                    !inside(at, source) && !inside(at, target),
                    "{target:?}: through a step at {at:?}"
                );
            }
        }
        assert_eq!(
            route(leaves_at(source), comes_in_at((300, 40)), false).len(),
            1
        );
    }

    #[test]
    fn a_page_reads_its_runs_again_only_while_one_goes_where_it_is_seen_and_awake() {
        let going = Live {
            running: true,
            shown: true,
            ..Live::default()
        };
        assert!(reads_again(going));
        assert!(reads_again(Live {
            running: false,
            waiting: true,
            ..going
        }));
        assert!(!reads_again(Live {
            running: false,
            ..going
        }));
        assert!(!reads_again(Live {
            shown: false,
            ..going
        }));
        assert!(!reads_again(Live {
            resting: true,
            ..going
        }));
        assert!(!reads_again(Live {
            pinned: true,
            ..going
        }));
    }
}
