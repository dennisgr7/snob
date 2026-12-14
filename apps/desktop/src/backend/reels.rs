//! What the Reels screen asks of the backend: entering the feed, moving to a
//! reel, fetching its files, reporting a play start, opening its decoded
//! streams for the player, and leaving cleanly.
//!
//! **No video URL, tracking token or play ID (`si`) crosses this trait**: the
//! UI sees only opaque [`ReelId`]s, display fields and the [`MediaOpener`] the
//! player reads decoded frames from.

#[cfg(feature = "testing")]
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use snob_core::{Epoch, Pk};
#[cfg(feature = "testing")]
use snob_engine::platform::ffmpeg::play::{FrameRate, Layout, Picture};

use super::Answer;
use crate::player::MediaOpener;
#[cfg(feature = "testing")]
use crate::player::{AudioStream, FrameReader, OpenedVideo, ReelMeta};

/// How many reels before the one shown stay ready to come back to at once:
/// their files on disk and the picture last drawn of each, so a quick
/// scroll back reads nothing again. Three is as far as a flick or two of
/// the wheel goes; each costs its files (a few MB: the track fitted to the
/// column and the sound) and one frame at the column's size (2.6 MB for a
/// 1080p display's 608 by 1080 column, 10.5 MB for a 4K display's).
pub const KEPT_BEHIND: usize = 3;

/// Opaque identifier of a reel in the feed (its media pk).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReelId(pub u64);

impl ReelId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// What a view draws of one reel. Every text field is already sanitized for
/// display (`snob_core::model::printable`), and no CDN URL or token is here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReelItem {
    pub id: ReelId,
    pub code: String,
    pub author: String,
    pub caption: Option<String>,
    pub duration: Option<Duration>,
    pub source_size: Option<(u32, u32)>,
    pub has_audio: bool,
    pub has_liked: bool,
    pub like_count: Option<u64>,
    pub comment_count: Option<u64>,
    pub counts_disabled: bool,
}

/// Opaque identifier of a comment on a reel (its comment pk).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommentId(pub u64);

impl CommentId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// One comment or reply shown in a list of them. Every text field is
/// already sanitized (`snob_core::model::printable`); the one address on
/// the CDN is its author's small picture, which a view hands back to be
/// fetched ([`crate::backend::ProfileBackend::pictures`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentItem {
    pub id: CommentId,
    pub text: String,
    pub username: Option<String>,
    /// Its author's pk, when the answer named it: the way to their profile.
    pub author: Option<Pk>,
    /// Where its author's small picture is on the CDN, as the answer named
    /// it; none for one with Instagram's default picture or none named.
    pub picture_from: Option<String>,
    pub is_verified: bool,
    pub created_at: Option<Epoch>,
    pub likes: Option<u64>,
    pub replies: u64,
    pub edited: bool,
}

/// A snapshot of loaded comments for one reel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentsPage {
    pub reel: ReelId,
    pub count: Option<u64>,
    pub disabled: bool,
    pub comments: Vec<CommentItem>,
    pub ended: bool,
}

/// Loaded replies for one top-level comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepliesPage {
    pub comment: CommentId,
    pub replies: Vec<CommentItem>,
    pub more: bool,
}

/// What Instagram answered after a like or unlike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Liked {
    pub id: ReelId,
    pub liked: bool,
}

/// Outcome of saving a reel into a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    /// Saved as `name` in the chosen folder.
    Saved { name: String },
    /// Already present in the folder; nothing was overwritten.
    AlreadySaved { name: String },
}

/// A feed update returned by entering or paging the Reels feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedUpdate {
    /// Full loaded list of reels in feed order (deduplicated by the engine).
    pub items: Vec<ReelItem>,
    /// Whether the feed has reached its end (no more pages to load).
    pub ended: bool,
}

/// Play-start telemetry handed from the viewer when a reel's first frame is
/// presented with its clock advancing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayStart {
    pub muted: bool,
    pub start_ms: u64,
    pub played_ms: u64,
}

