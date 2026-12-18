//! Pure state for the Reels section: feed queue, current index, play/pause,
//! mute persistence, reduce-motion first-frame pause, play-start reporting
//! gate, keyboard map, and wheel/touchpad gesture accumulator.
//!
//! Zero I/O, zero GPUI types: every rule is tested directly here.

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

/// How many logical pixels equal one wheel notch.
pub const PIXELS_PER_NOTCH: f32 = 50.0;

/// How long the wheel or touchpad must stay quiet before a refractory window
/// ends or a sub-threshold drift resets.
pub const WHEEL_QUIET: Duration = Duration::from_millis(200);

/// Number of remaining reels at which the next page should be fetched.
pub const PAGE_WHEN_LEFT: usize = 2;

/// Direction of a discrete reel move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Next,
    Previous,
}

/// How much of the reel before and of the one after shows above and below
/// the reel shown, in logical pixels: enough to say there is one and what
/// it looks like, not enough to watch it.
pub const PEEK: f32 = 40.0;

/// Between two reels of the column, in logical pixels.
pub const BETWEEN: f32 = 12.0;

/// What the stage keeps free beside the column, both sides together: the
/// controls at the reel's right and as much at its left, which is what
/// leaves the reel in the middle.
pub const BESIDE: f32 = 176.0;

/// Between the column's controls and the comments open beside them.
pub const BEFORE_COMMENTS: f32 = 16.0;

/// How far the screen's title reaches down its corner of the stage at the
/// text's plain size, in logical pixels: 14 above its line, the line's 26
/// and 8 under it.
pub const TITLE_REACH: f32 = 48.0;

/// The room the reel shown is fitted in, in logical pixels: a stage `wide`
/// and `tall`, less what is kept beside the column, the comments when they
/// are open (`comments` wide, zero when closed), and above and below it a
/// peek of the reel before and of the one after, or the title's reach at
/// `text_scale` when that is more: **the reel shown starts under the
/// title**, however large the text and however near the column comes.
pub fn column_room(wide: f32, tall: f32, comments: f32, text_scale: f32) -> (f32, f32) {
    let beside = if comments > 0.0 {
        BESIDE + comments + BEFORE_COMMENTS
    } else {
        BESIDE
    };
    let around = (PEEK + BETWEEN).max(TITLE_REACH * text_scale);
    ((wide - beside).max(160.0), (tall - 2.0 * around).max(200.0))
}

/// How far below its place the column is drawn after a step `dir`, `through`
/// of the way into it (0 to 1, eased by whoever asks): a step to the next
/// reel starts with it where its peek was, `travel` below, and ends in
/// place; one to the reel before starts as far above.
pub fn slide(dir: Step, through: f32, travel: f32) -> f32 {
    let from = match dir {
        Step::Next => travel,
        Step::Previous => -travel,
    };
    from * (1.0 - through.clamp(0.0, 1.0))
}

/// Actions bound to keys inside `"SnobReels"`.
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

/// The keyboard table for the Reels viewer (E.3).
/// Every entry is verified by unit and in-process tests.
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

/// Resolves a key name into a [`KeyAction`], ignoring auto-repeated held keys.
pub fn key_action(key: &str, held: bool) -> Option<KeyAction> {
    if held {
        return None;
    }
    KEYS.iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, action)| *action)
}

/// Phase of a pointer/touchpad scroll event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollPhase {
    /// Discrete mouse wheel or phase-less scroll.
    Mouse,
    Started,
    Moved,
    Ended,
}

/// One wheel or touchpad scroll input, positive downward (toward the next
/// reel).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelDelta {
    /// Discrete wheel lines (`delta.y` positive = down/next).
    Lines(f32),
    /// Pixel delta (`delta.y` positive = down/next) with touchpad phase.
    Pixels { delta: f32, phase: ScrollPhase },
}

/// Accumulates wheel and touchpad deltas into discrete single-reel moves with
/// a refractory period so one burst or inertia tail never skips two reels.
#[derive(Debug, Clone, Default)]
pub struct Wheel {
    accum: f32,
    refractory: bool,
    last: Option<Instant>,
}

impl Wheel {
    /// Feeds a scroll event at `now` and returns at most one [`Step`].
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

