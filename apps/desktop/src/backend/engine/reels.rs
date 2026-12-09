//! The engine's Reels backend: drives `snob_engine::reels::{Feed, fetch,
//! played}` and `snob_engine::ffmpeg::play` on the app's Tokio runtime and
//! exposes only opaque [`ReelId`]s, display metadata and a [`MediaOpener`] to
//! the desktop views.
//!
//! **Nothing here invents a request**: every feed page, play report and media
//! fetch goes through `snob_engine::reels` on the account's `Acting`. Leaving
//! the section, signing out or switching accounts cancels in-flight work and
//! clears every scratch file (`Fetcher::clear`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use snob_core::{Epoch, Pk};
use snob_engine::actions::writes::like::{self, Heart, Press};
use snob_engine::api::CancelToken;
use snob_engine::foundations::shortcode::{CommentPk, MediaPk};
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::platform::ffmpeg::play::{FrameRate, Source, When};
use snob_engine::platform::ffmpeg::{self, Ffmpeg};
use snob_engine::platform::log;
use snob_engine::platform::system::sync::lock;
use snob_engine::reels::comments::{Comments, ReelComment, Thread};
use snob_engine::reels::{Feed, Reel, ShownReel, fetch, save};

use super::{Engine, opened_as, unread};
use crate::backend::reels::{
    CommentId, CommentItem, CommentsPage, FeedUpdate, KEPT_BEHIND, Liked, PlayStart, Prepared,
    ReelId, ReelItem, Reels, ReelsError, RepliesPage, Saved,
};
#[cfg(feature = "testing")]
use crate::backend::reels::{StillAudio, StillVideo, synthetic_meta};
use crate::backend::{Answer, ReelsBackend, Unread};
use crate::player::read::{ffmpeg_meta, open_ffmpeg_audio, open_ffmpeg_pair, open_ffmpeg_video};
use crate::player::{
    AudioStream, FfmpegReel, MediaOpener, OpenRequest, OpenedPair, OpenedVideo, ReelMeta,
};
use crate::runtime::Runtime;
use crate::state::prefs::Prefs;

/// Prepared playback source for one reel in this visit.
#[derive(Clone)]
enum PreparedSource {
    Ffmpeg {
        reel: FfmpegReel,
        has_audio: bool,
    },
    #[cfg(feature = "testing")]
    Still {
        meta: ReelMeta,
        has_audio: bool,
    },
}

fn find_ffmpeg() -> Result<Ffmpeg> {
    Ffmpeg::find(None).ok_or_else(|| anyhow!("ffmpeg is not available"))
}

impl PreparedSource {
    fn meta(&self) -> ReelMeta {
        match self {
            Self::Ffmpeg { reel, .. } => ffmpeg_meta(reel),
            #[cfg(feature = "testing")]
            Self::Still { meta, .. } => *meta,
        }
    }
}

/// Dynamic [`MediaOpener`] backed by the reels prepared for the current visit.
struct EngineOpener {
    sources: Arc<Mutex<HashMap<u64, PreparedSource>>>,
}

impl MediaOpener for EngineOpener {
    fn meta(&self, reel: u64) -> Option<ReelMeta> {
        lock(&self.sources).get(&reel).map(PreparedSource::meta)
    }

    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
        let entry = lock(&self.sources)
            .get(&req.reel)
            .cloned()
            .ok_or_else(|| anyhow!("reel {} is not prepared", req.reel))?;
        match entry {
            PreparedSource::Ffmpeg { reel, has_audio } => {
                let ffmpeg = find_ffmpeg()?;
                let sound = if has_audio { req.sound } else { None };
                open_ffmpeg_pair(&ffmpeg, &reel, OpenRequest { sound, ..req })
            }
            #[cfg(feature = "testing")]
            PreparedSource::Still { meta, has_audio } => {
                let video = StillVideo::opened(req.reel, req.decode, req.from, meta);
                let audio = if has_audio {
                    req.sound
                        .map(|rate| StillAudio::opened(rate, req.from, meta))
                } else {
                    None
                };
                Ok(OpenedPair { video, audio, meta })
            }
        }
    }

    fn open_video(
        &self,
        reel: u64,
        from: u64,
        decode: (u32, u32),
        when: When,
    ) -> Result<OpenedVideo> {
        let entry = lock(&self.sources)
            .get(&reel)
            .cloned()
            .ok_or_else(|| anyhow!("reel {reel} is not prepared"))?;
        match entry {
            PreparedSource::Ffmpeg { reel: entry, .. } => {
                open_ffmpeg_video(&find_ffmpeg()?, &entry, from, decode, when)
            }
            #[cfg(feature = "testing")]
            PreparedSource::Still { meta, .. } => Ok(StillVideo::opened(reel, decode, from, meta)),
        }
    }

    fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
        let entry = lock(&self.sources)
            .get(&reel)
            .cloned()
            .ok_or_else(|| anyhow!("reel {reel} is not prepared"))?;
        match entry {
            PreparedSource::Ffmpeg {
                reel: entry,
                has_audio,
            } => {
                if !has_audio {
                    return Err(anyhow!("reel {reel} has no audio track"));
                }
                open_ffmpeg_audio(&find_ffmpeg()?, &entry, from, rate)
            }
            #[cfg(feature = "testing")]
            PreparedSource::Still { meta, has_audio } => {
                if !has_audio {
                    return Err(anyhow!("reel {reel} has no audio track"));
                }
                Ok(StillAudio::opened(rate, from, meta))
            }
        }
    }
}

