//! What the Reels section and the story viewer share on the engine: the
//! sources a visit prepared for the player ([`PreparedSource`]), the
//! [`MediaOpener`] that opens them ([`EngineOpener`]), and how a failure is
//! said to either ([`from_unread`]). **A sound decoded whole is opened again
//! from its copy** (`player::sound`): a loop starts an ffmpeg for the video
//! alone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::{Result, anyhow};
use snob_core::Pk;
use snob_engine::local::paths::AppPaths;
use snob_engine::platform::ffmpeg::Ffmpeg;
use snob_engine::platform::ffmpeg::play::{FrameRate, When};
use snob_engine::platform::system::sync::lock;

use super::unread;
use crate::backend::Unread;
use crate::backend::reels::ReelsError;
#[cfg(feature = "testing")]
use crate::backend::reels::{StillAudio, StillVideo};
use crate::player::read::{ffmpeg_meta, open_ffmpeg_audio, open_ffmpeg_pair, open_ffmpeg_video};
use crate::player::sound::KeptSounds;
use crate::player::{
    AudioStream, FfmpegReel, MediaOpener, OpenRequest, OpenedPair, OpenedVideo, ReelMeta,
};

/// What a visit prepared, by the number the player is told to play.
pub(super) type Sources = Arc<Mutex<HashMap<u64, PreparedSource>>>;

/// Prepared playback source for one reel in this visit.
#[derive(Clone)]
pub(super) enum PreparedSource {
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

pub(super) fn find_ffmpeg() -> Result<Ffmpeg> {
    Ffmpeg::find(None).ok_or_else(|| anyhow!("ffmpeg is not available"))
}

impl PreparedSource {
    pub(super) fn meta(&self) -> ReelMeta {
        match self {
            Self::Ffmpeg { reel, .. } => ffmpeg_meta(reel),
            #[cfg(feature = "testing")]
            Self::Still { meta, .. } => *meta,
        }
    }
}

/// Dynamic [`MediaOpener`] backed by the reels prepared for the current visit.
pub(super) struct EngineOpener {
    sources: Sources,
    /// The sounds of this player's reels decoded whole.
    sounds: Arc<KeptSounds>,
}

impl EngineOpener {
    pub(super) fn over(sources: Sources) -> Self {
        Self {
            sources,
            sounds: Arc::default(),
        }
    }

    /// The reel's source, and no sound kept of a reel no longer prepared.
    fn source(&self, reel: u64) -> Result<PreparedSource> {
        let sources = lock(&self.sources);
        self.sounds.keep_only(|reel| sources.contains_key(&reel));
        sources
            .get(&reel)
            .cloned()
            .ok_or_else(|| anyhow!("reel {reel} is not prepared"))
    }

    /// The reel's sound from frame `from`: its copy when it was decoded
    /// whole, or an ffmpeg's, kept as it plays when it plays from the start.
    fn sound(
        &self,
        ffmpeg: Option<&Ffmpeg>,
        reel: u64,
        entry: &FfmpegReel,
        from: u64,
        rate: u32,
    ) -> Result<AudioStream> {
        let from_secs = entry.source.rate.seconds_at(from);
        self.sounds.open(reel, rate, from_secs, || match ffmpeg {
            Some(ffmpeg) => open_ffmpeg_audio(ffmpeg, entry, from, rate),
            None => open_ffmpeg_audio(&find_ffmpeg()?, entry, from, rate),
        })
    }
}

impl MediaOpener for EngineOpener {
    fn meta(&self, reel: u64) -> Option<ReelMeta> {
        lock(&self.sources).get(&reel).map(PreparedSource::meta)
    }

    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
        match self.source(req.reel)? {
            PreparedSource::Ffmpeg { reel, has_audio } => {
                let ffmpeg = find_ffmpeg()?;
                let mut pair =
                    open_ffmpeg_pair(&ffmpeg, &reel, OpenRequest { sound: None, ..req })?;
                if let Some(rate) = req.sound.filter(|_| has_audio) {
                    pair.audio =
                        Some(self.sound(Some(&ffmpeg), req.reel, &reel, req.from, rate)?);
                }
                Ok(pair)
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
        match self.source(reel)? {
            PreparedSource::Ffmpeg { reel: entry, .. } => {
                open_ffmpeg_video(&find_ffmpeg()?, &entry, from, decode, when)
            }
            #[cfg(feature = "testing")]
            PreparedSource::Still { meta, .. } => Ok(StillVideo::opened(reel, decode, from, meta)),
        }
    }

    fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
        match self.source(reel)? {
            PreparedSource::Ffmpeg {
                reel: entry,
                has_audio,
            } => {
                if !has_audio {
                    return Err(anyhow!("reel {reel} has no audio track"));
                }
                self.sound(None, reel, &entry, from, rate)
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

pub(super) fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .map(str::to_string)
        .unwrap_or_else(|| path.display().to_string())
}

pub(super) fn from_unread(err: Unread) -> ReelsError {
    match err {
        Unread::NoSession => ReelsError::NoSession,
        Unread::Paused(until) => ReelsError::Paused(until),
        Unread::Failed(id) => ReelsError::Failed(id),
        Unread::Hidden | Unread::Nobody | Unread::BlocksYou | Unread::Elsewhere => {
            ReelsError::Failed(String::new())
        }
    }
}

pub(super) fn from_anyhow(
    paths: &AppPaths,
    viewer: Pk,
    err: impl Into<anyhow::Error>,
) -> ReelsError {
    from_unread(unread(paths, viewer, &err.into()))
}

/// `fps` frames a second as a player counts them: the broadcast rates as
/// the fractions they are, anything else to the whole frame.
pub(super) fn frame_rate(fps: f64) -> FrameRate {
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
