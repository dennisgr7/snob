//! The story viewer on the engine: every read is `api::media::StoryViewer`,
//! every file it shows `api::media::Fetch` into scratch files of the visit's
//! own, the copy of the story shown kept by `api::media::KeepStory`, and a
//! download of more than that `api::media::DownloadStories`,
//! `api::media::DownloadHighlights` or `api::media::DownloadHighlightTray`,
//! and a story's like `api::writes::LikeStory`, on a person's press alone.
//!
//! **Only use cases are called here**, and none of them marks a story as
//! seen: what the person looked at is said through `snob_engine::looked`
//! alone, which this app's engine gives a pass to and which sends nothing
//! while Incognito is on. A view is handed opaque [`StoryId`]s, never an address: what each
//! stands for stays in the visit. Closing the viewer, signing out or
//! switching accounts ends what is in flight and removes every scratch
//! file; a call made as an account no longer in use is refused before
//! anything is sent.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use snob_core::Pk;
use snob_core::doc::media::HighlightRef;
use snob_core::doc::saved::Report;
use snob_core::doc::writes::StoryVerb;
use snob_engine::actions::fetch::To;
use snob_engine::actions::media::{self, Kind, Selection, Story, USUAL_RATE};
use snob_engine::actions::viewer;
use snob_engine::api::{self, Call, CancelToken, Who, Yes};
use snob_engine::local::paths::AppPaths;
use snob_engine::looked;
use snob_engine::platform::ffmpeg::play::Source;
use snob_engine::platform::ffmpeg::{self, Ffmpeg};
use snob_engine::platform::log;
use snob_engine::platform::system::sync::lock;

use super::playing::{EngineOpener, PreparedSource, Sources, frame_rate, from_unread};
use super::{Engine, acting_as, said_as};
use crate::backend::feed::FeedUnread;
#[cfg(feature = "testing")]
use crate::backend::reels::synthetic_meta;
use crate::backend::stories::{
    KEPT_FILES, Open, Opened, Saved, SavedAll, Shown, Song, Stories, StoriesError, StoryId,
    StoryItem, StoryReel, Whole, media_of,
};
use crate::backend::{Answer, StoriesBackend, answered};
use crate::player::{FfmpegReel, MediaOpener};
use crate::runtime::Runtime;
use crate::state::flow::Named;

/// How long a video is played for when nothing says how long it lasts: a
/// story's most (the 140 items of the captures of 2026-11-21 lasted 60 s at
/// most, and a story is cut at 60).
const LASTS_AT_MOST: Duration = Duration::from_secs(60);

/// One item of the visit: the story a [`StoryId`] stands for, and what was
/// fetched of it.
struct Kept {
    story: Story,
    /// The reel it is an item of, and its number in it, from 1.
    reel: String,
    number: usize,
    /// The copy fetched to show it, which a save keeps.
    fetched: Option<media::Shown>,
    /// What its view was answered, while its files are kept.
    shown: Option<Shown>,
    /// When it was last asked for, among the visit's items.
    used: u64,
}

struct Visit {
    era: u64,
    viewer: Option<Pk>,
    /// The account viewed: its name and its pk, as its page holds them.
    who: Option<(String, Pk)>,
    tray: Vec<String>,
    /// Each reel read, by its id: its title.
    titles: HashMap<String, String>,
    items: HashMap<u64, Kept>,
    /// The id handed out for each item, by its reel and its pk: a reel read
    /// again keeps its items' ids.
    ids: HashMap<(String, String), u64>,
    made: u64,
    used: u64,
    cancel: CancelToken,
    /// What stops the fetch of the item shown: one item's at a time.
    fetching: CancelToken,
    scratch: PathBuf,
}

impl Visit {
    fn new(scratch: PathBuf) -> Self {
        Self {
            era: 0,
            viewer: None,
            who: None,
            tray: Vec::new(),
            titles: HashMap::new(),
            items: HashMap::new(),
            ids: HashMap::new(),
            made: 0,
            used: 0,
            cancel: CancelToken::default(),
            fetching: CancelToken::default(),
            scratch,
        }
    }

    /// A visit of its own, what the one before had in flight let go of.
    /// Its scratch files are removed by the caller, off this lock.
    fn reset(&mut self) {
        self.era += 1;
        self.cancel.cancel();
        self.cancel = CancelToken::default();
        self.fetching.cancel();
        self.fetching = CancelToken::default();
        self.viewer = None;
        self.who = None;
        self.tray.clear();
        self.titles.clear();
        self.items.clear();
        self.ids.clear();
    }