/// Active Reels visit state kept inside [`EngineReels`].
struct Visit {
    era: u64,
    viewer: Option<Pk>,
    feed: Feed,
    shown: HashMap<u64, ShownReel>,
    chosen: HashMap<u64, fetch::Chosen>,
    comments: HashMap<u64, Comments>,
    scratch_dir: PathBuf,
    cancel: CancelToken,
}

impl Visit {
    fn new(scratch_dir: PathBuf) -> Self {
        Self {
            era: 0,
            viewer: None,
            feed: Feed::new(),
            shown: HashMap::new(),
            chosen: HashMap::new(),
            comments: HashMap::new(),
            scratch_dir,
            cancel: CancelToken::default(),
        }
    }

    /// A visit of its own, its era moved on. **Its scratch directory is
    /// emptied by the caller once the visit's lock is let go of**: a press of
    /// a heart on the window's thread never waits on the disk.
    fn reset(&mut self) {
        self.era += 1;
        self.cancel.cancel();
        self.cancel = CancelToken::default();
        self.viewer = None;
        self.feed = Feed::new();
        self.shown.clear();
        self.chosen.clear();
        self.comments.clear();
    }

    /// A heart for the reel `id` as this visit holds it, Instagram having
    /// last said `said` of it: none when the visit does not hold the reel.
    fn heart_of(&self, id: ReelId, said: Option<bool>) -> Result<Heart, ReelsError> {
        let Some(reel) = self.feed.loaded().iter().find(|r| r.pk().get() == id.get()) else {
            return Err(ReelsError::Failed(String::new()));
        };
        let Some(liked_reel) = reel.liked() else {
            return Err(ReelsError::Failed(log::failed(&anyhow!(
                "reel has no like seed"
            ))));
        };
        Ok(Heart::new(
            liked_reel,
            reel.address(),
            said.or(reel.has_liked()),
        ))
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        self.cancel.cancel();
        let _ = std::fs::remove_dir_all(&self.scratch_dir);
    }
}

/// What the likes of a reel in flight came to, once none is.
type Settled = tokio::sync::watch::Sender<Option<Result<bool, ReelsError>>>;

/// A reel's heart (`like::Heart`), which keeps **at most one like of the
/// reel in flight, whoever asks**: a like asked meanwhile is only what is
/// wanted, sent once the one in flight is answered if it still differs
/// from what Instagram said, and every call is answered with what Instagram
/// said once none is in flight.
struct Hearted {
    heart: Heart,
    settled: Arc<Settled>,
    /// The visit whose item and address its likes are sent from: **never
    /// one of a visit before**, whose document the reel may not be on.
    era: u64,
}

/// Engine-backed implementation of [`Reels`].
#[derive(Clone)]
pub(super) struct EngineReels {
    runtime: Arc<Runtime>,
    paths: AppPaths,
    secrets: SecretStore,
    visit: Arc<Mutex<Visit>>,
    /// The hearts of the visit's reels, by the account liking and the
    /// reel's media pk, and those of a visit before with a like still in
    /// flight: **kept apart from the visit**, so leaving does not let a
    /// second like of a reel go beside the first.
    hearts: Arc<Mutex<HashMap<(Pk, u64), Hearted>>>,
    /// One fetcher per visit era, serialized across concurrent `prepare` and
    /// `keep_only` calls so a second fetch never drops the first's scratch files.
    fetcher: Arc<tokio::sync::Mutex<Option<(u64, fetch::Fetcher)>>>,
    sources: Arc<Mutex<HashMap<u64, PreparedSource>>>,
    #[cfg(feature = "testing")]
    still_reels: bool,
}

impl EngineReels {
    pub(super) fn new(runtime: Arc<Runtime>, paths: AppPaths, secrets: SecretStore) -> Self {
        let scratch_dir = paths
            .stories_root()
            .join(format!("reels-{}", std::process::id()));
        Self {
            runtime,
            paths,
            secrets,
            visit: Arc::new(Mutex::new(Visit::new(scratch_dir))),
            hearts: Arc::new(Mutex::new(HashMap::new())),
            fetcher: Arc::new(tokio::sync::Mutex::new(None)),
            sources: Arc::new(Mutex::new(HashMap::new())),
            #[cfg(feature = "testing")]
            still_reels: false,
        }
    }

    #[cfg(feature = "testing")]
    pub(super) fn still_reels(mut self) -> Self {
        self.still_reels = true;
        self
    }

