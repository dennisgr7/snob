//! Reader threads for one playing reel: the video reader reads one 4:2:0
//! frame at a time into a single reused buffer and converts it to BGRA off
//! the pacing thread (`yuv`), and the audio reader streams interleaved stereo
//! `f32le` samples into [`AudioTrack`](super::clock::AudioTrack).
//!
//! Stream creation sits behind [`MediaOpener`] so both real
//! `snob_engine::ffmpeg::play` processes ([`FfmpegOpener`]) and deterministic
//! scripted test streams plug into the same player.

use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use snob_engine::platform::ffmpeg::Ffmpeg;
use snob_engine::platform::ffmpeg::play::{Audio, FrameRate, Frames, Picture, Source, Video, When};
use snob_engine::platform::system::sync::lock;

use super::clock::AudioTrack;
use super::sound::KeptSounds;
use super::yuv::{self, Matrix};

/// Decoded BGRA frames buffered between the video reader thread and the
/// pacer, providing backpressure on ffmpeg's pipe.
const FRAMES_AHEAD: usize = 2;

static NEXT_PAIR: AtomicU64 = AtomicU64::new(1);

/// A single decoded video frame in BGRA format ready for `RenderImage`.
pub struct DecodedFrame {
    pub index: u64,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Metadata of a reel known before decoding starts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReelMeta {
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
    pub duration: Duration,
    pub bt709: bool,
}

/// Source of 4:2:0 video frames (an ffmpeg frame pipe or a scripted stream).
pub trait FrameReader: Send + 'static {
    fn picture(&self) -> Picture;

    /// Reads the next 4:2:0 frame into `buf` (reused across frames, never
    /// zeroed again once grown) and returns its frame index, or `None` at
    /// EOF.
    fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>>;
}

/// Wraps `snob_engine::ffmpeg::play::Frames`; the backing ffmpeg process is
/// held on [`VideoReader`] so dropping the handle kills it immediately even if
/// the reader thread is blocked in `read_into`.
pub struct FfmpegVideo {
    picture: Picture,
    frames: Frames,
}

impl FfmpegVideo {
    pub fn split(video: Video) -> (Self, Box<dyn Send>) {
        (
            Self {
                picture: video.picture,
                frames: video.frames,
            },
            Box::new(video.process),
        )
    }
}

impl FrameReader for FfmpegVideo {
    fn picture(&self) -> Picture {
        self.picture
    }

    fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        self.frames.read_into(buf)
    }
}

/// Opened video stream handed to [`VideoReader`].
pub struct OpenedVideo {
    pub reader: Box<dyn FrameReader>,
    pub bt709: bool,
    pub guard: Option<Box<dyn Send>>,
}

impl OpenedVideo {
    pub fn from_ffmpeg(video: Video, bt709: bool) -> Self {
        let (reader, guard) = FfmpegVideo::split(video);
        Self {
            reader: Box::new(reader),
            bt709,
            guard: Some(guard),
        }
    }

    pub fn from_reader(reader: Box<dyn FrameReader>, bt709: bool) -> Self {
        Self {
            reader,
            bt709,
            guard: None,
        }
    }
}

/// Source of interleaved stereo `f32le` PCM bytes; `guard` keeps the
/// backing ffmpeg process alive until [`AudioReader`] is dropped.
pub struct AudioStream {
    pub rate: u32,
    pub reader: Box<dyn Read + Send>,
    pub guard: Option<Box<dyn Send>>,
}

impl AudioStream {
    pub fn from_ffmpeg(audio: Audio) -> Self {
        Self {
            rate: audio.rate,
            reader: Box::new(audio.samples),
            guard: Some(Box::new(audio.process)),
        }
    }

    pub fn from_reader(rate: u32, reader: Box<dyn Read + Send>) -> Self {
        Self {
            rate,
            reader,
            guard: None,
        }
    }
}