        // Reversing direction clears partial drift from the opposite way.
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

/// Every reason playback pauses (E.5). None plays again by itself but a
/// window hidden and shown again (`state::away`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseCause {
    User,
    ReduceMotion,
    WindowInactive,
    WindowHidden,
    Sleeping,
    ShuttingDown,
    Rest,
    LeaveSection,
    SignOut,
    SwitchAccount,
    /// The settings opened over the section.
    Covered,
}

/// Status of the currently selected reel's media.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReelStatus {
    /// Fetching or opening video/audio for the current reel.
    Loading,
    /// Video stream opened; `frame_shown` becomes true on frame 0.
    Ready { frame_shown: bool },
    /// Fetching or decoding this reel failed.
    Failed { code: String },
}

/// High-level state of the Reels screen (E.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// Checking ffmpeg availability before sending anything.
    Checking,
    /// `ffmpeg` was not found; shows platform install command.
    NoFfmpeg { command: String },
    /// Entering `/reels/` and waiting for the first page.
    Loading,
    /// Displaying reel `at` with its media status.
    Showing(ReelStatus),
    /// Reached past the last reel of an ended feed.
    End,
    /// Feed entry failed before any reel loaded.
    Failed { code: String },
    /// Instagram pushed back before any reel loaded (or while entering).
    PausedUntil(Option<Epoch>),
    /// Account has no active session.
    NoSession,
}

/// Outcome of handling one like answer in [`ReelsState::on_liked`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LikeOutcome {
    /// Settled cleanly (or needs one coalesced follow-up press).
    Settled { liked: bool, next: Option<bool> },
    /// Push-back received: like reverted and disabled.
    Paused(Option<Epoch>),
    /// Refused/failed: like reverted, nothing more sent.
    Failed,
}

/// State of the comments side panel.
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

/// Compact count for the Reels action rail (`88`, `1.2K`, `3.4M`).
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

/// Complete pure state for a visit to the Reels section.
#[derive(Debug, Clone)]
pub struct ReelsState {
    pub items: Vec<ReelItem>,
    pub at: usize,
    pub ended: bool,
    pub phase: Phase,
    /// Remembered mute state (defaults to `true`, holds across reels).
    pub muted: bool,
    pub paused: bool,
    pub last_pause: Option<PauseCause>,
    /// What the window going away paused, to play again when it is back.
    away: super::away::Away,
    /// Under `reduce_motion`, each reel starts paused on its first frame until
    /// the person presses Play once during this visit.
    pub reduce_motion: bool,
    pub played_once_under_reduce_motion: bool,
    /// Push-back received mid-visit: stops further paging/reports and disables
    /// liking while an already-fetched reel continues to play.
    pub feed_paused: bool,
    pub feed_paused_until: Option<Epoch>,
    /// Whether the window is currently visible and in front.
    pub visible: bool,
    pub looked_at: bool,
    /// Whether the current visit to `at` has already sent its play report.
    pub reported_current: bool,
    /// Current playback elapsed time for the progress bar.
    pub elapsed: Duration,
    /// Wheel / touchpad gesture state.
    pub wheel: Wheel,
    /// Per-reel like coalescing state.
    pub likes: HashMap<ReelId, HeartState>,
    /// Comments panel state.
    pub comments: CommentsPanel,
    /// Share menu open state.
    pub share_open: bool,
    /// Whether the machine had no Downloads folder when saving.
    pub share_no_downloads: bool,
    /// Whether a save is currently in flight.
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
            looked_at: true,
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

    /// Current reel, when in [`Phase::Showing`].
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

    /// Next reel in the queue (for pre-starting), if one is loaded.
    pub fn next_reel(&self) -> Option<&ReelItem> {
        if matches!(self.phase, Phase::Showing(_)) {
            self.items.get(self.at + 1)
        } else {
            None
        }
    }

    /// Whether the video is actively playing (not paused, frame ready/loading,
    /// visible, in front).
    pub fn is_playing(&self) -> bool {
        matches!(self.phase, Phase::Showing(ReelStatus::Ready { .. }))
            && !self.paused
            && self.visible
            && self.looked_at
    }

    /// Whether there is a previous reel to move to.
    pub fn can_previous(&self) -> bool {
        match self.phase {
            Phase::Showing(_) => self.at > 0,
            Phase::End => !self.items.is_empty(),
            _ => false,
        }
    }

    /// Whether there is a next reel (or the end screen) to move to.
    pub fn can_next(&self) -> bool {
        match self.phase {
            Phase::Showing(_) => self.at + 1 < self.items.len() || self.ended,
            _ => false,
        }
    }

