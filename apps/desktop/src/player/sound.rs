//! A reel's sound kept once it was decoded whole ([`KeptSounds`]), so that
//! playing it again starts no decoder: every time a reel plays again an
//! ffmpeg was started for its sound, to decode the same samples. A loop, or
//! a sound opened again after a pause or a change of output, reads the copy.
//!
//! **Only a sound read to its own end is kept**, never one cut short by its
//! player letting go of it ([`Keeping`]), and only a short one
//! ([`MOST_KEPT`]): a longer one is decoded each time, as before.

use std::io::{self, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use snob_engine::platform::ffmpeg::play::CHANNELS;
use snob_engine::platform::system::sync::lock;

use super::read::AudioStream;

/// The most of one sound kept, in bytes of `f32` samples: 43 seconds of
/// stereo at 48 kHz, which most reels are under.
pub const MOST_KEPT: usize = 16 * 1024 * 1024;

/// How many sounds are kept: the one playing and the one before it, the two
/// a person goes between.
const SOUNDS_KEPT: usize = 2;

/// The bytes of one moment of sound: a sample of each channel.
const MOMENT: usize = CHANNELS as usize * std::mem::size_of::<f32>();

/// Which sound: its reel, and the rate it was decoded at.
type Key = (u64, u32);

/// The sounds decoded whole, newest first.
#[derive(Default)]
pub struct KeptSounds {
    kept: Mutex<Vec<(Key, Arc<Vec<u8>>)>>,
}

impl KeptSounds {
    /// The sound of `reel` at `rate` from `from_secs` on, when it is kept:
    /// a stream no process stands behind.
    pub fn again(&self, reel: u64, rate: u32, from_secs: f64) -> Option<AudioStream> {
        let sound = lock(&self.kept)
            .iter()
            .find(|(key, _)| *key == (reel, rate))
            .map(|(_, sound)| Arc::clone(sound))?;
        let moments = (from_secs.max(0.0) * f64::from(rate)).round() as usize;
        let at = moments.saturating_mul(MOMENT).min(sound.len());
        Some(AudioStream::from_reader(
            rate,
            Box::new(Again { sound, at }),
        ))
    }

    /// `stream`, the sound of `reel` at `rate` from its start, kept as it
    /// is read when it is read to its end.
    pub fn keeping(self: &Arc<Self>, reel: u64, rate: u32, stream: AudioStream) -> AudioStream {
        let let_go = Arc::new(AtomicBool::new(false));
        AudioStream {
            rate: stream.rate,
            reader: Box::new(Keeping {
                reader: stream.reader,
                heard: Some(Vec::new()),
                let_go: Arc::clone(&let_go),
                key: (reel, rate),
                into: Arc::clone(self),
            }),
            guard: Some(Box::new(LetGo {
                let_go,
                _process: stream.guard,
            })),
        }
    }

    /// The sound of `reel` at `rate` from `from_secs`: its copy when it was
    /// decoded whole, or what `open` starts, kept as it plays when it plays
    /// from the start.
    pub fn open(
        self: &Arc<Self>,
        reel: u64,
        rate: u32,
        from_secs: f64,
        open: impl FnOnce() -> anyhow::Result<AudioStream>,
    ) -> anyhow::Result<AudioStream> {
        if let Some(again) = self.again(reel, rate, from_secs) {
            return Ok(again);
        }
        let opened = open()?;
        Ok(if from_secs <= 0.0 {
            self.keeping(reel, rate, opened)
        } else {
            opened
        })
    }

    /// Lets go of every sound whose reel `still` does not hold.
    pub fn keep_only(&self, still: impl Fn(u64) -> bool) {
        lock(&self.kept).retain(|((reel, _), _)| still(*reel));
    }

    fn keep(&self, key: Key, sound: Vec<u8>) {
        let mut kept = lock(&self.kept);
        kept.retain(|(held, _)| *held != key);
        kept.insert(0, (key, Arc::new(sound)));
        kept.truncate(SOUNDS_KEPT);
    }

    #[cfg(test)]
    fn holds(&self, reel: u64, rate: u32) -> bool {
        lock(&self.kept).iter().any(|(key, _)| *key == (reel, rate))
    }
}

/// A kept sound read again, from where it was asked.
struct Again {
    sound: Arc<Vec<u8>>,
    at: usize,
}

impl Read for Again {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let take = out.len().min(self.sound.len() - self.at);
        out[..take].copy_from_slice(&self.sound[self.at..self.at + take]);
        self.at += take;
        Ok(take)
    }
}