/// Parameters for opening a video+audio pair for one reel.
#[derive(Debug, Clone, Copy)]
pub struct OpenRequest {
    pub reel: u64,
    pub from: u64,
    pub decode: (u32, u32),
    pub when: When,
    pub sound: Option<u32>,
}

/// Opened video and optional audio streams for one reel.
pub struct OpenedPair {
    pub video: OpenedVideo,
    pub audio: Option<AudioStream>,
    pub meta: ReelMeta,
}

/// Factory that opens video and audio streams for the player.
pub trait MediaOpener: Send + Sync + 'static {
    fn meta(&self, reel: u64) -> Option<ReelMeta>;
    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair>;
    fn open_video(
        &self,
        reel: u64,
        from: u64,
        decode: (u32, u32),
        when: When,
    ) -> Result<OpenedVideo>;
    fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream>;
}

/// One reel entry for [`FfmpegOpener`].
#[derive(Debug, Clone)]
pub struct FfmpegReel {
    pub source: Source,
    pub duration: Duration,
    pub bt709: bool,
}

/// [`MediaOpener`] backed by `snob_engine::ffmpeg::play`, a sound decoded
/// whole opened again from its copy (`super::sound`).
pub struct FfmpegOpener {
    ffmpeg: Ffmpeg,
    reels: HashMap<u64, FfmpegReel>,
    sounds: Arc<KeptSounds>,
}

impl FfmpegOpener {
    pub fn new(ffmpeg: Ffmpeg, reels: impl IntoIterator<Item = (u64, FfmpegReel)>) -> Self {
        Self {
            ffmpeg,
            reels: reels.into_iter().collect(),
            sounds: Arc::default(),
        }
    }

    fn sound(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
        let entry = self.reel(reel)?;
        let from_secs = entry.source.rate.seconds_at(from);
        self.sounds.open(reel, rate, from_secs, || {
            open_ffmpeg_audio(&self.ffmpeg, entry, from, rate)
        })
    }

    fn reel(&self, id: u64) -> Result<&FfmpegReel> {
        self.reels
            .get(&id)
            .ok_or_else(|| anyhow!("unknown reel {id}"))
    }
}

/// Returns the [`ReelMeta`] for one [`FfmpegReel`].
pub fn ffmpeg_meta(entry: &FfmpegReel) -> ReelMeta {
    ReelMeta {
        width: entry.source.width,
        height: entry.source.height,
        rate: entry.source.rate,
        duration: entry.duration,
        bt709: entry.bt709,
    }
}

/// Opens a video and optional audio pair for one [`FfmpegReel`] through `ffmpeg`.
pub fn open_ffmpeg_pair(
    ffmpeg: &Ffmpeg,
    entry: &FfmpegReel,
    req: OpenRequest,
) -> Result<OpenedPair> {
    let playing = ffmpeg.play(&entry.source, req.from, req.decode, req.when, req.sound)?;
    Ok(OpenedPair {
        video: OpenedVideo::from_ffmpeg(playing.video, entry.bt709),
        audio: playing.audio.map(AudioStream::from_ffmpeg),
        meta: ffmpeg_meta(entry),
    })
}

/// Opens only the video stream for one [`FfmpegReel`] through `ffmpeg`.
pub fn open_ffmpeg_video(
    ffmpeg: &Ffmpeg,
    entry: &FfmpegReel,
    from: u64,
    decode: (u32, u32),
    when: When,
) -> Result<OpenedVideo> {
    let video = ffmpeg.video(&entry.source, from, decode, when)?;
    Ok(OpenedVideo::from_ffmpeg(video, entry.bt709))
}

/// Opens only the audio stream for one [`FfmpegReel`] through `ffmpeg`.
pub fn open_ffmpeg_audio(
    ffmpeg: &Ffmpeg,
    entry: &FfmpegReel,
    from: u64,
    rate: u32,
) -> Result<AudioStream> {
    let audio = ffmpeg.audio(&entry.source, from, rate)?;
    Ok(AudioStream::from_ffmpeg(audio))
}

