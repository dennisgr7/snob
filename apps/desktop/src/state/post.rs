use std::collections::{HashMap, HashSet};
use std::time::Duration;

use snob_core::{Epoch, Pk};

use crate::backend::posts::{
    ItemId, ItemTag, Opened, Person, PostComments, PostItem, PostShown, PostsError, Role, Shown,
    Spot,
};
use crate::backend::reels::{CommentId, CommentItem, RepliesPage};
use crate::state::comments::{ThreadState, reads_on};
use crate::state::profile::Rect;
use crate::state::reels::Step;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Next,
    Previous,
    NextPost,
    PreviousPost,
    TogglePause,
    ToggleMute,
    ToggleLike,
    OpenMenu,
}

pub const KEYS: &[(&str, KeyAction, &str)] = &[
    ("right", KeyAction::Next, "ArrowRight"),
    ("left", KeyAction::Previous, "ArrowLeft"),
    ("j", KeyAction::NextPost, "J"),
    ("k", KeyAction::PreviousPost, "K"),
    ("space", KeyAction::TogglePause, "Space"),
    ("m", KeyAction::ToggleMute, "M"),
    ("l", KeyAction::ToggleLike, "L"),
    ("s", KeyAction::OpenMenu, "S"),
];

pub fn key_action(key: &str, held: bool) -> Option<KeyAction> {
    if held {
        return None;
    }
    KEYS.iter()
        .find(|(name, ..)| name.eq_ignore_ascii_case(key))
        .map(|(_, action, _)| *action)
}

pub fn aria_of(action: KeyAction) -> &'static str {
    KEYS.iter()
        .find(|(_, each, _)| *each == action)
        .map_or("", |(.., aria)| *aria)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unshown {
    Paused(Option<Epoch>),
    NoSession,
    Gone,
    Failed,
}

impl From<PostsError> for Unshown {
    fn from(error: PostsError) -> Self {
        match error {
            PostsError::Paused(until) => Self::Paused(until),
            PostsError::NoSession => Self::NoSession,
            PostsError::Gone => Self::Gone,
            PostsError::Failed(_) => Self::Failed,
        }
    }
}