    /// `reel` as a view shows it, its items kept under ids of this visit.
    fn take_in(&mut self, reel: &viewer::Reel) -> StoryReel {
        self.titles.insert(reel.id.clone(), reel.title.clone());
        let items = reel
            .items
            .iter()
            .enumerate()
            .map(|(at, story)| {
                let key = (reel.id.clone(), story.pk.clone());
                let id = match self.ids.get(&key) {
                    Some(id) => *id,
                    None => {
                        self.made += 1;
                        self.ids.insert(key, self.made);
                        self.made
                    }
                };
                let kept = self.items.entry(id).or_insert_with(|| Kept {
                    story: story.clone(),
                    reel: reel.id.clone(),
                    number: at + 1,
                    fetched: None,
                    shown: None,
                    used: 0,
                });
                // Its addresses as they were just read; its files, if any,
                // are the same story's.
                kept.story = story.clone();
                kept.number = at + 1;
                let mut item = item_of(StoryId(id), story);
                if reel.id.starts_with("highlight:") {
                    item.liked = None;
                }
                item
            })
            .collect();
        StoryReel {
            id: reel.id.clone(),
            title: reel.title.clone(),
            latest_at: reel.latest_at,
            items,
        }
    }

    /// The highlight the reel `id` is, by its place in the tray; none for
    /// the account's stories.
    fn highlight(&self, id: &str) -> Option<HighlightRef> {
        let at = self.tray.iter().position(|each| each == id)?;
        Some(HighlightRef {
            number: at + 1,
            id: id.to_string(),
            title: self.titles.get(id).cloned().unwrap_or_default(),
        })
    }

    /// The items whose files go so that at most [`KEPT_FILES`] are kept,
    /// the ones asked for longest ago first, `but` never among them.
    fn let_go_of_the_oldest(&mut self, but: u64) -> Vec<u64> {
        let mut kept: Vec<(u64, u64)> = self
            .items
            .iter()
            .filter(|(id, item)| **id != but && (item.shown.is_some() || item.fetched.is_some()))
            .map(|(id, item)| (item.used, *id))
            .collect();
        kept.sort_unstable();
        let spare = (kept.len() + 1).saturating_sub(KEPT_FILES);
        let gone: Vec<u64> = kept.into_iter().take(spare).map(|(_, id)| id).collect();
        for id in &gone {
            if let Some(item) = self.items.get_mut(id) {
                item.fetched = None;
                item.shown = None;
            }
        }
        gone
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        self.cancel.cancel();
        let _ = std::fs::remove_dir_all(&self.scratch);
    }
}

/// What a view shows of `story`, under `id`.
fn item_of(id: StoryId, story: &Story) -> StoryItem {
    let viewed = &story.viewed;
    let reshared_from = viewed.reshared_from.clone();
    StoryItem {
        id,
        media: media_of(&story.pk),
        video: story.kind == Kind::Video,
        taken_at: story.taken_at,
        lasts: viewed.lasts,
        sound: viewed.sound,
        song: viewed.song.as_ref().map(|song| Song {
            title: song.title.clone(),
            artist: song.artist.clone(),
        }),
        mentions: story
            .mentions
            .iter()
            .filter(|name| Some(*name) != reshared_from.as_ref())
            .cloned()
            .collect(),
        reshared_from,
        made_with: viewed.made_with.clone(),
        liked: viewed.liked,
    }
}

/// The files an item's copy may be in, in `scratch`.
fn files_of(scratch: &Path, id: u64) -> [PathBuf; 6] {
    [
        scratch.join(format!("{id}.pic")),
        scratch.join(format!("{id}.mp4")),
        scratch.join(format!("{id}-video.mp4")),
        scratch.join(format!("{id}-audio.mp4")),
        scratch.join(format!("{id}-cover.pic")),
        scratch.join(format!("{id}-still.png")),
    ]
}

/// A picture of the test build's own for the photo `id`, where a fake CDN
/// serves bytes that are no picture: a calm tone of its own per item, so
/// two photos are told apart in a run's pictures.
#[cfg(feature = "testing")]
pub(super) fn still_photo(id: u64, to: &Path) -> std::io::Result<()> {
    still_photo_shaped(id, (540, 960), to)
}

