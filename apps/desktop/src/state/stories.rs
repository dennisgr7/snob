//! Pure state of the story viewer: the cards of its carousel (an account's
//! stories, or each highlight of its tray) and the item each is at, what is
//! read and when the next read is due, the item's time, pause, hold, sound
//! and going on by itself, the keyboard map, where each card of the carousel
//! is drawn, how old a story is, and the blur of a card beside the one
//! shown.
//!
//! Zero I/O, zero GPUI types: every rule is tested directly here.
//! **Nothing here marks a story as seen**: [`StoriesState::to_say`] only
//! says when one is on screen for the person. Nothing reads ahead: a
//! highlight is read when it is the one shown, with those its answer brings
//! (`snob_engine::actions::viewer`), one read at a time and never again
//! after one that failed until the person asks.

use std::time::{Duration, Instant};

use snob_core::Epoch;

use crate::backend::stories::{Opened, Shown, StoriesError, StoryId, StoryItem};
use crate::state::reels::{Step, Wheel};

/// How long a photo is shown before the viewer goes on. Chosen, not
/// measured: Instagram's own viewer shows one for about as long
/// (docs/instagram.md, "Open questions").
pub const PHOTO_LASTS: Duration = Duration::from_secs(5);

/// How far back a video's time must jump to be its playing again from the
/// start, and not a frame out of order.
const LOOPED_BY: Duration = Duration::from_millis(500);

/// How far past its last frame a video's time is taken to have run. Its
/// frames come some 33 ms apart, and a segment that moved only with them
/// would step; a video that gives none for longer (it reads, or it lags)
/// holds its segment where it is.
const PAST_A_FRAME: Duration = Duration::from_millis(100);

/// Actions bound to keys inside `"SnobStories"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    NextStory,
    PreviousStory,
    NextCard,
    PreviousCard,
    TogglePause,
    ToggleMute,
    ToggleAdvance,
    OpenMenu,
    ToggleLike,
}

/// The keyboard table of the story viewer. Escape closes it, as it closes
/// everything open over a page (`Shell::dismiss`).
pub const KEYS: &[(&str, KeyAction)] = &[
    ("right", KeyAction::NextStory),
    ("left", KeyAction::PreviousStory),
    ("down", KeyAction::NextCard),
    ("j", KeyAction::NextCard),
    ("up", KeyAction::PreviousCard),
    ("k", KeyAction::PreviousCard),
    ("space", KeyAction::TogglePause),
    ("m", KeyAction::ToggleMute),
    ("a", KeyAction::ToggleAdvance),
    ("s", KeyAction::OpenMenu),
    ("l", KeyAction::ToggleLike),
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

/// Whether a card's items were read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read {
    No,
    Reading,
    Yes,
    /// The read failed, and is not asked again until the person does.
    Failed(StoriesError),
}

/// One card of the carousel: an account's stories, or one highlight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The reel's id, as the tray names it.
    pub id: String,
    /// A highlight's title: empty for an account's stories.
    pub title: String,
    /// When its newest item was posted, once read.
    pub latest_at: Option<Epoch>,
    pub items: Vec<StoryItem>,
    /// The item it is at.
    pub at: usize,
    pub read: Read,
}

impl Card {
    /// A card nothing was read of yet.
    pub fn unread(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            latest_at: None,
            items: Vec::new(),
            at: 0,
            read: Read::No,
        }
    }

    pub fn item(&self) -> Option<&StoryItem> {
        self.items.get(self.at)
    }
}

/// What the viewer shows in place of the card shown, or that it shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    /// The card shown is being read.
    Loading,
    Showing,
    /// Nothing is up, or the highlight holds nothing.
    Empty,
    /// The card shown could not be read.
    Failed,
    /// Instagram pushed back before the card was read.
    PausedUntil(Option<Epoch>),
    NoSession,
}

/// What is shown of the item the viewer is at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Media {
    /// Being fetched or opened.
    Loading,
    Photo,
    /// `frame_shown` becomes true on its first frame.
    Video {
        frame_shown: bool,
    },
    /// A video with no `ffmpeg` to play it: its cover, and the command
    /// that installs `ffmpeg`.
    Cover {
        command: String,
    },
    Failed,
}

/// What a step did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    Nowhere,
    /// To another item of the same card.
    Story,
    /// To another card.
    Card(Step),
    /// Back to the start of the first item, which has none before it.
    Restarted,
    /// Past the last item of the last card: the viewer closes.
    Close,
}

#[derive(Debug, Clone)]
pub struct StoriesState {
    pub phase: Phase,
    pub cards: Vec<Card>,
    /// The card shown.
    pub at: usize,
    pub media: Media,
    /// Paused by the person, or by what took the window away: it plays
    /// again by itself only when a hidden window is back (`state::away`).
    pub paused: bool,
    /// Held under the pointer: the item waits and its controls are hidden.
    pub held: bool,
    pub menu_open: bool,
    pub muted: bool,
    /// Whether the viewer goes on to the next item by itself. Off, a video
    /// plays again at its end and a photo stays.
    pub advance: bool,
    pub reduce_motion: bool,
    pub looked_at: bool,
    pub visible: bool,
    /// What the window going away paused, to play again when it is back.
    away: super::away::Away,
    /// A copy of the item shown is being kept.
    pub saving: bool,
    /// A download of more than one item is going.
    pub saving_all: bool,
    /// The machine reported no Downloads folder: the menu offers to choose.
    pub no_downloads: bool,
    pub wheel: Wheel,
    /// How long the item shown has run, the time it runs now left out: a
    /// photo's time, and nothing a video is asked.
    banked: Duration,
    running_since: Option<Instant>,
    /// Where the video shown is, and when its frame there was shown.
    video_at: Duration,
    video_seen: Option<Instant>,
    /// The item shown whose showing was said ([`Self::to_say`]).
    said: Option<StoryId>,
}

