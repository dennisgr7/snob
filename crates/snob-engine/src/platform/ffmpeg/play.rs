//! A reel played: its video's frames and its sound's samples, each from an
//! ffmpeg of its own reading a file the engine fetched, handed to the app's
//! player with their geometry. The player owns the clock, the pace, the
//! conversion to BGRA and the picture; nothing here chooses anything about
//! the screen.
//!
//! **Each process reads only the local file it is given** (an absolute path
//! to a file, never an address), with `-protocol_whitelist file,pipe`.
//! **Both spawns take the browsers' start lock** (`system::child`), and both
//! processes end with this one however it ends.
//!
//! A loop is a new pair from frame 0, never `-stream_loop`: the player
//! restarts both at the end of the sound, on one clock.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{ChildStdout, Command, Stdio};

use anyhow::{Result, anyhow};

use super::{Ffmpeg, STDERR_KEPT};
use crate::platform::system::child::{self, Child};

/// Channels of the sound handed out, interleaved `f32` little-endian.
pub const CHANNELS: u16 = 2;

/// The decoder used for a pair started ahead of need, where one is known to
/// be cheaper. DXVA2 for full 1080x1920 at 30 fps took 21.1% of one core
/// against 23.6% in software and 25.3% under d3d11va, whose download costs
/// more (Windows 11 x86-64, RTX 3060 Ti, the prototype of 2026-11-22); on
/// Linux and macOS, software until measured.
const HARDWARE: Option<&str> = if cfg!(windows) { Some("dxva2") } else { None };

/// How many threads a video's decoder is given, in hardware and in software,
/// and its filters one: left to itself ffmpeg takes a thread a processor for
/// each, and every decoding thread keeps frames of its own. Measured on a
/// 16-thread Windows PC with ffmpeg 9.0, December 2026, a 1080x1920 H.264
/// video at 30 fps decoded to 608x1080, private memory and share of one
/// processor: DXVA2 288 MB and 16.4% left to itself, 174 MB and 6.1% so;
/// software 122 MB and 17.4% left to itself, 71 MB and 12.1% so (720x1280 to
/// 344x610: 163 MB to 111, and 68 to 42). A reel on screen keeps three such
/// decoders. Two threads in hardware, where one would do, for a decoder that
/// falls back to software.
const THREADS: (&str, &str) = ("2", "4");

/// A frame rate as a Representation's `frameRate` says it: `30` or
/// `30000/1001`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRate {
    frames: u32,
    seconds: u32,
}

impl FrameRate {
    /// `frames` in `seconds`; `None` when either is 0.
    pub fn new(frames: u32, seconds: u32) -> Option<Self> {
        (frames > 0 && seconds > 0).then_some(Self { frames, seconds })
    }

    /// Reads `30`, or `30000/1001`; `None` for anything else.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        match text.split_once('/') {
            Some((frames, seconds)) => Self::new(frames.parse().ok()?, seconds.parse().ok()?),
            None => Self::new(text.parse().ok()?, 1),
        }
    }

    pub fn per_second(self) -> f64 {
        f64::from(self.frames) / f64::from(self.seconds)
    }

    /// When frame `frame` is shown, in seconds from the start.
    pub fn seconds_at(self, frame: u64) -> f64 {
        frame as f64 * f64::from(self.seconds) / f64::from(self.frames)
    }

    fn arg(self) -> String {
        if self.seconds == 1 {
            self.frames.to_string()
        } else {
            format!("{}/{}", self.frames, self.seconds)
        }
    }
}

/// The two files of one reel, as fetched, and what their manifest says.
#[derive(Debug, Clone)]
pub struct Source {
    pub video: PathBuf,
    pub audio: PathBuf,
    /// The video's own size.
    pub width: u32,
    pub height: u32,
    pub rate: FrameRate,
}

/// When a pair is started: which decoder it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// Ahead of need (the next reel, the loop): the hardware decoder where
    /// one is chosen ([`HARDWARE`]).
    Ahead,
    /// Wanted on screen now (a flick that found nothing ready, a resize, a
    /// resume): software, never `-hwaccel auto`. A cold first frame took
    /// 74 ms in software (worst 122) against 280 ms under `auto` (worst 296),
    /// past the 250 ms bar (the prototype of 2026-11-22).
    Now,
}

/// How a frame's 4:2:0 bytes are laid out on the pipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// Three planes, Y then U then V: a software decode's `yuv420p`.
    I420,
    /// Two planes, Y then U and V interleaved: what a hardware decode
    /// downloads.
    Nv12,
}

