//! What the post viewer asks of the backend: opening a post or a reel of a
//! profile's tab by its code, reading its comments further and a thread of
//! replies on a press, fetching what it shows of the item it is at, and
//! closing.
//!
//! **No address on the CDN, cursor or tracking value crosses this trait**: a
//! visit holds opaque [`ItemId`]s and [`CommentId`]s, what it shows of each,
//! and the file of this computer or the [`MediaOpener`] it draws one from.
//! The one exception is the small picture of someone it names, a
//! [`Person`] as a comment's author, which a view hands back to be fetched
//! ([`crate::backend::ProfileBackend::pictures`]).
//! **Nothing here likes, comments, marks anything as seen or reports a
//! play.**

use std::sync::Arc;
use std::time::Duration;

use snob_core::{Epoch, Pk};

use super::reels::{CommentId, CommentItem, RepliesPage};
pub use super::stories::Shown;
use super::{Answer, TileKind};
use crate::player::MediaOpener;
use crate::state::profile::Tab;

/// How many items a visit keeps the files of at most, the one shown
/// included: a carousel's items around it, so a step back shows at once,
/// and a carousel of twenty videos never fills the disk.
pub const KEPT_FILES: usize = 6;

/// One item of a visit's post, by the number the backend handed out for it:
/// what the player is told to play, and what a view hands back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ItemId(pub u64);

impl ItemId {
    pub fn get(self) -> u64 {
        self.0
    }
}

/// One photo or video of a post, as a viewer shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostItem {
    pub id: ItemId,
    pub video: bool,
    /// Its width and height, when its answer says.
    pub size: Option<(u32, u32)>,
    /// How long a video lasts, when its answer says.
    pub lasts: Option<Duration>,
    /// Whether a video has sound to play.
    pub sound: bool,
    /// The picture's description, as Instagram wrote it.
    pub alt: Option<String>,
    /// The accounts tagged on it, each once; a video's have no place.
    pub tags: Vec<ItemTag>,
}

/// An account tagged on one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTag {
    pub pk: Option<Pk>,
    pub username: String,
    /// Where on the photo, when the answer said.
    pub at: Option<Spot>,
}

/// A point of a photo, as fractions of its width and height from its top
/// left, each in `0..=1`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
}

// Never NaN: a spot is read from fractions in `0..=1` alone.
impl Eq for Spot {}

/// What someone other than its owner is to a post.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    CoAuthor,
    Tagged,
}

/// Someone a post names besides its owner: a co-author, or an account
/// tagged on it or on one of its items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub pk: Option<Pk>,
    pub username: String,
    /// Where their small picture is on the CDN, as the answer named it.
    pub picture_from: Option<String>,
    pub role: Role,
}

/// What a post plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Music {
    /// Licensed music; otherwise the video's own sound.
    pub song: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
}

/// What a viewer shows of a post. Every text was made printable where it
/// was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostShown {
    /// As its address carries it.
    pub code: String,
    pub kind: TileKind,
    /// Shown as a reel: posted as one, or opened from the reels tab. Its
    /// media is 9:16 and its address `/reel/<code>/`.
    pub reel: bool,
    pub owner: String,
    /// The owner's pk, when the answer named it: the way to their profile.
    pub owner_pk: Option<Pk>,
    pub taken_at: Option<Epoch>,
    /// One entry per line.
    pub caption: Vec<String>,
    pub caption_edited: bool,
    pub location: Option<String>,
    /// None under hidden counts.
    pub likes: Option<u64>,
    pub likes_hidden: bool,
    pub comments: Option<u64>,
    /// A video's plays, or its views where Instagram counts views instead.
    pub plays: Option<u64>,
    /// The likers the viewer knows that Instagram names under it.
    pub liked_by: Vec<String>,
    pub tagged: Vec<String>,
    pub with: Vec<String>,
    /// Its co-authors, then the accounts tagged on it, each once and never
    /// its owner.
    pub people: Vec<Person>,
    pub mentions: Vec<String>,
    pub music: Option<Music>,
    pub paid_partnership: bool,
    /// How Instagram labels it as made or changed with AI.
    pub ai_label: Option<String>,
    pub pinned: bool,
    pub items: Vec<PostItem>,
}

/// One page of a post's comments, as read: the comments of the page alone,
/// in order, and the replies a comment came with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostComments {
    /// How many comments the post has, as Instagram counts them.
    pub count: Option<u64>,
    /// The owner turned comments off.
    pub disabled: bool,
    pub comments: Vec<CommentItem>,
    /// The replies each comment came with, by its id.
    pub previews: Vec<(CommentId, Vec<CommentItem>)>,
    /// Another page follows, which [`Posts::more_comments`] reads.
    pub more: bool,
}

/// What an open answered: the post, and its first page of comments, none
/// where Instagram refused that page with the post there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub post: PostShown,
    pub comments: Option<PostComments>,
}

/// Why a read of the viewer did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostsError {
    /// No signed-in session, or the view acts as an account no longer in use.
    NoSession,
    /// Instagram pushed back; when the pause lifts, when known.
    Paused(Option<Epoch>),
    /// The post is no longer there, or is not shown to this account.
    Gone,
    /// Anything else, carrying only its logged error code.
    Failed(String),
}

/// What the post viewer asks of the engine (or a test's script).
pub trait Posts: Send + Sync + 'static {
    /// Whether `ffmpeg` is there to play a video: `Err(install_command)`
    /// when it is not. Nothing is sent, and photos are shown without it.
    fn check_ffmpeg(&self) -> Result<(), String>;

    /// The [`MediaOpener`] the player reads a prepared video from, by its
    /// [`ItemId`].
    fn opener(&self) -> Arc<dyn MediaOpener>;

    /// Opens the post `code` of the tab `from` as `viewer`, the account the
    /// view acts as: **the post and its first page of comments**, asked
    /// about from where `from` opens it. A visit before is closed first.
    /// **Refused as [`PostsError::NoSession`], with nothing sent, when
    /// `viewer` is no longer the account in use.**
    fn open(&self, code: String, from: Tab, viewer: Pk) -> Answer<Result<Opened, PostsError>>;

    /// Reads the page of comments after the last one read: one request.
    /// A page with nothing and `more` false when there is none to read.
    fn more_comments(&self) -> Answer<Result<PostComments, PostsError>>;

    /// Reads the replies under `comment`: one request.
    fn replies(&self, comment: CommentId) -> Answer<Result<RepliesPage, PostsError>>;

    /// Fetches what `item` is shown from into the visit's scratch files, and
    /// for a video registers it with [`Self::opener`]. One fetched before and
    /// still kept ([`KEPT_FILES`]) is answered at once. **Only the item asked
    /// for is fetched**: the fetch of another still in flight stops.
    fn prepare(&self, item: ItemId) -> Answer<Result<Shown, PostsError>>;

    /// Ends the visit: what is in flight is let go of and every scratch
    /// file removed.
    fn close(&self);
}
