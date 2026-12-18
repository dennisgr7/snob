//! The scripted story viewer for the tests that drive the views: invented
//! stories and highlights, read a window at a time as the engine reads them,
//! videos that are invented frames (no `ffmpeg`, no network), and every call
//! kept in order so a test reads back what the viewer asked.
//! **Only a `testing` build has it.**

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;
use snob_engine::platform::ffmpeg::play::When;
use snob_engine::platform::system::sync;
use tokio::sync::oneshot;

use super::{Asked, Scripted};
use crate::backend::feed::FeedUnread;
use crate::backend::reels::{StillAudio, StillVideo, synthetic_meta};
use crate::backend::stories::{
    Open, Opened, Saved, SavedAll, Shown, Song, Stories, StoriesError, StoryId, StoryItem,
    StoryReel, Whole,
};
use crate::backend::{Answer, StoriesBackend, answered};
use crate::player::{AudioStream, MediaOpener, OpenRequest, OpenedPair, OpenedVideo, ReelMeta};
use crate::state::flow::Named;

/// When the newest invented story was posted; each one before it an hour
/// earlier, and each highlight a week before the one after it in the tray.
pub const NEWEST: i64 = 1_790_000_000;

/// How many highlights a read holds on each side of the one asked for, as
/// the engine's does (`actions::viewer`).
const EACH_SIDE: usize = 2;

/// Calls recorded by [`ScriptedStories`], in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoriesAsked {
    CheckFfmpeg,
    Open {
        who: Pk,
        viewer: Pk,
        on: Open,
        tray: Vec<String>,
    },
    More(String),
    Prepare(StoryId),
    Save(StoryId, PathBuf),
    SaveAll(Whole, PathBuf),
    /// A story's like, or its undo (`false`).
    Like(StoryId, bool),
    /// A story on screen for the person, and for a video its sound.
    LookedAt(StoryId, Option<bool>),
    Close,
}

/// What an invented item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    /// A video of this many seconds.
    Video(u64),
}

type Held = Box<dyn FnOnce() + Send>;

struct State {
    /// What the account's stories are, in order; none with nothing up.
    stories: Vec<Kind>,
    /// What each highlight's items are, by its id: [`USUAL`] otherwise.
    highlights: HashMap<String, Vec<Kind>>,
    /// The visit: whose, the tray, and the reels read so far.
    who: Option<Named>,
    tray: Vec<String>,
    titles: HashMap<String, String>,
    ids: HashMap<(String, usize), u64>,
    items: HashMap<u64, StoryItem>,
    made: u64,
    ffmpeg_missing: Option<String>,
    open_fails: Option<StoriesError>,
    more_fails: Option<StoriesError>,
    prepare_fails: HashMap<usize, StoriesError>,
    save_outcome: Option<Result<Saved, StoriesError>>,
    saved: HashSet<(u64, PathBuf)>,
    save_all_outcome: Option<Result<SavedAll, StoriesError>>,
    /// The token of the last download of more than one item.
    save_all_stop: Option<CancelToken>,
    /// The picture every photo is shown from, when a test says.
    photo: Option<PathBuf>,
    holding_open: bool,
    holding_prepare: bool,
    holding_save_all: bool,
    held: Vec<Held>,
    asked: Vec<StoriesAsked>,
    prepared: HashMap<u64, ReelMeta>,
    /// The account's stories liked, by their ids.
    liked: HashSet<u64>,
    /// Why a like is refused, when a test says.
    like_refused: Option<FeedUnread>,
    /// Whether a story looked at is answered as marked seen: as with
    /// Incognito off.
    seen_sent: bool,
}

/// What a highlight nobody said otherwise of holds.
const USUAL: [Kind; 3] = [Kind::Photo, Kind::Video(8), Kind::Photo];

impl Default for State {
    fn default() -> Self {
        Self {
            stories: USUAL.to_vec(),
            highlights: HashMap::new(),
            who: None,
            tray: Vec::new(),
            titles: HashMap::new(),
            ids: HashMap::new(),
            items: HashMap::new(),
            made: 0,
            ffmpeg_missing: None,
            open_fails: None,
            more_fails: None,
            prepare_fails: HashMap::new(),
            save_outcome: None,
            saved: HashSet::new(),
            save_all_outcome: None,
            save_all_stop: None,
            photo: None,
            holding_open: false,
            holding_prepare: false,
            holding_save_all: false,
            held: Vec::new(),
            asked: Vec::new(),
            prepared: HashMap::new(),
            liked: HashSet::new(),
            like_refused: None,
            seen_sent: false,
        }
    }
}

