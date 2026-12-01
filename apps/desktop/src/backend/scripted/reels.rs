//! Scripted Reels backend for in-process GPUI tests: serves deterministic
//! invented reels, synthetic video/audio streams (no ffmpeg, no network), and
//! records every call so tests can assert exactly what the screen asked.
//! **Only a `testing` build has it.**

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use snob_core::Epoch;
use snob_engine::foundations::shortcode::{MediaPk, code_of};
use snob_engine::platform::ffmpeg::play::When;
use snob_engine::platform::system::sync;
use tokio::sync::oneshot;

use super::{Asked, Scripted};
use crate::backend::reels::{
    CommentId, CommentItem, CommentsPage, FeedUpdate, Liked, PlayStart, Prepared, ReelId, ReelItem,
    Reels, ReelsError, RepliesPage, Saved, StillAudio, StillVideo, synthetic_meta,
};
use crate::backend::{Answer, ReelsBackend, answered};
use crate::player::{AudioStream, MediaOpener, OpenRequest, OpenedPair, OpenedVideo, ReelMeta};

/// Calls recorded by [`ScriptedReels`], in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReelsAsked {
    CheckFfmpeg,
    Enter,
    MakeCurrent(usize),
    Prepare(usize, (u32, u32)),
    Played(ReelId, PlayStart),
    Like(ReelId, bool),
    Comments(ReelId),
    MoreComments(ReelId, usize),
    Replies(ReelId, CommentId),
    SaveReel(ReelId, PathBuf),
    Leave,
}

type Held = Box<dyn FnOnce() + Send>;

struct State {
    items: Vec<ReelItem>,
    /// How many items the first page reveals before paging unlocks the rest.
    first_page: usize,
    /// How many items are currently revealed in the feed.
    revealed: usize,
    ffmpeg_missing: Option<String>,
    enter_fails: Option<ReelsError>,
    prepare_fails: HashMap<usize, ReelsError>,
    played_fails: Option<ReelsError>,
    like_fails: Option<ReelsError>,
    like_unchanged: bool,
    holding_like: bool,
    liked: HashMap<u64, bool>,
    comments_disabled: bool,
    comments_fails: Option<ReelsError>,
    comments_revealed: HashMap<u64, usize>,
    save_outcome: Option<Result<Saved, ReelsError>>,
    saved: HashSet<(u64, PathBuf)>,
    paused_until: Option<Epoch>,
    holding_enter: bool,
    holding_prepare: bool,
    held: Vec<Held>,
    asked: Vec<ReelsAsked>,
    /// Prepared reels available to the opener.
    prepared: HashMap<u64, ReelMeta>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            first_page: 2,
            revealed: 0,
            ffmpeg_missing: None,
            enter_fails: None,
            prepare_fails: HashMap::new(),
            played_fails: None,
            like_fails: None,
            like_unchanged: false,
            holding_like: false,
            liked: HashMap::new(),
            comments_disabled: false,
            comments_fails: None,
            comments_revealed: HashMap::new(),
            save_outcome: None,
            saved: HashSet::new(),
            paused_until: None,
            holding_enter: false,
            holding_prepare: false,
            held: Vec::new(),
            asked: Vec::new(),
            prepared: HashMap::new(),
        }
    }
}

/// Deterministic invented reels for tests.
pub fn invented(count: usize) -> Vec<ReelItem> {
    (0..count)
        .map(|n| {
            let pk = 3_900_000_000_000_000_000 + (n as u64) * 1_000;
            ReelItem {
                id: ReelId(pk),
                code: code_of(MediaPk::new(pk)),
                author: format!("creator_{n}"),
                caption: Some(format!("Invented reel number {}", n + 1)),
                duration: Some(Duration::from_secs(10)),
                source_size: Some((1080, 1920)),
                has_audio: true,
                has_liked: false,
                like_count: Some(120 + n as u64 * 13),
                comment_count: Some(25),
                counts_disabled: false,
            }
        })
        .collect()
}

