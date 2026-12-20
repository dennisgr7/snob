use std::collections::HashMap;
use std::time::{Duration, Instant};

use snob_core::Epoch;
use snob_engine::actions::writes::like::HeartState;

use crate::backend::reels::{
    CommentId, CommentItem, CommentsPage, FeedUpdate, Liked, PlayStart, ReelId, ReelItem,
    ReelsError, RepliesPage,
};
pub use crate::state::comments::ThreadState;
use crate::state::comments::reads_on;

pub const PIXELS_PER_NOTCH: f32 = 50.0;

pub const WHEEL_QUIET: Duration = Duration::from_millis(200);

pub const PAGE_WHEN_LEFT: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
}

pub const PEEK: f32 = 40.0;

pub const BETWEEN: f32 = 12.0;

pub const BESIDE: f32 = 176.0;

pub const BEFORE_COMMENTS: f32 = 16.0;

pub const TITLE_REACH: f32 = 48.0;

pub fn column_room(wide: f32, tall: f32, comments: f32, text_scale: f32) -> (f32, f32) {
    let beside = if comments > 0.0 {
        BESIDE + comments + BEFORE_COMMENTS
    } else {
        BESIDE
    };
    let around = (PEEK + BETWEEN).max(TITLE_REACH * text_scale);
    ((wide - beside).max(160.0), (tall - 2.0 * around).max(200.0))
}