    /// The reel at `at`, when its files are on disk at a size `column`
    /// takes and its streams can be opened: a reel come back to opens at
    /// once, without the account opened again or its addresses read again.
    fn already_prepared(&self, at: usize, column: (u32, u32)) -> Option<Prepared> {
        let v = lock(&self.visit);
        let reel = v.feed.loaded().get(at)?;
        let id = reel.pk().get();
        let chosen = v.chosen.get(&id)?;
        let decode = fetch::Size {
            width: column.0.max(2),
            height: column.1.max(2),
        };
        if fetch::chosen_again(reel, chosen, decode).is_some()
            || !lock(&self.sources).contains_key(&id)
        {
            return None;
        }
        Some(Prepared {
            id: ReelId(id),
            has_audio: chosen.audio.is_some(),
        })
    }

    /// Forgets the hearts of the visit left, but those with a like in
    /// flight.
    fn let_go_of_hearts(&self) {
        lock(&self.hearts).retain(|_, hearted| hearted.heart.in_flight());
    }

    /// Sends `press`, then each like its answer leads to, as `viewer`, until
    /// the reel's heart has none in flight, and says what they came to to
    /// every call waiting on `settled`. **What comes back is Instagram's
    /// answer, or why none came**: nothing is answered for a like not sent.
    async fn send_likes(
        &self,
        id: ReelId,
        viewer: Pk,
        mut press: Press,
        settled: &Settled,
    ) -> Result<bool, ReelsError> {
        let refused = |err: ReelsError| {
            if let Some(hearted) = lock(&self.hearts).get_mut(&(viewer, id.get())) {
                hearted.heart.refused();
            }
            err
        };
        // No visit cancel token: leaving the screen never abandons a like.
        let came = match opened_as(&self.paths, &self.secrets, viewer, None, None) {
            Ok((viewer, app)) => loop {
                let said = match like::send(&app, press).await {
                    Ok(answer) => match answer.await {
                        Ok(said) => said,
                        Err(_) => break Err(refused(ReelsError::Failed(String::new()))),
                    },
                    Err(err) => break Err(refused(from_anyhow(&self.paths, viewer, err))),
                };
                let next = self.answered(id, viewer, &said);
                match (said, next) {
                    (Ok(_), Some(next)) => press = next,
                    (Ok(liked), None) => break Ok(liked),
                    (Err(err), _) => break Err(from_anyhow(&self.paths, viewer, err)),
                }
            },
            Err(err) => Err(refused(from_unread(err))),
        };
        settled.send_replace(Some(came.clone()));
        came
    }

    /// The like in flight of `id` answered `said`: the next like to send,
    /// if any, **from the visit going**. One wanted meanwhile on a heart of
    /// a visit before is sent from this visit's item, as this visit's
    /// heart; with no such item it is not sent, and the heart shows what
    /// Instagram said.
    fn answered(
        &self,
        id: ReelId,
        viewer: Pk,
        said: &Result<bool, snob_engine::foundations::ig::IgError>,
    ) -> Option<Press> {
        let v = lock(&self.visit);
        let mut hearts = lock(&self.hearts);
        let hearted = hearts.get_mut(&(viewer, id.get()))?;
        let next = hearted.heart.answered(said);
        if next.is_none() || (hearted.era == v.era && v.viewer == Some(viewer)) {
            return next;
        }
        let wanted = hearted.heart.shows();
        let fresh = (v.viewer == Some(viewer))
            .then(|| v.heart_of(id, hearted.heart.said()).ok())
            .flatten();
        match fresh {
            Some(mut heart) => {
                let press = heart.press(wanted);
                hearted.heart = heart;
                hearted.era = v.era;
                press
            }
            None => {
                hearted.heart.refused();
                None
            }
        }
    }

    fn snapshot(feed: &Feed) -> FeedUpdate {
        FeedUpdate {
            items: feed.loaded().iter().map(to_item).collect(),
            ended: feed.ended(),
        }
    }
}

/// Converts a `snob_engine::reels::Reel` into the opaque view item.
/// Never carries video URLs, tracking tokens, or play IDs.
fn to_item(reel: &Reel) -> ReelItem {
    let media = reel.media();
    let author = media
        .user
        .as_ref()
        .and_then(|u| u.username.as_deref())
        .map(snob_core::model::printable)
        .unwrap_or_default();
    let caption = media
        .caption
        .as_ref()
        .and_then(|c| c.text.as_deref())
        .map(snob_core::model::printable)
        .filter(|t| !t.trim().is_empty());
    let duration = media
        .video_duration
        .filter(|d| d.is_finite() && *d > 0.0)
        .map(Duration::from_secs_f64);
    let source_size = match (media.original_width, media.original_height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => Some((w, h)),
        _ => None,
    };
    let counts_disabled = media.like_and_view_counts_disabled.unwrap_or(false);
    ReelItem {
        id: ReelId(reel.pk().get()),
        code: reel.code(),
        author,
        caption,
        duration,
        source_size,
        has_audio: media.has_audio.unwrap_or(true),
        has_liked: reel.has_liked().unwrap_or(false),
        like_count: (!counts_disabled).then_some(media.like_count).flatten(),
        comment_count: media.comment_count,
        counts_disabled,
    }
}