impl State {
    /// The reel `id` as a read answers it, `back` weeks before the newest,
    /// its items kept under ids of the visit.
    fn reel(&mut self, id: &str, title: &str, kinds: &[Kind], back: i64) -> StoryReel {
        let newest = NEWEST - back * 7 * 86_400;
        let items: Vec<StoryItem> = kinds
            .iter()
            .enumerate()
            .map(|(at, kind)| {
                let key = (id.to_string(), at);
                let made = &mut self.made;
                let number = *self.ids.entry(key).or_insert_with(|| {
                    *made += 1;
                    *made
                });
                let before = (kinds.len() - 1 - at) as i64;
                let item = StoryItem {
                    id: StoryId(number),
                    media: format!("38{number:017}"),
                    video: matches!(kind, Kind::Video(_)),
                    taken_at: Epoch::new(newest - before * 3_600),
                    lasts: match kind {
                        Kind::Photo => None,
                        Kind::Video(seconds) => Some(Duration::from_secs(*seconds)),
                    },
                    sound: matches!(kind, Kind::Video(_)),
                    song: (at == 0).then(|| Song {
                        title: "Night Drive".into(),
                        artist: Some("The Invented".into()),
                    }),
                    reshared_from: (at == 1).then(|| "another_account".to_string()),
                    mentions: if at == 1 {
                        vec!["a_friend".into()]
                    } else {
                        Vec::new()
                    },
                    made_with: (at == 2).then(|| "Ray-Ban Meta glasses".to_string()),
                    liked: (!id.starts_with("highlight:")).then(|| self.liked.contains(&number)),
                };
                self.items.insert(number, item.clone());
                item
            })
            .collect();
        self.titles.insert(id.to_string(), title.to_string());
        StoryReel {
            id: id.to_string(),
            title: title.to_string(),
            latest_at: items.iter().map(|item| item.taken_at).max(),
            items,
        }
    }

    /// The highlight asked for and those around it in the tray.
    fn window(&mut self, id: &str) -> Option<Opened> {
        let at = self.tray.iter().position(|each| each == id)?;
        let from = at.saturating_sub(EACH_SIDE);
        let to = (at + EACH_SIDE + 1).min(self.tray.len());
        let last = self.tray.len() - 1;
        let reels = (from..to)
            .map(|n| {
                let id = self.tray[n].clone();
                let kinds = self
                    .highlights
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| USUAL.to_vec());
                let title = ["Trips", "Food", "35mm"]
                    .get(n)
                    .map_or_else(|| format!("Highlight {}", n + 1), |title| (*title).into());
                self.reel(&id, &title, &kinds, (last - n) as i64)
            })
            .collect();
        Some(Opened { reels })
    }
}

/// Scripted implementation of [`Stories`]. Clones share the same state.
#[derive(Clone, Default)]
pub struct ScriptedStories {
    state: Arc<Mutex<State>>,
}

impl ScriptedStories {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        sync::lock(&self.state)
    }

    /// What the account has up, in order: nothing with none.
    pub fn with_stories(&self, kinds: &[Kind]) -> &Self {
        self.state().stories = kinds.to_vec();
        self
    }

    /// What the highlight `id` holds, in order.
    pub fn with_highlight(&self, id: &str, kinds: &[Kind]) -> &Self {
        self.state().highlights.insert(id.into(), kinds.to_vec());
        self
    }

    /// Simulates missing `ffmpeg` with `command` as install instruction.
    pub fn no_ffmpeg(&self, command: impl Into<String>) -> &Self {
        self.state().ffmpeg_missing = Some(command.into());
        self
    }

    /// Makes every `open` fail with `err`.
    pub fn open_fails(&self, err: Option<StoriesError>) -> &Self {
        self.state().open_fails = err;
        self
    }

    /// Makes every `more` fail with `err`.
    pub fn more_fails(&self, err: Option<StoriesError>) -> &Self {
        self.state().more_fails = err;
        self
    }

    /// Makes the next `prepare` of the item numbered `id` fail with `err`.
    pub fn prepare_fails(&self, id: usize, err: StoriesError) -> &Self {
        self.state().prepare_fails.insert(id, err);
        self
    }

    /// Overrides the outcome of `save`.
    pub fn save_outcome(&self, outcome: Option<Result<Saved, StoriesError>>) -> &Self {
        self.state().save_outcome = outcome;
        self
    }

    /// Overrides the outcome of `save_all`.
    pub fn save_all_outcome(&self, outcome: Option<Result<SavedAll, StoriesError>>) -> &Self {
        self.state().save_all_outcome = outcome;
        self
    }

    /// Every photo is shown from `file`.
    pub fn photo(&self, file: PathBuf) -> &Self {
        self.state().photo = Some(file);
        self
    }

    /// Holds `open` and `more` answers until [`Self::release`].
    /// Refuses every like with `why`, or none.
    /// Answers each story looked at as marked seen, as with Incognito off.
    pub fn seen_sent(&self, sent: bool) -> &Self {
        self.state().seen_sent = sent;
        self
    }

    pub fn like_refused(&self, why: Option<FeedUnread>) -> &Self {
        self.state().like_refused = why;
        self
    }

    pub fn hold_open(&self, hold: bool) -> &Self {
        self.state().holding_open = hold;
        self
    }

    /// Holds `prepare` answers until [`Self::release`].
    pub fn hold_prepare(&self, hold: bool) -> &Self {
        self.state().holding_prepare = hold;
        self
    }

    /// Holds `save_all` answers until [`Self::release`].
    pub fn hold_save_all(&self, hold: bool) -> &Self {
        self.state().holding_save_all = hold;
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
    pub fn asked(&self) -> Vec<StoriesAsked> {
        self.state().asked.clone()
    }

    /// Forgets what was asked so far.
    pub fn forget_asked(&self) {
        self.state().asked.clear();
    }

    /// Whether the last download of more than one item was told to stop.
    pub fn save_all_stopped(&self) -> bool {
        self.state()
            .save_all_stop
            .as_ref()
            .is_some_and(CancelToken::is_canceled)
    }

    /// Answers through `produce`, at once or when the test lets it.
    fn answer<T: Send + 'static>(
        &self,
        hold: bool,
        produce: impl FnOnce(&mut State) -> T + Send + 'static,
    ) -> Answer<T> {
        let (tx, rx) = oneshot::channel();
        let this = self.clone();
        let run = move || {
            let value = produce(&mut this.state());
            let _ = tx.send(value);
        };
        if hold {
            self.state().held.push(Box::new(run));
        } else {
            run();
        }
        rx
    }
}