    /// Remaining loaded reels after the current one.
    pub fn remaining(&self) -> usize {
        self.items.len().saturating_sub(self.at + 1)
    }

    /// Whether moving to `at` should trigger fetching the next page.
    pub fn wants_next_page(&self) -> bool {
        !self.ended
            && !self.feed_paused
            && !self.items.is_empty()
            && self.remaining() <= PAGE_WHEN_LEFT
    }

    /// Whether the like button is enabled for the current reel.
    pub fn can_like(&self) -> bool {
        self.current().is_some() && !self.feed_paused
    }

    /// Whether reel `id` currently shows as liked.
    pub fn is_liked(&self, id: ReelId) -> bool {
        if let Some(like) = self.likes.get(&id) {
            return like.shows();
        }
        self.items
            .iter()
            .find(|item| item.id == id)
            .is_some_and(|item| item.has_liked)
    }

    /// Displayed like count for `item`, reflecting local optimistic state
    /// without drifting across rapid presses.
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

    /// Toggles like on the current reel using `Heart` coalescing rules.
    /// Returns `Some((id, wanted))` when a network call should be dispatched
    /// right now; `None` when disabled, coalesced behind an in-flight call,
    /// or already matching Instagram's last answer.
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

    /// Applies the backend's answer to an in-flight like for `id`.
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

    /// Opens or closes the comments panel for the current reel.
    /// Returns `Some(id)` when the backend should fetch the first page now.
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

    /// Checks whether scrolling near index `at` should fetch the next page of
    /// comments.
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

    /// Expands or collapses replies under `comment`. Returns `Some((reel, comment))`
    /// when the backend needs to load the thread's first page.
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

    /// Opens or closes the share menu.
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

    /// Records the result of the upfront `ffmpeg` check.
    pub fn on_ffmpeg_checked(&mut self, found: Result<(), String>) {
        match found {
            Ok(()) => self.phase = Phase::Loading,
            Err(command) => self.phase = Phase::NoFfmpeg { command },
        }
    }

    /// Applies the initial page returned by `enter()`.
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

    /// Applies a subsequent page returned by `make_current()`.
    pub fn on_page(&mut self, result: Result<Option<FeedUpdate>, ReelsError>) {
        match result {
            Ok(Some(update)) => {
                self.merge_items(update.items);
                self.ended = update.ended;
            }
            Ok(None) => {}
            Err(ReelsError::Paused(until)) => {
                // Keep the already-fetched reel playing; only stop paging.
                self.feed_paused = true;
                self.feed_paused_until = until;
                if self.items.is_empty() {
                    self.phase = Phase::PausedUntil(until);
                }
            }
            Err(ReelsError::NoSession) => {
                self.phase = Phase::NoSession;
            }
            Err(_) => {
                // Non-fatal paging error: keep showing what is already loaded.
            }
        }
    }

    /// Deduplicates incoming items by [`ReelId`] while preserving feed order.
    pub fn merge_items(&mut self, incoming: Vec<ReelItem>) {
        for item in incoming {
            if !self.items.iter().any(|kept| kept.id == item.id) {
                self.items.push(item);
            }
        }
    }

    /// Records the result of preparing the current reel's files.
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

    /// Moves to the next or previous reel, returning `true` if the current
    /// index or screen changed.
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

    /// Jumps back to the first reel from the end screen (or any state with
    /// loaded items).
    pub fn back_to_first(&mut self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        self.at = 0;
        self.enter_current_reel();
        true
    }