fn to_comment_item(comment: &ReelComment) -> CommentItem {
    CommentItem {
        id: CommentId(comment.pk.get()),
        text: comment.text.clone(),
        username: comment.username.clone(),
        is_verified: comment.is_verified,
        created_at: comment.created_at.filter(|&s| s > 0).map(Epoch::new),
        likes: comment.likes,
        replies: comment.replies,
        edited: comment.edited,
    }
}

fn to_comments_page(id: ReelId, comments: &Comments) -> CommentsPage {
    CommentsPage {
        reel: id,
        count: comments.count(),
        disabled: comments.disabled(),
        comments: comments.comments().iter().map(to_comment_item).collect(),
        ended: comments.ended(),
    }
}

fn to_replies_page(comment: CommentId, thread: &Thread) -> RepliesPage {
    RepliesPage {
        comment,
        replies: thread.replies.iter().map(to_comment_item).collect(),
        more: thread.more,
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| path.display().to_string())
}

fn from_unread(err: Unread) -> ReelsError {
    match err {
        Unread::NoSession => ReelsError::NoSession,
        Unread::Paused(until) => ReelsError::Paused(until),
        Unread::Failed(id) => ReelsError::Failed(id),
        Unread::Hidden | Unread::Nobody | Unread::BlocksYou | Unread::Elsewhere => {
            ReelsError::Failed(String::new())
        }
    }
}

fn from_anyhow(paths: &AppPaths, viewer: Pk, err: impl Into<anyhow::Error>) -> ReelsError {
    from_unread(unread(paths, viewer, &err.into()))
}

fn frame_rate_of(chosen: &fetch::Chosen) -> FrameRate {
    let fps = chosen.frame_rate.unwrap_or(30.0);
    if (fps - 29.97).abs() < 0.05 {
        FrameRate::new(30_000, 1_001).expect("29.97")
    } else if (fps - 23.976).abs() < 0.05 {
        FrameRate::new(24_000, 1_001).expect("23.976")
    } else if (fps - 59.94).abs() < 0.05 {
        FrameRate::new(60_000, 1_001).expect("59.94")
    } else {
        let rounded = fps.round().clamp(1.0, 240.0) as u32;
        FrameRate::new(rounded, 1).expect("fps")
    }
}

impl Reels for EngineReels {
    fn check_ffmpeg(&self) -> Result<(), String> {
        if Ffmpeg::find(None).is_some() {
            return Ok(());
        }
        #[cfg(feature = "testing")]
        if self.still_reels && std::env::var_os(ffmpeg::ENV).is_none() {
            return Ok(());
        }
        Err(ffmpeg::install_command().to_string())
    }

    fn opener(&self) -> Arc<dyn MediaOpener> {
        Arc::new(EngineOpener {
            sources: Arc::clone(&self.sources),
        })
    }

    fn enter(&self, viewer: Pk) -> Answer<Result<FeedUpdate, ReelsError>> {
        if let Err(command) = self.check_ffmpeg() {
            return crate::backend::answered(Err(ReelsError::NoFfmpeg { command }));
        }
        let this = self.clone();
        self.runtime.run(move || async move {
            let (era, cancel, want, scratch_dir) = {
                let mut v = lock(&this.visit);
                v.reset();
                lock(&this.sources).clear();
                this.let_go_of_hearts();
                let want = v.feed.start();
                (v.era, v.cancel.clone(), want, v.scratch_dir.clone())
            };
            {
                let mut guard = this.fetcher.lock().await;
                if let Some((_, mut old)) = guard.take() {
                    old.clear();
                }
                let _ = std::fs::remove_dir_all(&scratch_dir);
            }
            let (viewer, app) = opened_as(&this.paths, &this.secrets, viewer, Some(cancel), None)
                .map_err(from_unread)?;
            {
                let mut v = lock(&this.visit);
                if v.era != era {
                    return Err(ReelsError::Failed(String::new()));
                }
                v.viewer = Some(viewer);
            }
            let Some(mut want) = want else {
                let v = lock(&this.visit);
                return Ok(Self::snapshot(&v.feed));
            };
            loop {
                let answer = want.send(&app).await;
                let mut v = lock(&this.visit);
                if v.era != era {
                    return Err(ReelsError::Failed(String::new()));
                }
                match v.feed.answered(&want, answer) {
                    Ok(Some(next)) => want = next,
                    Ok(None) => return Ok(Self::snapshot(&v.feed)),
                    Err(err) => return Err(from_anyhow(&this.paths, viewer, err)),
                }
            }
        })
    }