impl MediaOpener for FfmpegOpener {
    fn meta(&self, reel: u64) -> Option<ReelMeta> {
        self.reels.get(&reel).map(ffmpeg_meta)
    }

    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
        let silent = OpenRequest { sound: None, ..req };
        let mut pair = open_ffmpeg_pair(&self.ffmpeg, self.reel(req.reel)?, silent)?;
        if let Some(rate) = req.sound {
            pair.audio = Some(self.sound(req.reel, req.from, rate)?);
        }
        Ok(pair)
    }

    fn open_video(
        &self,
        reel: u64,
        from: u64,
        decode: (u32, u32),
        when: When,
    ) -> Result<OpenedVideo> {
        open_ffmpeg_video(&self.ffmpeg, self.reel(reel)?, from, decode, when)
    }

    fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
        self.sound(reel, from, rate)
    }
}

/// Running video reader thread pushing converted BGRA frames over a bounded
/// channel. Dropping `VideoReader` closes the channel and drops the backing
/// process guard immediately so the thread unblocks and exits at once.
pub struct VideoReader {
    pub picture: Picture,
    pub frames: Receiver<DecodedFrame>,
    /// Set as soon as the first decoded BGRA frame is ready.
    pub first_ready: Arc<OnceLock<Instant>>,
    /// A copy of that first frame, where the stream was started ahead of
    /// its play: what the view shows of the reel before it plays. Taken
    /// once, by whoever hands it over.
    pub first_frame: Arc<Mutex<Option<DecodedFrame>>>,
    pub started: Instant,
    _guard: Option<Box<dyn Send>>,
}

impl VideoReader {
    pub fn spawn(opened: OpenedVideo) -> Result<Self> {
        Self::spawn_keeping(opened, false)
    }

    /// [`Self::spawn`], keeping a copy of the first frame when
    /// `keep_first`: one frame's bytes, for a stream started ahead alone.
    pub fn spawn_keeping(opened: OpenedVideo, keep_first: bool) -> Result<Self> {
        let picture = opened.reader.picture();
        let (tx, frames) = sync_channel(FRAMES_AHEAD);
        let first_ready = Arc::new(OnceLock::new());
        let ready = Arc::clone(&first_ready);
        let first_frame = Arc::new(Mutex::new(None));
        let kept = keep_first.then(|| Arc::clone(&first_frame));
        let matrix = Matrix::of(opened.bt709);
        let started = Instant::now();
        let guard = opened.guard;
        let reader = opened.reader;
        std::thread::Builder::new()
            .name("player-video".into())
            .spawn(move || read_video_loop(reader, picture, matrix, tx, ready, kept))
            .map_err(|e| anyhow!("video reader thread failed to start: {e}"))?;
        Ok(Self {
            picture,
            frames,
            first_ready,
            first_frame,
            started,
            _guard: guard,
        })
    }
}

fn read_video_loop(
    mut reader: Box<dyn FrameReader>,
    picture: Picture,
    matrix: Matrix,
    tx: SyncSender<DecodedFrame>,
    ready: Arc<OnceLock<Instant>>,
    mut kept: Option<Arc<Mutex<Option<DecodedFrame>>>>,
) {
    let (width, height) = (picture.width as usize, picture.height as usize);
    // One reused 4:2:0 buffer kept for the stream's life, never re-zeroed per frame.
    let mut wire = Vec::with_capacity(picture.frame_bytes());
    while let Ok(Some(index)) = reader.read_into(&mut wire) {
        if wire.len() < picture.frame_bytes() {
            return;
        }
        let bgra = yuv::convert(picture.layout, &matrix, &wire, width, height);
        if let Some(kept) = kept.take() {
            *lock(&kept) = Some(DecodedFrame {
                index,
                width: picture.width,
                height: picture.height,
                bgra: bgra.clone(),
            });
        }
        let _ = ready.set(Instant::now());
        let frame = DecodedFrame {
            index,
            width: picture.width,
            height: picture.height,
            bgra,
        };
        if tx.send(frame).is_err() {
            return;
        }
    }
}