impl StoriesState {
    /// A viewer of `cards`, opened on the one `at`. Under "reduce motion" it
    /// waits for the first Play.
    pub fn new(
        cards: Vec<Card>,
        at: usize,
        muted: bool,
        advance: bool,
        reduce_motion: bool,
    ) -> Self {
        let at = at.min(cards.len().saturating_sub(1));
        Self {
            phase: Phase::Loading,
            cards,
            at,
            media: Media::Loading,
            paused: reduce_motion,
            held: false,
            menu_open: false,
            muted,
            advance,
            reduce_motion,
            looked_at: true,
            visible: true,
            away: super::away::Away::default(),
            saving: false,
            saving_all: false,
            no_downloads: false,
            wheel: Wheel::default(),
            banked: Duration::ZERO,
            running_since: None,
            video_at: Duration::ZERO,
            video_seen: None,
            said: None,
        }
    }

    pub fn card(&self) -> Option<&Card> {
        self.cards.get(self.at)
    }

    pub fn item(&self) -> Option<&StoryItem> {
        self.card().and_then(Card::item)
    }

    pub fn item_id(&self) -> Option<StoryId> {
        self.item().map(|item| item.id)
    }

    /// The card to read now: the one shown, when nothing was read of it.
    /// **None while a read is in flight, and none after one that failed**.
    pub fn wants_read(&self) -> Option<String> {
        let reading = self.cards.iter().any(|card| card.read == Read::Reading);
        let card = self.card()?;
        (!reading && card.read == Read::No).then(|| card.id.clone())
    }

    /// The read of the card `id` was asked for.
    pub fn reading(&mut self, id: &str) {
        if let Some(card) = self.cards.iter_mut().find(|card| card.id == id) {
            card.read = Read::Reading;
        }
        self.settle();
    }

    /// The read asked for `asked` answered. A card its answer leaves out
    /// holds nothing; those it brings beside it are read with it.
    pub fn on_read(&mut self, asked: &str, result: Result<Opened, StoriesError>) {
        match result {
            Ok(opened) => {
                for reel in opened.reels {
                    let Some(card) = self.cards.iter_mut().find(|card| card.id == reel.id) else {
                        continue;
                    };
                    // A card being shown keeps the item it is at, by its id.
                    let was = card.item().map(|item| item.id);
                    if !reel.title.is_empty() {
                        card.title = reel.title;
                    }
                    card.latest_at = reel.latest_at;
                    card.items = reel.items;
                    card.at = was
                        .and_then(|was| card.items.iter().position(|item| item.id == was))
                        .unwrap_or(0);
                    card.read = Read::Yes;
                }
                if let Some(card) = self.cards.iter_mut().find(|card| card.id == asked)
                    && card.read != Read::Yes
                {
                    card.items.clear();
                    card.at = 0;
                    card.read = Read::Yes;
                }
            }
            Err(error) => {
                if let Some(card) = self.cards.iter_mut().find(|card| card.id == asked) {
                    card.read = Read::Failed(error);
                }
            }
        }
        self.settle();
    }

    /// The person asked for the card shown again after its read failed.
    pub fn retry(&mut self) -> bool {
        let Some(card) = self.cards.get_mut(self.at) else {
            return false;
        };
        if !matches!(card.read, Read::Failed(_)) {
            return false;
        }
        card.read = Read::No;
        self.settle();
        true
    }

    /// What the viewer shows, from what is read of the card shown.
    fn settle(&mut self) {
        let phase = match self.card().map(|card| (&card.read, card.items.is_empty())) {
            None => Phase::Empty,
            Some((Read::No | Read::Reading, _)) => Phase::Loading,
            Some((Read::Failed(StoriesError::Paused(until)), _)) => Phase::PausedUntil(*until),
            Some((Read::Failed(StoriesError::NoSession), _)) => Phase::NoSession,
            Some((Read::Failed(_), _)) => Phase::Failed,
            Some((Read::Yes, true)) => Phase::Empty,
            Some((Read::Yes, false)) => Phase::Showing,
        };
        if phase != self.phase {
            self.phase = phase;
            self.turn();
        }
    }

    /// Another item is the one shown: its time starts over.
    fn turn(&mut self) {
        self.media = Media::Loading;
        self.banked = Duration::ZERO;
        self.running_since = None;
        self.video_at = Duration::ZERO;
        self.video_seen = None;
        self.said = None;
    }

    pub fn can_previous_card(&self) -> bool {
        self.at > 0
    }

    pub fn can_next_card(&self) -> bool {
        self.at + 1 < self.cards.len()
    }

    /// One item on or back. Past a card's last item it goes to the card
    /// after, and past the last card's the viewer closes; before a card's
    /// first item it goes to the card before, and the very first item
    /// starts over.
    pub fn step_story(&mut self, dir: Step) -> Moved {
        let Some(card) = self.cards.get_mut(self.at) else {
            return Moved::Nowhere;
        };
        match dir {
            Step::Next if card.at + 1 < card.items.len() => {
                card.at += 1;
                self.turn();
                Moved::Story
            }
            Step::Previous if card.at > 0 && !card.items.is_empty() => {
                card.at -= 1;
                self.turn();
                Moved::Story
            }
            Step::Next if self.at + 1 < self.cards.len() => self.step_card(Step::Next),
            Step::Next => Moved::Close,
            Step::Previous if self.at > 0 => self.step_card(Step::Previous),
            Step::Previous if self.phase == Phase::Showing => {
                self.turn();
                Moved::Restarted
            }
            Step::Previous => Moved::Nowhere,
        }
    }