/// Deterministic invented comments for one reel (25 total, matching fake IG).
fn invented_comments(reel: ReelId) -> Vec<CommentItem> {
    let base = 18_000_000_000_000_000 + (reel.get() % 10_000) * 100;
    let base_time = 1_760_000_000i64;
    (0..25u64)
        .map(|i| CommentItem {
            id: CommentId(base + i + 1),
            text: format!("Invented comment number {}", i + 1),
            username: Some(format!("commenter_{i}")),
            is_verified: i == 0,
            created_at: Some(Epoch::new(base_time - (i as i64) * 3600)),
            likes: Some(i * 3 + 1),
            replies: if i % 4 == 0 { 3 } else { 0 },
            edited: i == 2,
        })
        .collect()
}

/// Deterministic invented replies for one top-level comment.
fn invented_replies(comment: CommentId) -> RepliesPage {
    let replies = (0..3u64)
        .map(|i| CommentItem {
            id: CommentId(comment.get() * 10 + i + 1),
            text: format!("Reply number {}", i + 1),
            username: Some(format!("replier_{i}")),
            is_verified: false,
            created_at: Some(Epoch::new(1_760_000_000 - (i as i64 + 1) * 600)),
            likes: Some(i + 1),
            replies: 0,
            edited: false,
        })
        .collect();
    RepliesPage {
        comment,
        replies,
        more: comment.get().is_multiple_of(2),
    }
}

/// Scripted implementation of [`Reels`]. Clones share the same state.
#[derive(Clone, Default)]
pub struct ScriptedReels {
    state: Arc<Mutex<State>>,
}

impl ScriptedReels {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        sync::lock(&self.state)
    }

    /// Replaces the invented feed with `count` reels.
    pub fn with_reels(&self, count: usize) -> &Self {
        let mut s = self.state();
        s.items = invented(count);
        s.revealed = 0;
        self
    }

    /// Replaces the feed with custom items.
    pub fn with_items(&self, items: Vec<ReelItem>) -> &Self {
        let mut s = self.state();
        s.items = items;
        s.revealed = 0;
        self
    }

    /// Simulates missing `ffmpeg` with `command` as install instruction.
    pub fn no_ffmpeg(&self, command: impl Into<String>) -> &Self {
        self.state().ffmpeg_missing = Some(command.into());
        self
    }

    /// Restores `ffmpeg` availability.
    pub fn with_ffmpeg(&self) -> &Self {
        self.state().ffmpeg_missing = None;
        self
    }

    /// Makes `enter()` fail with `err`.
    pub fn enter_fails(&self, err: Option<ReelsError>) -> &Self {
        self.state().enter_fails = err;
        self
    }

    /// Makes `prepare(at, ..)` fail with `err`.
    pub fn prepare_fails(&self, at: usize, err: ReelsError) -> &Self {
        self.state().prepare_fails.insert(at, err);
        self
    }

    /// Makes `played(..)` answer with a push-back / error.
    pub fn played_fails(&self, err: Option<ReelsError>) -> &Self {
        self.state().played_fails = err;
        self
    }

    /// Makes `like(..)` fail with `err`.
    pub fn like_fails(&self, err: Option<ReelsError>) -> &Self {
        self.state().like_fails = err;
        self
    }

    /// Makes `like(..)` answer with the opposite of what was asked (unchanged).
    pub fn like_unchanged(&self, unchanged: bool) -> &Self {
        self.state().like_unchanged = unchanged;
        self
    }

    /// Holds `like(..)` answers until [`Self::release`].
    pub fn hold_like(&self, hold: bool) -> &Self {
        self.state().holding_like = hold;
        self
    }

    /// Marks comments as disabled on scripted reels.
    pub fn comments_disabled(&self, disabled: bool) -> &Self {
        self.state().comments_disabled = disabled;
        self
    }

    /// Makes `comments(..)` fail with `err`.
    pub fn comments_fails(&self, err: Option<ReelsError>) -> &Self {
        self.state().comments_fails = err;
        self
    }

    /// Overrides the outcome of `save(..)`.
    pub fn save_outcome(&self, outcome: Option<Result<Saved, ReelsError>>) -> &Self {
        self.state().save_outcome = outcome;
        self
    }

    /// Makes the feed push back with `Paused(Some(until))` on enter/page/actions.
    pub fn paused_until(&self, until: Option<Epoch>) -> &Self {
        self.state().paused_until = until;
        self
    }

    /// Every `Like` call asked so far.
    pub fn likes_asked(&self) -> Vec<(ReelId, bool)> {
        self.state()
            .asked
            .iter()
            .filter_map(|a| match a {
                ReelsAsked::Like(id, wanted) => Some((*id, *wanted)),
                _ => None,
            })
            .collect()
    }

    /// Every `SaveReel` call asked so far.
    pub fn saves_asked(&self) -> Vec<(ReelId, PathBuf)> {
        self.state()
            .asked
            .iter()
            .filter_map(|a| match a {
                ReelsAsked::SaveReel(id, folder) => Some((*id, folder.clone())),
                _ => None,
            })
            .collect()
    }

    /// Holds `enter()` answers until [`Self::release`].
    pub fn hold_enter(&self, hold: bool) -> &Self {
        self.state().holding_enter = hold;
        self
    }

    /// Holds `prepare()` answers until [`Self::release`].
    pub fn hold_prepare(&self, hold: bool) -> &Self {
        self.state().holding_prepare = hold;
        self
    }

    /// Releases every held answer in order.
    pub fn release(&self) {
        let held: Vec<Held> = std::mem::take(&mut self.state().held);
        for run in held {
            run();
        }
    }

    /// Everything asked so far, in order.
    pub fn asked(&self) -> Vec<ReelsAsked> {
        self.state().asked.clone()
    }

    /// Clears the recorded calls.
    pub fn clear_asked(&self) {
        self.state().asked.clear();
    }

    /// Every `Played` report asked so far.
    pub fn played_reports(&self) -> Vec<(ReelId, PlayStart)> {
        self.state()
            .asked
            .iter()
            .filter_map(|a| match a {
                ReelsAsked::Played(id, start) => Some((*id, *start)),
                _ => None,
            })
            .collect()
    }
}