/// [`still_photo`] in the shape of `size`, its longer side 960 pixels: a
/// post's photo is drawn as wide as its answer says it is.
#[cfg(feature = "testing")]
pub(super) fn still_photo_shaped(id: u64, size: (u32, u32), to: &Path) -> std::io::Result<()> {
    let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
    let fit = 960.0 / w.max(h);
    let (wide, tall) = (
        ((w * fit).round() as u32).max(1),
        ((h * fit).round() as u32).max(1),
    );
    let seed = (id.wrapping_mul(2_654_435_761) >> 8) as u32;
    let base = [
        70.0 + (seed % 60) as f32,
        56.0 + ((seed / 7) % 50) as f32,
        88.0 + ((seed / 13) % 70) as f32,
    ];
    let picture = image::RgbImage::from_fn(wide, tall, |_, y| {
        let down = y as f32 / tall as f32;
        let lit = 1.15 - 0.6 * (down - 0.3).abs();
        image::Rgb(base.map(|tone| (tone * lit).clamp(0.0, 255.0) as u8))
    });
    picture
        .save_with_format(to, image::ImageFormat::Png)
        .map_err(std::io::Error::other)
}

/// The engine-backed story viewer.
#[derive(Clone)]
pub(super) struct EngineStories {
    runtime: Arc<Runtime>,
    engine: snob_engine::Engine,
    paths: AppPaths,
    visit: Arc<Mutex<Visit>>,
    sources: Sources,
    #[cfg(feature = "testing")]
    still: bool,
}

impl EngineStories {
    pub(super) fn new(runtime: Arc<Runtime>, engine: snob_engine::Engine) -> Self {
        let paths = engine.paths().clone();
        let scratch = paths
            .stories_root()
            .join(format!("viewer-{}", std::process::id()));
        Self {
            runtime,
            engine,
            paths,
            visit: Arc::new(Mutex::new(Visit::new(scratch))),
            sources: Sources::default(),
            #[cfg(feature = "testing")]
            still: false,
        }
    }

    /// Plays invented frames and shows invented photos, with no `ffmpeg`
    /// and whatever the CDN's bytes are: the files are fetched all the same.
    #[cfg(feature = "testing")]
    pub(super) fn still(mut self) -> Self {
        self.still = true;
        self
    }

    fn is_still(&self) -> bool {
        #[cfg(feature = "testing")]
        return self.still;
        #[cfg(not(feature = "testing"))]
        false
    }

    /// What a failed call is said as: its code logged, never its words.
    fn said(&self, viewer: Pk, failure: &api::Failure) -> StoriesError {
        from_unread(said_as(&self.paths, viewer, &failure.doc, failure.error()))
    }

    /// One read of the visit `era`, as `viewer`: one request.
    async fn read(
        &self,
        era: u64,
        open: viewer::Open,
        follows: bool,
    ) -> Result<Opened, StoriesError> {
        let (viewer, who, cancel) = {
            let v = lock(&self.visit);
            if v.era != era {
                return Err(StoriesError::Failed(String::new()));
            }
            (v.viewer, v.who.clone(), v.cancel.clone())
        };
        let (Some(viewer), Some((username, pk))) = (viewer, who) else {
            return Err(StoriesError::NoSession);
        };
        let viewer = acting_as(&self.paths, viewer).ok_or(StoriesError::NoSession)?;
        let request = api::media::story_viewer::Request {
            target: username,
            known: pk,
            open,
            follows,
        };
        let call = Call::quiet(Who::Pk(viewer)).stopped_by(cancel);
        let read = self
            .engine
            .run::<api::media::StoryViewer>(call, request)
            .await
            .map_err(|failure| self.said(viewer, &failure))?;
        let mut v = lock(&self.visit);
        if v.era != era {
            return Err(StoriesError::Failed(String::new()));
        }
        Ok(Opened {
            reels: read.reels.iter().map(|reel| v.take_in(reel)).collect(),
        })
    }

