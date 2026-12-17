//! What the story viewer asks of the backend: opening an account's stories
//! or one of its highlights, reading the highlights further along its tray,
//! fetching what it shows of one item, keeping a copy, liking a story, and
//! closing.
//!
//! **No address on the CDN crosses this trait**: a view holds opaque
//! [`StoryId`]s, what it shows of each, and the file of this computer or the
//! [`MediaOpener`] it draws one from. **Only [`Stories::looked_at`] may
//! mark a story as seen**, and only with Incognito off
//! (`snob_engine::looked`).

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

/// How many items a visit keeps the files of at most, the one shown
/// included: the ones around it, so a step back or on shows at once, and a
/// highlight of a hundred videos never fills the disk.
pub const KEPT_FILES: usize = 8;

/// One item of a visit, by the number the backend handed out for it: what
/// the player is told to play, and what a view hands back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StoryId(pub u64);

impl StoryId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// The song a story plays, as its sticker names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Song {
    pub title: String,
    pub artist: Option<String>,
}

/// What a viewer shows of one story or one item of a highlight. Every text
/// was made printable where it was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryItem {
    pub id: StoryId,
    /// Instagram's number for it, which its address carries; empty when its
    /// answer gave none a link can be made of.
    pub media: String,
    pub video: bool,
    pub taken_at: Epoch,
    /// How long a video lasts, when its answer says.
    pub lasts: Option<Duration>,
    /// Whether a video has sound to play.
    pub sound: bool,
    pub song: Option<Song>,
    /// The account whose story it shares.
    pub reshared_from: Option<String>,
    /// The accounts tagged in it, the one it shares left out.
    pub mentions: Vec<String>,
    /// What it was made with, as Instagram names it ("Ray-Ban Meta
    /// glasses").
    pub made_with: Option<String>,
    /// Whether the person has liked it, as its answer said: `None` for an
    /// item of a highlight, and when its answer did not say.
    pub liked: Option<bool>,
}

/// One reel a viewer shows: an account's stories, or one of its highlights.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoryReel {
    /// The owner's pk as text, or `highlight:<id>`, as the tray names it.
    pub id: String,
    /// A highlight's title: empty for an account's stories.
    pub title: String,
    /// When its newest item was posted.
    pub latest_at: Option<Epoch>,
    pub items: Vec<StoryItem>,
}

/// What a viewer is opened on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Open {
    /// What the account has up now.
    Stories,
    /// The highlight `id` of the tray its page holds.
    Highlight(String),
}

/// What one read answered: the account's stories as one reel, none with
/// nothing up; or the highlight asked for and those read with it, in the
/// tray's order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    pub reels: Vec<StoryReel>,
}

/// What a view draws one item from, once fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    /// A photo, as a file of snob's own on this computer.
    Photo(PathBuf),
    /// A video, which [`Stories::opener`] now opens by its id.
    Video { has_audio: bool },
    /// A video with no `ffmpeg` to play it: its cover, when it has one, and
    /// the command that installs `ffmpeg`.
    Cover {
        file: Option<PathBuf>,
        command: String,
    },
}

/// What a download of more than the item shown takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whole {
    /// Every item of the reel `id`: the stories up, or one highlight.
    Reel(String),
    /// Every highlight of the tray.
    Tray,
}

/// What became of a download of more than one item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SavedAll {
    /// Files written now.
    pub saved: usize,
    /// Files an earlier download had written.
    pub already: usize,
    /// Items that could not be fetched, or were not tried after one that
    /// stopped the run.
    pub failed: usize,
}

/// What the story viewer asks of the engine (or a test's script).
pub trait Stories: Send + Sync + 'static {
    /// Whether `ffmpeg` is there to play a video: `Err(install_command)`
    /// when it is not. Nothing is sent, and photos are shown without it.
    fn check_ffmpeg(&self) -> Result<(), String>;

    /// The [`MediaOpener`] the player reads a prepared video from, by its
    /// [`StoryId`].
    fn opener(&self) -> Arc<dyn MediaOpener>;

    /// Opens a viewer of `who` as `viewer`, the account the view acts as,
    /// on `on`: **one request**, and the profile is not read again. `tray`
    /// is every highlight of `who`'s page, in its order. A visit before is
    /// closed first. **Refused as [`StoriesError::NoSession`], with nothing
    /// sent, when `viewer` is no longer the account in use.**
    fn open(
        &self,
        who: Named,
        viewer: Pk,
        on: Open,
        tray: Vec<String>,
    ) -> Answer<Result<Opened, StoriesError>>;

    /// Reads the highlight `id` of the visit's tray and those around it:
    /// one request, a step after the read before.
    fn more(&self, id: String) -> Answer<Result<Opened, StoriesError>>;

    /// Fetches what `id` is shown from into the visit's scratch files, and
    /// for a video registers it with [`Self::opener`]. One fetched before
    /// and still kept ([`KEPT_FILES`]) is answered at once.
    fn prepare(&self, id: StoryId) -> Answer<Result<Shown, StoriesError>>;

    /// Keeps `id` in `folder` from the copy fetched to show it, under the
    /// name a download gives it and never over a file.
    fn save(&self, id: StoryId, folder: PathBuf) -> Answer<Result<Saved, StoriesError>>;

    /// Downloads `what` into `folder`, as `snob stories -d` and `snob
    /// highlights -d` do, until `stop`.
    fn save_all(
        &self,
        what: Whole,
        folder: PathBuf,
        stop: CancelToken,
    ) -> Answer<Result<SavedAll, StoriesError>>;

    /// Likes the story `id` of the visit, or takes its like back
    /// (`wanted`), as the visit's account, **on a person's press**: one
    /// request from snob's home tab, for a story the home tray's gallery
    /// served; any other is refused with nothing sent. Whether it is liked
    /// now, as Instagram said.
    fn like(&self, id: StoryId, wanted: bool) -> Answer<Result<bool, FeedUnread>>;

    /// The story `id` is on screen for the person to see, the first time
    /// in this showing; for a video that plays, `played` is its sound muted
    /// or not. **With Incognito off, and for a story the home tray's gallery
    /// served**, it is marked seen as Instagram's app marks it, and a
    /// video's play reported after. Nothing else is sent, and nothing is
    /// kept to send later. Whether the seen went.
    fn looked_at(&self, id: StoryId, played: Option<bool>) -> Answer<bool>;

    /// Ends the visit: what is in flight is let go of and every scratch
    /// file removed.
    fn close(&self);
}

/// The number of a story's own in `pk` (`<media>_<owner>`, or the media's
/// alone): what its address carries. Empty for anything else.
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