impl Layout {
    /// The bytes of one `width` by `height` frame.
    pub fn bytes(self, width: u32, height: u32) -> usize {
        let (width, height) = (width as usize, height as usize);
        width * height + 2 * width.div_ceil(2) * height.div_ceil(2)
    }

    fn pix_fmt(self) -> &'static str {
        match self {
            Self::I420 => "yuv420p",
            Self::Nv12 => "nv12",
        }
    }
}

/// What the video's frames are: their size, layout and rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub layout: Layout,
    pub rate: FrameRate,
}

impl Picture {
    pub fn frame_bytes(&self) -> usize {
        self.layout.bytes(self.width, self.height)
    }
}

/// The frames of a video being played, read one at a time.
pub struct Frames {
    pipe: File,
    bytes: usize,
    next: u64,
}

impl Frames {
    /// Reads the next frame into `frame`, made one frame long (zeroed only
    /// when it grows), and answers its index from the reel's start; `None` at
    /// the video's end.
    pub fn read_into(&mut self, frame: &mut Vec<u8>) -> io::Result<Option<u64>> {
        frame.resize(self.bytes, 0);
        let mut at = 0;
        while at < self.bytes {
            match self.pipe.read(&mut frame[at..]) {
                Ok(0) if at == 0 => return Ok(None),
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(read) => at += read,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        let index = self.next;
        self.next += 1;
        Ok(Some(index))
    }
}

/// A reel's video being decoded.
pub struct Video {
    pub picture: Picture,
    pub frames: Frames,
    pub process: Child,
}

/// The sound of a reel being decoded, as interleaved `f32` little-endian
/// samples of [`CHANNELS`] channels at `rate`.
pub struct Samples {
    out: ChildStdout,
}

impl Read for Samples {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.out.read(buf)
    }
}

/// A reel's sound being decoded.
pub struct Audio {
    pub rate: u32,
    pub samples: Samples,
    pub process: Child,
}

/// The two of a reel started together.
pub struct Playing {
    pub video: Video,
    /// `None` when no sound was asked for: no output device, so the player's
    /// clock is the wall's.
    pub audio: Option<Audio>,
}

impl Ffmpeg {
    /// Starts `source` at frame `from`, its video decoded at `decode` (the
    /// column's size in physical pixels) and, with `sound`, its sound at that
    /// sample rate.
    pub fn play(
        &self,
        source: &Source,
        from: u64,
        decode: (u32, u32),
        when: When,
        sound: Option<u32>,
    ) -> Result<Playing> {
        let video = self.video(source, from, decode, when)?;
        let audio = sound
            .map(|rate| self.audio(source, from, rate))
            .transpose()?;
        Ok(Playing { video, audio })
    }

    /// The video alone, as for a resize, which leaves the sound playing.
    pub fn video(
        &self,
        source: &Source,
        from: u64,
        decode: (u32, u32),
        when: When,
    ) -> Result<Video> {
        let (args, picture) = video_args(source, from, decode, when)?;
        let mut command = self.command(args);
        command.stderr(Stdio::piped());
        let (mut process, pipe) = child::start_into_a_pipe(command, picture.frame_bytes())
            .map_err(|e| {
                super::failed();
                anyhow!("ffmpeg would not start: {e}")
            })?;
        listen(&mut process, "video");
        Ok(Video {
            picture,
            frames: Frames {
                pipe,
                bytes: picture.frame_bytes(),
                next: from,
            },
            process,
        })
    }

    /// The sound alone, from frame `from`'s time, at `rate`.
    pub fn audio(&self, source: &Source, from: u64, rate: u32) -> Result<Audio> {
        let args = audio_args(source, from, rate)?;
        let mut command = self.command(args);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut process = child::start(command).map_err(|e| {
            super::failed();
            anyhow!("ffmpeg would not start: {e}")
        })?;
        let out = process
            .take_stdout()
            .ok_or_else(|| anyhow!("ffmpeg's sound has no pipe"))?;
        listen(&mut process, "audio");
        Ok(Audio {
            rate,
            samples: Samples { out },
            process,
        })
    }