struct ScriptedOpener {
    state: Arc<Mutex<State>>,
}

impl ScriptedOpener {
    fn meta_for(&self, reel: u64) -> Option<ReelMeta> {
        let state = sync::lock(&self.state);
        state.prepared.get(&reel).copied().or_else(|| {
            state
                .items
                .iter()
                .find(|item| item.id.get() == reel)
                .map(|item| synthetic_meta(item.duration, item.source_size))
        })
    }
}

impl MediaOpener for ScriptedOpener {
    fn meta(&self, reel: u64) -> Option<ReelMeta> {
        self.meta_for(reel)
    }

    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
        let meta = self
            .meta_for(req.reel)
            .ok_or_else(|| anyhow!("unknown scripted reel {}", req.reel))?;
        let video = StillVideo::opened(req.reel, req.decode, req.from, meta);
        let audio = req
            .sound
            .map(|rate| StillAudio::opened(rate, req.from, meta));
        Ok(OpenedPair { video, audio, meta })
    }

    fn open_video(
        &self,
        reel: u64,
        from: u64,
        decode: (u32, u32),
        _when: When,
    ) -> Result<OpenedVideo> {
        let meta = self
            .meta_for(reel)
            .ok_or_else(|| anyhow!("unknown scripted reel {reel}"))?;
        Ok(StillVideo::opened(reel, decode, from, meta))
    }

    fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
        let meta = self
            .meta_for(reel)
            .ok_or_else(|| anyhow!("unknown scripted reel {reel}"))?;
        Ok(StillAudio::opened(rate, from, meta))
    }
}

impl Reels for ScriptedReels {
    fn check_ffmpeg(&self) -> Result<(), String> {
        let mut s = self.state();
        s.asked.push(ReelsAsked::CheckFfmpeg);
        match &s.ffmpeg_missing {
            Some(cmd) => Err(cmd.clone()),
            None => Ok(()),
        }
    }

    fn opener(&self) -> Arc<dyn MediaOpener> {
        Arc::new(ScriptedOpener {
            state: Arc::clone(&self.state),
        })
    }

