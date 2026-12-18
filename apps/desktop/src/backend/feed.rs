//! What Home asks of the backend for its left column: the stories tray (the
//! accounts the person follows that have stories up) and the home feed, a
//! page at a time, and for a post of it a like, a save (Instagram's
//! bookmark) and a copy kept.
//!
//! The engine's backend reads both, the feed's pages after the first each
//! from the cursor the page before handed out, sends a like and a save as
//! `api::writes::{LikePost, SavePost}`, and keeps a post's files as
//! `snob post -d` does (`api::media::DownloadPost`). The scripted backend,
//! and a test build told `--feed-fixtures`, answer the invented ones of
//! [`invented`].
//!
//! **Nothing here marks a story as seen** (only the story viewer may, with
//! Incognito off: `stories::Stories::looked_at`), and a like, a save or a repost is
//! sent only
//! from a person's press, one at a time a post
//! (`snob_engine::actions::writes::like::HeartState`).
//! As elsewhere, a view hands back a [`Cursor`] it was handed and never makes
//! one, and no address on the CDN crosses this trait: pictures arrive as
//! files of this computer.

use std::path::PathBuf;

use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;
use tokio::sync::watch;

pub use super::reels::Saved;
pub use super::stories::SavedAll;
use super::{Answer, Cursor, Tile};
use crate::state::flow::Named;

#[cfg(feature = "testing")]
pub mod invented;

/// An account of the tray: one that has stories up now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayEntry {
    pub owner: Named,
    /// Its small picture on disk, when it came.
    pub picture: Option<PathBuf>,
    /// Where its small picture is, when it is not on disk yet: what
    /// `ProfileBackend::pictures` fetches.
    pub picture_at: Option<String>,
    /// Every story it has up was seen, as Instagram says, or as the story
    /// viewer marked them in this run with Incognito off; what the person
    /// watches under Incognito does not change it.
    pub seen: bool,
    /// When its newest story was posted.
    pub latest_at: Option<Epoch>,
}

/// The stories tray, in the order Instagram answered it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tray {
    pub entries: Vec<TrayEntry>,
}

/// One post of the home feed, as the app models a post of a profile's grid
/// ([`Tile`]), with what a card of the feed shows beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedPost {
    /// Its code, kind, caption, owner's username, time and counts. Its
    /// `thumb` is the picture the card shows: a photo, a carousel's first
    /// item, or a video's cover, at the card's width.
    pub tile: Tile,
    /// Whose it is: the way to their profile.
    pub owner: Named,
    /// The owner's small picture on disk, when it came.
    pub owner_picture: Option<PathBuf>,
    /// The picture's width and height, when the answer said: the card takes
    /// its shape, held between Instagram's 4:5 and 1.91:1.
    pub size: Option<(u32, u32)>,
    /// The account in use likes it, as the answer said.
    pub liked: Option<bool>,
    /// Instagram hides its likes count.
    pub likes_hidden: bool,
}

/// A page of the home feed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedPage {
    /// Its posts, newest first, ads and suggestions left out by the engine.
    pub posts: Vec<FeedPost>,
    /// Where the page after it is read from; none past the feed's end or
    /// past the most pages a visit reads.
    pub next: Option<Cursor>,
}

/// What became of a post's files kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostKept {
    /// Its one file, saved now or found there by an earlier download.
    One(Saved),
    /// Its files, when it had more than one or not all of them were saved.
    Several(SavedAll),
}

/// Why something of the feed was not read or done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedUnread {
    /// The engine cannot read it yet: Home shows its summary alone.
    NotYet,
    /// No account is signed in, or the view acts as one no longer in use.
    NoSession,
    /// Instagram asked for a pause, until then when it said.
    Paused(Option<Epoch>),
    /// A repost would wait for Instagram's pace until then, so it was not
    /// sent: a press is never held for it.
    Later(Epoch),
    /// Anything else, under the code it was logged as.
    Failed(String),
}

/// Home's stories tray and feed.
pub trait FeedBackend: Send + Sync + 'static {
    /// The stories tray of `viewer`, the account in use: **one request, and
    /// no story is read or marked as seen**; a story pressed is opened by
    /// the story viewer (`stories::Stories::open`).
    fn stories_tray(&self, viewer: Pk, stop: CancelToken) -> Answer<Result<Tray, FeedUnread>>;

    /// A page of `viewer`'s home feed: the first with `after` none, else the
    /// one `after` points at, handed out by the page before. **One request,
    /// paced by the engine** as a tab's next page is
    /// (`ProfileBackend::more_tiles`): `resting` says until when it rests,
    /// until `stop`. A page that failed leaves `after` where it was.
    fn home_feed(
        &self,
        after: Option<Cursor>,
        viewer: Pk,
        resting: watch::Sender<Option<Epoch>>,
        stop: CancelToken,
    ) -> Answer<Result<FeedPage, FeedUnread>>;

    /// Likes the post `code` of the feed, or with `wanted` false takes the
    /// like back, as `viewer`: **only on a person's press**, and the answer
    /// is whether the post is liked after.
    fn like_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>>;

    /// Saves the post `code` of the feed (Instagram's bookmark), or with
    /// `wanted` false takes it out of the saved, as `viewer`: **only on a
    /// person's press**, and the answer is whether the post is saved after.
    fn save_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>>;

    /// Reposts the post `code` of the feed to `viewer`'s followers, or with
    /// `wanted` false takes the repost back: **only on a person's press**,
    /// once they said yes to the question a repost asks, and the answer is
    /// whether the repost stands after. A repost Instagram's pace would
    /// hold is refused at once ([`FeedUnread::Later`]).
    fn repost_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>>;

    /// Keeps the files of the post `code` of the feed in `folder`, the
    /// system's downloads, as `snob post -d` does, never over a file: **only
    /// on a person's press**, one read of the post and its files, none of
    /// them asked again when one fails.
    fn keep_feed_post(
        &self,
        code: String,
        folder: PathBuf,
        viewer: Pk,
    ) -> Answer<Result<PostKept, FeedUnread>>;
}