    /// The file at `url` fetched into `to`, as `viewer`, until `cancel`.
    async fn fetch(
        &self,
        viewer: Pk,
        url: &str,
        to: PathBuf,
        cancel: &CancelToken,
    ) -> Result<PathBuf, StoriesError> {
        let request = api::media::fetch::Request {
            url: url.to_string(),
            to: To::File(to.clone()),
            user_agent: None,
        };
        let call = Call::quiet(Who::Pk(viewer)).stopped_by(cancel.clone());
        self.engine
            .run::<api::media::Fetch>(call, request)
            .await
            .map(|_| to)
            .map_err(|failure| {
                // The visit ended or the person went past the item, and what
                // was being written may have gone with it: nothing failed.
                if cancel.is_canceled() {
                    StoriesError::Failed(String::new())
                } else {
                    self.said(viewer, &failure)
                }
            })
    }

    /// What `id` is shown from, fetched into the visit's scratch files when
    /// it is not kept there.
    async fn prepared(&self, id: StoryId) -> Result<Shown, StoriesError> {
        let (era, viewer, cancel, story, scratch) = {
            let mut v = lock(&self.visit);
            v.used += 1;
            let used = v.used;
            let Some(item) = v.items.get_mut(&id.get()) else {
                return Err(StoriesError::Failed(String::new()));
            };
            item.used = used;
            if let Some(shown) = &item.shown {
                return Ok(shown.clone());
            }
            let story = item.story.clone();
            // Only the item shown is fetched: what was coming for one the
            // person went past stops here.
            v.fetching.cancel();
            v.fetching = CancelToken::default();
            (
                v.era,
                v.viewer,
                v.fetching.clone(),
                story,
                v.scratch.clone(),
            )
        };
        let viewer = viewer
            .and_then(|viewer| acting_as(&self.paths, viewer))
            .ok_or(StoriesError::NoSession)?;
        std::fs::create_dir_all(&scratch)
            .map_err(|e| StoriesError::Failed(log::failed(&anyhow::Error::from(e))))?;
        let n = id.get();
        let nothing =
            || StoriesError::Failed(log::failed(&anyhow::anyhow!("a story with no file")));
        let playable = self.is_still() || Ffmpeg::find(None).is_some();

        let (fetched, shown) = if story.kind != Kind::Video {
            let url = story.url.as_deref().ok_or_else(nothing)?;
            let file = self
                .fetch(viewer, url, scratch.join(format!("{n}.pic")), &cancel)
                .await?;
            #[cfg(feature = "testing")]
            let drawn = if self.still {
                let still = scratch.join(format!("{n}-still.png"));
                still_photo(n, &still).map_err(|e| {
                    // The visit ended while its file came, and its scratch
                    // files went with it: nothing failed.
                    if lock(&self.visit).era == era {
                        StoriesError::Failed(log::failed(&anyhow::Error::from(e)))
                    } else {
                        StoriesError::Failed(String::new())
                    }
                })?;
                still
            } else {
                file.clone()
            };
            #[cfg(not(feature = "testing"))]
            let drawn = file.clone();
            (Some(media::Shown::File(file)), Shown::Photo(drawn))
        } else if !playable {
            let file = match story.thumb.as_deref() {
                Some(url) => self
                    .fetch(viewer, url, scratch.join(format!("{n}-cover.pic")), &cancel)
                    .await
                    .ok(),
                None => None,
            };
            let command = ffmpeg::install_command().to_string();
            (None, Shown::Cover { file, command })
        } else {
            let viewed = &story.viewed;
            let (video, audio, size) = match &viewed.tracks {
                Some(tracks) => {
                    let video = self
                        .fetch(
                            viewer,
                            &tracks.video.url,
                            scratch.join(format!("{n}-video.mp4")),
                            &cancel,
                        )
                        .await?;
                    let audio = match &tracks.audio {
                        Some(audio) => Some(
                            self.fetch(
                                viewer,
                                &audio.url,
                                scratch.join(format!("{n}-audio.mp4")),
                                &cancel,
                            )
                            .await?,
                        ),
                        None => None,
                    };
                    let size = tracks.video.width.zip(tracks.video.height);
                    (video, audio, size)
                }
                // Its one file, which holds its sound when it has some.
                None => {
                    let url = story.url.as_deref().ok_or_else(nothing)?;
                    let file = self
                        .fetch(viewer, url, scratch.join(format!("{n}.mp4")), &cancel)
                        .await?;
                    (file, None, None)
                }
            };
            let has_audio = viewed.sound;
            let (width, height) = size.or(viewed.size).unwrap_or((1080, 1920));
            let duration = viewed.lasts.unwrap_or(LASTS_AT_MOST);
            let rate = frame_rate(viewed.rate.unwrap_or(USUAL_RATE));
            let fetched = match (&viewed.tracks, &audio) {
                (Some(_), audio) => media::Shown::Tracks {
                    video: video.clone(),
                    audio: audio.clone(),
                },
                (None, _) => media::Shown::File(video.clone()),
            };
            let played = FfmpegReel {
                source: Source {
                    // A video's one file is where its sound is read from.
                    audio: audio.unwrap_or_else(|| video.clone()),
                    video,
                    width: width.max(2),
                    height: height.max(2),
                    rate,
                },
                duration,
                bt709: true,
            };
            #[cfg(feature = "testing")]
            let source = if self.still {
                let mut meta = synthetic_meta(Some(duration), Some((width, height)));
                meta.rate = rate;
                PreparedSource::Still { meta, has_audio }
            } else {
                PreparedSource::Ffmpeg {
                    reel: played,
                    has_audio,
                }
            };
            #[cfg(not(feature = "testing"))]
            let source = PreparedSource::Ffmpeg {
                reel: played,
                has_audio,
            };
            if lock(&self.visit).era == era {
                lock(&self.sources).insert(n, source);
            }
            (Some(fetched), Shown::Video { has_audio })
        };

        let gone = {
            let mut v = lock(&self.visit);
            if v.era != era {
                return Err(StoriesError::Failed(String::new()));
            }
            let Some(item) = v.items.get_mut(&n) else {
                return Err(StoriesError::Failed(String::new()));
            };
            item.fetched = fetched;
            item.shown = Some(shown.clone());
            let gone = v.let_go_of_the_oldest(n);
            let mut sources = lock(&self.sources);
            for id in &gone {
                sources.remove(id);
            }
            gone
        };
        for id in gone {
            for file in files_of(&scratch, id) {
                let _ = std::fs::remove_file(file);
            }
        }
        Ok(shown)
    }