    fn make_current(&self, at: usize) -> Answer<Result<Option<FeedUpdate>, ReelsError>> {
        // Record `ShownReel` and trim in-memory sources synchronously before
        // returning so a back-to-back `prepare` or `played` call sees it even
        // when scheduled on another Tokio worker thread.
        let (era, viewer, cancel, nearest, want) = {
            let mut v = lock(&self.visit);
            let Some((shown, want)) = v.feed.make_current(at) else {
                return crate::backend::answered(Ok(None));
            };
            v.shown.insert(shown.pk().get(), shown);
            let nearest: Vec<MediaPk> = (at.saturating_sub(KEPT_BEHIND)..=at.saturating_add(1))
                .filter_map(|idx| v.feed.loaded().get(idx).map(Reel::pk))
                .collect();
            let kept_ids: Vec<u64> = nearest.iter().map(|pk| pk.get()).collect();
            v.chosen.retain(|id, _| kept_ids.contains(id));
            lock(&self.sources).retain(|id, _| kept_ids.contains(id));
            (v.era, v.viewer, v.cancel.clone(), nearest, want)
        };
        let this = self.clone();
        self.runtime.run(move || async move {
            {
                let mut guard = this.fetcher.lock().await;
                if let Some((f_era, fetcher)) = guard.as_mut()
                    && *f_era == era
                {
                    fetcher.keep_only(&nearest);
                }
            }
            let Some(mut want) = want else {
                return Ok(None);
            };
            let viewer = viewer.ok_or(ReelsError::NoSession)?;
            let (viewer, app) = opened_as(&this.paths, &this.secrets, viewer, Some(cancel), None)
                .map_err(from_unread)?;
            loop {
                let answer = want.send(&app).await;
                let mut v = lock(&this.visit);
                if v.era != era {
                    return Ok(None);
                }
                match v.feed.answered(&want, answer) {
                    Ok(Some(next)) => want = next,
                    Ok(None) => return Ok(Some(Self::snapshot(&v.feed))),
                    Err(err) => return Err(from_anyhow(&this.paths, viewer, err)),
                }
            }
        })
    }

    fn prepare(&self, at: usize, column: (u32, u32)) -> Answer<Result<Prepared, ReelsError>> {
        if let Some(ready) = self.already_prepared(at, column) {
            return crate::backend::answered(Ok(ready));
        }
        let this = self.clone();
        self.runtime.run(move || async move {
            let (era, viewer, cancel, reel, prev_chosen, from_addr) = {
                let v = lock(&this.visit);
                let Some(reel) = v.feed.loaded().get(at).cloned() else {
                    return Err(ReelsError::Failed(String::new()));
                };
                let prev = v.chosen.get(&reel.pk().get()).cloned();
                let from = v.feed.current_address().unwrap_or_else(|| reel.address());
                (v.era, v.viewer, v.cancel.clone(), reel, prev, from)
            };
            let id = ReelId(reel.pk().get());
            let decode = fetch::Size {
                width: column.0.max(2),
                height: column.1.max(2),
            };
            let viewer = viewer.ok_or(ReelsError::NoSession)?;
            let (viewer, app) = opened_as(&this.paths, &this.secrets, viewer, Some(cancel), None)
                .map_err(from_unread)?;

            // Refresh addresses older than REFRESH_AFTER before fetching.
            let age_ms = snob_core::clock::now_ms()
                .get()
                .saturating_sub(reel.served_at().get());
            let reel = if age_ms >= fetch::REFRESH_AFTER.as_millis() as i64 {
                match fetch::refreshed(&app, &reel, &from_addr).await {
                    Ok(fresh) => {
                        let mut v = lock(&this.visit);
                        if v.era == era {
                            v.feed.put_back(at, fresh.clone());
                        }
                        fresh
                    }
                    Err(err) => return Err(from_anyhow(&this.paths, viewer, err)),
                }
            } else {
                reel
            };

            let chosen = match prev_chosen {
                Some(prev) => match fetch::chosen_again(&reel, &prev, decode) {
                    Some(larger) => larger,
                    None => {
                        // Already fetched at an adequate or larger resolution.
                        if lock(&this.sources).contains_key(&id.get()) {
                            return Ok(Prepared {
                                id,
                                has_audio: prev.audio.is_some(),
                            });
                        }
                        prev
                    }
                },
                None => fetch::tracks(&reel, decode)
                    .ok_or_else(|| ReelsError::Failed(log::failed(&anyhow!("no video tracks"))))?,
            };

            // Serialize downloads through the single per-visit fetcher so two
            // concurrent `prepare` calls never create a second Fetcher whose
            // drop would wipe the first reel's scratch files.
            let fetched = {
                let mut guard = this.fetcher.lock().await;
                let scratch_dir = {
                    let v = lock(&this.visit);
                    if v.era != era {
                        return Err(ReelsError::Failed(String::new()));
                    }
                    v.scratch_dir.clone()
                };
                let same_era = guard.as_ref().is_some_and(|(f_era, _)| *f_era == era);
                if !same_era {
                    if let Some((_, mut old)) = guard.take() {
                        old.clear();
                    }
                    let created = fetch::Fetcher::new(&app, scratch_dir.clone())
                        .map_err(|e| ReelsError::Failed(log::failed(&e)))?;
                    *guard = Some((era, created));
                }
                let (_, fetcher) = guard.as_mut().expect("fetcher initialized for era");
                let fetched = fetcher.fetch(&app, &reel, &chosen).await;
                let still_same = lock(&this.visit).era == era;
                if !still_same {
                    if let Some((_, mut old)) = guard.take() {
                        old.clear();
                    }
                    let _ = std::fs::remove_dir_all(&scratch_dir);
                    return Err(ReelsError::Failed(String::new()));
                }
                fetched
            };
            let files = fetched.map_err(|err| from_anyhow(&this.paths, viewer, err))?;

            let has_audio = files.audio.is_some();
            let width = chosen
                .video
                .width
                .or(reel.media().original_width)
                .unwrap_or(1080);
            let height = chosen
                .video
                .height
                .or(reel.media().original_height)
                .unwrap_or(1920);
            let duration = chosen
                .duration_ms
                .map(Duration::from_millis)
                .or_else(|| {
                    reel.media()
                        .video_duration
                        .filter(|d| d.is_finite() && *d > 0.0)
                        .map(Duration::from_secs_f64)
                })
                .unwrap_or(Duration::from_secs(10));
            let rate = frame_rate_of(&chosen);

            #[cfg(feature = "testing")]
            let prepared_source = if this.still_reels {
                let mut meta = synthetic_meta(Some(duration), Some((width, height)));
                meta.rate = rate;
                PreparedSource::Still { meta, has_audio }
            } else {
                PreparedSource::Ffmpeg {
                    reel: FfmpegReel {
                        source: Source {
                            video: files.video,
                            audio: files.audio.unwrap_or_default(),
                            width,
                            height,
                            rate,
                        },
                        duration,
                        bt709: true,
                    },
                    has_audio,
                }
            };
            #[cfg(not(feature = "testing"))]
            let prepared_source = PreparedSource::Ffmpeg {
                reel: FfmpegReel {
                    source: Source {
                        video: files.video,
                        audio: files.audio.unwrap_or_default(),
                        width,
                        height,
                        rate,
                    },
                    duration,
                    bt709: true,
                },
                has_audio,
            };

            {
                let mut v = lock(&this.visit);
                if v.era != era {
                    return Err(ReelsError::Failed(String::new()));
                }
                v.chosen.insert(id.get(), chosen);
                lock(&this.sources).insert(id.get(), prepared_source);
            }
            Ok(Prepared { id, has_audio })
        })
    }