impl Unshown {
    pub fn retried(&self) -> bool {
        matches!(self, Self::Paused(_) | Self::Failed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Opening,
    Showing,
    Unshown(Unshown),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Media {
    Loading,
    Photo,
    Video { frame_shown: bool },
    Cover { command: String },
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FromTile {
    pub pinned: bool,
    pub ai_label: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comments {
    pub count: Option<u64>,
    pub disabled: bool,
    pub refused: bool,
    pub list: Vec<CommentItem>,
    pub threads: HashMap<CommentId, ThreadState>,
    pub read: HashSet<CommentId>,
    pub more: bool,
    pub loading_more: bool,
    pub more_failed: bool,
    pub loading_replies: Option<CommentId>,
}

impl Comments {
    fn of(page: Option<PostComments>) -> Self {
        let mut comments = Self {
            refused: page.is_none(),
            ..Self::default()
        };
        if let Some(page) = page {
            comments.count = page.count;
            comments.disabled = page.disabled;
            comments.take(page);
        }
        comments
    }

    fn take(&mut self, page: PostComments) {
        self.count = page.count.or(self.count);
        self.more = page.more;
        for (comment, replies) in page.previews {
            let whole = self
                .list
                .iter()
                .chain(&page.comments)
                .find(|each| each.id == comment)
                .is_some_and(|each| each.replies as usize <= replies.len());
            if whole {
                self.read.insert(comment);
            }
            self.threads.insert(
                comment,
                ThreadState {
                    replies,
                    more: false,
                    expanded: true,
                },
            );
        }
        self.list.extend(page.comments);
    }

    pub fn shown(&self, comment: CommentId) -> (Option<&ThreadState>, bool) {
        let thread = self.threads.get(&comment).filter(|thread| thread.expanded);
        (thread, thread.is_some() && self.read.contains(&comment))
    }
}

#[derive(Debug, Clone)]
pub struct PostState {
    pub phase: Phase,
    pub post: Option<PostShown>,
    pub at: usize,
    pub media: Media,
    pub paused: bool,
    pub muted: bool,
    pub reduce_motion: bool,
    pub visible: bool,
    away: super::away::Away,
    pub comments: Comments,
    pub video_at: Duration,
    pub people: Opening,
    pub tags: Opening,
}

impl PostState {
    pub fn new(muted: bool, reduce_motion: bool) -> Self {
        Self {
            phase: Phase::Opening,
            post: None,
            at: 0,
            media: Media::Loading,
            paused: reduce_motion,
            muted,
            reduce_motion,
            visible: true,
            away: super::away::Away::default(),
            comments: Comments::default(),
            video_at: Duration::ZERO,
            people: Opening::default(),
            tags: Opening::default(),
        }
    }

    pub fn item(&self) -> Option<&PostItem> {
        self.post.as_ref()?.items.get(self.at)
    }

    pub fn item_id(&self) -> Option<ItemId> {
        self.item().map(|item| item.id)
    }

    pub fn count(&self) -> usize {
        self.post.as_ref().map_or(0, |post| post.items.len())
    }

    pub fn on_opened(&mut self, result: Result<Opened, PostsError>, tile: FromTile) {
        match result {
            Ok(Opened { mut post, comments }) => {
                post.pinned |= tile.pinned;
                post.ai_label = post.ai_label.or(tile.ai_label);
                self.phase = if post.items.is_empty() {
                    Phase::Unshown(Unshown::Gone)
                } else {
                    Phase::Showing
                };
                self.comments = Comments::of(comments);
                self.comments.count = self.comments.count.or(post.comments);
                self.post = Some(post);
                self.at = 0;
                self.people = Opening::default();
                self.turn();
            }
            Err(error) => self.phase = Phase::Unshown(error.into()),
        }
    }

    pub fn retry(&mut self) -> bool {
        match &self.phase {
            Phase::Unshown(why) if why.retried() => {
                self.phase = Phase::Opening;
                true
            }
            _ => false,
        }
    }

    pub fn can_step(&self, dir: Step) -> bool {
        self.phase == Phase::Showing
            && match dir {
                Step::Previous => self.at > 0,
                Step::Next => self.at + 1 < self.count(),
            }
    }

    pub fn step(&mut self, dir: Step) -> bool {
        if !self.can_step(dir) {
            return false;
        }
        self.at = match dir {
            Step::Previous => self.at - 1,
            Step::Next => self.at + 1,
        };
        self.turn();
        true
    }

    fn turn(&mut self) {
        self.media = Media::Loading;
        self.video_at = Duration::ZERO;
        self.tags.again();
    }

    pub fn on_prepared(&mut self, id: ItemId, result: Result<Shown, PostsError>) {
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

    pub fn retry_item(&mut self) -> bool {
        if self.media != Media::Failed {
            return false;
        }
        self.turn();
        true
    }

    pub fn on_frame(&mut self, id: ItemId, time: Duration) {
        if self.item_id() != Some(id) {
            return;
        }
        if let Media::Video { frame_shown } = &mut self.media {
            *frame_shown = true;
            self.video_at = time;
        }
    }

    pub fn on_player_failed(&mut self, id: ItemId) {
        if self.item_id() == Some(id) {
            self.media = Media::Failed;
        }
    }

    pub fn is_video(&self) -> bool {
        matches!(self.media, Media::Video { .. })
    }

    pub fn progress(&self) -> f32 {
        match self.item().and_then(|item| item.lasts) {
            Some(lasts) if !lasts.is_zero() && self.is_video() => {
                (self.video_at.as_secs_f32() / lasts.as_secs_f32()).clamp(0.0, 1.0)
            }
            _ => 0.0,
        }
    }

    pub fn player_paused(&self) -> bool {
        self.paused || !self.visible
    }

    pub fn toggle_pause(&mut self) -> Option<bool> {
        if self.phase != Phase::Showing || !self.is_video() {
            return None;
        }
        self.away.forget();
        self.paused = !self.paused;
        Some(self.paused)
    }

    pub fn pause(&mut self) -> bool {
        let was = !self.paused && self.phase == Phase::Showing && self.is_video();
        self.paused = true;
        was
    }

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

    fn back(&mut self) -> bool {
        if !self.visible {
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

    pub fn wants_more_comments(&mut self, at: usize) -> bool {
        let c = &self.comments;
        let due = self.phase == Phase::Showing
            && c.more
            && !c.loading_more
            && !c.more_failed
            && !c.disabled
            && reads_on(c.list.len(), at);
        if due {
            self.comments.loading_more = true;
        }
        due
    }

    pub fn on_more_comments(&mut self, result: Result<PostComments, PostsError>) -> bool {
        self.comments.loading_more = false;
        match result {
            Ok(page) => {
                self.comments.take(page);
                false
            }
            Err(_) => {
                self.comments.more_failed = true;
                true
            }
        }
    }

    pub fn retry_comments(&mut self) -> bool {
        if !self.comments.more_failed {
            return false;
        }
        self.comments.more_failed = false;
        let last = self.comments.list.len().saturating_sub(1);
        self.wants_more_comments(last)
    }

    pub fn has_people(&self) -> bool {
        self.post
            .as_ref()
            .is_some_and(|post| !post.people.is_empty())
    }

    pub fn toggle_people(&mut self, through: f32) -> Option<bool> {
        (self.phase == Phase::Showing && self.has_people()).then(|| self.people.turn(through))
    }

    pub fn escape(&mut self, through: f32) -> bool {
        if !self.people.open {
            return false;
        }
        self.people.turn(through);
        true
    }

    pub fn placed_tags(&self) -> Vec<(&ItemTag, Spot)> {
        if self.phase != Phase::Showing || self.media != Media::Photo {
            return Vec::new();
        }
        self.item()
            .filter(|item| !item.video)
            .map(|item| {
                item.tags
                    .iter()
                    .filter_map(|tag| Some((tag, tag.at?)))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn toggle_tags(&mut self, through: f32) -> Option<bool> {
        (!self.placed_tags().is_empty()).then(|| self.tags.turn(through))
    }

    pub fn toggle_replies(&mut self, comment: CommentId) -> bool {
        let c = &mut self.comments;
        if c.read.contains(&comment) {
            if let Some(thread) = c.threads.get_mut(&comment) {
                thread.expanded = !thread.expanded;
            }
            return false;
        }
        if c.loading_replies.is_some() || self.phase != Phase::Showing {
            return false;
        }
        c.loading_replies = Some(comment);
        true
    }

    pub fn on_replies(
        &mut self,
        comment: CommentId,
        result: Result<RepliesPage, PostsError>,
    ) -> bool {
        if self.comments.loading_replies == Some(comment) {
            self.comments.loading_replies = None;
        }
        match result {
            Ok(page) => {
                self.comments.read.insert(comment);
                self.comments.threads.insert(
                    comment,
                    ThreadState {
                        replies: page.replies,
                        more: page.more,
                        expanded: true,
                    },
                );
                false
            }
            Err(_) => true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Opening {
    pub open: bool,
    from: f32,
}

impl Opening {
    pub fn at(&self, through: f32) -> f32 {
        let to = if self.open { 1.0 } else { 0.0 };
        self.from + (to - self.from) * through.clamp(0.0, 1.0)
    }

    pub fn turn(&mut self, through: f32) -> bool {
        self.from = self.at(through);
        self.open = !self.open;
        self.open
    }

    fn again(&mut self) {
        if self.open {
            self.from = 0.0;
        }
    }
}

pub const STACKED: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Author,
    CoAuthor,
    Tagged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub pk: Option<Pk>,
    pub username: String,
    pub standing: Standing,
}

pub fn others(post: &PostShown) -> Vec<&Person> {
    let mut others: Vec<&Person> = post.people.iter().collect();
    others.sort_by_key(|person| person.role != Role::CoAuthor);
    others
}

pub fn rows(post: &PostShown) -> Vec<Row> {
    let owner = Row {
        pk: post.owner_pk,
        username: post.owner.clone(),
        standing: Standing::Author,
    };
    std::iter::once(owner)
        .chain(others(post).into_iter().map(|person| Row {
            pk: person.pk,
            username: person.username.clone(),
            standing: match person.role {
                Role::CoAuthor => Standing::CoAuthor,
                Role::Tagged => Standing::Tagged,
            },
        }))
        .collect()
}

pub fn people_pictures_wanted(
    post: &PostShown,
    listed: bool,
    asked: &mut HashSet<Pk>,
) -> Vec<(Pk, String)> {
    let shown = if listed { usize::MAX } else { STACKED };
    others(post)
        .into_iter()
        .take(shown)
        .filter_map(|person| Some((person.pk?, person.picture_from.clone()?)))
        .filter(|(pk, _)| asked.insert(*pk))
        .collect()
}

pub const OWNER_CIRCLE: f32 = 32.0;
pub const STACKED_CIRCLE: f32 = 26.0;
pub const PEEKS: f32 = 12.0;
pub const HEADER_LEFT: f32 = 16.0;
pub const ROW: f32 = 44.0;
pub const ROW_CIRCLE: f32 = 30.0;
pub const LIST_LEFT: f32 = 16.0;
pub const LIST_PAD: f32 = 6.0;
pub const LIST_SHARE: f32 = 0.4;
const NAMES_FROM: f32 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Circle {
    pub x: f32,
    pub y: f32,
    pub size: f32,
}

impl Circle {
    pub fn toward(self, to: Circle, through: f32) -> Circle {
        let t = through.clamp(0.0, 1.0);
        let at = |from: f32, to: f32| from + (to - from) * t;
        Circle {
            x: at(self.x, to.x),
            y: at(self.y, to.y),
            size: at(self.size, to.size),
        }
    }
}

pub fn stack_wide(others: usize) -> f32 {
    OWNER_CIRCLE + PEEKS * others.min(STACKED) as f32
}

pub fn stacked_at(k: usize, header: f32) -> Circle {
    let right = HEADER_LEFT + OWNER_CIRCLE + PEEKS * (k + 1) as f32;
    Circle {
        x: right - STACKED_CIRCLE,
        y: (header - STACKED_CIRCLE) / 2.0,
        size: STACKED_CIRCLE,
    }
}

pub fn row_at(at: usize, header: f32) -> Circle {
    Circle {
        x: LIST_LEFT,
        y: header + LIST_PAD + at as f32 * ROW + (ROW - ROW_CIRCLE) / 2.0,
        size: ROW_CIRCLE,
    }
}

pub fn list_tall(rows: usize, panel: f32) -> f32 {
    (rows as f32 * ROW + 2.0 * LIST_PAD).min(panel * LIST_SHARE)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Unfolded {
    pub tall: f32,
    pub list: f32,
    pub rest: f32,
    pub names: f32,
    pub flying: bool,
}

pub fn unfolded(open: f32, reduce: bool, tall: f32) -> Unfolded {
    let open = open.clamp(0.0, 1.0);
    if reduce {
        return Unfolded {
            tall: if open > 0.0 { tall } else { 0.0 },
            list: open,
            rest: 1.0,
            names: 1.0,
            flying: false,
        };
    }
    Unfolded {
        tall: tall * open,
        list: 1.0,
        rest: open,
        names: ((open - NAMES_FROM) / (1.0 - NAMES_FROM)).clamp(0.0, 1.0),
        flying: open > 0.0 && open < 1.0,
    }
}

pub const PILL_INSET: f32 = 8.0;
pub const PILL_BELOW: f32 = 6.0;

pub fn pill_at(at: Spot, media: (f32, f32), pill: (f32, f32)) -> (f32, f32) {
    let ((w, h), (pw, ph)) = (media, pill);
    let x = (at.x * w - pw / 2.0)
        .min(w - PILL_INSET - pw)
        .max(PILL_INSET);
    let y = (at.y * h + PILL_BELOW)
        .min(h - PILL_INSET - ph)
        .max(PILL_INSET);
    (x, y)
}

const MARGIN: f32 = 24.0;
const MARGIN_SMALL: f32 = 16.0;
const SMALL: f32 = 960.0;
pub const PANEL: f32 = 380.0;
const MEDIA_AT_LEAST: f32 = 320.0;
const CARD_AT_LEAST: f32 = 520.0;
const MEDIA_SHARE: f32 = 0.5;
pub const NARROWEST: f32 = 9.0 / 16.0;
pub const WIDEST: f32 = 1.91;
pub const REEL: f32 = 9.0 / 16.0;
const OFF_BY: f32 = 0.02;

pub fn shape_of(reel: bool, size: Option<(u32, u32)>) -> f32 {
    match size {
        Some((w, h)) if w > 0 && h > 0 => (w as f32 / h as f32).clamp(NARROWEST, WIDEST),
        _ if reel => REEL,
        _ => 1.0,
    }
}

pub fn shape_of_item(post: &PostShown, at: usize) -> f32 {
    shape_of(post.reel, post.items.get(at).and_then(|item| item.size))
}

pub fn picture_shape(shape: f32, picture: (u32, u32)) -> Option<f32> {
    let own = shape_of(false, Some(picture));
    let (w, h) = picture;
    (w > 0 && h > 0 && (own / shape.max(0.01) - 1.0).abs() > OFF_BY).then_some(own)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shaping {
    pub from: f32,
    pub to: f32,
}

impl Shaping {
    pub fn new(shape: f32) -> Self {
        Self {
            from: shape,
            to: shape,
        }
    }

    pub fn at(&self, through: f32) -> f32 {
        self.from + (self.to - self.from) * through.clamp(0.0, 1.0)
    }

    pub fn toward(&mut self, to: f32, through: f32, reduce: bool) -> bool {
        if (to - self.to).abs() < 1e-4 {
            return false;
        }
        self.from = if reduce { to } else { self.at(through) };
        self.to = to;
        !reduce
    }
}

pub fn slid(dir: Step, through: f32, travels: f32) -> (f32, f32) {
    let through = through.clamp(0.0, 1.0);
    let side = match dir {
        Step::Next => 1.0,
        Step::Previous => -1.0,
    };
    (-side * travels * through, side * travels * (1.0 - through))
}

pub fn slide_over(elapsed: Duration, lasts: Duration) -> bool {
    elapsed >= lasts
}

pub const WAIT_UNSAID: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub card: Rect,
    pub stage: Rect,
    pub media: Rect,
    pub panel: Rect,
    pub stacked: bool,
}

pub fn layout(wide: f32, tall: f32, text_scale: f32, shape: f32) -> Layout {
    let margin = if wide < SMALL { MARGIN_SMALL } else { MARGIN };
    let (room_w, room_h) = (
        (wide - 2.0 * margin).max(1.0),
        (tall - 2.0 * margin).max(1.0),
    );
    let shape = shape.max(0.1);
    let panel_w = PANEL * text_scale.max(1.0);
    let beside = room_w - panel_w;
    if beside >= MEDIA_AT_LEAST {
        let (mut media_w, mut media_h) = (room_h * shape, room_h);
        if media_w > beside {
            media_w = beside;
            media_h = media_w / shape;
        }
        let card_h = media_h.max(CARD_AT_LEAST.min(room_h));
        let card_w = media_w + panel_w;
        return Layout {
            card: Rect {
                x: (wide - card_w) / 2.0,
                y: (tall - card_h) / 2.0,
                w: card_w,
                h: card_h,
            },
            stage: Rect {
                x: 0.0,
                y: 0.0,
                w: media_w,
                h: card_h,
            },
            media: Rect {
                x: 0.0,
                y: (card_h - media_h) / 2.0,
                w: media_w,
                h: media_h,
            },
            panel: Rect {
                x: media_w,
                y: 0.0,
                w: panel_w,
                h: card_h,
            },
            stacked: false,
        };
    }
    let most = room_h * MEDIA_SHARE;
    let (mut media_w, mut media_h) = (room_w, room_w / shape);
    if media_h > most {
        media_h = most;
        media_w = media_h * shape;
    }
    Layout {
        card: Rect {
            x: margin,
            y: margin,
            w: room_w,
            h: room_h,
        },
        stage: Rect {
            x: 0.0,
            y: 0.0,
            w: room_w,
            h: media_h,
        },
        media: Rect {
            x: (room_w - media_w) / 2.0,
            y: 0.0,
            w: media_w,
            h: media_h,
        },
        panel: Rect {
            x: 0.0,
            y: media_h,
            w: room_w,
            h: room_h - media_h,
        },
        stacked: true,
    }
}

pub const DOTS_AT_MOST: usize = 10;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::backend::TileKind;
    use crate::state::prefs::{MIN_HEIGHT, MIN_WIDTH};
    use crate::theme::tokens::frame;

    fn item(id: u64, video: bool) -> PostItem {
        PostItem {
            id: ItemId(id),
            video,
            size: Some((1080, 1350)),
            lasts: video.then_some(Duration::from_secs(10)),
            sound: video,
            alt: None,
            tags: Vec::new(),
        }
    }

    fn post(items: Vec<PostItem>) -> PostShown {
        PostShown {
            code: "DYflVZABgAL".into(),
            kind: TileKind::Carousel(items.len()),
            reel: false,
            owner: "someone".into(),
            owner_pk: None,
            taken_at: None,
            caption: Vec::new(),
            caption_edited: false,
            location: None,
            likes: Some(3),
            likes_hidden: false,
            comments: Some(40),
            plays: None,
            liked_by: Vec::new(),
            tagged: Vec::new(),
            with: Vec::new(),
            people: Vec::new(),
            mentions: Vec::new(),
            music: None,
            paid_partnership: false,
            ai_label: None,
            pinned: false,
            items,
        }
    }

    fn comment(n: u64, replies: u64) -> CommentItem {
        CommentItem {
            id: CommentId(n),
            text: format!("comment {n}"),
            username: Some("someone".into()),
            author: None,
            picture_from: None,
            is_verified: false,
            created_at: None,
            likes: None,
            replies,
            edited: false,
        }
    }

    fn page(from: u64, to: u64, more: bool) -> PostComments {
        PostComments {
            count: Some(40),
            disabled: false,
            comments: (from..to).map(|n| comment(n, 0)).collect(),
            previews: Vec::new(),
            more,
        }
    }

    fn opened(items: Vec<PostItem>) -> PostState {
        let mut state = PostState::new(true, false);
        state.on_opened(
            Ok(Opened {
                post: post(items),
                comments: Some(page(1, 16, true)),
            }),
            FromTile::default(),
        );
        state
    }

    #[test]
    fn every_key_of_the_table_resolves_says_its_name_and_a_held_key_does_nothing() {
        for (key, action, aria) in KEYS {
            assert_eq!(key_action(key, false), Some(*action), "{key}");
            assert_eq!(key_action(&key.to_uppercase(), false), Some(*action));
            assert_eq!(key_action(key, true), None, "{key} held");
            assert_eq!(aria_of(*action), *aria);
        }
        for scrolls in ["up", "down", "pageup", "pagedown", "home", "end", "escape"] {
            assert_eq!(key_action(scrolls, false), None, "{scrolls} is the list's");
        }
    }

    #[test]
    fn a_carousel_steps_through_its_items_and_never_past_either_end() {
        let mut state = opened(vec![item(1, false), item(2, true), item(3, false)]);
        assert_eq!(state.item_id(), Some(ItemId(1)));
        assert!(!state.can_step(Step::Previous));
        assert!(!state.step(Step::Previous), "none before the first");
        state.on_prepared(ItemId(1), Ok(Shown::Photo(PathBuf::from("a"))));
        assert_eq!(state.media, Media::Photo);

        assert!(state.step(Step::Next));
        assert_eq!(state.item_id(), Some(ItemId(2)));
        assert_eq!(state.media, Media::Loading, "nothing of it shown yet");
        state.on_prepared(ItemId(1), Ok(Shown::Photo(PathBuf::from("a"))));
        assert_eq!(state.media, Media::Loading);
        assert!(state.step(Step::Next));
        assert!(!state.can_step(Step::Next));
        assert!(!state.step(Step::Next), "none after the last");
        assert_eq!(state.at, 2);
        assert!(state.step(Step::Previous));
        assert_eq!(state.at, 1);
    }

    #[test]
    fn a_post_not_opened_says_why_and_offers_again_only_what_may_answer() {
        for (error, why, again) in [
            (PostsError::Gone, Unshown::Gone, false),
            (PostsError::NoSession, Unshown::NoSession, false),
            (PostsError::Paused(None), Unshown::Paused(None), true),
            (PostsError::Failed("X".into()), Unshown::Failed, true),
        ] {
            let mut state = PostState::new(true, false);
            state.on_opened(Err(error), FromTile::default());
            assert_eq!(state.phase, Phase::Unshown(why));
            assert_eq!(state.retry(), again);
            assert!(!state.can_step(Step::Next));
        }
    }

    #[test]
    fn what_the_tile_knew_is_kept_and_a_post_with_nothing_to_show_is_gone() {
        let mut state = PostState::new(true, false);
        state.on_opened(
            Ok(Opened {
                post: post(vec![item(1, false)]),
                comments: None,
            }),
            FromTile {
                pinned: true,
                ai_label: Some("made with AI".into()),
            },
        );
        let shown = state.post.as_ref().unwrap();
        assert!(shown.pinned);
        assert_eq!(shown.ai_label.as_deref(), Some("made with AI"));
        assert!(state.comments.refused);
        assert_eq!(state.comments.count, Some(40), "the post's own count");

        state.on_opened(
            Ok(Opened {
                post: post(Vec::new()),
                comments: None,
            }),
            FromTile::default(),
        );
        assert_eq!(state.phase, Phase::Unshown(Unshown::Gone));
    }

    #[test]
    fn the_next_page_is_read_once_as_the_end_nears_and_not_again_after_a_failure() {
        let mut state = opened(vec![item(1, false)]);
        assert!(!state.wants_more_comments(0), "far from the end");
        assert!(state.wants_more_comments(14));
        assert!(!state.wants_more_comments(14), "one read at a time");
        assert!(state.on_more_comments(Err(PostsError::Failed(String::new()))));
        assert!(!state.wants_more_comments(14), "not again by itself");

        assert!(state.retry_comments(), "the person asks");
        assert!(!state.on_more_comments(Ok(page(16, 31, false))));
        assert_eq!(state.comments.list.len(), 30);
        assert!(!state.wants_more_comments(29), "the last page");
        assert!(!state.retry_comments());
    }

    #[test]
    fn a_thread_shows_what_came_with_its_comment_and_is_read_whole_on_a_press() {
        let mut state = PostState::new(true, false);
        let mut first = page(1, 1, false);
        first.comments = vec![comment(1, 3), comment(2, 1), comment(3, 0)];
        first.previews = vec![
            (CommentId(1), vec![comment(11, 0)]),
            (CommentId(2), vec![comment(21, 0)]),
        ];
        state.on_opened(
            Ok(Opened {
                post: post(vec![item(1, false)]),
                comments: Some(first),
            }),
            FromTile::default(),
        );
        let (shown, hides) = state.comments.shown(CommentId(1));
        assert_eq!(shown.map(|t| t.replies.len()), Some(1));
        assert!(!hides, "more of it is to be read");
        assert!(state.comments.shown(CommentId(2)).1, "it came whole");

        assert!(state.toggle_replies(CommentId(1)));
        assert!(!state.toggle_replies(CommentId(3)), "one read at a time");
        let thread = RepliesPage {
            comment: CommentId(1),
            replies: vec![comment(11, 0), comment(12, 0), comment(13, 0)],
            more: false,
        };
        assert!(!state.on_replies(CommentId(1), Ok(thread)));
        let (shown, hides) = state.comments.shown(CommentId(1));
        assert_eq!(shown.map(|t| t.replies.len()), Some(3));
        assert!(hides);
        assert!(!state.toggle_replies(CommentId(1)), "read: it closes");
        assert_eq!(state.comments.shown(CommentId(1)), (None, false));
        assert!(
            !state.toggle_replies(CommentId(1)),
            "and opens with no read"
        );
        assert!(state.comments.shown(CommentId(1)).1);
    }

    #[test]
    fn a_video_pauses_on_every_cause_and_nothing_plays_it_again_but_the_person() {
        let mut state = opened(vec![item(1, true), item(2, false)]);
        assert_eq!(state.toggle_pause(), None, "nothing is shown yet");
        state.on_prepared(ItemId(1), Ok(Shown::Video { has_audio: true }));
        assert!(!state.player_paused());

        assert!(state.set_visible(false));
        assert!(state.player_paused());
        assert!(state.set_visible(true));
        assert!(
            !state.player_paused(),
            "what a hidden window paused plays again"
        );
        assert_eq!(state.toggle_pause(), Some(true));
        state.set_visible(false);
        assert!(!state.set_visible(true));
        assert!(state.player_paused(), "paused by the person, it stays so");
        assert_eq!(state.toggle_pause(), Some(false));
        assert!(state.pause());
        assert!(!state.pause(), "already paused");

        let mut calm = PostState::new(true, true);
        assert!(calm.paused, "under reduce motion it waits for Play");
        calm.on_opened(
            Ok(Opened {
                post: post(vec![item(1, true)]),
                comments: None,
            }),
            FromTile::default(),
        );
        calm.on_prepared(ItemId(1), Ok(Shown::Video { has_audio: true }));
        assert!(calm.player_paused());

        state.step(Step::Next);
        state.on_prepared(ItemId(2), Ok(Shown::Photo(PathBuf::from("a"))));
        assert_eq!(state.toggle_pause(), None, "a photo does not play");
    }

    #[test]
    fn a_videos_progress_follows_its_frames() {
        let mut state = opened(vec![item(1, true)]);
        state.on_prepared(ItemId(1), Ok(Shown::Video { has_audio: true }));
        assert_eq!(state.progress(), 0.0);
        state.on_frame(ItemId(1), Duration::from_secs(5));
        assert!((state.progress() - 0.5).abs() < 1e-6);
        state.on_frame(ItemId(9), Duration::from_secs(9));
        assert!((state.progress() - 0.5).abs() < 1e-6, "another's frame");
        state.on_player_failed(ItemId(1));
        assert_eq!(state.media, Media::Failed);
        assert!(state.retry_item());
        assert_eq!(state.media, Media::Loading);
    }

    #[test]
    fn the_media_keeps_its_own_shape_between_a_reels_and_the_widest() {
        assert_eq!(shape_of(false, Some((1080, 1440))), 0.75);
        assert_eq!(shape_of(false, Some((1080, 1350))), 0.8);
        assert_eq!(shape_of(true, Some((1080, 1920))), REEL);
        assert_eq!(shape_of(true, Some((1920, 1080))), 1920.0 / 1080.0);
        assert_eq!(shape_of(false, Some((1080, 2400))), NARROWEST);
        assert_eq!(shape_of(false, Some((3000, 1000))), WIDEST);
        assert_eq!(shape_of(false, Some((1080, 1080))), 1.0);
        assert_eq!(shape_of(true, None), REEL, "a reel unsaid");
        assert_eq!(shape_of(false, None), 1.0, "a post unsaid");
        assert_eq!(shape_of(false, Some((0, 10))), 1.0);
        assert_eq!(shape_of(true, Some((10, 0))), REEL);
    }

    #[test]
    fn each_item_of_a_carousel_has_its_own_shape() {
        let mut tall = item(2, true);
        tall.size = Some((1080, 1920));
        let mut unsaid = item(3, false);
        unsaid.size = None;
        let carousel = post(vec![item(1, false), tall, unsaid]);
        assert_eq!(shape_of_item(&carousel, 0), 0.8);
        assert_eq!(shape_of_item(&carousel, 1), NARROWEST, "a 9:16 video");
        assert_eq!(shape_of_item(&carousel, 2), 1.0, "unsaid");
        assert_eq!(shape_of_item(&carousel, 3), 1.0, "past its end");
    }

    #[test]
    fn the_card_takes_the_pictures_shape_only_when_the_answers_is_off() {
        assert_eq!(picture_shape(0.8, (1080, 1350)), None, "the same");
        assert_eq!(picture_shape(0.75, (1078, 1440)), None, "a rounding");
        assert_eq!(picture_shape(1.0, (1080, 1440)), Some(0.75), "unsaid");
        assert_eq!(picture_shape(0.8, (1080, 1440)), Some(0.75), "wrong");
        assert_eq!(picture_shape(1.0, (1080, 4000)), Some(NARROWEST));
        assert_eq!(picture_shape(1.0, (0, 1440)), None, "no picture");
    }

    #[test]
    fn a_three_by_four_photo_fills_its_stage_beside_the_panel() {
        for (window_w, window_h) in [(1100.0, 760.0), (1920.0, 1080.0), (1280.0, 720.0)] {
            let (w, h) = stage(window_w, window_h);
            let at = layout(w, h, 1.0, shape_of(false, Some((1080, 1440))));
            assert!(!at.stacked, "{window_w}: {at:?}");
            assert_eq!(at.media, at.stage, "{window_w}: no band beside it");
        }
    }

    #[test]
    fn the_card_eases_from_the_shape_it_had_and_at_once_under_reduce_motion() {
        let mut shaping = Shaping::new(1.0);
        assert_eq!(shaping.at(0.5), 1.0, "still");
        assert!(!shaping.toward(1.0, 0.0, false), "already there");
        assert!(shaping.toward(0.75, 0.0, false));
        assert_eq!(shaping.at(0.0), 1.0, "no jump");
        assert!((shaping.at(0.5) - 0.875).abs() < 1e-6);
        assert_eq!(shaping.at(1.0), 0.75);
        assert_eq!(shaping.at(7.0), 0.75);
        assert!(shaping.toward(0.5, 0.5, false));
        assert!((shaping.at(0.0) - 0.875).abs() < 1e-6);
        assert_eq!(shaping.at(1.0), 0.5);

        let mut calm = Shaping::new(1.0);
        assert!(!calm.toward(0.75, 0.0, true), "no ease");
        assert_eq!((calm.at(0.0), calm.at(1.0)), (0.75, 0.75));
    }

    #[test]
    fn a_step_on_comes_from_the_right_one_back_from_the_left_and_both_move_together() {
        assert_eq!(slid(Step::Next, 0.0, 400.0), (0.0, 400.0));
        assert_eq!(slid(Step::Next, 0.25, 400.0), (-100.0, 300.0));
        assert_eq!(slid(Step::Next, 1.0, 400.0), (-400.0, 0.0));
        assert_eq!(slid(Step::Previous, 0.0, 400.0), (0.0, -400.0));
        assert_eq!(slid(Step::Previous, 0.25, 400.0), (100.0, -300.0));
        assert_eq!(slid(Step::Previous, 1.0, 400.0), (400.0, 0.0));
        assert_eq!(
            slid(Step::Next, 3.0, 400.0),
            (-400.0, 0.0),
            "held at its end"
        );
        for through in [0.0, 0.3, 0.7, 1.0] {
            let (left, come) = slid(Step::Next, through, 400.0);
            assert!((come - left - 400.0).abs() < 1e-4, "side by side");
            assert_eq!(slid(Step::Previous, through, 0.0), (0.0, 0.0), "no travel");
        }
        let lasts = Duration::from_millis(260);
        assert!(!slide_over(Duration::from_millis(259), lasts));
        assert!(slide_over(lasts, lasts));
        assert!(slide_over(Duration::ZERO, Duration::ZERO));
    }

    fn person(pk: Option<u64>, username: &str, role: Role, picture: bool) -> Person {
        Person {
            pk: pk.map(Pk::new),
            username: username.into(),
            picture_from: picture.then(|| format!("https://cdn.test/{username}.jpg")),
            role,
        }
    }

    fn with_people() -> PostState {
        let tag = |pk: u64, username: &str, at: Option<(f32, f32)>| ItemTag {
            pk: Some(Pk::new(pk)),
            username: username.into(),
            at: at.map(|(x, y)| Spot { x, y }),
        };
        let mut photo = item(1, false);
        photo.tags = vec![
            tag(11, "one", Some((0.2, 0.3))),
            tag(12, "two", None),
            tag(13, "three", Some((0.9, 0.9))),
        ];
        let mut video = item(2, true);
        video.tags = vec![tag(14, "four", None)];
        let mut shown = post(vec![photo, video, item(3, false)]);
        shown.owner_pk = Some(Pk::new(1));
        shown.people = vec![
            person(Some(11), "one", Role::Tagged, true),
            person(Some(12), "two", Role::Tagged, false),
            person(Some(10), "partner", Role::CoAuthor, true),
            person(None, "nameless", Role::Tagged, true),
            person(Some(13), "three", Role::Tagged, true),
            person(Some(14), "four", Role::Tagged, true),
        ];
        let mut state = PostState::new(true, false);
        state.on_opened(
            Ok(Opened {
                post: shown,
                comments: None,
            }),
            FromTile::default(),
        );
        state
    }

    #[test]
    fn the_list_shows_the_owner_then_the_coauthors_then_the_tagged() {
        let state = with_people();
        let rows = rows(state.post.as_ref().unwrap());
        let said: Vec<(&str, Standing)> = rows
            .iter()
            .map(|row| (row.username.as_str(), row.standing))
            .collect();
        assert_eq!(
            said,
            [
                ("someone", Standing::Author),
                ("partner", Standing::CoAuthor),
                ("one", Standing::Tagged),
                ("two", Standing::Tagged),
                ("nameless", Standing::Tagged),
                ("three", Standing::Tagged),
                ("four", Standing::Tagged),
            ]
        );
        assert_eq!(rows[0].pk, Some(Pk::new(1)));
        assert!(state.has_people());
        assert!(!opened(vec![item(1, false)]).has_people());
    }

    #[test]
    fn the_stacks_pictures_are_wanted_at_open_the_rest_once_listed_each_once() {
        let state = with_people();
        let post = state.post.as_ref().unwrap();
        let mut asked: HashSet<Pk> = HashSet::new();
        let pks = |wanted: Vec<(Pk, String)>| -> Vec<u64> {
            wanted.into_iter().map(|(pk, _)| pk.get()).collect()
        };
        assert_eq!(
            pks(people_pictures_wanted(post, false, &mut asked)),
            [10, 11],
            "the two the header stacks"
        );
        assert!(people_pictures_wanted(post, false, &mut asked).is_empty());
        asked.insert(Pk::new(13));
        assert_eq!(
            pks(people_pictures_wanted(post, true, &mut asked)),
            [14],
            "no picture, no id, or asked for before: none"
        );
        assert!(people_pictures_wanted(post, true, &mut asked).is_empty());
    }

    #[test]
    fn an_opening_turned_on_its_way_goes_back_from_where_it_is() {
        let mut opening = Opening::default();
        assert_eq!(opening.at(0.7), 0.0);
        assert!(opening.turn(0.0));
        assert_eq!(opening.at(0.0), 0.0);
        assert!((opening.at(0.25) - 0.25).abs() < 1e-6);
        assert!(!opening.turn(0.25), "closed halfway in");
        assert!((opening.at(0.0) - 0.25).abs() < 1e-6, "no jump");
        assert_eq!(opening.at(1.0), 0.0);
        assert!(opening.turn(1.0));
        assert_eq!(opening.at(1.0), 1.0);
        assert_eq!(opening.at(9.0), 1.0);
    }

    #[test]
    fn escape_closes_the_list_of_people_first_and_then_the_viewer() {
        let mut state = with_people();
        assert!(!state.escape(1.0), "nothing open: the viewer closes");
        assert_eq!(state.toggle_people(1.0), Some(true));
        assert!(state.escape(1.0), "the list closes");
        assert!(!state.people.open);
        assert!(!state.escape(1.0), "then the viewer");
        assert_eq!(
            opened(vec![item(1, false)]).toggle_people(1.0),
            None,
            "no one but the owner: no list"
        );
    }

    #[test]
    fn tags_are_shown_on_a_photo_alone_and_the_choice_holds_across_steps() {
        let mut state = with_people();
        assert!(state.placed_tags().is_empty(), "the photo is not drawn yet");
        assert_eq!(state.toggle_tags(1.0), None);
        state.on_prepared(ItemId(1), Ok(Shown::Photo(PathBuf::from("a"))));
        let placed: Vec<&str> = state
            .placed_tags()
            .iter()
            .map(|(tag, _)| tag.username.as_str())
            .collect();
        assert_eq!(placed, ["one", "three"], "the one with no place is not");
        assert_eq!(state.toggle_tags(1.0), Some(true));
        assert_eq!(state.tags.at(1.0), 1.0);

        state.step(Step::Next);
        state.on_prepared(ItemId(2), Ok(Shown::Video { has_audio: true }));
        assert!(state.placed_tags().is_empty(), "a video's have no place");
        assert_eq!(state.toggle_tags(1.0), None);
        state.step(Step::Next);
        state.on_prepared(ItemId(3), Ok(Shown::Photo(PathBuf::from("c"))));
        assert!(state.placed_tags().is_empty(), "none on it");

        state.step(Step::Previous);
        state.step(Step::Previous);
        state.on_prepared(ItemId(1), Ok(Shown::Photo(PathBuf::from("a"))));
        assert!(state.tags.open, "still chosen");
        assert_eq!(state.tags.at(0.0), 0.0, "and in again from nothing");
        assert_eq!(state.toggle_tags(1.0), Some(false));
    }

    #[test]
    fn a_stacked_picture_flies_from_behind_the_owner_to_its_row() {
        let header = 60.0;
        let first = stacked_at(0, header);
        let second = stacked_at(1, header);
        assert_eq!(first.size, STACKED_CIRCLE);
        assert!(
            (first.y + first.size / 2.0 - header / 2.0).abs() < 1e-4,
            "in the middle"
        );
        assert!(second.x > first.x, "each further right");
        assert!(
            (first.x + first.size - (HEADER_LEFT + OWNER_CIRCLE + PEEKS)).abs() < 1e-4,
            "peeking out past the owner"
        );
        assert_eq!(stack_wide(1), OWNER_CIRCLE + PEEKS);
        assert_eq!(stack_wide(5), OWNER_CIRCLE + 2.0 * PEEKS);

        let row = row_at(1, header);
        assert_eq!(row.y, header + LIST_PAD + ROW + (ROW - ROW_CIRCLE) / 2.0);
        assert_eq!(row.size, ROW_CIRCLE);
        assert_eq!(first.toward(row, 0.0), first);
        assert_eq!(first.toward(row, 1.0), row);
        assert_eq!(first.toward(row, 3.0), row, "held at its end");
        let half = first.toward(row, 0.5);
        assert!((half.size - (STACKED_CIRCLE + ROW_CIRCLE) / 2.0).abs() < 1e-4);
        assert!((half.y - (first.y + row.y) / 2.0).abs() < 1e-4);

        assert_eq!(list_tall(3, 1000.0), 3.0 * ROW + 2.0 * LIST_PAD);
        assert_eq!(
            list_tall(30, 500.0),
            500.0 * LIST_SHARE,
            "past it, it scrolls"
        );
    }

    #[test]
    fn the_list_grows_as_the_pictures_fly_and_only_fades_under_reduce_motion() {
        assert_eq!(
            unfolded(0.0, false, 200.0),
            Unfolded {
                tall: 0.0,
                list: 1.0,
                rest: 0.0,
                names: 0.0,
                flying: false
            }
        );
        let half = unfolded(0.5, false, 200.0);
        assert_eq!(half.tall, 100.0);
        assert!(half.flying);
        assert_eq!(half.rest, 0.5);
        assert_eq!(half.names, 0.0, "names wait for the pictures to land");
        let landing = unfolded(0.8, false, 200.0);
        assert!(landing.names > 0.0 && landing.names < 1.0);
        let open = unfolded(1.0, false, 200.0);
        assert_eq!((open.tall, open.names, open.flying), (200.0, 1.0, false));

        let calm = unfolded(0.5, true, 200.0);
        assert_eq!(calm.tall, 200.0, "no travel");
        assert_eq!(calm.list, 0.5, "a fade");
        assert!(!calm.flying);
        assert_eq!(unfolded(0.0, true, 200.0).tall, 0.0);
    }

    #[test]
    fn a_pill_sits_under_its_point_and_inside_the_photo() {
        let media = (400.0, 500.0);
        let pill = (80.0, 24.0);
        assert_eq!(
            pill_at(Spot { x: 0.5, y: 0.5 }, media, pill),
            (160.0, 250.0 + PILL_BELOW)
        );
        assert_eq!(
            pill_at(Spot { x: 0.0, y: 0.0 }, media, pill),
            (PILL_INSET, PILL_BELOW.max(PILL_INSET))
        );
        assert_eq!(
            pill_at(Spot { x: 1.0, y: 1.0 }, media, pill),
            (400.0 - PILL_INSET - 80.0, 500.0 - PILL_INSET - 24.0)
        );
        assert_eq!(
            pill_at(Spot { x: 0.5, y: 0.5 }, media, (600.0, 24.0)).0,
            PILL_INSET,
            "wider than the photo: from its inset"
        );
    }

    fn stage(wide: f32, tall: f32) -> (f32, f32) {
        (wide, tall - frame::BAND)
    }

    fn inside(inner: Rect, outer: Rect) -> bool {
        inner.x >= -0.01
            && inner.y >= -0.01
            && inner.x + inner.w <= outer.w + 0.01
            && inner.y + inner.h <= outer.h + 0.01
    }

    #[test]
    fn beside_the_panel_a_reel_is_as_tall_as_the_stage_allows() {
        let (w, h) = stage(1100.0, 760.0);
        let at = layout(w, h, 1.0, REEL);
        assert!(!at.stacked);
        assert_eq!(at.card.h, h - 2.0 * MARGIN);
        assert_eq!(at.media.h, at.card.h);
        assert!((at.media.w / at.media.h - REEL).abs() < 1e-4);
        assert_eq!(at.panel.w, PANEL);
        assert_eq!(at.panel.x, at.media.w);
        assert!(at.card.x >= MARGIN && at.card.x + at.card.w <= w - MARGIN + 0.01);
    }

    #[test]
    fn a_wide_video_sits_in_the_middle_of_a_card_tall_enough_for_its_panel() {
        let (w, h) = stage(1100.0, 760.0);
        let at = layout(w, h, 1.0, WIDEST);
        assert!(!at.stacked);
        assert!((at.media.w / at.media.h - WIDEST).abs() < 1e-3);
        assert!(at.media.w <= w - 2.0 * MARGIN - PANEL + 0.01);
        assert_eq!(at.card.h, CARD_AT_LEAST);
        assert!((at.media.y - (at.card.h - at.media.h) / 2.0).abs() < 1e-3);
        assert!(inside(at.media, at.card) && inside(at.panel, at.card));
    }

    #[test]
    fn the_smallest_window_keeps_the_panel_beside_and_large_text_puts_it_under() {
        let (w, h) = stage(MIN_WIDTH, MIN_HEIGHT);
        let small = layout(w, h, 1.0, NARROWEST);
        assert!(!small.stacked, "{small:?}");
        assert!(small.media.w >= MEDIA_AT_LEAST - 0.01 || small.media.h == small.card.h);
        assert!(inside(small.media, small.card) && inside(small.panel, small.card));
        assert!(small.card.w <= w && small.card.h <= h);

        for (window_w, window_h) in [(MIN_WIDTH, MIN_HEIGHT), (1100.0, 760.0)] {
            let (w, h) = stage(window_w, window_h);
            for shape in [REEL, NARROWEST, 1.0, WIDEST] {
                let large = layout(w, h, 2.0, shape);
                assert!(large.stacked, "{window_w}: {large:?}");
                assert!(large.media.h <= large.card.h * MEDIA_SHARE + 0.01);
                assert!((large.media.w / large.media.h - shape).abs() < 1e-3);
                assert_eq!(large.panel.y, large.media.h);
                assert_eq!(large.panel.w, large.card.w);
                assert!(large.panel.h >= large.card.h * (1.0 - MEDIA_SHARE) - 0.01);
                assert!(inside(large.media, large.card));
                assert!(large.card.x + large.card.w <= w + 0.01);
                assert!(large.card.y + large.card.h <= h + 0.01);
            }
        }
    }

    #[test]
    fn a_large_window_keeps_the_media_whole_and_the_card_in_the_middle() {
        let (w, h) = stage(1920.0, 1080.0);
        let at = layout(w, h, 1.0, 1.0);
        assert!(!at.stacked);
        assert_eq!(at.media.h, h - 2.0 * MARGIN);
        assert_eq!(at.media.w, at.media.h);
        assert!((at.card.x - (w - at.card.w) / 2.0).abs() < 1e-3);
        let larger = layout(w, h, 1.5, 1.0);
        assert_eq!(larger.panel.w, PANEL * 1.5);
    }
}