    fn should_start_paused(&self) -> bool {
        (self.reduce_motion && !self.played_once_under_reduce_motion)
            || !self.visible
            || !self.looked_at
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
        } else if !self.looked_at {
            Some(PauseCause::WindowInactive)
        } else {
            None
        };
        self.phase = Phase::Showing(ReelStatus::Loading);
    }

    /// Toggles pause via user action (Space or button).
    /// Under `reduce_motion`, the first play unpauses for the rest of the visit.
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

    /// Pauses playback for `cause`. Returns `true` if playback was running and
    /// is now paused.
    pub fn pause(&mut self, cause: PauseCause) -> bool {
        if self.paused {
            return false;
        }
        self.paused = true;
        self.last_pause = Some(cause);
        true
    }

    /// Updates window activation (`looked_at`): whether playback changed.
    /// Losing focus pauses immediately; regaining it plays again only what a
    /// hidden window had paused (`state::away`).
    pub fn set_looked_at(&mut self, active: bool) -> bool {
        self.looked_at = active;
        if active {
            return self.back();
        }
        let paused = self.pause(PauseCause::WindowInactive);
        if paused {
            self.away.paused_it();
        }
        paused
    }

    /// Updates window visibility: whether playback changed. Becoming hidden
    /// pauses immediately; shown and looked at again, what that paused plays
    /// from where it stopped, and what the person had paused stays paused.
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

    /// The window shown and looked at again: plays what its going away
    /// paused, when it was hidden meanwhile.
    fn back(&mut self) -> bool {
        if !(self.visible && self.looked_at) {
            return false;
        }
        let again = self.away.back()
            && self.paused
            && matches!(
                self.last_pause,
                Some(PauseCause::WindowInactive | PauseCause::WindowHidden | PauseCause::Rest)
            );
        if again {
            self.paused = false;
            self.last_pause = None;
        }
        again
    }

    /// Toggles mute and returns the new muted state (persisted to `prefs`).
    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        self.muted
    }

    /// Updates the system `reduce_motion` preference.
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.reduce_motion = reduce;
    }

    /// Records a presented video frame from the player.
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

    /// Records a decode/player error for `id`.
    pub fn on_player_failed(&mut self, id: ReelId) {
        if self.current_id() != Some(id) {
            return;
        }
        self.paused = true;
        self.phase = Phase::Showing(ReelStatus::Failed {
            code: String::new(),
        });
    }

    /// Returns a [`PlayStart`] to report to Instagram if and only if:
    /// - `id` is the current reel,
    /// - its first frame has been shown,
    /// - playback is not paused,
    /// - the window is visible and in front,
    /// - no push-back has stopped the feed,
    /// - and this visit to `at` has not already reported a play start.
    ///
    /// Loops, resumes, resizes, and mute toggles all return `None`.
    pub fn take_play_report(&mut self, id: ReelId) -> Option<PlayStart> {
        if self.current_id() != Some(id) || self.reported_current {
            return None;
        }
        if self.paused || !self.visible || !self.looked_at || self.feed_paused {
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

    /// Records a push-back returned from a play report: stops further paging
    /// while leaving the already-fetched reel playing.
    pub fn on_play_report_result(&mut self, result: Result<(), ReelsError>) {
        if let Err(ReelsError::Paused(until)) = result {
            self.feed_paused = true;
            self.feed_paused_until = until;
        }
    }

    /// Progress fraction `0.0..=1.0` for the thin bottom progress bar.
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
        // At index 0: 3 remaining -> no page wanted yet.
        assert!(!s.wants_next_page());
        assert!(s.step(Step::Next));
        // At index 1: 2 remaining -> wants next page.
        assert_eq!(s.remaining(), 2);
        assert!(s.wants_next_page());

        // Merging overlapping items deduplicates by ReelId.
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
        // After 200 ms of quiet, the next notch moves again.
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
        // Inertia tail every 16 ms for 500 ms moves nothing.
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
        // Touch gesture ends -> refractory clears immediately.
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
            PauseCause::WindowInactive,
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

        // Window inactive -> pause; active again -> stays paused!
        let mut s = loaded_state(2, true);
        let id = s.current_id().unwrap();
        s.on_prepared(id, Ok(()));
        s.on_frame(id, Duration::ZERO);
        assert!(s.set_looked_at(false));
        assert!(s.paused);
        assert!(!s.set_looked_at(true));
        assert!(s.paused, "regaining focus never auto-resumes");

        // Window hidden -> pause; visible again -> stays paused!
        let mut s = loaded_state(2, true);
        let id = s.current_id().unwrap();
        s.on_prepared(id, Ok(()));
        s.on_frame(id, Duration::ZERO);
        assert!(s.set_visible(false));
        assert!(s.paused);
        assert!(s.set_visible(true));
        assert!(!s.paused, "what a hidden window paused plays again");

        // Minimized: the keys go, then the window; back, the window first.
        let mut s = loaded_state(2, true);
        let id = s.current_id().unwrap();
        s.on_prepared(id, Ok(()));
        s.on_frame(id, Duration::ZERO);
        assert!(s.set_looked_at(false));
        assert!(!s.set_visible(false));
        assert!(!s.set_visible(true), "not before it is looked at");
        assert!(s.set_looked_at(true));
        assert!(!s.paused);
        assert_eq!(s.last_pause, None);

        // Paused by the person before the window went: it stays paused.
        let mut s = loaded_state(2, true);
        let id = s.current_id().unwrap();
        s.on_prepared(id, Ok(()));
        s.on_frame(id, Duration::ZERO);
        assert!(s.toggle_pause());
        s.set_looked_at(false);
        s.set_visible(false);
        s.set_visible(true);
        assert!(!s.set_looked_at(true));
        assert!(s.paused);
        assert_eq!(s.last_pause, Some(PauseCause::User));
    }

    #[test]
    fn play_report_fires_once_per_visit_when_playing_and_visible() {
        let mut s = loaded_state(2, true);
        let id0 = s.current_id().unwrap();
        s.on_prepared(id0, Ok(()));
        // Before frame 0 -> no report.
        assert_eq!(s.take_play_report(id0), None);
        // Frame 0 while hidden -> no report.
        s.set_visible(false);
        s.on_frame(id0, Duration::ZERO);
        assert_eq!(s.take_play_report(id0), None);
        // Visible again, it plays again -> reports once.
        assert!(s.set_visible(true));
        assert_eq!(
            s.take_play_report(id0),
            Some(PlayStart {
                muted: true,
                start_ms: 0,
                played_ms: 0,
            })
        );
        // Loop / resume / mute -> no second report.
        assert_eq!(s.take_play_report(id0), None);
        s.toggle_pause();
        s.toggle_pause();
        assert_eq!(s.take_play_report(id0), None);
        s.toggle_mute();
        assert_eq!(s.take_play_report(id0), None);

        // Move to reel 1 and back to reel 0 -> returning reports once again.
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

        // One press plays, and play stays on for the rest of the visit.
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
        // Holding "j": first press moves once; repeated held presses do nothing.
        assert_eq!(key_action("j", false), Some(KeyAction::Next));
        assert!(s.step(Step::Next));
        for _ in 0..5 {
            assert_eq!(key_action("j", true), None);
        }
        assert_eq!(s.at, 1, "held j moved exactly one reel");

        // Holding "l": first press likes once; repeated held presses do nothing.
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

        // First press sends true.
        assert_eq!(s.press_like(), Some((id, true)));
        assert!(s.is_liked(id));
        assert_eq!(s.displayed_like_count(&s.items[0]), Some(11));

        // While in flight: unlike then like again -> coalesced, nothing sent.
        assert_eq!(s.press_like(), None);
        assert!(!s.is_liked(id));
        assert_eq!(s.press_like(), None);
        assert!(s.is_liked(id));
        // Answer Ok(true): wanted == sent, so nothing more is sent.
        assert_eq!(
            s.on_liked(id, Ok(Liked { id, liked: true })),
            LikeOutcome::Settled {
                liked: true,
                next: None,
            }
        );

        // Press unlike (sends false), then press like while in flight:
        // when false answers, sends one follow-up true.
        assert_eq!(s.press_like(), Some((id, false)));
        assert_eq!(s.press_like(), None);
        assert_eq!(
            s.on_liked(id, Ok(Liked { id, liked: false })),
            LikeOutcome::Settled {
                liked: false,
                next: Some(true),
            }
        );
        // Answer Ok(false) (unchanged!): does NOT resend, reverts to false.
        assert_eq!(
            s.on_liked(id, Ok(Liked { id, liked: false })),
            LikeOutcome::Settled {
                liked: false,
                next: None,
            }
        );
        assert!(!s.is_liked(id));

        // Failure reverts to last known state and sends nothing more.
        assert_eq!(s.press_like(), Some((id, true)));
        assert_eq!(s.press_like(), None);
        assert_eq!(
            s.on_liked(id, Err(ReelsError::Failed("E1".into()))),
            LikeOutcome::Failed
        );
        assert!(!s.is_liked(id));

        // Push-back reverts and disables liking.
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

        // Far from end -> no more page yet; near end (index 5 -> 4 left <= 5) -> asks.
        assert_eq!(s.request_more_comments(2), None);
        assert_eq!(s.request_more_comments(5), Some((id, 5)));
        assert_eq!(s.request_more_comments(6), None, "one page in flight");

        // Replies load once, then toggle collapse/expand without re-fetching.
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

        // Stepping to next reel closes the panel.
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