/// A sound copied as it is read, and kept at its end. **An end that came
/// because the player let go of the stream is not the sound's**: the process
/// is ended then, which reads as an end too.
struct Keeping {
    reader: Box<dyn Read + Send>,
    /// What was read so far; none once it is longer than [`MOST_KEPT`].
    heard: Option<Vec<u8>>,
    let_go: Arc<AtomicBool>,
    key: Key,
    into: Arc<KeptSounds>,
}

impl Read for Keeping {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let read = self.reader.read(out)?;
        if out.is_empty() {
            return Ok(read);
        }
        if read == 0 {
            if let Some(heard) = self.heard.take()
                && !self.let_go.load(Ordering::SeqCst)
            {
                self.into.keep(self.key, heard);
            }
        } else if let Some(heard) = &mut self.heard {
            if heard.len() + read > MOST_KEPT {
                self.heard = None;
            } else {
                heard.extend_from_slice(&out[..read]);
            }
        }
        Ok(read)
    }
}

/// Says the stream was let go of, before the process behind it is ended:
/// the fields are dropped after this is.
struct LetGo {
    let_go: Arc<AtomicBool>,
    _process: Option<Box<dyn Send>>,
}

impl Drop for LetGo {
    fn drop(&mut self) {
        self.let_go.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(bytes: Vec<u8>) -> AudioStream {
        AudioStream::from_reader(48_000, Box::new(io::Cursor::new(bytes)))
    }

    fn all(mut stream: AudioStream) -> Vec<u8> {
        let mut read = Vec::new();
        stream.reader.read_to_end(&mut read).unwrap();
        read
    }

    #[test]
    fn a_sound_read_to_its_end_is_kept_and_read_again_from_any_moment() {
        let sounds = Arc::new(KeptSounds::default());
        let sound: Vec<u8> = (0..48_000u32 * 8).map(|n| n as u8).collect();
        assert!(sounds.again(7, 48_000, 0.0).is_none());

        let first = sounds.keeping(7, 48_000, stream(sound.clone()));
        assert_eq!(all(first), sound, "it plays as it is kept");
        assert_eq!(all(sounds.again(7, 48_000, 0.0).unwrap()), sound);
        // Half a second in: 24 000 moments of 8 bytes.
        assert_eq!(
            all(sounds.again(7, 48_000, 0.5).unwrap()),
            sound[24_000 * 8..]
        );
        assert!(all(sounds.again(7, 48_000, 9.0).unwrap()).is_empty());
        assert!(sounds.again(7, 44_100, 0.0).is_none(), "another rate");
        assert!(sounds.again(8, 48_000, 0.0).is_none(), "another reel");
    }

    #[test]
    fn a_sound_let_go_of_before_its_end_is_not_kept() {
        let sounds = Arc::new(KeptSounds::default());
        let mut cut = sounds.keeping(7, 48_000, stream(vec![1; 64]));
        let mut some = [0u8; 16];
        assert_eq!(cut.reader.read(&mut some).unwrap(), 16);
        // The player lets go: the guard goes first, then the end is read.
        cut.guard = None;
        assert!(all(cut).len() == 48);
        assert!(!sounds.holds(7, 48_000));
    }

    #[test]
    fn a_long_sound_is_not_kept_and_only_the_last_two_are() {
        let sounds = Arc::new(KeptSounds::default());
        let long = sounds.keeping(1, 48_000, stream(vec![0; MOST_KEPT + 8]));
        assert_eq!(all(long).len(), MOST_KEPT + 8);
        assert!(!sounds.holds(1, 48_000));

        for reel in 2..=4 {
            all(sounds.keeping(reel, 48_000, stream(vec![0; 80])));
        }
        assert!(!sounds.holds(2, 48_000), "the oldest went");
        assert!(sounds.holds(3, 48_000) && sounds.holds(4, 48_000));
        sounds.keep_only(|reel| reel == 4);
        assert!(!sounds.holds(3, 48_000) && sounds.holds(4, 48_000));
    }
}
