//! The engine's Reels backend: drives `snob_engine::reels::{Feed, fetch,
//! played}` and `snob_engine::ffmpeg::play` on the app's Tokio runtime and
//! exposes only opaque [`ReelId`]s, display metadata and a [`MediaOpener`] to
//! the desktop views.
//!
//! **Nothing here invents a request**: every feed page, play report and media
//! fetch goes through `snob_engine::reels` on the account's `App`. Leaving
//! the section, signing out or switching accounts cancels in-flight work and
//! clears every scratch file (`Fetcher::clear`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Result, anyhow};
use snob_core::Pk;
use snob_engine::ffmpeg::Ffmpeg;
use snob_engine::ffmpeg::play::{FrameRate, Source, When};
use snob_engine::log;
use snob_engine::reels::{Feed, Reel, ShownReel, fetch};
use snob_ig::pace::CancelToken;
use snob_ig::shortcode::MediaPk;
use snob_store::paths::AppPaths;
use snob_store::secrets::SecretStore;

use super::{in_use, opened, unread};
use crate::backend::reels::{FeedUpdate, PlayStart, Prepared, ReelId, ReelItem, Reels, ReelsError};
#[cfg(feature = "testing")]
use crate::backend::reels::{StillAudio, StillVideo, synthetic_meta};
use crate::backend::{Answer, Unread};
use crate::player::{
    AudioStream, FfmpegReel, MediaOpener, OpenRequest, OpenedPair, OpenedVideo, ReelMeta,
};
use crate::runtime::Runtime;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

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

impl PreparedSource {
    fn meta(&self) -> ReelMeta {
        match self {
            Self::Ffmpeg { reel, .. } => ReelMeta {
                width: reel.source.width,
                height: reel.source.height,
                rate: reel.source.rate,
                duration: reel.duration,
                bt709: reel.bt709,
            },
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
                let ffmpeg =
                    Ffmpeg::find(None).ok_or_else(|| anyhow!("ffmpeg is not available"))?;
                let sound = if has_audio { req.sound } else { None };
                let playing = ffmpeg.play(&reel.source, req.from, req.decode, req.when, sound)?;
                Ok(OpenedPair {
                    video: OpenedVideo::from_ffmpeg(playing.video, reel.bt709),
                    audio: playing.audio.map(AudioStream::from_ffmpeg),
                    meta: ReelMeta {
                        width: reel.source.width,
                        height: reel.source.height,
                        rate: reel.source.rate,
                        duration: reel.duration,
                        bt709: reel.bt709,
                    },
                })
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
                let ffmpeg =
                    Ffmpeg::find(None).ok_or_else(|| anyhow!("ffmpeg is not available"))?;
                let video = ffmpeg.video(&entry.source, from, decode, when)?;
                Ok(OpenedVideo::from_ffmpeg(video, entry.bt709))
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
                let ffmpeg =
                    Ffmpeg::find(None).ok_or_else(|| anyhow!("ffmpeg is not available"))?;
                let audio = ffmpeg.audio(&entry.source, from, rate)?;
                Ok(AudioStream::from_ffmpeg(audio))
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
    fetcher: Option<fetch::Fetcher>,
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
            fetcher: None,
            scratch_dir,
            cancel: CancelToken::default(),
        }
    }

    fn reset(&mut self) {
        self.era += 1;
        self.cancel.cancel();
        self.cancel = CancelToken::default();
        self.viewer = None;
        self.feed = Feed::new();
        self.shown.clear();
        self.chosen.clear();
        if let Some(mut fetcher) = self.fetcher.take() {
            fetcher.clear();
        }
        let _ = std::fs::remove_dir_all(&self.scratch_dir);
    }
}

/// Engine-backed implementation of [`Reels`].
#[derive(Clone)]
pub(super) struct EngineReels {
    runtime: Arc<Runtime>,
    paths: AppPaths,
    secrets: SecretStore,
    visit: Arc<Mutex<Visit>>,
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
        like_count: (!counts_disabled).then_some(media.like_count).flatten(),
        comment_count: media.comment_count,
        counts_disabled,
    }
}