    /// Keeps the copy fetched of `id` in `folder`: fetched first when the
    /// visit no longer holds it, and a video shown by its cover alone from
    /// its one file.
    async fn kept(&self, id: StoryId, folder: PathBuf) -> Result<Saved, StoriesError> {
        self.prepared(id).await?;
        let n = id.get();
        let (era, viewer, cancel, username, item, scratch) = {
            let v = lock(&self.visit);
            let (Some(item), Some((username, _))) = (v.items.get(&n), v.who.clone()) else {
                return Err(StoriesError::Failed(String::new()));
            };
            let item = (
                item.story.clone(),
                item.fetched.clone(),
                item.number,
                v.highlight(&item.reel),
            );
            let scratch = v.scratch.clone();
            (v.era, v.viewer, v.cancel.clone(), username, item, scratch)
        };
        let (story, fetched, number, highlight) = item;
        let viewer = viewer
            .and_then(|viewer| acting_as(&self.paths, viewer))
            .ok_or(StoriesError::NoSession)?;
        let shown = match fetched {
            Some(shown) => shown,
            None => {
                let Some(url) = story.url.as_deref() else {
                    return Err(StoriesError::Failed(String::new()));
                };
                let file = self
                    .fetch(viewer, url, scratch.join(format!("{n}.mp4")), &cancel)
                    .await?;
                let shown = media::Shown::File(file);
                let mut v = lock(&self.visit);
                if v.era != era {
                    return Err(StoriesError::Failed(String::new()));
                }
                if let Some(item) = v.items.get_mut(&n) {
                    item.fetched = Some(shown.clone());
                }
                shown
            }
        };
        let request = api::media::keep_story::Request {
            target: username,
            highlight,
            item: number,
            pk: story.pk.clone(),
            video: story.kind == Kind::Video,
            shown,
            into: folder,
        };
        let call = Call::quiet(Who::Nobody).stopped_by(cancel);
        let saved = self
            .engine
            .run::<api::media::KeepStory>(call, request)
            .await
            .map_err(|failure| self.said(viewer, &failure))?;
        let Some(file) = saved.report.saved.first() else {
            return Err(StoriesError::Failed(String::new()));
        };
        let name = file.file.clone().unwrap_or_default();
        Ok(if file.already {
            Saved::AlreadySaved { name }
        } else {
            Saved::Saved { name }
        })
    }