    fn played(&self, id: ReelId, start: PlayStart) -> Answer<Result<(), ReelsError>> {
        // Mint `Play` synchronously while `id` is still current so a fast step
        // to the next reel cannot clear `owed` before the async task runs.
        let (era, viewer, cancel, play) = {
            let mut v = lock(&self.visit);
            let Some(shown) = v.shown.get(&id.get()).cloned() else {
                return crate::backend::answered(Ok(()));
            };
            let ig_start = snob_engine::reels::PlayStart {
                muted: start.muted,
                start_ms: start.start_ms,
                played_ms: start.played_ms,
            };
            let Some(play) = v.feed.presented(&shown, ig_start) else {
                return crate::backend::answered(Ok(()));
            };
            (v.era, v.viewer, v.cancel.clone(), play)
        };
        let this = self.clone();
        self.runtime.run(move || async move {
            let viewer = viewer.ok_or(ReelsError::NoSession)?;
            let (viewer, app) = opened_as(&this.paths, &this.secrets, viewer, Some(cancel), None)
                .map_err(from_unread)?;
            let sent = play.send(&app).await;
            let mut v = lock(&this.visit);
            if v.era != era {
                return Ok(());
            }
            match v.feed.reported(sent) {
                Ok(()) => Ok(()),
                Err(err) => Err(from_anyhow(&this.paths, viewer, err)),
            }
        })
    }

    fn like(&self, id: ReelId, wanted: bool) -> Answer<Result<Liked, ReelsError>> {
        /// What a press of the reel's heart leads to.
        enum Then {
            /// The like to send, nothing being in flight.
            Send(Press, Arc<Settled>),
            /// One is in flight: what it comes to answers this too.
            Wait(tokio::sync::watch::Receiver<Option<Result<bool, ReelsError>>>),
        }
        let refused = |why| crate::backend::answered(Err(why));
        // **Pressed here, before anything runs**, so presses count in the
        // order they are asked for.
        let (viewer, then) = {
            let v = lock(&self.visit);
            // As the account the feed was entered as, or nobody.
            let Some(viewer) = v.viewer else {
                return refused(ReelsError::NoSession);
            };
            let mut hearts = lock(&self.hearts);
            let hearted = match hearts.entry((viewer, id.get())) {
                std::collections::hash_map::Entry::Occupied(kept) => {
                    let kept = kept.into_mut();
                    // A heart of a visit before with nothing in flight is
                    // made again from this visit's item, as Instagram last
                    // said of it.
                    if kept.era != v.era && !kept.heart.in_flight() {
                        match v.heart_of(id, kept.heart.said()) {
                            Ok(heart) => {
                                kept.heart = heart;
                                kept.era = v.era;
                            }
                            Err(why) => return refused(why),
                        }
                    }
                    kept
                }
                std::collections::hash_map::Entry::Vacant(none) => match v.heart_of(id, None) {
                    Ok(heart) => none.insert(Hearted {
                        heart,
                        settled: Arc::new(Settled::new(None)),
                        era: v.era,
                    }),
                    Err(why) => return refused(why),
                },
            };
            let in_flight = hearted.heart.in_flight();
            let then = match hearted.heart.press(wanted) {
                Some(press) => {
                    hearted.settled = Arc::new(Settled::new(None));
                    Then::Send(press, Arc::clone(&hearted.settled))
                }
                None if in_flight => Then::Wait(hearted.settled.subscribe()),
                // Pressed for what Instagram last said of it, nothing is
                // sent; a heart that knows nothing sends whatever is pressed.
                None => {
                    return match hearted.heart.said() {
                        Some(liked) => crate::backend::answered(Ok(Liked { id, liked })),
                        None => refused(ReelsError::Failed(String::new())),
                    };
                }
            };
            (viewer, then)
        };
        let this = self.clone();
        self.runtime.run(move || async move {
            let liked = match then {
                Then::Send(press, settled) => this.send_likes(id, viewer, press, &settled).await?,
                Then::Wait(mut came) => match came.wait_for(Option::is_some).await {
                    Ok(came) => came
                        .clone()
                        .unwrap_or(Err(ReelsError::Failed(String::new())))?,
                    Err(_) => return Err(ReelsError::Failed(String::new())),
                },
            };
            Ok(Liked { id, liked })
        })
    }