    /// One card on or back, to the item it was left at: its first when it
    /// was played to its end.
    pub fn step_card(&mut self, dir: Step) -> Moved {
        let to = match dir {
            Step::Next if self.can_next_card() => self.at + 1,
            Step::Previous if self.can_previous_card() => self.at - 1,
            _ => return Moved::Nowhere,
        };
        self.go_to(to);
        Moved::Card(dir)
    }

    /// To the card `to`, by a press on it: which way it went.
    pub fn go_to_card(&mut self, to: usize) -> Moved {
        if to >= self.cards.len() || to == self.at {
            return Moved::Nowhere;
        }
        let dir = if to > self.at {
            Step::Next
        } else {
            Step::Previous
        };
        self.go_to(to);
        Moved::Card(dir)
    }

    fn go_to(&mut self, to: usize) {
        // The card left starts over when it comes back, once at its end.
        if let Some(left) = self.cards.get_mut(self.at)
            && left.at + 1 >= left.items.len()
        {
            left.at = 0;
        }
        self.at = to;
        self.menu_open = false;
        self.turn();
        self.settle();
    }

    /// What the backend answered for the item `id`, once its picture is
    /// ready to draw: nothing of an item no longer shown.
    pub fn on_prepared(&mut self, id: StoryId, result: Result<Shown, StoriesError>) {
        if self.item_id() != Some(id) || self.phase != Phase::Showing {
            return;
        }
        self.media = match result {
            Ok(Shown::Photo(_)) => Media::Photo,
            Ok(Shown::Video { .. }) => Media::Video { frame_shown: false },
            Ok(Shown::Cover { command, .. }) => Media::Cover { command },
            Err(_) => Media::Failed,
        };
    }

    /// The item shown is asked for again after it failed.
    pub fn retry_item(&mut self) -> bool {
        if self.media != Media::Failed {
            return false;
        }
        self.turn();
        true
    }

    /// A frame of the video `id` at `time`, shown at `now`: whether it
    /// played again from its start since the frame before.
    pub fn on_frame(&mut self, id: StoryId, time: Duration, now: Instant) -> bool {
        if self.item_id() != Some(id) {
            return false;
        }
        if let Media::Video { frame_shown } = &mut self.media {
            *frame_shown = true;
        } else {
            return false;
        }
        let looped = time + LOOPED_BY < self.video_at;
        self.video_at = time;
        self.video_seen = Some(now);
        looped
    }

    pub fn on_player_failed(&mut self, id: StoryId) {
        if self.item_id() == Some(id) {
            self.media = Media::Failed;
        }
    }

    /// Whether the item shown is there to look at.
    pub fn is_ready(&self) -> bool {
        self.phase == Phase::Showing
            && matches!(
                self.media,
                Media::Photo | Media::Cover { .. } | Media::Video { frame_shown: true }
            )
    }

    /// The item shown, the first time in this showing that the person can
    /// see it: there to look at (a photo, a video's first frame, a cover),
    /// the window shown and active. With it, for a video that plays, its
    /// sound's state. A step away and back is a showing of its own; one
    /// prefetched, or skipped before its picture came, never is.
    pub fn to_say(&mut self) -> Option<(StoryId, Option<bool>)> {
        let id = self.item_id()?;
        if self.said == Some(id) || !(self.is_ready() && self.looked_at && self.visible) {
            return None;
        }
        self.said = Some(id);
        let played = matches!(self.media, Media::Video { .. }).then_some(self.muted);
        Some((id, played))
    }

    /// Whether the item's time runs.
    pub fn is_running(&self) -> bool {
        self.is_ready()
            && !self.paused
            && !self.held
            && !self.menu_open
            && self.looked_at
            && self.visible
    }

    /// Whether the player is to wait: everything that stops the time stops
    /// a video too.
    pub fn player_paused(&self) -> bool {
        self.paused || self.held || self.menu_open || !self.looked_at || !self.visible
    }

    /// Starts or stops the item's time as [`Self::is_running`] says, at
    /// `now`: called after anything that may have changed it.
    pub fn sync(&mut self, now: Instant) {
        match (self.is_running(), self.running_since) {
            (true, None) => self.running_since = Some(now),
            (false, Some(since)) => {
                self.banked += now.saturating_duration_since(since);
                self.running_since = None;
            }
            _ => {}
        }
    }

    /// How long the item shown has played.
    pub fn elapsed(&self, now: Instant) -> Duration {
        match self.media {
            // Between two frames it runs on from the later of its last
            // frame and its starting again, never from a frame it waited at.
            Media::Video { .. } => {
                let past = match self.video_seen.max(self.running_since) {
                    Some(from) if self.is_running() => {
                        now.saturating_duration_since(from).min(PAST_A_FRAME)
                    }
                    _ => Duration::ZERO,
                };
                self.video_at + past
            }
            _ => {
                self.banked
                    + self
                        .running_since
                        .map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
            }
        }
    }

    /// How long the item shown lasts, when that is known.
    pub fn lasts(&self) -> Option<Duration> {
        match self.media {
            Media::Photo | Media::Cover { .. } => Some(PHOTO_LASTS),
            Media::Video { .. } => self.item().and_then(|item| item.lasts),
            Media::Loading | Media::Failed => None,
        }
    }