    // The script's feed is nobody's: any account the view acts as enters it.
    fn enter(&self, _viewer: snob_core::Pk) -> Answer<Result<FeedUpdate, ReelsError>> {
        let (tx, rx) = oneshot::channel();
        let this = self.clone();
        let produce = move || {
            let mut s = this.state();
            if let Some(err) = s.enter_fails.clone() {
                let _ = tx.send(Err(err));
                return;
            }
            if let Some(until) = s.paused_until {
                let _ = tx.send(Err(ReelsError::Paused(Some(until))));
                return;
            }
            s.revealed = s.first_page.min(s.items.len());
            let items = s.items[..s.revealed].to_vec();
            let ended = s.revealed >= s.items.len();
            let _ = tx.send(Ok(FeedUpdate { items, ended }));
        };
        let mut s = self.state();
        s.asked.push(ReelsAsked::Enter);
        if s.holding_enter {
            s.held.push(Box::new(produce));
        } else {
            drop(s);
            produce();
        }
        rx
    }

    fn make_current(&self, at: usize) -> Answer<Result<Option<FeedUpdate>, ReelsError>> {
        let mut s = self.state();
        s.asked.push(ReelsAsked::MakeCurrent(at));
        if let Some(until) = s.paused_until {
            return answered(Err(ReelsError::Paused(Some(until))));
        }
        let left = s.revealed.saturating_sub(at + 1);
        if left <= 2 && s.revealed < s.items.len() {
            s.revealed = (s.revealed + 15).min(s.items.len());
            let items = s.items[..s.revealed].to_vec();
            let ended = s.revealed >= s.items.len();
            answered(Ok(Some(FeedUpdate { items, ended })))
        } else {
            answered(Ok(None))
        }
    }

    fn prepare(&self, at: usize, column: (u32, u32)) -> Answer<Result<Prepared, ReelsError>> {
        let (tx, rx) = oneshot::channel();
        let this = self.clone();
        let produce = move || {
            let mut s = this.state();
            if let Some(err) = s.prepare_fails.get(&at).cloned() {
                let _ = tx.send(Err(err));
                return;
            }
            let Some(item) = s.items.get(at).cloned() else {
                let _ = tx.send(Err(ReelsError::Failed("missing".into())));
                return;
            };
            let meta = synthetic_meta(item.duration, item.source_size);
            s.prepared.insert(item.id.get(), meta);
            let _ = tx.send(Ok(Prepared {
                id: item.id,
                has_audio: item.has_audio,
            }));
        };
        let mut s = self.state();
        s.asked.push(ReelsAsked::Prepare(at, column));
        if s.holding_prepare {
            s.held.push(Box::new(produce));
        } else {
            drop(s);
            produce();
        }
        rx
    }

    fn played(&self, id: ReelId, start: PlayStart) -> Answer<Result<(), ReelsError>> {
        let mut s = self.state();
        s.asked.push(ReelsAsked::Played(id, start));
        if let Some(err) = s.played_fails.clone() {
            return answered(Err(err));
        }
        if let Some(until) = s.paused_until {
            return answered(Err(ReelsError::Paused(Some(until))));
        }
        answered(Ok(()))
    }

    fn like(&self, id: ReelId, wanted: bool) -> Answer<Result<Liked, ReelsError>> {
        let (tx, rx) = oneshot::channel();
        let this = self.clone();
        let produce = move || {
            let mut s = this.state();
            if let Some(err) = s.like_fails.clone() {
                let _ = tx.send(Err(err));
                return;
            }
            if let Some(until) = s.paused_until {
                let _ = tx.send(Err(ReelsError::Paused(Some(until))));
                return;
            }
            let current = s.liked.get(&id.get()).copied().unwrap_or(false);
            let answered_liked = if s.like_unchanged { current } else { wanted };
            s.liked.insert(id.get(), answered_liked);
            let _ = tx.send(Ok(Liked {
                id,
                liked: answered_liked,
            }));
        };
        let mut s = self.state();
        s.asked.push(ReelsAsked::Like(id, wanted));
        if s.holding_like {
            s.held.push(Box::new(produce));
        } else {
            drop(s);
            produce();
        }
        rx
    }