    fn command(&self, args: Vec<OsString>) -> Command {
        let mut command = Command::new(self.path());
        command.args(args).stdin(Stdio::null());
        command
    }
}

/// What every process of a reel is told first: no input, no banner, errors
/// only, and local files and pipes alone.
fn first(args: &mut Vec<OsString>) {
    for arg in [
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-protocol_whitelist",
        "file,pipe",
    ] {
        args.push(arg.into());
    }
}

/// `path`, when it is an absolute path to a file on this machine.
fn local_file(path: &Path) -> Result<&Path> {
    if path.is_absolute() && path.is_file() {
        Ok(path)
    } else {
        Err(anyhow!("{} is not a file on this machine", path.display()))
    }
}

/// Frame `from`'s time, as ffmpeg reads one; `None` at the start.
fn time_of(rate: FrameRate, from: u64) -> Option<String> {
    (from > 0).then(|| format!("{:.6}", rate.seconds_at(from)))
}

/// The size `asked` is decoded at: the source's own when `asked` is as large
/// or larger (the GPU only scales up past it), else `asked` rounded down to
/// even, which 4:2:0 needs. `true` when it is scaled.
fn decoded(source: (u32, u32), asked: (u32, u32)) -> ((u32, u32), bool) {
    if asked.0 >= source.0 || asked.1 >= source.1 {
        return (source, false);
    }
    let even = |n: u32| (n & !1).max(2);
    ((even(asked.0), even(asked.1)), true)
}

fn video_args(
    source: &Source,
    from: u64,
    decode: (u32, u32),
    when: When,
) -> Result<(Vec<OsString>, Picture)> {
    if source.width == 0 || source.height == 0 {
        return Err(anyhow!("the video's size is not known"));
    }
    let input = local_file(&source.video)?;
    let hardware = match when {
        When::Ahead => HARDWARE,
        When::Now => None,
    };
    let ((width, height), scaled) = decoded((source.width, source.height), decode);
    // A software decode writes its own `yuv420p`; a hardware one, the NV12 it
    // downloads, named so a decoder that falls back to software still writes
    // the layout the reader was told.
    let layout = if hardware.is_some() {
        Layout::Nv12
    } else {
        Layout::I420
    };
    let mut args = Vec::new();
    first(&mut args);
    args.extend(["-filter_threads".into(), "1".into()]);
    if let Some(hardware) = hardware {
        args.extend(["-hwaccel".into(), hardware.into()]);
    }
    let threads = if hardware.is_some() {
        THREADS.0
    } else {
        THREADS.1
    };
    args.extend(["-threads".into(), threads.into()]);
    if let Some(at) = time_of(source.rate, from) {
        args.extend(["-ss".into(), at.into()]);
    }
    args.push("-i".into());
    args.push(input.as_os_str().to_os_string());
    args.push("-an".into());
    if scaled {
        // Bilinear, as measured: decoded at the column's size, the picture was
        // presented one to one (max difference 0, 3 of 3), where GPUI drawing
        // a 1080x1920 frame down differed by a mean of 39.8 (2026-11-22).
        args.extend([
            "-vf".into(),
            format!("scale={width}:{height}:flags=bilinear").into(),
        ]);
    }
    for arg in ["-pix_fmt", layout.pix_fmt(), "-fps_mode", "cfr", "-r"] {
        args.push(arg.into());
    }
    args.push(source.rate.arg().into());
    // Each frame in one write into a pipe one frame large (`system::child`).
    for arg in ["-avioflags", "direct", "-f", "rawvideo", "pipe:1"] {
        args.push(arg.into());
    }
    let picture = Picture {
        width,
        height,
        layout,
        rate: source.rate,
    };
    Ok((args, picture))
}

fn audio_args(source: &Source, from: u64, rate: u32) -> Result<Vec<OsString>> {
    if rate == 0 {
        return Err(anyhow!("no sample rate was given"));
    }
    let input = local_file(&source.audio)?;
    let mut args = Vec::new();
    first(&mut args);
    // Its resampler's pool is otherwise a thread a processor: 24 threads on
    // one of 16, 9 with this, for a filter that resamples sound (2026-12-18).
    args.extend(["-filter_threads".into(), "1".into()]);
    args.push("-i".into());
    args.push(input.as_os_str().to_os_string());
    // After `-i`: cut after decoding, exact to the sample. A seek on the
    // input lands on an AAC frame and put the sound 15 to 37 ms off after a
    // resume, against +0.16 to +2.42 ms this way (2026-11-22).
    if let Some(at) = time_of(source.rate, from) {
        args.extend(["-ss".into(), at.into()]);
    }
    args.extend(["-vn".into(), "-ac".into(), CHANNELS.to_string().into()]);
    args.extend(["-ar".into(), rate.to_string().into()]);
    for arg in ["-f", "f32le", "pipe:1"] {
        args.push(arg.into());
    }
    Ok(args)
}

/// Reads what `process` says on a thread of its own, so it never stops on a
/// full pipe, and logs the first of it when it has said anything.
fn listen(process: &mut Child, role: &'static str) {
    let Some(stderr) = process.take_stderr() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name(format!("ffmpeg-{role}"))
        .spawn(move || {
            let mut kept = Vec::new();
            let mut stderr = stderr;
            let _ = (&mut stderr)
                .take(STDERR_KEPT as u64)
                .read_to_end(&mut kept);
            let _ = io::copy(&mut stderr, &mut io::sink());
            let said = String::from_utf8_lossy(&kept);
            let said = said.trim();
            if !said.is_empty() {
                tracing::debug!(role, said = %snob_core::model::printable(said), "ffmpeg said");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(dir: &Path) -> Source {
        let video = dir.join("video.mp4");
        let audio = dir.join("audio.m4a");
        std::fs::write(&video, b"").unwrap();
        std::fs::write(&audio, b"").unwrap();
        Source {
            video,
            audio,
            width: 1080,
            height: 1920,
            rate: FrameRate::new(30, 1).unwrap(),
        }
    }

    fn strings(args: &[OsString]) -> Vec<String> {
        args.iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    fn before(args: &[String], first: &str, then: &str) -> bool {
        let at = |s: &str| args.iter().position(|a| a == s);
        matches!((at(first), at(then)), (Some(a), Some(b)) if a < b)
    }

    #[test]
    fn a_column_as_large_as_the_source_decodes_it_at_its_own_size_unscaled() {
        let dir = tempfile::tempdir().unwrap();
        let (args, picture) = video_args(&source(dir.path()), 0, (1440, 2560), When::Now).unwrap();
        let args = strings(&args);
        assert_eq!((picture.width, picture.height), (1080, 1920));
        assert!(!args.iter().any(|a| a == "-vf"), "{args:?}");
        assert_eq!(picture.layout, Layout::I420);
        assert!(args.windows(2).any(|w| w == ["-pix_fmt", "yuv420p"]));
    }

    #[test]
    fn a_smaller_column_is_decoded_at_its_size_rounded_to_even() {
        let dir = tempfile::tempdir().unwrap();
        let (args, picture) = video_args(&source(dir.path()), 0, (567, 1009), When::Now).unwrap();
        assert_eq!((picture.width, picture.height), (566, 1008));
        assert!(
            strings(&args)
                .windows(2)
                .any(|w| w == ["-vf", "scale=566:1008:flags=bilinear"])
        );
    }

    #[test]
    fn a_pair_wanted_now_decodes_in_software_and_none_is_ever_auto() {
        let dir = tempfile::tempdir().unwrap();
        let source = source(dir.path());
        let (now, _) = video_args(&source, 0, (540, 960), When::Now).unwrap();
        let now = strings(&now);
        assert!(!now.iter().any(|a| a == "-hwaccel"));
        // The decoder's threads are an option of the input, its filters' one
        // of the whole run.
        assert!(now.windows(2).any(|w| w == ["-threads", "4"]));
        assert!(before(&now, "-threads", "-i"), "{now:?}");
        assert!(now.windows(2).any(|w| w == ["-filter_threads", "1"]));
        let (ahead, picture) = video_args(&source, 0, (540, 960), When::Ahead).unwrap();
        let ahead = strings(&ahead);
        assert!(!ahead.iter().any(|a| a == "auto"));
        assert!(ahead.windows(2).any(|w| w == ["-filter_threads", "1"]));
        assert!(before(&ahead, "-threads", "-i"), "{ahead:?}");
        if cfg!(windows) {
            assert!(ahead.windows(2).any(|w| w == ["-threads", "2"]));
            assert!(ahead.windows(2).any(|w| w == ["-hwaccel", "dxva2"]));
            assert_eq!(picture.layout, Layout::Nv12);
            assert!(ahead.windows(2).any(|w| w == ["-pix_fmt", "nv12"]));
        } else {
            assert!(!ahead.iter().any(|a| a == "-hwaccel"));
            assert_eq!(picture.layout, Layout::I420);
        }
    }

    #[test]
    fn the_sound_filters_on_one_thread() {
        let dir = tempfile::tempdir().unwrap();
        let sound = strings(&audio_args(&source(dir.path()), 0, 48_000).unwrap());
        assert!(sound.windows(2).any(|w| w == ["-filter_threads", "1"]));
        assert!(before(&sound, "-filter_threads", "-i"), "{sound:?}");
    }

    #[test]
    fn the_video_seeks_its_input_and_the_sound_its_output_at_one_frames_time() {
        let dir = tempfile::tempdir().unwrap();
        let source = source(dir.path());
        let (video, _) = video_args(&source, 45, (540, 960), When::Now).unwrap();
        let video = strings(&video);
        assert!(before(&video, "-ss", "-i"), "{video:?}");
        assert!(video.windows(2).any(|w| w == ["-ss", "1.500000"]));
        let audio = strings(&audio_args(&source, 45, 48_000).unwrap());
        assert!(before(&audio, "-i", "-ss"), "{audio:?}");
        assert!(audio.windows(2).any(|w| w == ["-ss", "1.500000"]));
        let start = strings(&audio_args(&source, 0, 48_000).unwrap());
        assert!(!start.iter().any(|a| a == "-ss"));
    }

    #[test]
    fn every_process_reads_local_files_and_pipes_alone_at_a_constant_rate() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = source(dir.path());
        source.rate = FrameRate::parse("30000/1001").unwrap();
        let (video, _) = video_args(&source, 0, (540, 960), When::Now).unwrap();
        let video = strings(&video);
        let audio = strings(&audio_args(&source, 0, 44_100).unwrap());
        for args in [&video, &audio] {
            assert!(
                args.windows(2)
                    .any(|w| w == ["-protocol_whitelist", "file,pipe"])
            );
            assert!(before(args, "-protocol_whitelist", "-i"));
            assert!(args.iter().any(|a| a == "-nostdin"));
            assert!(!args.iter().any(|a| a == "-stream_loop"));
        }
        assert!(
            video
                .windows(4)
                .any(|w| w == ["-fps_mode", "cfr", "-r", "30000/1001"])
        );
        assert!(video.windows(2).any(|w| w == ["-avioflags", "direct"]));
        assert!(audio.windows(2).any(|w| w == ["-ar", "44100"]));
        assert!(audio.windows(2).any(|w| w == ["-f", "f32le"]));
    }

    #[test]
    fn an_address_or_a_relative_path_is_never_played() {
        let dir = tempfile::tempdir().unwrap();
        let mut source = source(dir.path());
        source.video = PathBuf::from("https://cdn.example.test/v.mp4");
        assert!(video_args(&source, 0, (540, 960), When::Now).is_err());
        source.video = PathBuf::from("video.mp4");
        assert!(video_args(&source, 0, (540, 960), When::Now).is_err());
        source.audio = dir.path().join("missing.m4a");
        assert!(audio_args(&source, 0, 48_000).is_err());
    }

    #[test]
    fn a_frame_of_either_layout_holds_a_full_plane_and_two_quarter_ones() {
        assert_eq!(Layout::I420.bytes(1080, 1920), 1080 * 1920 * 3 / 2);
        assert_eq!(Layout::Nv12.bytes(1080, 1920), 1080 * 1920 * 3 / 2);
        assert_eq!(Layout::I420.bytes(3, 3), 9 + 2 * 2 * 2);
    }

    #[test]
    fn a_frame_rate_reads_as_a_manifest_writes_it() {
        assert_eq!(FrameRate::parse("30"), FrameRate::new(30, 1));
        assert_eq!(FrameRate::parse("30000/1001"), FrameRate::new(30000, 1001));
        assert_eq!(FrameRate::parse("0"), None);
        assert_eq!(FrameRate::parse("30/0"), None);
        assert_eq!(FrameRate::parse("29.97"), None);
        assert_eq!(FrameRate::new(30, 1).unwrap().seconds_at(45), 1.5);
    }

    proptest::proptest! {
        /// Read from a manifest Instagram wrote: never a panic, and a rate
        /// read is never zero.
        #[test]
        fn a_frame_rate_never_panics_and_is_never_zero(text in ".{0,24}") {
            if let Some(rate) = FrameRate::parse(&text) {
                proptest::prop_assert!(rate.per_second() > 0.0);
                proptest::prop_assert!(rate.seconds_at(u64::from(u32::MAX)).is_finite());
            }
        }
    }
}
