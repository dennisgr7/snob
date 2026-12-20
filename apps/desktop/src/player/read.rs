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

const FRAMES_AHEAD: usize = 2;

const BGRA_POOL_MAX: usize = 4;

static NEXT_PAIR: AtomicU64 = AtomicU64::new(1);

static BGRA_POOL: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

pub fn take_bgra(bytes: usize) -> Vec<u8> {
    if bytes == 0 {
        return Vec::new();
    }
    let mut pool = lock(&BGRA_POOL);
    if let Some(pos) = pool
        .iter()
        .position(|buf| buf.capacity() >= bytes && buf.capacity() <= bytes.saturating_mul(2))
    {
        let mut buf = pool.swap_remove(pos);
        buf.clear();
        return buf;
    }
    Vec::with_capacity(bytes)
}

pub fn recycle_bgra(mut buf: Vec<u8>) {
    if buf.capacity() == 0 {
        return;
    }
    buf.clear();
    let mut pool = lock(&BGRA_POOL);
    if pool.len() < BGRA_POOL_MAX {
        pool.push(buf);
    }
}

pub struct DecodedFrame {
    pub index: u64,
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReelMeta {
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
    pub duration: Duration,
    pub bt709: bool,
}

pub trait FrameReader: Send + 'static {
    fn picture(&self) -> Picture;

    fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>>;
}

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

impl FrameReader for crate::system::media::NativeVideo {
    fn picture(&self) -> Picture {
        crate::system::media::NativeVideo::picture(self)
    }

    fn read_into(&mut self, buf: &mut Vec<u8>) -> io::Result<Option<u64>> {
        crate::system::media::NativeVideo::read_into(self, buf)
    }
}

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

#[derive(Debug, Clone, Copy)]
pub struct OpenRequest {
    pub reel: u64,
    pub from: u64,
    pub decode: (u32, u32),
    pub when: When,
    pub sound: Option<u32>,
}

pub struct OpenedPair {
    pub video: OpenedVideo,
    pub audio: Option<AudioStream>,
    pub meta: ReelMeta,
}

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

#[derive(Debug, Clone)]
pub struct FfmpegReel {
    pub source: Source,
    pub duration: Duration,
    pub bt709: bool,
}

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

pub fn ffmpeg_meta(entry: &FfmpegReel) -> ReelMeta {
    ReelMeta {
        width: entry.source.width,
        height: entry.source.height,
        rate: entry.source.rate,
        duration: entry.duration,
        bt709: entry.bt709,
    }
}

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

pub fn open_ffmpeg_audio(
    ffmpeg: &Ffmpeg,
    entry: &FfmpegReel,
    from: u64,
    rate: u32,
) -> Result<AudioStream> {
    let audio = ffmpeg.audio(&entry.source, from, rate)?;
    Ok(AudioStream::from_ffmpeg(audio))
}

pub fn open_native_video(entry: &FfmpegReel, from: u64, decode: (u32, u32)) -> Result<OpenedVideo> {
    let video = crate::system::media::open_video(
        &entry.source.video,
        entry.source.width,
        entry.source.height,
        entry.source.rate,
        from,
        decode,
    )?;
    Ok(OpenedVideo::from_reader(Box::new(video), entry.bt709))
}

pub fn open_native_audio(entry: &FfmpegReel, from: u64, rate: u32) -> Result<AudioStream> {
    let from_secs = entry.source.rate.seconds_at(from);
    let audio = crate::system::media::open_audio(&entry.source.audio, rate, from_secs)?;
    Ok(AudioStream::from_reader(rate, Box::new(audio)))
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

pub struct VideoReader {
    pub picture: Picture,
    pub frames: Receiver<DecodedFrame>,
    pub first_ready: Arc<OnceLock<Instant>>,
    pub first_frame: Arc<Mutex<Option<DecodedFrame>>>,
    pub started: Instant,
    _guard: Option<Box<dyn Send>>,
}

impl VideoReader {
    pub fn spawn(opened: OpenedVideo) -> Result<Self> {
        Self::spawn_keeping(opened, false)
    }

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

impl Drop for VideoReader {
    fn drop(&mut self) {
        if let Some(frame) = lock(&self.first_frame).take() {
            recycle_bgra(frame.bgra);
        }
        while let Ok(frame) = self.frames.try_recv() {
            recycle_bgra(frame.bgra);
        }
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
    crate::system::media::init_thread();
    let (width, height) = (picture.width as usize, picture.height as usize);
    let mut wire = Vec::with_capacity(picture.frame_bytes());
    while let Ok(Some(index)) = reader.read_into(&mut wire) {
        if wire.len() < picture.frame_bytes() {
            return;
        }
        let mut bgra = take_bgra(width * height * 4);
        yuv::convert_into(picture.layout, &matrix, &wire, width, height, &mut bgra);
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
        if let Err(err) = tx.send(frame) {
            recycle_bgra(err.0.bgra);
            return;
        }
    }
}

pub struct AudioReader {
    pub track: Arc<AudioTrack>,
    pub rate: u32,
    _guard: Option<Box<dyn Send>>,
}

impl AudioReader {
    pub fn spawn(stream: AudioStream) -> Result<Self> {
        let rate = stream.rate.max(1);
        let track = AudioTrack::new(rate, 0);
        let filling = Arc::clone(&track);
        let guard = stream.guard;
        let reader = stream.reader;
        std::thread::Builder::new()
            .name("player-audio".into())
            .spawn(move || {
                crate::system::media::init_thread();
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

pub struct Pair {
    pub id: u64,
    pub reel: u64,
    pub meta: ReelMeta,
    pub start_frame: u64,
    pub when: When,
    pub audio_start: f64,
    pub video: VideoReader,
    pub audio: Option<AudioReader>,
    pub started: Instant,
}

impl Pair {
    pub fn start(opener: &dyn MediaOpener, req: OpenRequest) -> Result<Self> {
        Self::start_keeping(opener, req, matches!(req.when, When::Ahead))
    }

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

    pub fn replace_video(&mut self, video: VideoReader) -> VideoReader {
        std::mem::replace(&mut self.video, video)
    }

    pub fn replace_audio(
        &mut self,
        audio: Option<AudioReader>,
        start_secs: f64,
    ) -> Option<AudioReader> {
        self.audio_start = start_secs;
        std::mem::replace(&mut self.audio, audio)
    }
}