/// Files prepared in scratch for one reel so the player can open it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub id: ReelId,
    pub has_audio: bool,
}

/// Why a Reels operation did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReelsError {
    /// `ffmpeg` was not found; carries the platform's install command.
    NoFfmpeg { command: String },
    /// No signed-in session, or the session expired.
    NoSession,
    /// Instagram pushed back; carries when the cooldown lifts when known.
    Paused(Option<Epoch>),
    /// Another failure, carrying only its logged error code.
    Failed(String),
}

/// What the Reels screen asks of the engine (or a test script).
pub trait Reels: Send + Sync + 'static {
    /// Checks whether `ffmpeg` is available before any feed request or browser
    /// starts. Returns `Err(install_command)` when missing.
    fn check_ffmpeg(&self) -> Result<(), String>;

    /// The [`MediaOpener`] the player reads prepared reels from.
    fn opener(&self) -> Arc<dyn MediaOpener>;

    /// Enters `/reels/` as `viewer`, the account the view acts as, and
    /// returns its first page. **Refused as [`ReelsError::NoSession`], with
    /// nothing sent, when `viewer` is no longer the account in use**: every
    /// call of the visit after acts as the account it was entered as.
    fn enter(&self, viewer: Pk) -> Answer<Result<FeedUpdate, ReelsError>>;

    /// Marks the reel at `at` current in the feed, trims scratch to the
    /// nearest reels, and fetches the next page when the feed wants one.
    /// Returns `Ok(Some(update))` when a new page arrived, `Ok(None)` when
    /// none was needed.
    fn make_current(&self, at: usize) -> Answer<Result<Option<FeedUpdate>, ReelsError>>;

    /// Fetches the tracks for the reel at `at` sized for `column` physical
    /// pixels and registers them with [`Self::opener`].
    fn prepare(&self, at: usize, column: (u32, u32)) -> Answer<Result<Prepared, ReelsError>>;

    /// Reports one play start for `id` (once per time it became current).
    fn played(&self, id: ReelId, start: PlayStart) -> Answer<Result<(), ReelsError>>;

    /// Asks for `id` liked or not (`wanted`), sent on a task of its own
    /// (leaving the screen does not abandon an in-flight like), and answers
    /// with what Instagram said. **At most one like of a reel is in flight,
    /// whoever asks** (`like::Heart`): asked while one is, it is sent once
    /// that one answers, only if it still differs from what Instagram said,
    /// and answered with what they came to. Asked for what Instagram already
    /// says, nothing is sent.
    fn like(&self, id: ReelId, wanted: bool) -> Answer<Result<Liked, ReelsError>>;

    /// Opens the first page of comments for `id`.
    fn comments(&self, id: ReelId) -> Answer<Result<CommentsPage, ReelsError>>;

    /// Fetches the next page of comments for `id` when scrolled near index `at`.
    /// Returns `Ok(None)` when no more page is needed or available.
    fn more_comments(
        &self,
        id: ReelId,
        at: usize,
    ) -> Answer<Result<Option<CommentsPage>, ReelsError>>;

    /// Loads replies for `comment` on reel `id`.
    fn replies(&self, id: ReelId, comment: CommentId) -> Answer<Result<RepliesPage, ReelsError>>;

    /// Saves `id` into `folder`, never overwriting an existing file.
    fn save(&self, id: ReelId, folder: PathBuf) -> Answer<Result<Saved, ReelsError>>;

    /// Stops the visit, cancels in-flight work, and clears every scratch file.
    fn leave(&self);
}

/// Deterministic 4:2:0 I420 frame generator for scripted tests and
/// `--still-reels` visual snapshots: renders a crisp tonal gradient keyed by
/// reel id so each reel is visually distinct without spawning ffmpeg.
#[cfg(feature = "testing")]
pub(crate) struct StillVideo {
    reel: u64,
    picture: Picture,
    next: u64,
    total_frames: u64,
}