struct ScriptedOpener {
    state: Arc<Mutex<State>>,
}

impl ScriptedOpener {
    fn meta_for(&self, id: u64) -> Result<ReelMeta> {
        sync::lock(&self.state)
            .prepared
            .get(&id)
            .copied()
            .ok_or_else(|| anyhow!("unknown scripted story {id}"))
    }
}

impl MediaOpener for ScriptedOpener {
    fn meta(&self, reel: u64) -> Option<ReelMeta> {
        self.meta_for(reel).ok()
    }

    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
        let meta = self.meta_for(req.reel)?;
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
        Ok(StillVideo::opened(reel, decode, from, self.meta_for(reel)?))
    }

    fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
        Ok(StillAudio::opened(rate, from, self.meta_for(reel)?))
    }
}

impl Stories for ScriptedStories {
    fn check_ffmpeg(&self) -> Result<(), String> {
        let mut s = self.state();
        s.asked.push(StoriesAsked::CheckFfmpeg);
        match &s.ffmpeg_missing {
            Some(command) => Err(command.clone()),
            None => Ok(()),
        }
    }

    fn opener(&self) -> Arc<dyn MediaOpener> {
        Arc::new(ScriptedOpener {
            state: Arc::clone(&self.state),
        })
    }

    fn open(
        &self,
        who: Named,
        viewer: Pk,
        on: Open,
        tray: Vec<String>,
    ) -> Answer<Result<Opened, StoriesError>> {
        let hold = {
            let mut s = self.state();
            s.asked.push(StoriesAsked::Open {
                who: who.pk,
                viewer,
                on: on.clone(),
                tray: tray.clone(),
            });
            s.who = Some(who.clone());
            s.tray = tray;
            s.ids.clear();
            s.items.clear();
            s.titles.clear();
            s.prepared.clear();
            s.holding_open
        };
        self.answer(hold, move |s| {
            if let Some(err) = s.open_fails.clone() {
                return Err(err);
            }
            match on {
                Open::Stories => {
                    let kinds = s.stories.clone();
                    if kinds.is_empty() {
                        return Ok(Opened::default());
                    }
                    let id = who.pk.to_string();
                    Ok(Opened {
                        reels: vec![s.reel(&id, "", &kinds, 0)],
                    })
                }
                Open::Highlight(id) => s
                    .window(&id)
                    .ok_or_else(|| StoriesError::Failed("not of the tray".into())),
            }
        })
    }

    fn more(&self, id: String) -> Answer<Result<Opened, StoriesError>> {
        let hold = {
            let mut s = self.state();
            s.asked.push(StoriesAsked::More(id.clone()));
            s.holding_open
        };
        self.answer(hold, move |s| {
            if let Some(err) = s.more_fails.clone() {
                return Err(err);
            }
            s.window(&id)
                .ok_or_else(|| StoriesError::Failed("not of the tray".into()))
        })
    }