    fn comments(&self, id: ReelId) -> Answer<Result<CommentsPage, ReelsError>> {
        let this = self.clone();
        self.runtime.run(move || async move {
            let (era, viewer, cancel, want) = {
                let mut v = lock(&this.visit);
                let Some(reel) = v
                    .feed
                    .loaded()
                    .iter()
                    .find(|r| r.pk().get() == id.get())
                    .cloned()
                else {
                    return Err(ReelsError::Failed(String::new()));
                };
                let comments = v
                    .comments
                    .entry(id.get())
                    .or_insert_with(|| Comments::new(&reel));
                let Some(want) = comments.open() else {
                    return Ok(to_comments_page(id, comments));
                };
                (v.era, v.viewer, v.cancel.clone(), want)
            };
            let viewer = viewer.ok_or(ReelsError::NoSession)?;
            let (viewer, app) = opened_as(&this.paths, &this.secrets, viewer, Some(cancel), None)
                .map_err(from_unread)?;
            let answer = want.send(&app).await;
            let mut v = lock(&this.visit);
            if v.era != era {
                return Err(ReelsError::Failed(String::new()));
            }
            let Some(comments) = v.comments.get_mut(&id.get()) else {
                return Err(ReelsError::Failed(String::new()));
            };
            match comments.answered(&want, answer) {
                Ok(()) => Ok(to_comments_page(id, comments)),
                Err(err) => Err(from_anyhow(&this.paths, viewer, err)),
            }
        })
    }

    fn more_comments(
        &self,
        id: ReelId,
        at: usize,
    ) -> Answer<Result<Option<CommentsPage>, ReelsError>> {
        let this = self.clone();
        self.runtime.run(move || async move {
            let (era, viewer, cancel, want) = {
                let mut v = lock(&this.visit);
                let Some(comments) = v.comments.get_mut(&id.get()) else {
                    return Ok(None);
                };
                let Some(want) = comments.nearing(at) else {
                    return Ok(None);
                };
                (v.era, v.viewer, v.cancel.clone(), want)
            };
            let viewer = viewer.ok_or(ReelsError::NoSession)?;
            let (viewer, app) = opened_as(&this.paths, &this.secrets, viewer, Some(cancel), None)
                .map_err(from_unread)?;
            let answer = want.send(&app).await;
            let mut v = lock(&this.visit);
            if v.era != era {
                return Ok(None);
            }
            let Some(comments) = v.comments.get_mut(&id.get()) else {
                return Ok(None);
            };
            match comments.answered(&want, answer) {
                Ok(()) => Ok(Some(to_comments_page(id, comments))),
                Err(err) => Err(from_anyhow(&this.paths, viewer, err)),
            }
        })
    }

    fn replies(&self, id: ReelId, comment: CommentId) -> Answer<Result<RepliesPage, ReelsError>> {
        let this = self.clone();
        self.runtime.run(move || async move {
            let cpk = CommentPk::new(comment.get());
            let (era, viewer, cancel, want) = {
                let mut v = lock(&this.visit);
                let Some(comments) = v.comments.get_mut(&id.get()) else {
                    return Err(ReelsError::Failed(String::new()));
                };
                if let Some(thread) = comments.thread(cpk) {
                    return Ok(to_replies_page(comment, thread));
                }
                let Some(want) = comments.replies(cpk) else {
                    return Ok(RepliesPage {
                        comment,
                        replies: Vec::new(),
                        more: false,
                    });
                };
                (v.era, v.viewer, v.cancel.clone(), want)
            };
            let viewer = viewer.ok_or(ReelsError::NoSession)?;
            let (viewer, app) = opened_as(&this.paths, &this.secrets, viewer, Some(cancel), None)
                .map_err(from_unread)?;
            let answer = want.send(&app).await;
            let mut v = lock(&this.visit);
            if v.era != era {
                return Err(ReelsError::Failed(String::new()));
            }
            let Some(comments) = v.comments.get_mut(&id.get()) else {
                return Err(ReelsError::Failed(String::new()));
            };
            match comments.answered(&want, answer) {
                Ok(()) => Ok(comments
                    .thread(cpk)
                    .map(|thread| to_replies_page(comment, thread))
                    .unwrap_or(RepliesPage {
                        comment,
                        replies: Vec::new(),
                        more: false,
                    })),
                Err(err) => Err(from_anyhow(&this.paths, viewer, err)),
            }
        })
    }