    /// How far through the item shown the viewer is, 0 to 1.
    pub fn progress(&self, now: Instant) -> f32 {
        match self.lasts() {
            Some(lasts) if !lasts.is_zero() => {
                (self.elapsed(now).as_secs_f32() / lasts.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    /// Whether the segment of the item shown moves at `now`: its time runs
    /// toward an end that is known, and a video gave a frame lately.
    pub fn is_filling(&self, now: Instant) -> bool {
        if !self.is_running() || self.lasts().is_none_or(|lasts| lasts.is_zero()) {
            return false;
        }
        let comes = match self.media {
            Media::Video { .. } => self
                .video_seen
                .max(self.running_since)
                .is_some_and(|from| now.saturating_duration_since(from) < PAST_A_FRAME),
            _ => true,
        };
        comes && self.progress(now) < 1.0
    }

    /// How long until the photo shown has been looked at long enough to go
    /// on: none of a video, of a photo that stays, or of one that waits.
    pub fn photo_left(&self, now: Instant) -> Option<Duration> {
        let timed = matches!(self.media, Media::Photo | Media::Cover { .. });
        (timed && self.advance && self.is_running())
            .then(|| PHOTO_LASTS.saturating_sub(self.elapsed(now)))
    }

    /// How full each segment of the card shown is: the items before the
    /// one shown whole, the one shown as far as it played, the rest empty.
    pub fn segments(&self, now: Instant) -> Vec<f32> {
        let Some(card) = self.card() else {
            return Vec::new();
        };
        (0..card.items.len())
            .map(|each| match each.cmp(&card.at) {
                std::cmp::Ordering::Less => 1.0,
                std::cmp::Ordering::Equal => self.progress(now),
                std::cmp::Ordering::Greater => 0.0,
            })
            .collect()
    }

    /// Pauses or plays, by the person: whether it is paused now, and none
    /// while nothing is shown.
    pub fn toggle_pause(&mut self) -> Option<bool> {
        if self.phase != Phase::Showing {
            return None;
        }
        self.away.forget();
        self.paused = !self.paused;
        Some(self.paused)
    }

    /// Pauses what plays: whether anything did.
    pub fn pause(&mut self) -> bool {
        let was = !self.paused && self.phase == Phase::Showing;
        self.paused = true;
        was
    }

    /// The window was given or taken focus: whether what plays changed.
    /// Taken, it pauses, and given back it plays again only when the window
    /// was hidden meanwhile (`state::away`).
    pub fn set_looked_at(&mut self, active: bool) -> bool {
        self.looked_at = active;
        if active {
            return self.back();
        }
        let paused = self.pause();
        if paused {
            self.away.paused_it();
        }
        paused
    }

    /// The window was hidden or shown: whether what plays changed.
    pub fn set_visible(&mut self, visible: bool) -> bool {
        self.visible = visible;
        if visible {
            return self.back();
        }
        self.away.hidden();
        let paused = self.pause();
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
        let again = self.away.back() && self.paused;
        if again {
            self.paused = false;
        }
        again
    }

    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        self.muted
    }

    pub fn toggle_advance(&mut self) -> bool {
        self.advance = !self.advance;
        self.advance
    }

    /// Holds the item, or lets it go: whether that changed anything.
    pub fn hold(&mut self, held: bool) -> bool {
        let changed = self.held != held && (self.is_ready() || !held);
        if changed {
            self.held = held;
        }
        changed
    }
}

/// The room between the card shown and the first card beside it, which
/// holds the arrow, and between two cards beside it, in logical pixels.
pub const BESIDE: f32 = 72.0;
pub const BETWEEN: f32 = 28.0;
/// How large a card beside the one shown is drawn, of the one shown.
pub const SIDE: f32 = 0.44;
/// What the stage keeps free above and below the card shown, and at its
/// own edges.
pub const AROUND: f32 = 20.0;
/// The most cards drawn on each side of the one shown.
pub const SIDES_AT_MOST: usize = 2;

/// Where the carousel's cards go in a stage.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Carousel {
    /// The card shown, in logical pixels.
    pub card: (f32, f32),
    /// A card beside it.
    pub side: (f32, f32),
    /// How many cards beside it fit whole on each side.
    pub sides: usize,
    /// How far from the stage's middle the first card beside it is centered,
    /// and each one after it from the one before.
    first: f32,
    pitch: f32,
}

/// One card of the carousel as it is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    /// Its middle, from the stage's.
    pub x: f32,
    pub w: f32,
    pub h: f32,
    /// How much it is the card shown: 1 in the middle, 0 beside it.
    pub central: f32,
    /// How much of it is drawn: nothing past the cards that fit.
    pub shown: f32,
}

/// The carousel of a stage `wide` by `tall`: a 9:16 card as tall as the
/// stage leaves, never wider than it leaves beside its arrows, and as many
/// cards beside it as fit whole.
pub fn carousel(wide: f32, tall: f32) -> Carousel {
    let tall_most = (tall - 2.0 * AROUND).max(160.0);
    let wide_most = (wide - 2.0 * BESIDE).max(90.0);
    let h = tall_most.min(wide_most * 16.0 / 9.0);
    let w = h * 9.0 / 16.0;
    let side = (w * SIDE, h * SIDE);
    let first = w / 2.0 + BESIDE + side.0 / 2.0;
    let pitch = side.0 + BETWEEN;
    let sides = (1..=SIDES_AT_MOST)
        .take_while(|n| first + (*n as f32 - 1.0) * pitch + side.0 / 2.0 + AROUND <= wide / 2.0)
        .count();
    Carousel {
        card: (w, h),
        side,
        sides,
        first,
        pitch,
    }
}

impl Carousel {
    /// The card `k` places after the one shown (before it, negative; a
    /// fraction while the carousel slides).
    pub fn slot(&self, k: f32) -> Slot {
        let k = if k.is_finite() { k } else { 0.0 };
        let (far, sign) = (k.abs(), k.signum());
        let central = (1.0 - far).clamp(0.0, 1.0);
        let grown = |side: f32, card: f32| side + (card - side) * central;
        let x = if far <= 1.0 {
            self.first * far
        } else {
            self.first + (far - 1.0) * self.pitch
        };
        Slot {
            x: sign * x,
            w: grown(self.side.0, self.card.0),
            h: grown(self.side.1, self.card.1),
            central,
            shown: (self.sides as f32 + 1.0 - far).clamp(0.0, 1.0),
        }
    }