/// Running audio reader thread filling an [`AudioTrack`]. Dropping it closes
/// the track and drops the backing process guard immediately so the thread
/// unblocks and exits at once.
pub struct AudioReader {
    pub track: Arc<AudioTrack>,
    pub rate: u32,
    _guard: Option<Box<dyn Send>>,
}

impl AudioReader {
    pub fn spawn(stream: AudioStream) -> Result<Self> {
        let rate = stream.rate.max(1);
        // Play to the audio stream's actual EOF rather than truncating at the
        // container's declared video duration (an unequal pair loops at the
        // end of the audio track).
        let track = AudioTrack::new(rate, 0);
        let filling = Arc::clone(&track);
        let guard = stream.guard;
        let reader = stream.reader;
        std::thread::Builder::new()
            .name("player-audio".into())
            .spawn(move || {
                filling.fill_from(reader);
            })
            .map_err(|e| anyhow!("audio reader thread failed to start: {e}"))?;
        Ok(Self {
            track,
            rate,
            _guard: guard,
        })
    }
}

impl Drop for AudioReader {
    fn drop(&mut self) {
        self.track.close();
    }
}

/// A live video+audio pair for one reel, started at `start_frame`.
pub struct Pair {
    pub id: u64,
    pub reel: u64,
    pub meta: ReelMeta,
    pub start_frame: u64,
    /// The decoder it was started with.
    pub when: When,
    /// Reel position in seconds where the current audio track begins.
    pub audio_start: f64,
    pub video: VideoReader,
    pub audio: Option<AudioReader>,
    pub started: Instant,
}

impl Pair {
    pub fn start(opener: &dyn MediaOpener, req: OpenRequest) -> Result<Self> {
        Self::start_keeping(opener, req, matches!(req.when, When::Ahead))
    }

    /// [`Self::start`], keeping a copy of its first frame when `keep_first`:
    /// a pair started ahead, whichever decoder it was given.
    pub fn start_keeping(
        opener: &dyn MediaOpener,
        req: OpenRequest,
        keep_first: bool,
    ) -> Result<Self> {
        let started = Instant::now();
        let opened = opener.open_pair(req)?;
        let start_secs = opened.meta.rate.seconds_at(req.from);
        let video = VideoReader::spawn_keeping(opened.video, keep_first)?;
        let audio = opened.audio.map(AudioReader::spawn).transpose()?;
        Ok(Self {
            id: NEXT_PAIR.fetch_add(1, Ordering::Relaxed),
            reel: req.reel,
            meta: opened.meta,
            start_frame: req.from,
            when: req.when,
            audio_start: start_secs,
            video,
            audio,
            started,
        })
    }

    pub fn decode_size(&self) -> (u32, u32) {
        (self.video.picture.width, self.video.picture.height)
    }

    pub fn audio_rate(&self) -> Option<u32> {
        self.audio.as_ref().map(|a| a.rate)
    }

    pub fn track(&self) -> Option<Arc<AudioTrack>> {
        self.audio.as_ref().map(|a| Arc::clone(&a.track))
    }

    /// Replaces the video stream, returning the previous one to drop off the
    /// pacing thread.
    pub fn replace_video(&mut self, video: VideoReader) -> VideoReader {
        std::mem::replace(&mut self.video, video)
    }

    /// Replaces the audio stream, returning the previous one to drop off the
    /// pacing thread.
    pub fn replace_audio(
        &mut self,
        audio: Option<AudioReader>,
        start_secs: f64,
    ) -> Option<AudioReader> {
        self.audio_start = start_secs;
        std::mem::replace(&mut self.audio, audio)
    }
}