    fn save(&self, id: ReelId, folder: PathBuf) -> Answer<Result<Saved, ReelsError>> {
        let this = self.clone();
        self.runtime.run(move || async move {
            let Some(ffmpeg) = Ffmpeg::find(None) else {
                return Err(ReelsError::NoFfmpeg {
                    command: ffmpeg::install_command().to_string(),
                });
            };
            let (viewer, cancel, reel, from) = {
                let v = lock(&this.visit);
                let Some(reel) = v
                    .feed
                    .loaded()
                    .iter()
                    .find(|r| r.pk().get() == id.get())
                    .cloned()
                else {
                    return Err(ReelsError::Failed(String::new()));
                };
                let from = v.feed.current_address().unwrap_or_else(|| reel.address());
                (v.viewer, v.cancel.clone(), reel, from)
            };
            let viewer = viewer.ok_or(ReelsError::NoSession)?;
            let (viewer, app) = opened_as(&this.paths, &this.secrets, viewer, Some(cancel), None)
                .map_err(from_unread)?;
            match save::save(&app, &reel, &from, Arc::new(ffmpeg), &folder).await {
                Ok(save::Outcome::Saved { path, .. }) => Ok(Saved::Saved {
                    name: file_name(&path),
                }),
                Ok(save::Outcome::AlreadySaved(path)) => Ok(Saved::AlreadySaved {
                    name: file_name(&path),
                }),
                Err(err) => Err(from_anyhow(&this.paths, viewer, err)),
            }
        })
    }

    fn leave(&self) {
        let (era, scratch_dir) = {
            let mut v = lock(&self.visit);
            v.reset();
            (v.era, v.scratch_dir.clone())
        };
        lock(&self.sources).clear();
        self.let_go_of_hearts();
        let_go_of(&self.fetcher, era, &self.runtime);
        let _ = std::fs::remove_dir_all(&scratch_dir);
    }
}

/// Lets go of the fetcher in `slot` when it is of a visit before `era`,
/// which removes its files (`Fetcher`'s drop): at once when nothing holds
/// it, else on `runtime` as soon as the fetch holding it lets go. **Leaving
/// always clears them**; a fetcher of the visit after is never touched.
fn let_go_of<T: Send + 'static>(
    slot: &Arc<tokio::sync::Mutex<Option<(u64, T)>>>,
    era: u64,
    runtime: &Runtime,
) {
    fn older<T>(kept: &mut Option<(u64, T)>, era: u64) {
        if kept.as_ref().is_some_and(|(of, _)| *of < era) {
            drop(kept.take());
        }
    }
    match slot.try_lock() {
        Ok(mut kept) => older(&mut kept, era),
        Err(_) => {
            let slot = Arc::clone(slot);
            drop(runtime.run(move || async move { older(&mut *slot.lock().await, era) }));
        }
    }
}

impl ReelsBackend for Engine {
    fn reels(&self) -> Arc<dyn Reels> {
        Arc::clone(&self.reels) as Arc<dyn Reels>
    }

    fn remember_reels_muted(&self, muted: bool) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            Prefs::change(&paths, |prefs| prefs.reels_muted = muted);
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    /// A fetcher's files, which say when they are let go of.
    struct Files(Arc<AtomicBool>);

    impl Drop for Files {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    type Slot = Arc<tokio::sync::Mutex<Option<(u64, Files)>>>;

    fn kept_by(era: u64) -> (Slot, Arc<AtomicBool>) {
        let cleared = Arc::new(AtomicBool::new(false));
        let slot = Arc::new(tokio::sync::Mutex::new(Some((
            era,
            Files(Arc::clone(&cleared)),
        ))));
        (slot, cleared)
    }

    #[test]
    fn leaving_while_a_fetch_holds_the_fetcher_clears_it_once_the_fetch_lets_go() {
        let runtime = Runtime::start().unwrap();
        let (slot, cleared) = kept_by(1);
        let fetching = slot.blocking_lock();

        let_go_of(&slot, 2, &runtime);
        assert!(!cleared.load(Ordering::SeqCst), "the fetch still holds it");

        drop(fetching);
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !cleared.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(cleared.load(Ordering::SeqCst), "its files went");
        assert!(slot.blocking_lock().is_none());
    }

    #[test]
    fn leaving_clears_a_fetcher_nothing_holds_at_once_and_never_one_of_the_visit_after() {
        let runtime = Runtime::start().unwrap();
        let (slot, cleared) = kept_by(1);
        let_go_of(&slot, 2, &runtime);
        assert!(cleared.load(Ordering::SeqCst));

        let (after, kept) = kept_by(2);
        let_go_of(&after, 2, &runtime);
        assert!(!kept.load(Ordering::SeqCst));
        assert!(after.blocking_lock().is_some());
    }
}
