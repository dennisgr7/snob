use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;

use super::Answer;
use super::feed::FeedUnread;
pub use super::reels::{ReelsError as StoriesError, Saved};
use crate::player::MediaOpener;
use crate::state::flow::Named;

pub const KEPT_FILES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StoryId(pub u64);

impl StoryId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryItem {
    pub id: StoryId,
    pub media: String,
    pub video: bool,
    pub taken_at: Epoch,
    pub lasts: Option<Duration>,
    pub sound: bool,
    pub song: Option<Song>,
    pub reshared_from: Option<String>,
    pub mentions: Vec<String>,
    pub made_with: Option<String>,
    pub liked: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryReel {
    pub id: String,
    pub title: String,
    pub latest_at: Option<Epoch>,
    pub items: Vec<StoryItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    Stories,
    Highlight(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    pub reels: Vec<StoryReel>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Photo(PathBuf),
    Video {
        has_audio: bool,
    },
    Cover {
        file: Option<PathBuf>,
        command: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whole {
    Reel(String),
    Tray,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SavedAll {
    pub saved: usize,
    pub already: usize,
    pub failed: usize,
}

pub trait Stories: Send + Sync + 'static {
    fn check_ffmpeg(&self) -> Result<(), String>;

    fn opener(&self) -> Arc<dyn MediaOpener>;

    fn open(
        &self,
        who: Named,
        viewer: Pk,
        on: Open,
        tray: Vec<String>,
    ) -> Answer<Result<Opened, StoriesError>>;

    fn more(&self, id: String) -> Answer<Result<Opened, StoriesError>>;

    fn prepare(&self, id: StoryId) -> Answer<Result<Shown, StoriesError>>;

    fn save(&self, id: StoryId, folder: PathBuf) -> Answer<Result<Saved, StoriesError>>;

    fn save_all(
        &self,
        what: Whole,
        folder: PathBuf,
        stop: CancelToken,
    ) -> Answer<Result<SavedAll, StoriesError>>;

    fn like(&self, id: StoryId, wanted: bool) -> Answer<Result<bool, FeedUnread>>;

    fn looked_at(&self, id: StoryId, played: Option<bool>) -> Answer<bool>;

    fn close(&self);
}

pub fn media_of(pk: &str) -> String {
    let media = pk.split('_').next().unwrap_or_default();
    if !media.is_empty() && media.len() <= 24 && media.bytes().all(|b| b.is_ascii_digit()) {
        media.to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_storys_number_is_the_digits_before_its_owners() {
        assert_eq!(media_of("3600000000000000001_9001"), "3600000000000000001");
        assert_eq!(media_of("3600000000000000001"), "3600000000000000001");
        for odd in ["", "_9001", "abc_1", "12/34", "1 2", &"9".repeat(25)] {
            assert_eq!(media_of(odd), "", "{odd:?}");
        }
    }

    proptest::proptest! {
        #[test]
        fn a_storys_number_never_panics_and_is_digits_alone(pk in ".{0,48}") {
            let media = media_of(&pk);
            proptest::prop_assert!(media.bytes().all(|b| b.is_ascii_digit()));
        }
    }
}