    /// Downloads `what` into `folder`, as the command line's downloads do.
    async fn downloaded(
        &self,
        what: Whole,
        folder: PathBuf,
        stop: CancelToken,
    ) -> Result<SavedAll, StoriesError> {
        use snob_core::doc::saved::{SavedHighlight, SavedTray};
        let (viewer, who, highlight) = {
            let v = lock(&self.visit);
            let highlight = match &what {
                Whole::Reel(id) => v.highlight(id),
                Whole::Tray => None,
            };
            (v.viewer, v.who.clone(), highlight)
        };
        let (Some(viewer), Some((username, _))) = (viewer, who) else {
            return Err(StoriesError::NoSession);
        };
        let viewer = acting_as(&self.paths, viewer).ok_or(StoriesError::NoSession)?;
        let call = Call::quiet(Who::Pk(viewer)).stopped_by(stop);
        let said = |failure: api::Failure| self.said(viewer, &failure);
        let target = Some(username);
        let mode = media::SaveMode::Directory;
        let bounds = media::Bounds::default();
        match (what, highlight) {
            (Whole::Tray, _) => {
                let request = api::media::download_highlight_tray::Request {
                    target,
                    highlights: Selection::All,
                    into: folder,
                    mode,
                    bounds,
                };
                let saved = self
                    .engine
                    .run::<api::media::DownloadHighlightTray>(call, request)
                    .await
                    .map_err(said)?;
                Ok(match saved {
                    SavedTray::Saved(tray) => {
                        let mut all = SavedAll::default();
                        for highlight in &tray.highlights {
                            tally(&mut all, &highlight.report);
                        }
                        all.failed += tray.failed.len() + tray.not_tried.len();
                        all
                    }
                    SavedTray::NotShown(_) => SavedAll::default(),
                })
            }
            (Whole::Reel(_), Some(highlight)) => {
                let request = api::media::download_highlights::Request {
                    target,
                    highlight: highlight.number,
                    items: Selection::All,
                    into: folder,
                    bounds,
                    mode,
                };
                let saved = self
                    .engine
                    .run::<api::media::DownloadHighlights>(call, request)
                    .await
                    .map_err(said)?;
                let mut all = SavedAll::default();
                if let SavedHighlight::Saved(saved) = &saved {
                    tally(&mut all, &saved.report);
                }
                Ok(all)
            }
            (Whole::Reel(_), None) => {
                let request = api::media::download_stories::Request {
                    target,
                    items: Selection::All,
                    videos: media::VideosAsked::default(),
                    into: folder,
                    bounds,
                    mode,
                };
                let saved = self
                    .engine
                    .run::<api::media::DownloadStories>(call, request)
                    .await
                    .map_err(said)?;
                let mut all = SavedAll::default();
                tally(&mut all, &saved.report);
                Ok(all)
            }
        }
    }
}

/// Adds what `report` says became of its files to `all`.
fn tally(all: &mut SavedAll, report: &Report) {
    let already = report.saved.iter().filter(|file| file.already).count();
    all.already += already;
    all.saved += report.saved.len() - already;
    all.failed += report.failed.len() + report.left.len();
}

impl Stories for EngineStories {
    fn check_ffmpeg(&self) -> Result<(), String> {
        if self.is_still() || Ffmpeg::find(None).is_some() {
            return Ok(());
        }
        Err(ffmpeg::install_command().to_string())
    }

    fn opener(&self) -> Arc<dyn MediaOpener> {
        Arc::new(EngineOpener {
            sources: Arc::clone(&self.sources),
        })
    }

    fn open(
        &self,
        who: Named,
        viewer: Pk,
        on: Open,
        tray: Vec<String>,
    ) -> Answer<Result<Opened, StoriesError>> {
        let Some(username) = who.username.clone() else {
            return answered(Err(StoriesError::Failed(String::new())));
        };
        let (era, scratch) = {
            let mut v = lock(&self.visit);
            v.reset();
            v.viewer = Some(viewer);
            v.who = Some((username, who.pk));
            v.tray = tray.clone();
            (v.era, v.scratch.clone())
        };
        lock(&self.sources).clear();
        let open = match on {
            Open::Stories => viewer::Open::Stories,
            Open::Highlight(id) => viewer::Open::Highlight { id, tray },
        };
        let this = self.clone();
        self.runtime.run(move || async move {
            let _ = std::fs::remove_dir_all(&scratch);
            this.read(era, open, false).await
        })
    }

