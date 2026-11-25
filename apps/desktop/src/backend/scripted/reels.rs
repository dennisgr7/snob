//! Scripted Reels backend for in-process GPUI tests: serves deterministic
//! invented reels, synthetic video/audio streams (no ffmpeg, no network), and
//! records every call so tests can assert exactly what the screen asked.
//! **Only a `testing` build has it.**

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Result, anyhow};
use snob_core::Epoch;
use snob_engine::ffmpeg::play::When;
use tokio::sync::oneshot;

use crate::backend::reels::{
    FeedUpdate, PlayStart, Prepared, ReelId, ReelItem, Reels, ReelsError, StillAudio, StillVideo,
    synthetic_meta,
};
use crate::backend::{Answer, answered};
use crate::player::{AudioStream, MediaOpener, OpenRequest, OpenedPair, OpenedVideo, ReelMeta};

/// Calls recorded by [`ScriptedReels`], in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReelsAsked {
    CheckFfmpeg,
    Enter,
    MakeCurrent(usize),
    Prepare(usize, (u32, u32)),
    Played(ReelId, PlayStart),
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
                code: format!("reel{n:04}"),
                author: format!("creator_{n}"),
                caption: Some(format!("Invented reel number {}", n + 1)),
                duration: Some(Duration::from_secs(10)),
                source_size: Some((1080, 1920)),
                has_audio: true,
                like_count: Some(120 + n as u64 * 13),
                comment_count: Some(4 + n as u64),
                counts_disabled: false,
            }
        })
        .collect()
}

/// Scripted implementation of [`Reels`]. Clones share the same state.
#[derive(Clone, Default)]
pub struct ScriptedReels {
    state: Arc<Mutex<State>>,
}

impl ScriptedReels {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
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

    /// Makes the feed push back with `Paused(Some(until))` on enter/page.
    pub fn paused_until(&self, until: Option<Epoch>) -> &Self {
        self.state().paused_until = until;
        self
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
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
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

    fn enter(&self) -> Answer<Result<FeedUpdate, ReelsError>> {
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
                poster: None,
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

    fn leave(&self) {
        let mut s = self.state();
        s.asked.push(ReelsAsked::Leave);
        s.revealed = 0;
        s.prepared.clear();
    }
}