    /// Where the arrow to the card after is centered, from the stage's
    /// middle, in a stage `wide`: in the room beside the card shown, or over
    /// its edge where the stage leaves none.
    pub fn arrow(&self, wide: f32) -> f32 {
        (self.card.0 / 2.0 + BESIDE / 2.0).min(wide / 2.0 - 24.0)
    }
}

/// How many places from where it ends each card is drawn, `through` of the
/// way into a step `dir` (0 to 1, eased by whoever asks): a step to the
/// card after starts with every card one place to the right.
pub fn slide(dir: Step, through: f32) -> f32 {
    let from = match dir {
        Step::Next => 1.0,
        Step::Previous => -1.0,
    };
    from * (1.0 - through.clamp(0.0, 1.0))
}

/// How old a story is, as its card says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Age {
    Now,
    Minutes(u64),
    Hours(u64),
    Days(u64),
    Weeks(u64),
}

/// How old what was posted `at` is `now`: in the largest unit it fills.
pub fn age(now: Epoch, at: Epoch) -> Age {
    let seconds = u64::try_from(now.get().saturating_sub(at.get())).unwrap_or(0);
    match seconds {
        0..60 => Age::Now,
        60..3_600 => Age::Minutes(seconds / 60),
        3_600..86_400 => Age::Hours(seconds / 3_600),
        86_400..604_800 => Age::Days(seconds / 86_400),
        _ => Age::Weeks(seconds / 604_800),
    }
}

/// Blurs the picture `wide` by `tall` in `bgra` (four bytes a pixel) in
/// place, about `radius` pixels: three box blurs each way, which is a
/// gaussian to the eye. Its alpha is left opaque.
pub fn blurred(wide: usize, tall: usize, bgra: &mut [u8], radius: usize) {
    if wide == 0 || tall == 0 || radius == 0 || bgra.len() < wide * tall * 4 {
        return;
    }
    let mut line = vec![0u8; wide.max(tall)];
    for _ in 0..3 {
        for channel in 0..3 {
            for row in 0..tall {
                let at = |x: usize| (row * wide + x) * 4 + channel;
                for (x, kept) in line.iter_mut().enumerate().take(wide) {
                    *kept = bgra[at(x)];
                }
                box_blur(&line[..wide], radius, |x, value| bgra[at(x)] = value);
            }
            for column in 0..wide {
                let at = |y: usize| (y * wide + column) * 4 + channel;
                for (y, kept) in line.iter_mut().enumerate().take(tall) {
                    *kept = bgra[at(y)];
                }
                box_blur(&line[..tall], radius, |y, value| bgra[at(y)] = value);
            }
        }
    }
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel[3] = 0xff;
    }
}