    fn more(&self, id: String) -> Answer<Result<Opened, StoriesError>> {
        let (era, tray) = {
            let v = lock(&self.visit);
            (v.era, v.tray.clone())
        };
        let this = self.clone();
        self.runtime.run(move || async move {
            this.read(era, viewer::Open::Highlight { id, tray }, true)
                .await
        })
    }

    fn prepare(&self, id: StoryId) -> Answer<Result<Shown, StoriesError>> {
        let this = self.clone();
        self.runtime
            .run(move || async move { this.prepared(id).await })
    }

    fn save(&self, id: StoryId, folder: PathBuf) -> Answer<Result<Saved, StoriesError>> {
        let this = self.clone();
        self.runtime
            .run(move || async move { this.kept(id, folder).await })
    }

    fn save_all(
        &self,
        what: Whole,
        folder: PathBuf,
        stop: CancelToken,
    ) -> Answer<Result<SavedAll, StoriesError>> {
        let this = self.clone();
        self.runtime
            .run(move || async move { this.downloaded(what, folder, stop).await })
    }

    fn like(&self, id: StoryId, wanted: bool) -> Answer<Result<bool, FeedUnread>> {
        let found = {
            let v = lock(&self.visit);
            let item = v.items.get(&id.get());
            match (item, v.who.clone(), v.viewer) {
                (Some(item), Some((owner, _)), Some(viewer))
                    if !item.reel.starts_with("highlight:") =>
                {
                    Some((media_of(&item.story.pk), owner, viewer))
                }
                _ => None,
            }
        };
        let Some((story, owner, viewer)) = found.filter(|(story, ..)| !story.is_empty()) else {
            return answered(Err(FeedUnread::Failed(String::new())));
        };
        let (engine, paths) = (self.engine.clone(), self.paths.clone());
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer).ok_or(FeedUnread::NoSession)?;
            let call = Call::quiet(Who::Pk(viewer)).with_yes(Yes::Person);
            let verb = if wanted {
                StoryVerb::Like
            } else {
                StoryVerb::Unlike
            };
            let request = api::writes::like_story::Request { verb, story, owner };
            engine
                .run::<api::writes::LikeStory>(call, request)
                .await
                .map(|done| done.liked)
                .map_err(|failure| super::feed::unread_of(&paths, viewer, &failure))
        })
    }

    fn looked_at(&self, id: StoryId, played: Option<bool>) -> Answer<bool> {
        let found = {
            let v = lock(&self.visit);
            match (v.items.get(&id.get()), v.viewer) {
                (Some(item), Some(viewer)) if !item.reel.starts_with("highlight:") => item
                    .story
                    .viewed
                    .served
                    .clone()
                    .map(|served| (served, viewer)),
                _ => None,
            }
        };
        let Some((served, viewer)) = found else {
            return answered(false);
        };
        let Some(pass) = looked::Pass::of(&self.engine) else {
            return answered(false);
        };
        // Both made now: Incognito turned off later reaches only what is
        // shown later.
        let Some(shown) = pass.story_shown(&served) else {
            return answered(false);
        };
        let played = played.and_then(|muted| pass.story_played(&served, muted));
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let Some(viewer) = acting_as(&paths, viewer) else {
                return false;
            };
            let who = Who::Pk(viewer);
            let seen = match shown.send(&who).await {
                Ok(seen) => seen,
                Err(failure) => {
                    tracing::info!(why = %failure, "a story's seen was not sent");
                    return false;
                }
            };
            if let Some(played) = played
                && let Err(failure) = played.send(&who).await
            {
                tracing::info!(why = %failure, "a story's play report was not sent");
            }
            seen
        })
    }

    fn close(&self) {
        let scratch = {
            let mut v = lock(&self.visit);
            v.reset();
            v.scratch.clone()
        };
        lock(&self.sources).clear();
        // What a fetch in flight was writing goes too, once it lets go.
        drop(self.runtime.run(move || async move {
            let _ = std::fs::remove_dir_all(&scratch);
        }));
    }
}

impl StoriesBackend for Engine {
    fn stories(&self) -> Arc<dyn Stories> {
        Arc::clone(&self.stories) as Arc<dyn Stories>
    }

    fn remember_stories_advance(&self, on: bool) {
        self.remember(move |prefs| prefs.stories_advance = on);
    }
}

#[cfg(test)]
mod tests {
    use snob_core::Epoch;
    use snob_engine::actions::media::Viewed;