#[cfg(feature = "testing")]
impl StillVideo {
    pub(crate) fn new(reel: u64, decode: (u32, u32), from: u64, meta: ReelMeta) -> Self {
        let width = (decode.0 & !1).max(2);
        let height = (decode.1 & !1).max(2);
        let total = ((meta.duration.as_secs_f64() * meta.rate.per_second()).round() as u64).max(1);
        Self {
            reel,
            picture: Picture {
                width,
                height,
                layout: Layout::I420,
                rate: meta.rate,
            },
            next: from,
            total_frames: total,
        }
    }

    pub(crate) fn opened(reel: u64, decode: (u32, u32), from: u64, meta: ReelMeta) -> OpenedVideo {
        OpenedVideo::from_reader(Box::new(Self::new(reel, decode, from, meta)), meta.bt709)
    }
}

#[cfg(feature = "testing")]
impl FrameReader for StillVideo {
    fn picture(&self) -> Picture {
        self.picture
    }

    fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        if self.next >= self.total_frames {
            return Ok(None);
        }
        let index = self.next;
        self.next += 1;
        let w = self.picture.width as usize;
        let h = self.picture.height as usize;
        let y_len = w * h;
        let uv_len = (w / 2) * (h / 2);
        let need = y_len + 2 * uv_len;
        if buf.len() != need {
            buf.resize(need, 0);
        }
        // Distinct, calm dark editorial tone per reel so screenshots look
        // intentional and adjacent reels are visually distinguishable.
        let seed = self.reel.wrapping_mul(2_654_435_761) >> 24;
        let base_u = 104u8.wrapping_add(((seed * 17) % 48) as u8);
        let base_v = 112u8.wrapping_add(((seed * 29) % 44) as u8);
        let y_plane = &mut buf[..y_len];
        for row in 0..h {
            // Subtle vertical vignette: lighter in the upper middle, darker
            // near the bottom caption strip.
            let t = (row as f32) / (h.max(1) as f32);
            let luma = (34.0 + 38.0 * (1.0 - (t - 0.35).abs() * 1.4).max(0.0)) as u8;
            let start = row * w;
            y_plane[start..start + w].fill(luma);
        }
        let (u_plane, v_plane) = buf[y_len..].split_at_mut(uv_len);
        u_plane.fill(base_u);
        v_plane.fill(base_v);
        Ok(Some(index))
    }
}

/// Silent interleaved stereo `f32le` audio stream of fixed duration for
/// scripted tests and `--still-reels`.
#[cfg(feature = "testing")]
pub(crate) struct StillAudio {
    remaining_bytes: usize,
}

#[cfg(feature = "testing")]
impl StillAudio {
    pub(crate) fn opened(rate: u32, from: u64, meta: ReelMeta) -> AudioStream {
        let elapsed = meta.rate.seconds_at(from);
        let left_secs = (meta.duration.as_secs_f64() - elapsed).max(0.0);
        let frames = (left_secs * f64::from(rate)).round() as usize;
        let remaining_bytes = frames * 2 * std::mem::size_of::<f32>();
        AudioStream::from_reader(rate, Box::new(Self { remaining_bytes }))
    }
}

#[cfg(feature = "testing")]
impl Read for StillAudio {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.remaining_bytes == 0 || out.is_empty() {
            return Ok(0);
        }
        let take = out.len().min(self.remaining_bytes);
        out[..take].fill(0);
        self.remaining_bytes -= take;
        Ok(take)
    }
}

/// Default metadata for synthetic reels when a manifest gives none.
#[cfg(feature = "testing")]
pub(crate) fn synthetic_meta(duration: Option<Duration>, size: Option<(u32, u32)>) -> ReelMeta {
    let (width, height) = size.unwrap_or((1080, 1920));
    ReelMeta {
        width: (width & !1).max(2),
        height: (height & !1).max(2),
        rate: FrameRate::new(30, 1).expect("30 fps"),
        duration: duration.unwrap_or(Duration::from_secs(10)),
        bt709: true,
    }
}
