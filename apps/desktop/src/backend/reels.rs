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

pub const KEPT_BEHIND: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReelId(pub u64);

impl ReelId {
    pub fn get(self) -> u64 {
        self.0
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CommentId(pub u64);

impl CommentId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentItem {
    pub id: CommentId,
    pub text: String,
    pub username: Option<String>,
    pub author: Option<Pk>,
    pub picture_from: Option<String>,
    pub is_verified: bool,
    pub created_at: Option<Epoch>,
    pub likes: Option<u64>,
    pub replies: u64,
    pub edited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentsPage {
    pub reel: ReelId,
    pub count: Option<u64>,
    pub disabled: bool,
    pub comments: Vec<CommentItem>,
    pub ended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepliesPage {
    pub comment: CommentId,
    pub replies: Vec<CommentItem>,
    pub more: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Liked {
    pub id: ReelId,
    pub liked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Saved {
    Saved { name: String },
    AlreadySaved { name: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedUpdate {
    pub items: Vec<ReelItem>,
    pub ended: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayStart {
    pub muted: bool,
    pub start_ms: u64,
    pub played_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub id: ReelId,
    pub has_audio: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReelsError {
    NoFfmpeg { command: String },
    NoSession,
    Paused(Option<Epoch>),
    Failed(String),
}

pub trait Reels: Send + Sync + 'static {
    fn check_ffmpeg(&self) -> Result<(), String>;

    fn opener(&self) -> Arc<dyn MediaOpener>;

    fn enter(&self, viewer: Pk) -> Answer<Result<FeedUpdate, ReelsError>>;

    fn make_current(&self, at: usize) -> Answer<Result<Option<FeedUpdate>, ReelsError>>;

    fn prepare(&self, at: usize, column: (u32, u32)) -> Answer<Result<Prepared, ReelsError>>;

    fn played(&self, id: ReelId, start: PlayStart) -> Answer<Result<(), ReelsError>>;

    fn like(&self, id: ReelId, wanted: bool) -> Answer<Result<Liked, ReelsError>>;

    fn comments(&self, id: ReelId) -> Answer<Result<CommentsPage, ReelsError>>;

    fn more_comments(
        &self,
        id: ReelId,
        at: usize,
    ) -> Answer<Result<Option<CommentsPage>, ReelsError>>;

    fn replies(&self, id: ReelId, comment: CommentId) -> Answer<Result<RepliesPage, ReelsError>>;

    fn save(&self, id: ReelId, folder: PathBuf) -> Answer<Result<Saved, ReelsError>>;

    fn leave(&self);
}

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
        let seed = self.reel.wrapping_mul(2_654_435_761) >> 24;
        let base_u = 104u8.wrapping_add(((seed * 17) % 48) as u8);
        let base_v = 112u8.wrapping_add(((seed * 29) % 44) as u8);
        let y_plane = &mut buf[..y_len];
        for row in 0..h {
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