/// The mean of each value of `line` and its `radius` neighbors each side,
/// the line's ends repeated past them.
fn box_blur(line: &[u8], radius: usize, mut put: impl FnMut(usize, u8)) {
    let last = line.len() - 1;
    let span = (2 * radius + 1) as u32;
    let at = |i: isize| u32::from(line[i.clamp(0, last as isize) as usize]);
    let mut sum: u32 = (-(radius as isize)..=radius as isize).map(at).sum();
    for i in 0..line.len() {
        put(i, (sum / span) as u8);
        let i = i as isize;
        sum += at(i + radius as isize + 1);
        sum -= at(i - radius as isize);
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::backend::stories::StoryReel;

    fn item(id: u64, video: Option<u64>) -> StoryItem {
        StoryItem {
            id: StoryId(id),
            media: id.to_string(),
            video: video.is_some(),
            taken_at: Epoch::new(1_790_000_000),
            lasts: video.map(Duration::from_secs),
            sound: video.is_some(),
            song: None,
            reshared_from: None,
            mentions: Vec::new(),
            made_with: None,
            liked: None,
        }
    }

    fn reel(id: &str, items: Vec<StoryItem>) -> StoryReel {
        StoryReel {
            id: id.into(),
            title: format!("Title of {id}"),
            latest_at: Some(Epoch::new(1_790_000_000)),
            items,
        }
    }

    /// A viewer of five highlights opened on the third, its window read.
    fn opened() -> StoriesState {
        let cards = ["a", "b", "c", "d", "e"]
            .into_iter()
            .map(|id| Card::unread(id, ""))
            .collect();
        let mut state = StoriesState::new(cards, 2, true, true, false);
        assert_eq!(state.wants_read().as_deref(), Some("c"));
        state.reading("c");
        assert_eq!(state.wants_read(), None, "one read at a time");
        state.on_read(
            "c",
            Ok(Opened {
                reels: vec![
                    reel("b", vec![item(1, None)]),
                    reel("c", vec![item(2, None), item(3, Some(8)), item(4, None)]),
                    reel("d", vec![item(5, None), item(6, None)]),
                ],
            }),
        );
        state
    }

    fn photo() -> Result<Shown, StoriesError> {
        Ok(Shown::Photo(PathBuf::from("a.pic")))
    }

    /// An item is said once a showing, when the person can see it: a
    /// photo once there, a video at its first frame with its sound's state,
    /// a cover with no play; never while loading, or with the window
    /// hidden or not active; again after a step away and back.
    #[test]
    fn an_item_is_said_once_a_showing_once_the_person_can_see_it() {
        let mut state = opened();
        assert_eq!(state.to_say(), None, "loading");
        state.set_looked_at(false);
        state.on_prepared(StoryId(2), photo());
        assert_eq!(state.to_say(), None, "the window not active");
        state.set_looked_at(true);
        state.set_visible(false);
        assert_eq!(state.to_say(), None, "the window hidden");
        state.set_visible(true);
        assert_eq!(state.to_say(), Some((StoryId(2), None)));
        assert_eq!(state.to_say(), None, "once a showing");

        state.step_story(Step::Next);
        state.on_prepared(StoryId(3), Ok(Shown::Video { has_audio: true }));
        assert_eq!(state.to_say(), None, "before its first frame");
        state.on_frame(StoryId(3), Duration::ZERO, Instant::now());
        assert_eq!(state.to_say(), Some((StoryId(3), Some(true))), "muted");
        state.on_frame(StoryId(3), Duration::from_secs(1), Instant::now());
        assert_eq!(state.to_say(), None);

        state.step_story(Step::Previous);
        assert_eq!(state.to_say(), None, "not there yet");
        state.on_prepared(StoryId(2), photo());
        assert_eq!(state.to_say(), Some((StoryId(2), None)), "shown again");

        state.step_story(Step::Next);
        state.on_prepared(
            StoryId(3),
            Ok(Shown::Cover {
                file: None,
                command: "install".into(),
            }),
        );
        assert_eq!(
            state.to_say(),
            Some((StoryId(3), None)),
            "a cover plays nothing"
        );
    }

    #[test]
    fn every_key_of_the_table_resolves_and_a_held_key_does_nothing() {
        for (key, action) in KEYS {
            assert_eq!(key_action(key, false), Some(*action), "{key}");
            assert_eq!(key_action(&key.to_uppercase(), false), Some(*action));
            assert_eq!(key_action(key, true), None, "{key} held");
        }
        assert_eq!(key_action("escape", false), None, "the shell closes it");
        assert_eq!(
            key_action("l", false),
            Some(KeyAction::ToggleLike),
            "the heart, where the viewer shows one"
        );
    }

    #[test]
    fn a_window_read_fills_the_cards_it_brings_and_no_other_is_asked_for() {
        let state = opened();
        assert_eq!(state.phase, Phase::Showing);
        assert_eq!(state.cards[1].read, Read::Yes);
        assert_eq!(state.cards[3].read, Read::Yes);
        assert_eq!(state.cards[0].read, Read::No);
        assert_eq!(state.cards[2].title, "Title of c");
        assert_eq!(state.wants_read(), None, "the cards beside it ask nothing");
    }

    #[test]
    fn a_card_nothing_was_read_of_is_read_when_it_is_the_one_shown() {
        let mut state = opened();
        assert_eq!(state.step_card(Step::Next), Moved::Card(Step::Next));
        assert_eq!(state.wants_read(), None, "d came with the window");
        assert_eq!(state.step_card(Step::Next), Moved::Card(Step::Next));
        assert_eq!(state.phase, Phase::Loading);
        assert_eq!(state.wants_read().as_deref(), Some("e"));
        assert_eq!(state.step_card(Step::Next), Moved::Nowhere, "e is the last");
    }

    #[test]
    fn a_read_that_failed_is_not_asked_again_until_the_person_does() {
        let mut state = opened();
        state.go_to_card(0);
        assert_eq!(state.wants_read().as_deref(), Some("a"));
        state.reading("a");
        state.on_read("a", Err(StoriesError::Failed("server".into())));
        assert_eq!(state.phase, Phase::Failed);
        assert_eq!(state.wants_read(), None);
        // Leaving the card and coming back asks nothing either.
        state.step_card(Step::Next);
        state.step_card(Step::Previous);
        assert_eq!(state.wants_read(), None);
        assert!(state.retry());
        assert_eq!(state.wants_read().as_deref(), Some("a"));
        assert!(!state.retry(), "nothing failed now");

        state.reading("a");
        state.on_read("a", Err(StoriesError::Paused(Some(Epoch::new(7)))));
        assert_eq!(state.phase, Phase::PausedUntil(Some(Epoch::new(7))));
        state.retry();
        state.reading("a");
        state.on_read("a", Err(StoriesError::NoSession));
        assert_eq!(state.phase, Phase::NoSession);
    }

    #[test]
    fn a_card_its_read_leaves_out_holds_nothing_and_stories_with_nothing_up_are_empty() {
        let mut state = opened();
        state.go_to_card(4);
        state.reading("e");
        state.on_read("e", Ok(Opened::default()));
        assert_eq!(state.phase, Phase::Empty);
        assert_eq!(state.wants_read(), None);

        let mut stories = StoriesState::new(vec![Card::unread("9001", "")], 0, true, true, false);
        stories.reading("9001");
        stories.on_read("9001", Ok(Opened::default()));
        assert_eq!(stories.phase, Phase::Empty);
        assert_eq!(stories.step_story(Step::Next), Moved::Close);
    }

    #[test]
    fn a_step_goes_through_the_items_then_the_cards_and_closes_past_the_last() {
        let mut state = opened();
        assert_eq!(state.item_id(), Some(StoryId(2)));
        assert_eq!(state.step_story(Step::Next), Moved::Story);
        assert_eq!(state.step_story(Step::Next), Moved::Story);
        assert_eq!(state.item_id(), Some(StoryId(4)));
        assert_eq!(state.step_story(Step::Next), Moved::Card(Step::Next));
        assert_eq!(state.item_id(), Some(StoryId(5)));
        assert_eq!(state.cards[2].at, 0, "a card played to its end starts over");

        assert_eq!(
            state.step_story(Step::Previous),
            Moved::Card(Step::Previous)
        );
        assert_eq!(state.item_id(), Some(StoryId(2)));
        assert_eq!(
            state.step_story(Step::Previous),
            Moved::Card(Step::Previous)
        );
        assert_eq!(state.item_id(), Some(StoryId(1)));
        state.go_to_card(0);
        state.reading("a");
        state.on_read(
            "a",
            Ok(Opened {
                reels: vec![reel("a", vec![item(9, None)])],
            }),
        );
        state.on_prepared(StoryId(9), photo());
        assert_eq!(state.step_story(Step::Previous), Moved::Restarted);
        assert_eq!(state.media, Media::Loading, "the first item starts over");

        let mut one = StoriesState::new(vec![Card::unread("9001", "")], 0, true, true, false);
        one.reading("9001");
        one.on_read(
            "9001",
            Ok(Opened {
                reels: vec![reel("9001", vec![item(1, None)])],
            }),
        );
        assert_eq!(one.step_story(Step::Next), Moved::Close);
    }

    #[test]
    fn a_card_left_in_its_middle_is_come_back_to_where_it_was() {
        let mut state = opened();
        state.step_story(Step::Next);
        assert_eq!(state.go_to_card(3), Moved::Card(Step::Next));
        assert_eq!(state.go_to_card(2), Moved::Card(Step::Previous));
        assert_eq!(state.item_id(), Some(StoryId(3)));
        assert_eq!(state.go_to_card(2), Moved::Nowhere);
        assert_eq!(state.go_to_card(9), Moved::Nowhere);
    }

    #[test]
    fn a_photos_time_runs_only_while_it_is_looked_at_and_ends_after_five_seconds() {
        let mut state = opened();
        let start = Instant::now();
        state.sync(start);
        assert_eq!(state.photo_left(start), None, "nothing is shown yet");
        state.on_prepared(StoryId(2), photo());
        state.sync(start);
        assert!(state.is_running());
        let later = start + Duration::from_secs(2);
        assert_eq!(state.photo_left(later), Some(Duration::from_secs(3)));
        assert!((state.progress(later) - 0.4).abs() < 1e-6);
        assert_eq!(state.segments(later), [0.4, 0.0, 0.0]);

        // Held: the time waits, and goes on from where it was.
        assert!(state.hold(true));
        state.sync(later);
        let much_later = later + Duration::from_secs(60);
        assert_eq!(state.elapsed(much_later), Duration::from_secs(2));
        assert_eq!(state.photo_left(much_later), None);
        assert!(state.hold(false));
        state.sync(much_later);
        let end = much_later + Duration::from_secs(3);
        assert_eq!(state.photo_left(end), Some(Duration::ZERO));
        assert_eq!(state.progress(end + Duration::from_secs(9)), 1.0);

        // The menu, a pause and a window out of sight stop it the same.
        for stop in [
            |state: &mut StoriesState| state.menu_open = true,
            |state: &mut StoriesState| {
                state.toggle_pause();
            },
            |state: &mut StoriesState| {
                state.set_looked_at(false);
            },
            |state: &mut StoriesState| {
                state.set_visible(false);
            },
        ] {
            let mut stopped = state.clone();
            stop(&mut stopped);
            assert!(!stopped.is_running());
            assert!(stopped.player_paused());
        }
    }

    #[test]
    fn a_photo_stays_with_going_on_off_and_a_window_back_does_not_play_again() {
        let mut state = opened();
        state.toggle_advance();
        let start = Instant::now();
        state.on_prepared(StoryId(2), photo());
        state.sync(start);
        assert_eq!(state.photo_left(start + Duration::from_secs(9)), None);
        assert!(state.toggle_advance());
        assert_eq!(
            state.photo_left(start + Duration::from_secs(9)),
            Some(Duration::ZERO),
            "turned on past its time, it goes on at once"
        );

        assert!(state.set_looked_at(false));
        assert!(!state.set_looked_at(true), "nothing plays again by itself");
        assert!(state.paused);
        assert_eq!(state.toggle_pause(), Some(false));
    }

    #[test]
    fn a_videos_time_is_its_frames_and_a_jump_back_is_its_playing_again() {
        let mut state = opened();
        state.step_story(Step::Next);
        state.on_prepared(StoryId(3), Ok(Shown::Video { has_audio: true }));
        assert!(!state.is_ready(), "not before its first frame");
        let now = Instant::now();
        assert!(!state.on_frame(StoryId(3), Duration::from_secs(2), now));
        assert!(state.is_ready());
        assert!((state.progress(now) - 0.25).abs() < 1e-6);
        assert_eq!(state.photo_left(now), None, "a video ends by itself");

        // Its time runs on between two frames, and no further than a few.
        let ms = Duration::from_millis;
        assert_eq!(state.elapsed(now + ms(40)), ms(2_040));
        assert_eq!(state.elapsed(now + ms(900)), ms(2_100), "it waits");
        assert!(state.is_filling(now + ms(40)));
        assert!(
            !state.is_filling(now + ms(900)),
            "nothing moves while it waits"
        );
        // Paused, it is where its last frame was; played again, it runs on
        // from then, not from that frame.
        assert_eq!(state.toggle_pause(), Some(true));
        state.sync(now + ms(50));
        assert_eq!(state.elapsed(now + ms(60)), ms(2_000));
        assert_eq!(state.toggle_pause(), Some(false));
        state.sync(now + ms(5_000));
        assert_eq!(state.elapsed(now + ms(5_000)), ms(2_000));
        assert_eq!(state.elapsed(now + ms(5_030)), ms(2_030));

        assert!(!state.on_frame(StoryId(3), ms(1_900), now));
        assert!(state.on_frame(StoryId(3), Duration::ZERO, now));
        assert!(
            !state.on_frame(StoryId(2), Duration::ZERO, now),
            "another item's"
        );

        state.on_player_failed(StoryId(3));
        assert_eq!(state.media, Media::Failed);
        assert!(state.retry_item());
        assert_eq!(state.media, Media::Loading);
    }

    #[test]
    fn a_video_with_no_ffmpeg_shows_its_cover_for_a_photos_time() {
        let mut state = opened();
        state.step_story(Step::Next);
        state.on_prepared(
            StoryId(3),
            Ok(Shown::Cover {
                file: None,
                command: "winget install ffmpeg".into(),
            }),
        );
        assert!(state.is_ready());
        assert_eq!(state.lasts(), Some(PHOTO_LASTS));
        // An answer for an item no longer shown changes nothing.
        state.on_prepared(StoryId(2), Err(StoriesError::Failed(String::new())));
        assert!(matches!(state.media, Media::Cover { .. }));
    }

    #[test]
    fn under_reduce_motion_the_viewer_waits_for_the_first_play() {
        let mut state = StoriesState::new(vec![Card::unread("9001", "")], 0, true, true, true);
        state.reading("9001");
        state.on_read(
            "9001",
            Ok(Opened {
                reels: vec![reel("9001", vec![item(1, None)])],
            }),
        );
        state.on_prepared(StoryId(1), photo());
        assert!(state.is_ready() && !state.is_running());
        assert_eq!(state.toggle_pause(), Some(false));
        assert!(state.is_running());
    }

    #[test]
    fn nothing_is_held_or_paused_while_nothing_is_shown() {
        let mut state = StoriesState::new(vec![Card::unread("a", "")], 0, true, true, false);
        assert_eq!(state.toggle_pause(), None);
        assert!(!state.hold(true));
        assert!(!state.held);
    }

    #[test]
    fn the_carousel_fits_a_card_and_as_many_beside_it_as_the_stage_leaves_whole() {
        let wide = carousel(1600.0, 860.0);
        assert_eq!(wide.card.1, 820.0);
        assert!((wide.card.0 - 461.25).abs() < 1e-3);
        assert_eq!(wide.sides, 2);
        let narrow = carousel(900.0, 860.0);
        assert_eq!(narrow.sides, 0, "a card cut by the edge is not drawn");
        let slim = carousel(400.0, 860.0);
        assert!(
            (slim.card.0 - 256.0).abs() < 1e-3,
            "it leaves its arrows room"
        );
        assert!((slim.card.1 * 9.0 / 16.0 - slim.card.0).abs() < 1e-3);
        let middle = carousel(1200.0, 860.0);
        assert_eq!(middle.sides, 1);

        let shown = wide.slot(0.0);
        assert_eq!(
            (shown.x, shown.w, shown.central, shown.shown),
            (0.0, wide.card.0, 1.0, 1.0)
        );
        let after = wide.slot(1.0);
        assert_eq!(after.w, wide.side.0);
        assert_eq!(after.central, 0.0);
        assert!(after.x - after.w / 2.0 >= wide.card.0 / 2.0 + BESIDE - 1e-3);
        let before = wide.slot(-1.0);
        assert_eq!(before.x, -after.x);
        let second = wide.slot(2.0);
        assert!((second.x - after.x - wide.side.0 - BETWEEN).abs() < 1e-3);
        assert_eq!(second.shown, 1.0);
        assert_eq!(wide.slot(3.0).shown, 0.0, "past what fits");
        assert_eq!(middle.slot(2.0).shown, 0.0);
        // Half way between two places it is half way between their sizes.
        let half = wide.slot(0.5);
        assert!((half.w - (wide.card.0 + wide.side.0) / 2.0).abs() < 1e-3);
        assert_eq!(wide.slot(f32::NAN), shown);
        assert!(wide.arrow(1600.0) < after.x - after.w / 2.0);
        assert_eq!(slim.arrow(400.0), 164.0);
        assert_eq!(
            carousel(200.0, 860.0).arrow(200.0),
            76.0,
            "never past the stage"
        );
    }

    #[test]
    fn a_step_slides_every_card_one_place_from_the_side_it_came() {
        assert_eq!(slide(Step::Next, 0.0), 1.0);
        assert_eq!(slide(Step::Next, 1.0), 0.0);
        assert_eq!(slide(Step::Previous, 0.25), -0.75);
        assert_eq!(slide(Step::Previous, 7.0), 0.0);
    }

    #[test]
    fn an_age_is_said_in_the_largest_unit_it_fills() {
        let now = Epoch::new(1_790_000_000);
        let ago = |seconds: i64| age(now, Epoch::new(now.get() - seconds));
        assert_eq!(ago(0), Age::Now);
        assert_eq!(ago(59), Age::Now);
        assert_eq!(ago(60), Age::Minutes(1));
        assert_eq!(ago(3_599), Age::Minutes(59));
        assert_eq!(ago(3_600), Age::Hours(1));
        assert_eq!(ago(86_399), Age::Hours(23));
        assert_eq!(ago(86_400), Age::Days(1));
        assert_eq!(ago(6 * 86_400), Age::Days(6));
        assert_eq!(ago(37 * 7 * 86_400 + 5), Age::Weeks(37));
        assert_eq!(ago(-500), Age::Now, "a clock behind says now");
    }

    #[test]
    fn a_blur_spreads_a_point_keeps_a_flat_picture_flat_and_leaves_it_opaque() {
        let (wide, tall) = (9, 9);
        let mut flat = vec![120u8; wide * tall * 4];
        blurred(wide, tall, &mut flat, 2);
        assert!(
            flat.as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [120, 120, 120, 255])
        );

        let mut point = vec![0u8; wide * tall * 4];
        let middle = (4 * wide + 4) * 4;
        point[middle..middle + 3].copy_from_slice(&[255, 255, 255]);
        blurred(wide, tall, &mut point, 2);
        assert!(point[middle] < 60, "the point is spread: {}", point[middle]);
        assert!(point[middle] > point[middle - 8], "and still its middle");
        let beside = (4 * wide + 2) * 4;
        assert!(point[beside] > 0);
        assert_eq!(point[3], 255);

        // Nothing of a picture that is none, and nothing with no radius.
        let mut same = vec![7u8; 16];
        blurred(2, 2, &mut same, 0);
        assert_eq!(same, vec![7u8; 16]);
        blurred(0, 2, &mut same, 3);
        blurred(4, 4, &mut same, 3);
        assert_eq!(same, vec![7u8; 16]);
    }
}