pub fn slide(dir: Step, through: f32, travel: f32) -> f32 {
    let from = match dir {
        Step::Next => travel,
        Step::Previous => -travel,
    };
    from * (1.0 - through.clamp(0.0, 1.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Next,
    Previous,
    TogglePause,
    ToggleMute,
    ToggleLike,
    ToggleComments,
    OpenShare,
}

pub const KEYS: &[(&str, KeyAction)] = &[
    ("j", KeyAction::Next),
    ("down", KeyAction::Next),
    ("pagedown", KeyAction::Next),
    ("k", KeyAction::Previous),
    ("up", KeyAction::Previous),
    ("pageup", KeyAction::Previous),
    ("space", KeyAction::TogglePause),
    ("m", KeyAction::ToggleMute),
    ("l", KeyAction::ToggleLike),
    ("c", KeyAction::ToggleComments),
    ("s", KeyAction::OpenShare),
];

pub fn key_action(key: &str, held: bool) -> Option<KeyAction> {
    if held {
        return None;
    }
    KEYS.iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, action)| *action)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollPhase {
    Mouse,
    Started,
    Moved,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelDelta {
    Lines(f32),
    Pixels { delta: f32, phase: ScrollPhase },
}

#[derive(Debug, Clone, Default)]
pub struct Wheel {
    accum: f32,
    refractory: bool,
    last: Option<Instant>,
}

impl Wheel {
    pub fn on_scroll(&mut self, input: WheelDelta, now: Instant) -> Option<Step> {
        let quiet = self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) >= WHEEL_QUIET);
        if quiet {
            self.refractory = false;
            self.accum = 0.0;
        }
        self.last = Some(now);

        let (notches, phase) = match input {
            WheelDelta::Lines(lines) => (lines, ScrollPhase::Mouse),
            WheelDelta::Pixels { delta, phase } => (delta / PIXELS_PER_NOTCH, phase),
        };

        if phase == ScrollPhase::Ended {
            self.refractory = false;
            self.accum = 0.0;
            return None;
        }

        if self.refractory {
            return None;
        }

        if (self.accum > 0.0 && notches < 0.0) || (self.accum < 0.0 && notches > 0.0) {
            self.accum = 0.0;
        }
        self.accum += notches;

        if self.accum >= 1.0 {
            self.accum = 0.0;
            self.refractory = true;
            Some(Step::Next)
        } else if self.accum <= -1.0 {
            self.accum = 0.0;
            self.refractory = true;
            Some(Step::Previous)
        } else {
            None
        }
    }

    pub fn reset(&mut self) {
        self.accum = 0.0;
        self.refractory = false;
        self.last = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseCause {
    User,
    ReduceMotion,
    WindowHidden,
    Sleeping,
    ShuttingDown,
    Rest,
    LeaveSection,
    SignOut,
    SwitchAccount,
    Covered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReelStatus {
    Loading,
    Ready { frame_shown: bool },
    Failed { code: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Checking,
    NoFfmpeg { command: String },
    Loading,
    Showing(ReelStatus),
    End,
    Failed { code: String },
    PausedUntil(Option<Epoch>),
    NoSession,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LikeOutcome {
    Settled { liked: bool, next: Option<bool> },
    Paused(Option<Epoch>),
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentsPanel {
    pub open: bool,
    pub reel: Option<ReelId>,
    pub count: Option<u64>,
    pub disabled: bool,
    pub comments: Vec<CommentItem>,
    pub threads: HashMap<CommentId, ThreadState>,
    pub loading: bool,
    pub loading_more: bool,
    pub loading_replies: Option<CommentId>,
    pub ended: bool,
    pub failed: bool,
}

pub fn compact_count(count: u64) -> String {
    if count >= 1_000_000 {
        let m = count as f64 / 1_000_000.0;
        if m >= 10.0 {
            format!("{:.0}M", m.floor())
        } else {
            let text = format!("{m:.1}");
            format!("{}M", text.trim_end_matches(".0"))
        }
    } else if count >= 1_000 {
        let k = count as f64 / 1_000.0;
        if k >= 10.0 {
            format!("{:.0}K", k.floor())
        } else {
            let text = format!("{k:.1}");
            format!("{}K", text.trim_end_matches(".0"))
        }
    } else {
        count.to_string()
    }
}

#[derive(Debug, Clone)]
pub struct ReelsState {
    pub items: Vec<ReelItem>,
    pub at: usize,
    pub ended: bool,
    pub phase: Phase,
    pub muted: bool,
    pub paused: bool,
    pub last_pause: Option<PauseCause>,
    away: super::away::Away,
    pub reduce_motion: bool,
    pub played_once_under_reduce_motion: bool,
    pub feed_paused: bool,
    pub feed_paused_until: Option<Epoch>,
    pub visible: bool,
    pub reported_current: bool,
    pub elapsed: Duration,
    pub wheel: Wheel,
    pub likes: HashMap<ReelId, HeartState>,
    pub comments: CommentsPanel,
    pub share_open: bool,
    pub share_no_downloads: bool,
    pub saving: bool,
}

impl ReelsState {
    pub fn new(muted: bool, reduce_motion: bool) -> Self {
        Self {
            items: Vec::new(),
            at: 0,
            ended: false,
            phase: Phase::Checking,
            muted,
            paused: reduce_motion,
            last_pause: reduce_motion.then_some(PauseCause::ReduceMotion),
            away: super::away::Away::default(),
            reduce_motion,
            played_once_under_reduce_motion: false,
            feed_paused: false,
            feed_paused_until: None,
            visible: true,
            reported_current: false,
            elapsed: Duration::ZERO,
            wheel: Wheel::default(),
            likes: HashMap::new(),
            comments: CommentsPanel::default(),
            share_open: false,
            share_no_downloads: false,
            saving: false,
        }
    }

    pub fn current(&self) -> Option<&ReelItem> {
        if matches!(self.phase, Phase::Showing(_)) {
            self.items.get(self.at)
        } else {
            None
        }
    }

    pub fn current_id(&self) -> Option<ReelId> {
        self.current().map(|r| r.id)
    }

    pub fn next_reel(&self) -> Option<&ReelItem> {
        if matches!(self.phase, Phase::Showing(_)) {
            self.items.get(self.at + 1)
        } else {
            None
        }
    }

    pub fn is_playing(&self) -> bool {
        matches!(self.phase, Phase::Showing(ReelStatus::Ready { .. }))
            && !self.paused
            && self.visible
    }

    pub fn can_previous(&self) -> bool {
        match self.phase {
            Phase::Showing(_) => self.at > 0,
            Phase::End => !self.items.is_empty(),
            _ => false,
        }
    }

    pub fn can_next(&self) -> bool {
        match self.phase {
            Phase::Showing(_) => self.at + 1 < self.items.len() || self.ended,
            _ => false,
        }
    }

    pub fn remaining(&self) -> usize {
        self.items.len().saturating_sub(self.at + 1)
    }

    pub fn wants_next_page(&self) -> bool {
        !self.ended
            && !self.feed_paused
            && !self.items.is_empty()
            && self.remaining() <= PAGE_WHEN_LEFT
    }

    pub fn can_like(&self) -> bool {
        self.current().is_some() && !self.feed_paused
    }

    pub fn is_liked(&self, id: ReelId) -> bool {
        if let Some(like) = self.likes.get(&id) {
            return like.shows();
        }
        self.items
            .iter()
            .find(|item| item.id == id)
            .is_some_and(|item| item.has_liked)
    }

    pub fn displayed_like_count(&self, item: &ReelItem) -> Option<u64> {
        if item.counts_disabled {
            return None;
        }
        let base = item.like_count?;
        let shown = self.is_liked(item.id);
        match (item.has_liked, shown) {
            (false, true) => Some(base.saturating_add(1)),
            (true, false) => Some(base.saturating_sub(1)),
            _ => Some(base),
        }
    }

    pub fn press_like(&mut self) -> Option<(ReelId, bool)> {
        if !self.can_like() {
            return None;
        }
        let item = self.current()?;
        let id = item.id;
        let initial = item.has_liked;
        let entry = self
            .likes
            .entry(id)
            .or_insert_with(|| HeartState::new(Some(initial)));
        let next_wanted = !entry.shows();
        entry.press(next_wanted).map(|send| (id, send))
    }

    pub fn on_liked(&mut self, id: ReelId, result: Result<Liked, ReelsError>) -> LikeOutcome {
        let initial = self
            .items
            .iter()
            .find(|item| item.id == id)
            .is_some_and(|item| item.has_liked);
        let entry = self
            .likes
            .entry(id)
            .or_insert_with(|| HeartState::new(Some(initial)));
        match result {
            Ok(answered) => {
                let next = entry.answered(Ok(answered.liked));
                if self.feed_paused {
                    entry.refused();
                    return LikeOutcome::Settled {
                        liked: answered.liked,
                        next: None,
                    };
                }
                LikeOutcome::Settled {
                    liked: answered.liked,
                    next,
                }
            }
            Err(ReelsError::Paused(until)) => {
                entry.answered(Err(()));
                self.feed_paused = true;
                self.feed_paused_until = until;
                LikeOutcome::Paused(until)
            }
            Err(_) => {
                entry.answered(Err(()));
                LikeOutcome::Failed
            }
        }
    }

    pub fn toggle_comments(&mut self) -> Option<ReelId> {
        if self.comments.open {
            self.comments.open = false;
            return None;
        }
        let item = self.current()?.clone();
        self.share_open = false;
        self.share_no_downloads = false;
        let already_loaded = self.comments.reel == Some(item.id)
            && (!self.comments.comments.is_empty()
                || self.comments.disabled
                || self.comments.ended);
        if already_loaded {
            self.comments.open = true;
            return None;
        }
        self.comments = CommentsPanel {
            open: true,
            reel: Some(item.id),
            count: item.comment_count,
            loading: true,
            ..CommentsPanel::default()
        };
        Some(item.id)
    }

    pub fn close_comments(&mut self) -> bool {
        if self.comments.open {
            self.comments.open = false;
            true
        } else {
            false
        }
    }

    pub fn on_comments_loaded(&mut self, id: ReelId, result: Result<CommentsPage, ReelsError>) {
        if self.comments.reel != Some(id) {
            return;
        }
        self.comments.loading = false;
        self.comments.loading_more = false;
        match result {
            Ok(page) => {
                self.comments.count = page.count.or(self.comments.count);
                self.comments.disabled = page.disabled;
                self.comments.comments = page.comments;
                self.comments.ended = page.ended;
                self.comments.failed = false;
            }
            Err(ReelsError::Paused(until)) => {
                self.feed_paused = true;
                self.feed_paused_until = until;
                self.comments.ended = true;
                self.comments.failed = self.comments.comments.is_empty();
            }
            Err(_) => {
                self.comments.failed = self.comments.comments.is_empty();
            }
        }
    }

    pub fn request_more_comments(&mut self, at: usize) -> Option<(ReelId, usize)> {
        if !self.comments.open
            || self.comments.loading
            || self.comments.loading_more
            || self.comments.ended
            || self.comments.disabled
            || self.feed_paused
        {
            return None;
        }
        let reel = self.comments.reel?;
        if !reads_on(self.comments.comments.len(), at) {
            return None;
        }
        self.comments.loading_more = true;
        Some((reel, at))
    }

    pub fn on_more_comments(
        &mut self,
        id: ReelId,
        result: Result<Option<CommentsPage>, ReelsError>,
    ) {
        if self.comments.reel != Some(id) {
            return;
        }
        self.comments.loading_more = false;
        match result {
            Ok(Some(page)) => {
                self.comments.count = page.count.or(self.comments.count);
                self.comments.comments = page.comments;
                self.comments.ended = page.ended;
            }
            Ok(None) => {
                self.comments.ended = true;
            }
            Err(ReelsError::Paused(until)) => {
                self.feed_paused = true;
                self.feed_paused_until = until;
                self.comments.ended = true;
            }
            Err(_) => {}
        }
    }

    pub fn toggle_replies(&mut self, comment: CommentId) -> Option<(ReelId, CommentId)> {
        let reel = self.comments.reel?;
        if let Some(thread) = self.comments.threads.get_mut(&comment) {
            thread.expanded = !thread.expanded;
            return None;
        }
        if self.comments.loading_replies.is_some() || self.feed_paused {
            return None;
        }
        self.comments.loading_replies = Some(comment);
        Some((reel, comment))
    }

    pub fn on_replies_loaded(
        &mut self,
        id: ReelId,
        comment: CommentId,
        result: Result<RepliesPage, ReelsError>,
    ) {
        if self.comments.reel != Some(id) {
            return;
        }
        if self.comments.loading_replies == Some(comment) {
            self.comments.loading_replies = None;
        }
        match result {
            Ok(page) => {
                self.comments.threads.insert(
                    comment,
                    ThreadState {
                        replies: page.replies,
                        more: page.more,
                        expanded: true,
                    },
                );
            }
            Err(ReelsError::Paused(until)) => {
                self.feed_paused = true;
                self.feed_paused_until = until;
                self.comments.ended = true;
            }
            Err(_) => {}
        }
    }

    pub fn toggle_share(&mut self) -> bool {
        if self.share_open {
            self.share_open = false;
            self.share_no_downloads = false;
            return false;
        }
        if self.current().is_none() {
            return false;
        }
        self.comments.open = false;
        self.share_open = true;
        self.share_no_downloads = false;
        true
    }

    pub fn close_share(&mut self) -> bool {
        if self.share_open {
            self.share_open = false;
            self.share_no_downloads = false;
            true
        } else {
            false
        }
    }

    pub fn on_ffmpeg_checked(&mut self, found: Result<(), String>) {
        match found {
            Ok(()) => self.phase = Phase::Loading,
            Err(command) => self.phase = Phase::NoFfmpeg { command },
        }
    }

    pub fn on_entered(&mut self, result: Result<FeedUpdate, ReelsError>) {
        match result {
            Ok(update) => {
                self.items.clear();
                self.merge_items(update.items);
                self.ended = update.ended;
                self.at = 0;
                self.reported_current = false;
                self.elapsed = Duration::ZERO;
                if self.items.is_empty() {
                    self.phase = Phase::End;
                } else {
                    self.paused = self.should_start_paused();
                    self.last_pause = self.paused.then_some(PauseCause::ReduceMotion);
                    self.phase = Phase::Showing(ReelStatus::Loading);
                }
            }
            Err(ReelsError::NoFfmpeg { command }) => {
                self.phase = Phase::NoFfmpeg { command };
            }
            Err(ReelsError::Paused(until)) => {
                self.feed_paused = true;
                self.feed_paused_until = until;
                self.phase = Phase::PausedUntil(until);
            }
            Err(ReelsError::NoSession) => {
                self.phase = Phase::NoSession;
            }
            Err(ReelsError::Failed(code)) => {
                self.phase = Phase::Failed { code };
            }
        }
    }

    pub fn on_page(&mut self, result: Result<Option<FeedUpdate>, ReelsError>) {
        match result {
            Ok(Some(update)) => {
                self.merge_items(update.items);
                self.ended = update.ended;
            }
            Ok(None) => {}
            Err(ReelsError::Paused(until)) => {
                self.feed_paused = true;
                self.feed_paused_until = until;
                if self.items.is_empty() {
                    self.phase = Phase::PausedUntil(until);
                }
            }
            Err(ReelsError::NoSession) => {
                self.phase = Phase::NoSession;
            }
            Err(_) => {}
        }
    }

    pub fn merge_items(&mut self, incoming: Vec<ReelItem>) {
        for item in incoming {
            if !self.items.iter().any(|kept| kept.id == item.id) {
                self.items.push(item);
            }
        }
    }

    pub fn on_prepared(&mut self, id: ReelId, result: Result<(), ReelsError>) {
        if self.current_id() != Some(id) {
            return;
        }
        match result {
            Ok(()) => {
                self.phase = Phase::Showing(ReelStatus::Ready { frame_shown: false });
            }
            Err(ReelsError::Paused(until)) => {
                self.feed_paused = true;
                self.feed_paused_until = until;
                self.phase = Phase::PausedUntil(until);
            }
            Err(ReelsError::NoSession) => {
                self.phase = Phase::NoSession;
            }
            Err(ReelsError::NoFfmpeg { command }) => {
                self.phase = Phase::NoFfmpeg { command };
            }
            Err(ReelsError::Failed(code)) => {
                self.phase = Phase::Showing(ReelStatus::Failed { code });
            }
        }
    }

    pub fn step(&mut self, dir: Step) -> bool {
        match (&self.phase, dir) {
            (Phase::Showing(_), Step::Next) => {
                if self.at + 1 < self.items.len() {
                    self.at += 1;
                    self.enter_current_reel();
                    true
                } else if self.ended {
                    self.phase = Phase::End;
                    self.paused = true;
                    self.reported_current = false;
                    self.elapsed = Duration::ZERO;
                    true
                } else {
                    false
                }
            }
            (Phase::Showing(_), Step::Previous) => {
                if self.at > 0 {
                    self.at -= 1;
                    self.enter_current_reel();
                    true
                } else {
                    false
                }
            }
            (Phase::End, Step::Previous) if !self.items.is_empty() => {
                self.at = self.items.len() - 1;
                self.enter_current_reel();
                true
            }
            _ => false,
        }
    }

    pub fn back_to_first(&mut self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        self.at = 0;
        self.enter_current_reel();
        true
    }

    fn should_start_paused(&self) -> bool {
        (self.reduce_motion && !self.played_once_under_reduce_motion) || !self.visible
    }

    fn enter_current_reel(&mut self) {
        self.reported_current = false;
        self.elapsed = Duration::ZERO;
        self.share_open = false;
        self.share_no_downloads = false;
        self.comments.open = false;
        self.away.forget();
        self.paused = self.should_start_paused();
        self.last_pause = if self.paused && self.reduce_motion {
            Some(PauseCause::ReduceMotion)
        } else if !self.visible {
            Some(PauseCause::WindowHidden)
        } else {
            None
        };
        self.phase = Phase::Showing(ReelStatus::Loading);
    }

    pub fn toggle_pause(&mut self) -> bool {
        if !matches!(
            self.phase,
            Phase::Showing(ReelStatus::Ready { .. } | ReelStatus::Loading)
        ) {
            return false;
        }
        self.away.forget();
        self.paused = !self.paused;
        if self.paused {
            self.last_pause = Some(PauseCause::User);
        } else {
            self.last_pause = None;
            if self.reduce_motion {
                self.played_once_under_reduce_motion = true;
            }
        }
        true
    }

    pub fn pause(&mut self, cause: PauseCause) -> bool {
        if self.paused {
            return false;
        }
        self.paused = true;
        self.last_pause = Some(cause);
        true
    }

    pub fn set_visible(&mut self, visible: bool) -> bool {
        self.visible = visible;
        if visible {
            return self.back();
        }
        self.away.hidden();
        let paused = self.pause(PauseCause::WindowHidden);
        if paused {
            self.away.paused_it();
        }
        paused
    }

    fn back(&mut self) -> bool {
        if !self.visible {
            return false;
        }
        let again = self.away.back()
            && self.paused
            && matches!(
                self.last_pause,
                Some(PauseCause::WindowHidden | PauseCause::Rest)
            );
        if again {
            self.paused = false;
            self.last_pause = None;
        }
        again
    }

    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        self.muted
    }

    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.reduce_motion = reduce;
    }

    pub fn on_frame(&mut self, id: ReelId, time: Duration) {
        if self.current_id() != Some(id) {
            return;
        }
        self.elapsed = time;
        if let Phase::Showing(ReelStatus::Ready { frame_shown }) = &mut self.phase {
            *frame_shown = true;
        } else if matches!(self.phase, Phase::Showing(ReelStatus::Loading)) {
            self.phase = Phase::Showing(ReelStatus::Ready { frame_shown: true });
        }
    }

    pub fn on_player_failed(&mut self, id: ReelId) {
        if self.current_id() != Some(id) {
            return;
        }
        self.paused = true;
        self.phase = Phase::Showing(ReelStatus::Failed {
            code: String::new(),
        });
    }

    pub fn take_play_report(&mut self, id: ReelId) -> Option<PlayStart> {
        if self.current_id() != Some(id) || self.reported_current {
            return None;
        }
        if self.paused || !self.visible || self.feed_paused {
            return None;
        }
        if !matches!(
            self.phase,
            Phase::Showing(ReelStatus::Ready { frame_shown: true })
        ) {
            return None;
        }
        self.reported_current = true;
        Some(PlayStart {
            muted: self.muted,
            start_ms: 0,
            played_ms: 0,
        })
    }

    pub fn on_play_report_result(&mut self, result: Result<(), ReelsError>) {
        if let Err(ReelsError::Paused(until)) = result {
            self.feed_paused = true;
            self.feed_paused_until = until;
        }
    }

    pub fn progress(&self) -> f32 {
        let Some(duration) = self.current().and_then(|r| r.duration) else {
            return 0.0;
        };
        let total = duration.as_secs_f32();
        if total <= 0.0 {
            return 0.0;
        }
        (self.elapsed.as_secs_f32() / total).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_column_leaves_a_peek_above_and_below_and_room_beside() {
        let (wide, tall) = column_room(1000.0, 718.0, 0.0, 1.0);
        assert_eq!(wide, 1000.0 - BESIDE);
        assert_eq!(tall, 718.0 - 2.0 * (PEEK + BETWEEN));
        let (narrower, same) = column_room(1000.0, 718.0, 320.0, 1.0);
        assert_eq!(narrower, wide - 320.0 - BEFORE_COMMENTS);
        assert_eq!(same, tall, "the comments take width alone");
        assert_eq!(
            column_room(100.0, 100.0, 0.0, 1.0),
            (160.0, 200.0),
            "never less"
        );
        assert_eq!(
            column_room(1000.0, 718.0, 320.0, 2.0),
            (narrower, 718.0 - 2.0 * 2.0 * TITLE_REACH),
            "at twice the text the title reaches further down than a peek does"
        );
    }

    #[test]
    fn a_step_slides_the_column_in_from_where_the_peek_was() {
        assert_eq!(slide(Step::Next, 0.0, 600.0), 600.0);
        assert_eq!(slide(Step::Previous, 0.0, 600.0), -600.0);
        assert_eq!(slide(Step::Next, 0.5, 600.0), 300.0);
        assert_eq!(slide(Step::Next, 1.0, 600.0), 0.0);
        assert_eq!(
            slide(Step::Previous, 2.0, 600.0),
            0.0,
            "never past its place"
        );
    }

    fn item(n: u64) -> ReelItem {
        ReelItem {
            id: ReelId(3_900_000_000_000_000_000 + n * 1_000),
            code: format!("code{n}"),
            author: format!("user_{n}"),
            caption: Some(format!("Caption {n}")),
            duration: Some(Duration::from_secs(10)),
            source_size: Some((1080, 1920)),
            has_audio: true,
            has_liked: false,
            like_count: Some(10 + n),
            comment_count: Some(2),
            counts_disabled: false,
        }
    }

    fn loaded_state(count: u64, ended: bool) -> ReelsState {
        let mut s = ReelsState::new(true, false);
        s.on_ffmpeg_checked(Ok(()));
        s.on_entered(Ok(FeedUpdate {
            items: (0..count).map(item).collect(),
            ended,
        }));
        s
    }

    #[test]
    fn items_are_deduplicated_by_id_and_page_triggers_at_two_left() {
        let mut s = loaded_state(4, false);
        assert_eq!(s.items.len(), 4);
        assert!(!s.wants_next_page());
        assert!(s.step(Step::Next));
        assert_eq!(s.remaining(), 2);
        assert!(s.wants_next_page());

        s.on_page(Ok(Some(FeedUpdate {
            items: vec![item(2), item(3), item(4), item(5)],
            ended: true,
        })));
        assert_eq!(s.items.len(), 6);
        assert!(s.ended);
        assert!(!s.wants_next_page());
    }

    #[test]
    fn a_single_notch() {
        let mut w = Wheel::default();
        let t0 = Instant::now();
        assert_eq!(w.on_scroll(WheelDelta::Lines(1.0), t0), Some(Step::Next));
        let t1 = t0 + Duration::from_millis(250);
        assert_eq!(
            w.on_scroll(WheelDelta::Lines(-1.0), t1),
            Some(Step::Previous)
        );
    }

    #[test]
    fn a_burst() {
        let mut w = Wheel::default();
        let t0 = Instant::now();
        let mut moves = Vec::new();
        for i in 0..6u64 {
            if let Some(step) =
                w.on_scroll(WheelDelta::Lines(1.0), t0 + Duration::from_millis(i * 15))
            {
                moves.push(step);
            }
        }
        assert_eq!(moves, vec![Step::Next], "one burst moves exactly one reel");
        let after = t0 + Duration::from_millis(75 + 210);
        assert_eq!(w.on_scroll(WheelDelta::Lines(1.0), after), Some(Step::Next));
    }

    #[test]
    fn a_slow_drift_below_the_threshold() {
        let mut w = Wheel::default();
        let t0 = Instant::now();
        for i in 0..10u64 {
            let at = t0 + Duration::from_millis(i * 250);
            assert_eq!(
                w.on_scroll(
                    WheelDelta::Pixels {
                        delta: 20.0,
                        phase: ScrollPhase::Moved,
                    },
                    at
                ),
                None,
                "slow drift below 50 px per gesture never advances"
            );
        }
    }

    #[test]
    fn a_touchpad_with_inertia() {
        let mut w = Wheel::default();
        let t0 = Instant::now();
        let first = w.on_scroll(
            WheelDelta::Pixels {
                delta: 60.0,
                phase: ScrollPhase::Moved,
            },
            t0,
        );
        assert_eq!(first, Some(Step::Next));
        for i in 1..=30u64 {
            assert_eq!(
                w.on_scroll(
                    WheelDelta::Pixels {
                        delta: 40.0,
                        phase: ScrollPhase::Moved,
                    },
                    t0 + Duration::from_millis(i * 16)
                ),
                None
            );
        }
        let end_at = t0 + Duration::from_millis(500);
        assert_eq!(
            w.on_scroll(
                WheelDelta::Pixels {
                    delta: 0.0,
                    phase: ScrollPhase::Ended,
                },
                end_at
            ),
            None
        );
        assert_eq!(
            w.on_scroll(
                WheelDelta::Pixels {
                    delta: -55.0,
                    phase: ScrollPhase::Moved,
                },
                end_at + Duration::from_millis(20)
            ),
            Some(Step::Previous)
        );
    }

    #[test]
    fn every_key_in_the_table_acts_and_held_keys_do_nothing() {
        assert!(!KEYS.is_empty());
        for &(name, expected) in KEYS {
            assert_eq!(key_action(name, false), Some(expected), "key {name}");
            assert_eq!(key_action(name, true), None, "held key {name} ignored");
        }
        assert_eq!(key_action("x", false), None);
    }

    #[test]
    fn mute_starts_true_and_holds_across_reels() {
        let mut s = loaded_state(3, true);
        assert!(s.muted);
        s.toggle_mute();
        assert!(!s.muted);
        assert!(s.step(Step::Next));
        assert!(!s.muted, "mute holds across reels");
        s.toggle_mute();
        assert!(s.muted);
        assert!(s.step(Step::Previous));
        assert!(s.muted);
    }

    #[test]
    fn a_playing_reel_pauses_on_every_cause_and_never_auto_resumes() {
        let causes = [
            PauseCause::WindowHidden,
            PauseCause::Sleeping,
            PauseCause::ShuttingDown,
            PauseCause::Rest,
            PauseCause::LeaveSection,
            PauseCause::SignOut,
            PauseCause::SwitchAccount,
            PauseCause::Covered,
        ];
        for cause in causes {
            let mut s = loaded_state(2, true);
            let id = s.current_id().unwrap();
            s.on_prepared(id, Ok(()));
            s.on_frame(id, Duration::ZERO);
            assert!(s.is_playing(), "playing before {cause:?}");
            assert!(s.pause(cause));
            assert!(s.paused);
            assert!(!s.is_playing());
        }

        let mut s = loaded_state(2, true);
        let id = s.current_id().unwrap();
        s.on_prepared(id, Ok(()));
        s.on_frame(id, Duration::ZERO);
        assert!(s.set_visible(false));
        assert!(s.paused);
        assert!(s.set_visible(true));
        assert!(!s.paused, "what a hidden window paused plays again");
        assert_eq!(s.last_pause, None);

        let mut s = loaded_state(2, true);
        let id = s.current_id().unwrap();
        s.on_prepared(id, Ok(()));
        s.on_frame(id, Duration::ZERO);
        assert!(s.toggle_pause());
        s.set_visible(false);
        assert!(!s.set_visible(true));
        assert!(s.paused);
        assert_eq!(s.last_pause, Some(PauseCause::User));
    }

    #[test]
    fn play_report_fires_once_per_visit_when_playing_and_visible() {
        let mut s = loaded_state(2, true);
        let id0 = s.current_id().unwrap();
        s.on_prepared(id0, Ok(()));
        assert_eq!(s.take_play_report(id0), None);
        s.set_visible(false);
        s.on_frame(id0, Duration::ZERO);
        assert_eq!(s.take_play_report(id0), None);
        assert!(s.set_visible(true));
        assert_eq!(
            s.take_play_report(id0),
            Some(PlayStart {
                muted: true,
                start_ms: 0,
                played_ms: 0,
            })
        );
        assert_eq!(s.take_play_report(id0), None);
        s.toggle_pause();
        s.toggle_pause();
        assert_eq!(s.take_play_report(id0), None);
        s.toggle_mute();
        assert_eq!(s.take_play_report(id0), None);

        assert!(s.step(Step::Next));
        assert!(s.step(Step::Previous));
        s.on_prepared(id0, Ok(()));
        s.on_frame(id0, Duration::ZERO);
        assert_eq!(
            s.take_play_report(id0),
            Some(PlayStart {
                muted: false,
                start_ms: 0,
                played_ms: 0,
            })
        );
    }

    #[test]
    fn reduce_motion_starts_paused_until_person_plays_once_then_plays_on() {
        let mut s = ReelsState::new(true, true);
        s.on_ffmpeg_checked(Ok(()));
        s.on_entered(Ok(FeedUpdate {
            items: vec![item(0), item(1)],
            ended: true,
        }));
        let id0 = s.current_id().unwrap();
        s.on_prepared(id0, Ok(()));
        s.on_frame(id0, Duration::ZERO);
        assert!(s.paused, "starts paused on frame 0 under reduce motion");
        assert_eq!(
            s.take_play_report(id0),
            None,
            "no report while paused on frame 0"
        );

        assert!(s.toggle_pause());
        assert!(!s.paused);
        assert!(s.take_play_report(id0).is_some());

        assert!(s.step(Step::Next));
        assert!(!s.paused, "play stays on for the rest of the visit");
    }

    #[test]
    fn push_back_mid_visit_keeps_fetched_reel_playing() {
        let mut s = loaded_state(2, false);
        let id0 = s.current_id().unwrap();
        s.on_prepared(id0, Ok(()));
        s.on_frame(id0, Duration::ZERO);
        let until = Epoch::new(1_800_000_000);
        s.on_page(Err(ReelsError::Paused(Some(until))));
        assert_eq!(s.feed_paused_until, Some(until));
        assert!(s.is_playing(), "already-fetched reel continues playing");
        assert!(!s.wants_next_page(), "no more pages asked while paused");
    }

    #[test]
    fn end_screen_and_back_to_first() {
        let mut s = loaded_state(2, true);
        assert!(s.step(Step::Next));
        assert_eq!(s.at, 1);
        assert!(s.step(Step::Next));
        assert_eq!(s.phase, Phase::End);
        assert!(s.back_to_first());
        assert_eq!(s.at, 0);
        assert_eq!(s.phase, Phase::Showing(ReelStatus::Loading));
    }

    #[test]
    fn a_held_key_moves_one_reel_and_likes_once() {
        let mut s = loaded_state(4, true);
        assert_eq!(key_action("j", false), Some(KeyAction::Next));
        assert!(s.step(Step::Next));
        for _ in 0..5 {
            assert_eq!(key_action("j", true), None);
        }
        assert_eq!(s.at, 1, "held j moved exactly one reel");

        assert_eq!(key_action("l", false), Some(KeyAction::ToggleLike));
        let sent = s.press_like();
        assert_eq!(sent, Some((s.current_id().unwrap(), true)));
        for _ in 0..5 {
            assert_eq!(key_action("l", true), None);
        }
        assert!(s.is_liked(s.current_id().unwrap()));
    }

    #[test]
    fn like_coalescing_follows_heart_rules() {
        let mut s = loaded_state(2, true);
        let id = s.current_id().unwrap();

        assert_eq!(s.press_like(), Some((id, true)));
        assert!(s.is_liked(id));
        assert_eq!(s.displayed_like_count(&s.items[0]), Some(11));

        assert_eq!(s.press_like(), None);
        assert!(!s.is_liked(id));
        assert_eq!(s.press_like(), None);
        assert!(s.is_liked(id));
        assert_eq!(
            s.on_liked(id, Ok(Liked { id, liked: true })),
            LikeOutcome::Settled {
                liked: true,
                next: None,
            }
        );

        assert_eq!(s.press_like(), Some((id, false)));
        assert_eq!(s.press_like(), None);
        assert_eq!(
            s.on_liked(id, Ok(Liked { id, liked: false })),
            LikeOutcome::Settled {
                liked: false,
                next: Some(true),
            }
        );
        assert_eq!(
            s.on_liked(id, Ok(Liked { id, liked: false })),
            LikeOutcome::Settled {
                liked: false,
                next: None,
            }
        );
        assert!(!s.is_liked(id));

        assert_eq!(s.press_like(), Some((id, true)));
        assert_eq!(s.press_like(), None);
        assert_eq!(
            s.on_liked(id, Err(ReelsError::Failed("E1".into()))),
            LikeOutcome::Failed
        );
        assert!(!s.is_liked(id));

        let until = Epoch::new(1_800_000_000);
        assert_eq!(s.press_like(), Some((id, true)));
        assert_eq!(
            s.on_liked(id, Err(ReelsError::Paused(Some(until)))),
            LikeOutcome::Paused(Some(until))
        );
        assert!(!s.is_liked(id));
        assert!(!s.can_like());
        assert_eq!(s.press_like(), None);
    }

    #[test]
    fn comments_panel_opens_pages_loads_replies_and_closes_on_step() {
        let mut s = loaded_state(2, true);
        let id = s.current_id().unwrap();
        assert_eq!(s.toggle_comments(), Some(id));
        assert!(s.comments.open);
        assert!(s.comments.loading);

        let first_page: Vec<CommentItem> = (0..10u64)
            .map(|i| CommentItem {
                id: CommentId(100 + i),
                text: format!("c{i}"),
                username: Some(format!("u{i}")),
                author: None,
                picture_from: None,
                is_verified: false,
                created_at: None,
                likes: Some(i),
                replies: if i == 0 { 2 } else { 0 },
                edited: false,
            })
            .collect();
        s.on_comments_loaded(
            id,
            Ok(CommentsPage {
                reel: id,
                count: Some(15),
                disabled: false,
                comments: first_page,
                ended: false,
            }),
        );
        assert!(!s.comments.loading);
        assert_eq!(s.comments.comments.len(), 10);

        assert_eq!(s.request_more_comments(2), None);
        assert_eq!(s.request_more_comments(5), Some((id, 5)));
        assert_eq!(s.request_more_comments(6), None, "one page in flight");

        let cid = CommentId(100);
        assert_eq!(s.toggle_replies(cid), Some((id, cid)));
        s.on_replies_loaded(
            id,
            cid,
            Ok(RepliesPage {
                comment: cid,
                replies: vec![],
                more: true,
            }),
        );
        assert!(s.comments.threads[&cid].expanded);
        assert_eq!(s.toggle_replies(cid), None);
        assert!(!s.comments.threads[&cid].expanded);

        assert!(s.step(Step::Next));
        assert!(!s.comments.open);
    }

    #[test]
    fn compact_count_formats_cleanly() {
        assert_eq!(compact_count(0), "0");
        assert_eq!(compact_count(88), "88");
        assert_eq!(compact_count(1_000), "1K");
        assert_eq!(compact_count(1_240), "1.2K");
        assert_eq!(compact_count(12_500), "12K");
        assert_eq!(compact_count(1_500_000), "1.5M");
    }
}