    fn comments(&self, id: ReelId) -> Answer<Result<CommentsPage, ReelsError>> {
        let mut s = self.state();
        s.asked.push(ReelsAsked::Comments(id));
        if let Some(err) = s.comments_fails.clone() {
            return answered(Err(err));
        }
        if let Some(until) = s.paused_until {
            return answered(Err(ReelsError::Paused(Some(until))));
        }
        if s.comments_disabled {
            return answered(Ok(CommentsPage {
                reel: id,
                count: Some(0),
                disabled: true,
                comments: Vec::new(),
                ended: true,
            }));
        }
        let all = invented_comments(id);
        let take = 10.min(all.len());
        s.comments_revealed.insert(id.get(), take);
        answered(Ok(CommentsPage {
            reel: id,
            count: Some(all.len() as u64),
            disabled: false,
            comments: all[..take].to_vec(),
            ended: take >= all.len(),
        }))
    }

    fn more_comments(
        &self,
        id: ReelId,
        at: usize,
    ) -> Answer<Result<Option<CommentsPage>, ReelsError>> {
        let mut s = self.state();
        s.asked.push(ReelsAsked::MoreComments(id, at));
        if let Some(err) = s.comments_fails.clone() {
            return answered(Err(err));
        }
        if let Some(until) = s.paused_until {
            return answered(Err(ReelsError::Paused(Some(until))));
        }
        let all = invented_comments(id);
        let revealed = s.comments_revealed.get(&id.get()).copied().unwrap_or(0);
        if revealed >= all.len() {
            return answered(Ok(None));
        }
        let next = (revealed + 10).min(all.len());
        s.comments_revealed.insert(id.get(), next);
        answered(Ok(Some(CommentsPage {
            reel: id,
            count: Some(all.len() as u64),
            disabled: false,
            comments: all[..next].to_vec(),
            ended: next >= all.len(),
        })))
    }

    fn replies(&self, id: ReelId, comment: CommentId) -> Answer<Result<RepliesPage, ReelsError>> {
        let mut s = self.state();
        s.asked.push(ReelsAsked::Replies(id, comment));
        if let Some(err) = s.comments_fails.clone() {
            return answered(Err(err));
        }
        if let Some(until) = s.paused_until {
            return answered(Err(ReelsError::Paused(Some(until))));
        }
        answered(Ok(invented_replies(comment)))
    }

    fn save(&self, id: ReelId, folder: PathBuf) -> Answer<Result<Saved, ReelsError>> {
        let mut s = self.state();
        s.asked.push(ReelsAsked::SaveReel(id, folder.clone()));
        if let Some(outcome) = s.save_outcome.clone() {
            return answered(outcome);
        }
        if let Some(until) = s.paused_until {
            return answered(Err(ReelsError::Paused(Some(until))));
        }
        let author = s
            .items
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.author.clone())
            .unwrap_or_else(|| "reel".into());
        let name = format!("{author}-reel-{}.mp4", id.get());
        if !s.saved.insert((id.get(), folder)) {
            return answered(Ok(Saved::AlreadySaved { name }));
        }
        answered(Ok(Saved::Saved { name }))
    }

    fn leave(&self) {
        let mut s = self.state();
        s.asked.push(ReelsAsked::Leave);
        s.revealed = 0;
        s.prepared.clear();
        s.comments_revealed.clear();
    }
}

impl Scripted {
    /// The scripted Reels backend, so a test can seed reels, failures, or
    /// inspect recorded Reels calls.
    pub fn reels_script(&self) -> Arc<ScriptedReels> {
        Arc::clone(&self.state().reels)
    }
}

impl ReelsBackend for Scripted {
    fn reels(&self) -> Arc<dyn Reels> {
        Arc::clone(&self.state().reels) as Arc<dyn Reels>
    }

    fn remember_reels_muted(&self, muted: bool) {
        let mut state = self.state();
        state.asked.push(Asked::RememberReelsMuted(muted));
        state.reels_muted = muted;
    }
}