fn from_unread(err: Unread) -> ReelsError {
    match err {
        Unread::NoSession => ReelsError::NoSession,
        Unread::Paused(until) => ReelsError::Paused(until),
        Unread::Failed(id) => ReelsError::Failed(id),
        Unread::Hidden | Unread::Nobody => ReelsError::Failed(String::new()),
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
        if self.still_reels && std::env::var_os(snob_engine::ffmpeg::ENV).is_none() {
            return Ok(());
        }
        Err(snob_engine::ffmpeg::how_to_install().to_string())
    }

    fn opener(&self) -> Arc<dyn MediaOpener> {
        Arc::new(EngineOpener {
            sources: Arc::clone(&self.sources),
        })
    }

    fn enter(&self) -> Answer<Result<FeedUpdate, ReelsError>> {
        if let Err(command) = self.check_ffmpeg() {
            return crate::backend::answered(Err(ReelsError::NoFfmpeg { command }));
        }
        let this = self.clone();
        self.runtime.run(move || async move {
            let (era, cancel, want) = {
                let mut v = lock(&this.visit);
                v.reset();
                lock(&this.sources).clear();
                let want = v.feed.start();
                (v.era, v.cancel.clone(), want)
            };
            let (viewer, app) =
                opened(&this.paths, &this.secrets, Some(cancel), None).map_err(from_unread)?;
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
                let answer = want.send(app.client()).await;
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
        let this = self.clone();
        self.runtime.run(move || async move {
            let (era, viewer, cancel, want) = {
                let mut v = lock(&this.visit);
                let Some((shown, want)) = v.feed.make_current(at) else {
                    return Ok(None);
                };
                v.shown.insert(shown.pk().get(), shown);
                // Keep only the nearest KEPT reels' scratch files.
                let nearest: Vec<MediaPk> = [at.checked_sub(1), Some(at), at.checked_add(1)]
                    .into_iter()
                    .flatten()
                    .filter_map(|idx| v.feed.loaded().get(idx).map(Reel::pk))
                    .collect();
                if let Some(fetcher) = &mut v.fetcher {
                    fetcher.keep_only(&nearest);
                }
                let kept_ids: Vec<u64> = nearest.iter().map(|pk| pk.get()).collect();
                v.chosen.retain(|id, _| kept_ids.contains(id));
                lock(&this.sources).retain(|id, _| kept_ids.contains(id));
                (v.era, v.viewer, v.cancel.clone(), want)
            };
            let Some(mut want) = want else {
                return Ok(None);
            };
            let (viewer, app) = match viewer {
                Some(_) => {
                    opened(&this.paths, &this.secrets, Some(cancel), None).map_err(from_unread)?
                }
                None => return Err(ReelsError::NoSession),
            };
            loop {
                let answer = want.send(app.client()).await;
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
        let this = self.clone();
        self.runtime.run(move || async move {
            let (era, cancel, reel, prev_chosen, from_addr) = {
                let v = lock(&this.visit);
                let Some(reel) = v.feed.loaded().get(at).cloned() else {
                    return Err(ReelsError::Failed(String::new()));
                };
                let prev = v.chosen.get(&reel.pk().get()).cloned();
                let from = v.feed.current_address().unwrap_or_else(|| reel.address());
                (v.era, v.cancel.clone(), reel, prev, from)
            };
            let id = ReelId(reel.pk().get());
            let decode = fetch::Size {
                width: column.0.max(2),
                height: column.1.max(2),
            };
            let (viewer, app) =
                opened(&this.paths, &this.secrets, Some(cancel), None).map_err(from_unread)?;

            // Refresh addresses older than REFRESH_AFTER before fetching.
            let age_ms = snob_core::clock::now_ms()
                .get()
                .saturating_sub(reel.served_at().get());
            let reel = if age_ms >= fetch::REFRESH_AFTER.as_millis() as i64 {
                match fetch::refreshed(app.client(), &reel, &from_addr).await {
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
                                poster: None,
                                has_audio: prev.audio.is_some(),
                            });
                        }
                        prev
                    }
                },
                None => fetch::tracks(&reel, decode)
                    .ok_or_else(|| ReelsError::Failed(log::failed(&anyhow!("no video tracks"))))?,
            };

            // Move the fetcher out across the await so the visit lock is never
            // held across network I/O.
            let mut fetcher = {
                let mut v = lock(&this.visit);
                if v.era != era {
                    return Err(ReelsError::Failed(String::new()));
                }
                match v.fetcher.take() {
                    Some(f) => f,
                    None => fetch::Fetcher::new(app.client(), v.scratch_dir.clone())
                        .map_err(|e| ReelsError::Failed(log::failed(&e)))?,
                }
            };
            let fetched = fetcher.fetch(app.client(), &reel, &chosen).await;
            {
                let mut v = lock(&this.visit);
                if v.era == era {
                    v.fetcher = Some(fetcher);
                } else {
                    fetcher.clear();
                    return Err(ReelsError::Failed(String::new()));
                }
            }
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
            Ok(Prepared {
                id,
                poster: None,
                has_audio,
            })
        })
    }

    fn played(&self, id: ReelId, start: PlayStart) -> Answer<Result<(), ReelsError>> {
        let this = self.clone();
        self.runtime.run(move || async move {
            let (era, cancel, play) = {
                let mut v = lock(&this.visit);
                let Some(shown) = v.shown.get(&id.get()).cloned() else {
                    return Ok(());
                };
                let ig_start = snob_ig::web::PlayStart {
                    muted: start.muted,
                    start_ms: start.start_ms,
                    played_ms: start.played_ms,
                };
                let Some(play) = v.feed.presented(&shown, ig_start) else {
                    return Ok(());
                };
                (v.era, v.cancel.clone(), play)
            };
            let Some(viewer) = in_use(&this.paths) else {
                return Err(ReelsError::NoSession);
            };
            let (_, app) =
                opened(&this.paths, &this.secrets, Some(cancel), None).map_err(from_unread)?;
            let sent = play.send(app.client()).await;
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

    fn leave(&self) {
        lock(&self.visit).reset();
        lock(&self.sources).clear();
    }
}
