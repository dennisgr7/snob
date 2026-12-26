use std::time::Duration;

use snob_core::{Epoch, Pk};

use crate::backend::Tile;
use crate::theme::motion::{self, Curve};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    Stacked,
    Split,
}

pub fn layout_for(room: f32, split_from: f32, scale: f32) -> Layout {
    if room >= split_from * scale {
        Layout::Split
    } else {
        Layout::Stacked
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Showing {
    #[default]
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tab {
    #[default]
    Posts,
    Reels,
    Reposts,
    Tagged,
}

impl Tab {
    pub const ALL: [Self; 4] = [Self::Posts, Self::Reels, Self::Reposts, Self::Tagged];

    pub fn tile_shape(self) -> f32 {
        match self {
            Self::Reels => 9.0 / 16.0,
            Self::Posts | Self::Reposts | Self::Tagged => 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Over {
    pub likes: Option<u64>,
    pub comments: Option<u64>,
    pub plays: Option<u64>,
}

pub fn over(tile: &Tile, tab: Tab) -> Over {
    Over {
        likes: tile.likes,
        comments: tile.comments,
        plays: tile.plays.filter(|_| tab == Tab::Reels),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Followers,
    Following,
}

pub fn asks_first(owner: Pk, viewer: Pk) -> bool {
    owner != viewer
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureClick {
    Open,
    Choose,
}

pub fn picture_click(story_up: bool) -> PictureClick {
    if story_up {
        PictureClick::Choose
    } else {
        PictureClick::Open
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub scale: f32,
    pub x: f32,
    pub y: f32,
}

impl Default for Zoom {
    fn default() -> Self {
        Self::FIT
    }
}

impl Zoom {
    pub const FIT: Self = Self {
        scale: 1.0,
        x: 0.0,
        y: 0.0,
    };

    pub const MOST: f32 = 8.0;

    const NOTCH: f32 = 1.2;

    pub fn zoomed(&self) -> bool {
        self.scale > 1.0 + 1e-3
    }

    #[must_use]
    pub fn wheeled(self, notches: f32, at: (f32, f32), size: (f32, f32)) -> Self {
        if !notches.is_finite() {
            return self;
        }
        self.scaled(Self::NOTCH.powf(notches), at, size)
    }

    #[must_use]
    pub fn scaled(self, factor: f32, at: (f32, f32), size: (f32, f32)) -> Self {
        if !(factor.is_finite() && factor > 0.0) {
            return self;
        }
        let scale = (self.scale * factor).clamp(1.0, Self::MOST);
        let (px, py) = ((at.0 - self.x) / self.scale, (at.1 - self.y) / self.scale);
        Self {
            scale,
            x: at.0 - px * scale,
            y: at.1 - py * scale,
        }
        .held(size)
    }

    #[must_use]
    pub fn dragged(self, by: (f32, f32), size: (f32, f32)) -> Self {
        if !self.zoomed() || !by.0.is_finite() || !by.1.is_finite() {
            return self;
        }
        Self {
            x: self.x + by.0,
            y: self.y + by.1,
            ..self
        }
        .held(size)
    }

    fn held(self, size: (f32, f32)) -> Self {
        let room = |side: f32| ((side * self.scale - side) / 2.0).max(0.0);
        Self {
            x: self.x.clamp(-room(size.0), room(size.0)),
            y: self.y.clamp(-room(size.1), room(size.1)),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    #[must_use]
    pub fn inset(self, by: f32) -> Self {
        let w = (self.w - 2.0 * by).max(0.0);
        let h = (self.h - 2.0 * by).max(0.0);
        Self {
            x: self.x + (self.w - w) / 2.0,
            y: self.y + (self.h - h) / 2.0,
            w,
            h,
        }
    }

    pub fn inside(self, other: Self) -> bool {
        let finite = [self.x, self.y, self.w, self.h]
            .iter()
            .all(|side| side.is_finite());
        finite
            && self.w > 0.0
            && self.h > 0.0
            && self.x >= other.x
            && self.y >= other.y
            && self.x + self.w <= other.x + other.w
            && self.y + self.h <= other.y + other.h
    }

    fn toward(self, to: Self, t: f32) -> Self {
        Self {
            x: between(self.x, to.x, t),
            y: between(self.y, to.y, t),
            w: between(self.w, to.w, t),
            h: between(self.h, to.h, t),
        }
    }
}

fn between(a: f32, b: f32, t: f32) -> f32 {
    a * (1.0 - t) + b * t
}

pub const VIEWER_CORNER: f32 = 10.0;

const FITS: f32 = 0.72;

const FITS_AT_MOST: f32 = 720.0;

pub fn viewer_place(width: f32, height: f32, band: f32) -> Rect {
    let side = (width.min(height - band) * FITS).clamp(80.0, FITS_AT_MOST);
    Rect {
        x: (width - side) / 2.0,
        y: (height - side) / 2.0,
        w: side,
        h: side,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Moves,
    Fades,
}

pub fn way(page: Rect, seen: Rect, clip: Rect, reduce_motion: bool) -> Way {
    if !reduce_motion && page.inside(seen) && page.inside(clip) {
        Way::Moves
    } else {
        Way::Fades
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    from: f32,
    opening: bool,
}

impl Run {
    pub const OPENING: Self = Self {
        from: 0.0,
        opening: true,
    };

    pub fn opening(self) -> bool {
        self.opening
    }

    pub fn lasts(self, whole: Duration) -> Duration {
        whole.mul_f32(self.left_at_start())
    }

    pub fn at(self, elapsed: Duration, whole: Duration, curve: Curve) -> f32 {
        let eased = curve.at(motion::progress(elapsed, self.lasts(whole)));
        let end = if self.opening { 1.0 } else { 0.0 };
        between(self.from, end, eased)
    }

    pub fn arrived(self, elapsed: Duration, whole: Duration) -> bool {
        motion::progress(elapsed, self.lasts(whole)) >= 1.0
    }

    #[must_use]
    pub fn turned(self, at: f32) -> Self {
        Self {
            from: if at.is_finite() {
                at.clamp(0.0, 1.0)
            } else {
                self.from
            },
            opening: !self.opening,
        }
    }

    pub fn left(self, at: f32) -> f32 {
        let total = self.left_at_start();
        if total <= 0.0 {
            return 0.0;
        }
        let to_go = if self.opening { 1.0 - at } else { at };
        if to_go.is_nan() {
            return 0.0;
        }
        (to_go / total).clamp(0.0, 1.0)
    }

    fn left_at_start(self) -> f32 {
        let from = if self.from.is_finite() {
            self.from.clamp(0.0, 1.0)
        } else {
            0.0
        };
        if self.opening { 1.0 - from } else { from }
    }
}

pub fn moved_picture(page: Rect, viewer: Rect, viewer_corner: f32, at: f32) -> (Rect, f32) {
    let at = if at.is_finite() {
        at.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let round = page.w.min(page.h) / 2.0;
    (page.toward(viewer, at), between(round, viewer_corner, at))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Verified,
    Private,
    Friend,
    FollowsYou,
}

pub fn marks(
    verified: bool,
    private: bool,
    you_follow: Option<bool>,
    follows_you: Option<bool>,
) -> Vec<Mark> {
    let follows_you = follows_you == Some(true);
    let friend = follows_you && you_follow == Some(true);
    [
        verified.then_some(Mark::Verified),
        private.then_some(Mark::Private),
        friend.then_some(Mark::Friend),
        (follows_you && !friend).then_some(Mark::FollowsYou),
    ]
    .into_iter()
    .flatten()
    .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    Follow,
    FollowBack,
    Following,
    Requested,
}

pub fn follow(
    you_follow: Option<bool>,
    you_requested: Option<bool>,
    follows_you: Option<bool>,
) -> Option<Follow> {
    Some(match (you_follow?, you_requested?) {
        (true, _) => Follow::Following,
        (false, true) => Follow::Requested,
        (false, false) if follows_you == Some(true) => Follow::FollowBack,
        (false, false) => Follow::Follow,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct About {
    pub joined: Option<Joined>,
    pub based_in: Option<String>,
    pub username_changes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Joined {
    pub year: i32,
    pub month: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AboutRow {
    Joined,
    BasedIn,
    UsernameChanges,
}

impl AboutRow {
    pub const ALL: [Self; 3] = [Self::Joined, Self::BasedIn, Self::UsernameChanges];
}

pub fn crossing(t: f32) -> (f32, f32) {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        1.0
    };
    ((1.0 - 2.0 * t).max(0.0), (2.0 * t - 1.0).max(0.0))
}

pub fn share_read(read: usize, expected: Option<u64>) -> Option<f32> {
    let expected = expected.filter(|expected| *expected > 0)?;
    Some((read as f64 / expected as f64).min(1.0) as f32)
}

pub fn columns(width: f32, widest: f32) -> usize {
    if !width.is_finite() || !widest.is_finite() || widest <= 0.0 {
        return 3;
    }
    ((width / widest).ceil() as usize).clamp(3, 6)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabLook {
    DrawingsAndNames,
    Names,
    Drawings,
}

const TAB_DRAWINGS_FROM: f32 = 640.0;

const TAB_NAMES_FROM: f32 = 420.0;

pub fn tab_look(room: f32, scale: f32) -> TabLook {
    if room >= TAB_DRAWINGS_FROM * scale {
        TabLook::DrawingsAndNames
    } else if room >= TAB_NAMES_FROM * scale {
        TabLook::Names
    } else {
        TabLook::Drawings
    }
}

pub const READ_ON_WITHIN: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReadOn {
    pub scrolled: f32,
    pub content: f32,
    pub seen: f32,
    pub measured: bool,
    pub pending: bool,
    pub next: bool,
    pub resting_until: Option<Epoch>,
    pub now: Epoch,
    pub failed: bool,
    pub looked_at: bool,
    pub at_rest: bool,
    pub held_back: bool,
    pub visible: bool,
}

pub fn reads_on(at: &ReadOn) -> bool {
    let sizes = [at.scrolled, at.content, at.seen];
    if !at.measured || sizes.iter().any(|size| !size.is_finite()) || at.seen <= 0.0 {
        return false;
    }
    let resting = at
        .resting_until
        .is_some_and(|until| until.get() > at.now.get());
    let may = at.next
        && at.visible
        && !at.pending
        && !at.failed
        && !resting
        && at.looked_at
        && !at.at_rest
        && !at.held_back;
    let left = at.content - (at.scrolled + at.seen);
    let near = at.scrolled > 0.0 && left <= at.seen * READ_ON_WITHIN;
    may && (left <= 0.0 || near)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Nothing,
    FirstPage,
    Reading,
    Resting(Epoch),
    Failed,
    MostPages,
    Everything,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabEnd {
    pub kept: bool,
    pub more: bool,
    pub next: bool,
    pub pages: u32,
    pub pending: bool,
    pub resting_until: Option<Epoch>,
    pub now: Epoch,
    pub failed: bool,
}

pub fn ending(tab: &TabEnd) -> Ending {
    if tab.kept {
        return if tab.more {
            Ending::FirstPage
        } else {
            Ending::Nothing
        };
    }
    let resting = tab
        .resting_until
        .filter(|until| until.get() > tab.now.get());
    match (tab.failed, tab.pending, resting) {
        (true, _, _) => Ending::Failed,
        (false, true, Some(until)) => Ending::Resting(until),
        (false, true, None) => Ending::Reading,
        (false, false, _) if !tab.more => {
            if tab.pages > 1 {
                Ending::Everything
            } else {
                Ending::Nothing
            }
        }
        (false, false, _) if tab.next => Ending::Nothing,
        (false, false, _) if tab.pages >= snob_engine::actions::posts::MOST_PAGES => {
            Ending::MostPages
        }
        (false, false, _) => Ending::FirstPage,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_viewer_s_own_lists_are_read_without_asking() {
        let me = Pk::new(42);
        assert!(!asks_first(me, me));
        assert!(asks_first(Pk::new(9001), me));
    }

    #[test]
    fn a_story_up_asks_which_and_otherwise_the_picture_opens() {
        assert_eq!(picture_click(false), PictureClick::Open);
        assert_eq!(picture_click(true), PictureClick::Choose);
    }

    #[test]
    fn the_layout_button_goes_from_one_layout_to_the_other_and_back() {
        assert_eq!(Layout::default(), Layout::Stacked);
        assert_eq!(layout_for(1299.0, 1300.0, 1.0), Layout::Stacked);
        assert_eq!(layout_for(1300.0, 1300.0, 1.0), Layout::Split);
        assert_eq!(layout_for(1300.0, 1300.0, 1.5), Layout::Stacked);
    }

    #[test]
    fn the_wheel_zooms_about_the_pointer_within_its_bounds() {
        let size = (400.0, 400.0);
        let fit = Zoom::FIT;
        assert!(!fit.zoomed());
        let once = fit.wheeled(1.0, (0.0, 0.0), size);
        assert!((once.scale - 1.2).abs() < 1e-4 && once.x == 0.0 && once.y == 0.0);
        let at = (100.0, -50.0);
        let near = fit.wheeled(2.0, at, size);
        let under = ((at.0 - near.x) / near.scale, (at.1 - near.y) / near.scale);
        assert!((under.0 - 100.0).abs() < 1e-3 && (under.1 + 50.0).abs() < 1e-3);
        assert_eq!(fit.wheeled(100.0, at, size).scale, Zoom::MOST);
        let out = near.wheeled(-100.0, at, size);
        assert_eq!(out, Zoom::FIT);
        assert_eq!(fit.wheeled(f32::NAN, at, size), fit);
    }

    #[test]
    fn a_drag_moves_the_picture_only_when_zoomed_and_never_off_its_place() {
        let size = (400.0, 300.0);
        assert_eq!(Zoom::FIT.dragged((50.0, 50.0), size), Zoom::FIT);
        let twice = Zoom {
            scale: 2.0,
            ..Zoom::FIT
        };
        let moved = twice.dragged((50.0, -20.0), size);
        assert_eq!((moved.x, moved.y), (50.0, -20.0));
        let far = twice.dragged((10_000.0, -10_000.0), size);
        assert_eq!((far.x, far.y), (200.0, -150.0));
    }

    #[test]
    fn what_was_read_of_a_list_is_a_share_of_what_it_says_it_holds() {
        assert_eq!(share_read(0, None), None);
        assert_eq!(share_read(5, Some(0)), None);
        assert_eq!(share_read(25, Some(100)), Some(0.25));
        assert_eq!(share_read(130, Some(100)), Some(1.0));
    }

    #[test]
    fn the_follow_button_says_how_the_viewer_stands_and_waits_for_a_read() {
        assert_eq!(
            follow(Some(true), Some(false), Some(true)),
            Some(Follow::Following)
        );
        assert_eq!(
            follow(Some(false), Some(true), None),
            Some(Follow::Requested)
        );
        assert_eq!(
            follow(Some(false), Some(false), Some(true)),
            Some(Follow::FollowBack)
        );
        assert_eq!(
            follow(Some(false), Some(false), Some(false)),
            Some(Follow::Follow)
        );
        assert_eq!(follow(Some(false), Some(false), None), Some(Follow::Follow));
        assert_eq!(follow(Some(true), None, Some(true)), None);
        assert_eq!(follow(None, None, None), None);
    }

    #[test]
    fn friends_are_marked_friend_and_not_follows_you() {
        assert_eq!(marks(false, false, Some(true), Some(true)), [Mark::Friend]);
        assert_eq!(
            marks(false, false, Some(false), Some(true)),
            [Mark::FollowsYou]
        );
        assert_eq!(marks(false, false, None, Some(true)), [Mark::FollowsYou]);
        assert_eq!(marks(false, false, Some(true), Some(false)), []);
        assert_eq!(marks(false, false, None, None), []);
        assert_eq!(
            marks(true, true, Some(true), Some(true)),
            [Mark::Verified, Mark::Private, Mark::Friend]
        );
    }

    #[test]
    fn the_name_of_one_view_leaves_before_the_other_comes() {
        assert_eq!(crossing(0.0), (1.0, 0.0));
        assert_eq!(crossing(0.5), (0.0, 0.0));
        assert_eq!(crossing(1.0), (0.0, 1.0));
        for step in 0..=20 {
            let (leaving, coming) = crossing(step as f32 / 20.0);
            assert!(
                leaving == 0.0 || coming == 0.0,
                "both shown at {step}: {leaving}, {coming}"
            );
        }
        assert_eq!(crossing(f32::NAN), (0.0, 1.0));
        assert_eq!(crossing(7.0), (0.0, 1.0));
    }

    const PAGE: Rect = Rect {
        x: 120.0,
        y: 90.0,
        w: 132.0,
        h: 132.0,
    };

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn the_picture_moves_from_where_the_page_drew_it_to_where_it_fits_each_end_exactly() {
        let viewer = viewer_place(1200.0, 800.0, 42.0);
        assert_eq!(
            moved_picture(PAGE, viewer, VIEWER_CORNER, 0.0),
            (PAGE, 66.0)
        );
        assert_eq!(
            moved_picture(PAGE, viewer, VIEWER_CORNER, 1.0),
            (viewer, VIEWER_CORNER)
        );
        let (half, corner) = moved_picture(PAGE, viewer, VIEWER_CORNER, 0.5);
        assert!(PAGE.x < half.x && half.x < viewer.x, "{half:?}");
        assert!(PAGE.w < half.w && half.w < viewer.w, "{half:?}");
        assert!(VIEWER_CORNER < corner && corner < 66.0, "{corner}");
        assert_eq!(moved_picture(PAGE, viewer, VIEWER_CORNER, -2.0).0, PAGE);
        assert_eq!(moved_picture(PAGE, viewer, VIEWER_CORNER, 3.0).0, viewer);
        assert_eq!(
            moved_picture(PAGE, viewer, VIEWER_CORNER, f32::NAN).0,
            viewer
        );
    }

    #[test]
    fn the_picture_fits_as_a_square_in_the_middle_of_the_window() {
        let place = viewer_place(1200.0, 800.0, 42.0);
        assert_eq!(place.w, place.h);
        assert!((place.w - (800.0 - 42.0) * 0.72).abs() < 1e-3);
        assert!((place.x + place.w / 2.0 - 600.0).abs() < 1e-3);
        assert!((place.y + place.h / 2.0 - 400.0).abs() < 1e-3);
        assert_eq!(viewer_place(4000.0, 4000.0, 42.0).w, FITS_AT_MOST);
        assert_eq!(viewer_place(60.0, 60.0, 42.0).w, 80.0);
    }

    #[test]
    fn a_run_starts_where_it_is_and_ends_exactly_at_its_end() {
        let whole = ms(300);
        let open = Run::OPENING;
        assert!(open.opening());
        assert_eq!(open.at(Duration::ZERO, whole, motion::STANDARD), 0.0);
        assert_eq!(open.at(whole, whole, motion::STANDARD), 1.0);
        assert_eq!(open.at(ms(9_000), whole, motion::STANDARD), 1.0);
        assert!(!open.arrived(ms(299), whole) && open.arrived(whole, whole));
        let back = open.turned(1.0);
        assert!(!back.opening());
        assert_eq!(back.at(Duration::ZERO, ms(250), motion::STANDARD), 1.0);
        assert_eq!(back.at(ms(250), ms(250), motion::STANDARD), 0.0);
        let mut before = 1.0;
        for step in 1..=25 {
            let now = back.at(ms(step * 10), ms(250), motion::STANDARD);
            assert!(now <= before, "never back toward the viewer");
            before = now;
        }
    }

    #[test]
    fn a_run_turned_back_continues_from_where_it_was_and_takes_only_its_share_of_the_time() {
        let (enter, exit) = (ms(300), ms(250));
        let open = Run::OPENING;
        let at = open.at(ms(60), enter, motion::STANDARD);
        assert!(0.0 < at && at < 1.0, "{at}");
        let back = open.turned(at);
        assert_eq!(back.at(Duration::ZERO, exit, motion::STANDARD), at);
        assert_eq!(back.lasts(exit), exit.mul_f32(at));
        assert_eq!(back.at(back.lasts(exit), exit, motion::STANDARD), 0.0);
        let later = back.at(ms(20), exit, motion::STANDARD);
        let again = back.turned(later);
        assert!(again.opening());
        assert_eq!(again.at(Duration::ZERO, enter, motion::STANDARD), later);
        assert_eq!(again.at(enter, enter, motion::STANDARD), 1.0);
        let done = open.turned(0.0);
        assert_eq!(done.lasts(exit), Duration::ZERO);
        assert_eq!(done.at(Duration::ZERO, exit, motion::STANDARD), 0.0);
        assert_eq!(
            open.turned(f32::NAN),
            Run {
                from: 0.0,
                opening: false
            }
        );
    }

    #[test]
    fn what_is_left_of_a_run_is_all_of_it_at_its_start_and_none_at_its_end() {
        let back = Run::OPENING.turned(0.6);
        assert_eq!(back.left(0.6), 1.0);
        assert!((back.left(0.3) - 0.5).abs() < 1e-6);
        assert_eq!(back.left(0.0), 0.0);
        assert_eq!(back.left(f32::NAN), 0.0);
        let open = Run::OPENING;
        assert_eq!(open.left(0.0), 1.0);
        assert_eq!(open.left(1.0), 0.0);
        assert_eq!(Run::OPENING.turned(0.0).left(0.0), 0.0);
    }

    #[test]
    fn a_picture_out_of_sight_or_scrolled_out_of_its_card_fades_and_so_does_any_under_less_motion()
    {
        let seen = Rect {
            x: 0.0,
            y: 42.0,
            w: 1200.0,
            h: 758.0,
        };
        assert_eq!(way(PAGE, seen, seen, false), Way::Moves);
        assert_eq!(way(PAGE, seen, seen, true), Way::Fades);
        let under_the_band = Rect { y: 10.0, ..PAGE };
        assert_eq!(way(under_the_band, seen, seen, false), Way::Fades);
        let below = Rect { y: 790.0, ..PAGE };
        assert_eq!(way(below, seen, seen, false), Way::Fades);
        assert_eq!(way(Rect::default(), seen, seen, false), Way::Fades);
        let broken = Rect {
            x: f32::NAN,
            ..PAGE
        };
        assert_eq!(way(broken, seen, seen, false), Way::Fades);
        let card = Rect {
            x: 0.0,
            y: 100.0,
            w: 400.0,
            h: 700.0,
        };
        assert_eq!(way(PAGE, seen, card, false), Way::Fades);
        assert_eq!(
            way(Rect { y: 120.0, ..PAGE }, seen, card, false),
            Way::Moves
        );
    }

    #[test]
    fn a_rectangle_inset_keeps_its_middle_and_never_turns_inside_out() {
        let inset = PAGE.inset(6.0);
        assert_eq!(
            inset,
            Rect {
                x: 126.0,
                y: 96.0,
                w: 120.0,
                h: 120.0
            }
        );
        let gone = PAGE.inset(500.0);
        assert_eq!((gone.w, gone.h), (0.0, 0.0));
        assert_eq!(gone.x, PAGE.x + PAGE.w / 2.0);
    }

    fn tile(likes: Option<u64>, comments: Option<u64>, plays: Option<u64>) -> Tile {
        Tile {
            code: "C".into(),
            kind: crate::backend::TileKind::Reel,
            thumb: None,
            caption: None,
            owner: None,
            taken_at: None,
            likes,
            comments,
            plays,
            pinned: false,
            ai_label: None,
        }
    }

    #[test]
    fn a_post_shows_the_counts_its_tile_holds_and_its_plays_on_the_reels_tab_alone() {
        let reel = tile(Some(120), Some(4), Some(9_000));
        assert_eq!(
            over(&reel, Tab::Reels),
            Over {
                likes: Some(120),
                comments: Some(4),
                plays: Some(9_000)
            }
        );
        for tab in [Tab::Posts, Tab::Reposts, Tab::Tagged] {
            assert_eq!(over(&reel, tab).plays, None, "{tab:?}");
            assert_eq!(over(&reel, tab).likes, Some(120), "{tab:?}");
        }
    }

    #[test]
    fn hidden_likes_and_counts_not_read_are_left_out_never_said_as_nought() {
        let hidden = tile(None, Some(0), None);
        assert_eq!(
            over(&hidden, Tab::Reels),
            Over {
                likes: None,
                comments: Some(0),
                plays: None
            }
        );
        assert_eq!(over(&tile(None, None, None), Tab::Posts), Over::default());
    }

    #[test]
    fn the_tabs_are_in_instagram_s_order_and_only_the_reels_tab_is_upright() {
        assert_eq!(
            Tab::ALL,
            [Tab::Posts, Tab::Reels, Tab::Reposts, Tab::Tagged]
        );
        assert_eq!(Tab::default(), Tab::Posts);
        for tab in Tab::ALL {
            let shape = tab.tile_shape();
            if tab == Tab::Reels {
                assert!((shape - 9.0 / 16.0).abs() < 1e-6);
            } else {
                assert_eq!(shape, 1.0, "{tab:?}");
            }
        }
    }

    #[test]
    fn short_of_room_the_tabs_lose_their_drawings_then_their_names_and_never_break_a_word() {
        assert_eq!(tab_look(900.0, 1.0), TabLook::DrawingsAndNames);
        assert_eq!(tab_look(640.0, 1.0), TabLook::DrawingsAndNames);
        assert_eq!(tab_look(639.0, 1.0), TabLook::Names);
        assert_eq!(tab_look(420.0, 1.0), TabLook::Names);
        assert_eq!(tab_look(419.0, 1.0), TabLook::Drawings);
        assert_eq!(tab_look(900.0, 2.0), TabLook::Names);
        assert_eq!(tab_look(800.0, 2.0), TabLook::Drawings);
        assert_eq!(tab_look(f32::NAN, 1.0), TabLook::Drawings);
    }

    #[test]
    fn the_grid_has_three_columns_and_more_on_a_wide_page() {
        assert_eq!(columns(600.0, 260.0), 3);
        assert_eq!(columns(1100.0, 260.0), 5);
        assert_eq!(columns(5000.0, 260.0), 6);
        assert_eq!(columns(f32::NAN, 260.0), 3);
    }

    fn near_the_end() -> ReadOn {
        ReadOn {
            scrolled: 1300.0,
            content: 2400.0,
            seen: 700.0,
            measured: true,
            pending: false,
            next: true,
            resting_until: None,
            now: Epoch::new(1_000),
            failed: false,
            looked_at: true,
            at_rest: false,
            held_back: false,
            visible: true,
        }
    }

    #[test]
    fn the_next_page_is_asked_for_within_a_window_of_the_end_or_while_nothing_scrolls() {
        assert!(reads_on(&near_the_end()));
        let unscrolled = ReadOn {
            scrolled: 0.0,
            content: 1200.0,
            ..near_the_end()
        };
        assert!(
            !reads_on(&unscrolled),
            "its end is within a window, and nobody scrolled toward it"
        );
        let scrolled = ReadOn {
            scrolled: 1.0,
            ..unscrolled
        };
        assert!(reads_on(&scrolled));
        let far = ReadOn {
            scrolled: 0.0,
            ..near_the_end()
        };
        assert!(!reads_on(&far), "two windows from the end");
        let at_one_window = ReadOn {
            scrolled: 1000.0,
            ..near_the_end()
        };
        assert!(reads_on(&at_one_window));
        let short = ReadOn {
            scrolled: 0.0,
            content: 500.0,
            ..near_the_end()
        };
        assert!(reads_on(&short), "a page that does not fill the window");
    }

    #[test]
    fn nothing_is_asked_from_sizes_not_measured_of_what_is_drawn() {
        let stale = ReadOn {
            measured: false,
            ..near_the_end()
        };
        assert!(!reads_on(&stale));
        let unlaid = ReadOn {
            scrolled: 0.0,
            content: 0.0,
            seen: 0.0,
            ..near_the_end()
        };
        assert!(!reads_on(&unlaid), "a window not laid out yet");
        let broken = ReadOn {
            content: f32::NAN,
            ..near_the_end()
        };
        assert!(!reads_on(&broken));
    }

    #[test]
    fn one_page_is_on_its_way_at_a_time() {
        let pending = ReadOn {
            pending: true,
            ..near_the_end()
        };
        assert!(!reads_on(&pending));
    }

    #[test]
    fn nothing_is_asked_past_the_tab_s_end() {
        let ended = ReadOn {
            next: false,
            ..near_the_end()
        };
        assert!(!reads_on(&ended));
    }

    #[test]
    fn nothing_is_asked_while_the_engine_says_it_rests_and_once_it_is_over_it_may_be() {
        let resting = ReadOn {
            resting_until: Some(Epoch::new(1_300)),
            ..near_the_end()
        };
        assert!(!reads_on(&resting));
        let rested = ReadOn {
            resting_until: Some(Epoch::new(1_000)),
            ..near_the_end()
        };
        assert!(reads_on(&rested));
    }

    #[test]
    fn a_failed_page_is_not_asked_again_until_somebody_asks() {
        let failed = ReadOn {
            failed: true,
            ..near_the_end()
        };
        assert!(!reads_on(&failed));
    }

    #[test]
    fn nothing_is_asked_while_nobody_looks_at_the_window_or_the_app_rests() {
        let away = ReadOn {
            looked_at: false,
            ..near_the_end()
        };
        assert!(!reads_on(&away));
        let resting = ReadOn {
            at_rest: true,
            ..near_the_end()
        };
        assert!(!reads_on(&resting));
    }

    #[test]
    fn nothing_is_asked_in_a_pause_or_with_no_network() {
        let held = ReadOn {
            held_back: true,
            ..near_the_end()
        };
        assert!(!reads_on(&held));
    }

    #[test]
    fn nothing_is_asked_of_a_private_account_not_followed() {
        let hidden = ReadOn {
            visible: false,
            ..near_the_end()
        };
        assert!(!reads_on(&hidden));
    }

    fn read_on() -> TabEnd {
        TabEnd {
            kept: false,
            more: true,
            next: true,
            pages: 2,
            pending: false,
            resting_until: None,
            now: Epoch::new(4_000),
            failed: false,
        }
    }

    #[test]
    fn under_the_posts_is_said_how_the_tab_reads_on() {
        assert_eq!(ending(&read_on()), Ending::Nothing, "it reads on");
        let reading = TabEnd {
            pending: true,
            ..read_on()
        };
        assert_eq!(ending(&reading), Ending::Reading);
        let until = Epoch::new(5_000);
        let resting = TabEnd {
            resting_until: Some(until),
            ..reading
        };
        assert_eq!(ending(&resting), Ending::Resting(until));
        let rested = TabEnd {
            now: until,
            ..resting
        };
        assert_eq!(ending(&rested), Ending::Reading, "a rest past is over");
        let failed = TabEnd {
            failed: true,
            ..read_on()
        };
        assert_eq!(ending(&failed), Ending::Failed);
    }

    #[test]
    fn the_end_of_a_tab_is_said_once_it_was_read_on_to_it_and_so_are_the_most_pages() {
        let ended = TabEnd {
            more: false,
            next: false,
            ..read_on()
        };
        assert_eq!(ending(&ended), Ending::Everything);
        let one_page = TabEnd { pages: 1, ..ended };
        assert_eq!(
            ending(&one_page),
            Ending::Nothing,
            "a short tab says nothing"
        );
        let most = TabEnd {
            next: false,
            pages: snob_engine::actions::posts::MOST_PAGES,
            ..read_on()
        };
        assert_eq!(ending(&most), Ending::MostPages);
        let nowhere = TabEnd {
            next: false,
            pages: 1,
            ..read_on()
        };
        assert_eq!(ending(&nowhere), Ending::FirstPage);
        let kept = TabEnd {
            kept: true,
            pending: true,
            ..read_on()
        };
        assert_eq!(ending(&kept), Ending::FirstPage, "kept from before");
    }
}