    use super::*;

    fn story(pk: &str) -> Story {
        Story {
            pk: pk.into(),
            kind: Kind::Photo,
            taken_at: Epoch::new(1_790_000_000),
            expiring_at: None,
            url: Some("https://cdn.test/a.jpg".into()),
            mentions: vec!["shared".into(), "tagged".into()],
            thumb: None,
            best: None,
            viewed: Viewed {
                reshared_from: Some("shared".into()),
                ..Viewed::default()
            },
        }
    }

    fn reel(id: &str, pks: &[&str]) -> viewer::Reel {
        viewer::Reel {
            id: id.into(),
            title: "Trips".into(),
            latest_at: None,
            items: pks.iter().map(|pk| story(pk)).collect(),
        }
    }

    #[test]
    fn a_reel_read_again_keeps_its_items_ids_and_a_new_item_takes_a_new_one() {
        let mut visit = Visit::new(PathBuf::from("scratch"));
        let first = visit.take_in(&reel("highlight:1", &["31_9", "32_9"]));
        let ids: Vec<u64> = first.items.iter().map(|item| item.id.get()).collect();
        assert_eq!(ids, [1, 2]);
        assert_eq!(first.items[0].media, "31");
        assert_eq!(first.items[0].reshared_from.as_deref(), Some("shared"));
        assert_eq!(
            first.items[0].mentions,
            ["tagged"],
            "whose it shares is said once"
        );

        let again = visit.take_in(&reel("highlight:1", &["30_9", "31_9", "32_9"]));
        let ids: Vec<u64> = again.items.iter().map(|item| item.id.get()).collect();
        assert_eq!(ids, [3, 1, 2]);
        assert_eq!(
            visit.items[&1].number, 2,
            "its number as the reel now holds it"
        );
        // The same pk in another reel is another item.
        let other = visit.take_in(&reel("highlight:2", &["31_9"]));
        assert_eq!(other.items[0].id.get(), 4);
    }

    #[test]
    fn a_reels_highlight_is_its_place_in_the_tray_and_the_stories_are_none() {
        let mut visit = Visit::new(PathBuf::from("scratch"));
        visit.tray = vec!["highlight:1".into(), "highlight:2".into()];
        visit.take_in(&reel("highlight:2", &["31_9"]));
        assert_eq!(
            visit.highlight("highlight:2"),
            Some(HighlightRef {
                number: 2,
                id: "highlight:2".into(),
                title: "Trips".into(),
            })
        );
        assert_eq!(visit.highlight("9001"), None);
    }

    #[test]
    fn past_the_most_files_kept_the_item_asked_for_longest_ago_goes() {
        let mut visit = Visit::new(PathBuf::from("scratch"));
        let pks: Vec<String> = (0..=KEPT_FILES).map(|n| format!("{n}_9")).collect();
        let pks: Vec<&str> = pks.iter().map(String::as_str).collect();
        visit.take_in(&reel("highlight:1", &pks));
        for id in 1..=KEPT_FILES as u64 {
            let item = visit.items.get_mut(&id).unwrap();
            item.shown = Some(Shown::Photo(PathBuf::from("a")));
            item.used = id;
        }
        assert!(visit.let_go_of_the_oldest(KEPT_FILES as u64).is_empty());

        let last = KEPT_FILES as u64 + 1;
        visit.items.get_mut(&last).unwrap().shown = Some(Shown::Photo(PathBuf::from("b")));
        assert_eq!(visit.let_go_of_the_oldest(last), [1]);
        assert!(visit.items[&1].shown.is_none());
        assert!(visit.items[&2].shown.is_some());
    }

    #[test]
    fn a_downloads_report_is_counted_as_written_found_and_not_saved() {
        use snob_core::doc::saved::{FailedFile, SavedFile};
        let file = |already| SavedFile {
            item: 1,
            pk: None,
            kind: None,
            file: None,
            bytes: 1,
            already,
            note: None,
        };
        let report = Report {
            directory: String::new(),
            saved: vec![file(false), file(true), file(false)],
            failed: vec![FailedFile {
                item: 4,
                why: String::new(),
            }],
            left: Vec::new(),
            bytes: 2,
        };
        let mut all = SavedAll::default();
        tally(&mut all, &report);
        assert_eq!(
            all,
            SavedAll {
                saved: 2,
                already: 1,
                failed: 1,
            }
        );
    }
}