    fn prepare(&self, id: StoryId) -> Answer<Result<Shown, StoriesError>> {
        let hold = {
            let mut s = self.state();
            s.asked.push(StoriesAsked::Prepare(id));
            s.holding_prepare
        };
        self.answer(hold, move |s| {
            if let Some(err) = s.prepare_fails.remove(&(id.get() as usize)) {
                return Err(err);
            }
            let Some(item) = s.items.get(&id.get()).cloned() else {
                return Err(StoriesError::Failed("missing".into()));
            };
            if !item.video {
                let file = s
                    .photo
                    .clone()
                    .unwrap_or_else(|| PathBuf::from(format!("story-{}.pic", id.get())));
                return Ok(Shown::Photo(file));
            }
            if let Some(command) = s.ffmpeg_missing.clone() {
                return Ok(Shown::Cover {
                    file: s.photo.clone(),
                    command,
                });
            }
            s.prepared
                .insert(id.get(), synthetic_meta(item.lasts, Some((1080, 1920))));
            Ok(Shown::Video {
                has_audio: item.sound,
            })
        })
    }

    fn save(&self, id: StoryId, folder: PathBuf) -> Answer<Result<Saved, StoriesError>> {
        let mut s = self.state();
        s.asked.push(StoriesAsked::Save(id, folder.clone()));
        if let Some(outcome) = s.save_outcome.clone() {
            return answered(outcome);
        }
        let Some(item) = s.items.get(&id.get()).cloned() else {
            return answered(Err(StoriesError::Failed("missing".into())));
        };
        let name = format!(
            "story-{}.{}",
            item.media,
            if item.video { "mp4" } else { "jpg" }
        );
        if !s.saved.insert((id.get(), folder)) {
            return answered(Ok(Saved::AlreadySaved { name }));
        }
        answered(Ok(Saved::Saved { name }))
    }

    fn save_all(
        &self,
        what: Whole,
        folder: PathBuf,
        stop: CancelToken,
    ) -> Answer<Result<SavedAll, StoriesError>> {
        let hold = {
            let mut s = self.state();
            s.asked.push(StoriesAsked::SaveAll(what.clone(), folder));
            s.save_all_stop = Some(stop);
            s.holding_save_all
        };
        self.answer(hold, move |s| {
            if let Some(outcome) = s.save_all_outcome.clone() {
                return outcome;
            }
            let saved = match &what {
                Whole::Reel(id) => s.ids.keys().filter(|(reel, _)| reel == id).count(),
                Whole::Tray => s.tray.len() * USUAL.len(),
            };
            Ok(SavedAll {
                saved,
                already: 0,
                failed: 0,
            })
        })
    }

    fn like(&self, id: StoryId, wanted: bool) -> Answer<Result<bool, FeedUnread>> {
        let mut s = self.state();
        s.asked.push(StoriesAsked::Like(id, wanted));
        if let Some(why) = s.like_refused.clone() {
            return answered(Err(why));
        }
        let Some(item) = s
            .items
            .get_mut(&id.get())
            .filter(|item| item.liked.is_some())
        else {
            return answered(Err(FeedUnread::Failed(String::new())));
        };
        item.liked = Some(wanted);
        if wanted {
            s.liked.insert(id.get());
        } else {
            s.liked.remove(&id.get());
        }
        answered(Ok(wanted))
    }

    fn looked_at(&self, id: StoryId, played: Option<bool>) -> Answer<bool> {
        let mut s = self.state();
        s.asked.push(StoriesAsked::LookedAt(id, played));
        answered(s.seen_sent)
    }

    fn close(&self) {
        let mut s = self.state();
        s.asked.push(StoriesAsked::Close);
        s.who = None;
        s.tray.clear();
        s.ids.clear();
        s.items.clear();
        s.prepared.clear();
    }
}

impl Scripted {
    /// The scripted story viewer, so a test can say what an account has up,
    /// make calls fail, or read back what the viewer asked.
    pub fn stories_script(&self) -> Arc<ScriptedStories> {
        Arc::clone(&self.state().stories)
    }
}

impl Scripted {
    /// What the preferences kept say of stories going on by themselves,
    /// before the app reads them.
    pub fn stories_advance(&self, on: bool) -> &Self {
        self.state().stories_advance = on;
        self
    }
}

impl StoriesBackend for Scripted {
    fn stories(&self) -> Arc<dyn Stories> {
        Arc::clone(&self.state().stories) as Arc<dyn Stories>
    }

    fn remember_stories_advance(&self, on: bool) {
        let mut state = self.state();
        state.asked.push(Asked::RememberStoriesAdvance(on));
        state.stories_advance = on;
    }
}
