use std::sync::Arc;
use std::time::Duration;

use snob_core::{Epoch, Pk};

use super::reels::{CommentId, CommentItem, RepliesPage};
pub use super::stories::Shown;
use super::{Answer, TileKind};
use crate::player::MediaOpener;
use crate::state::profile::Tab;

pub const KEPT_FILES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ItemId(pub u64);

impl ItemId {
    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostItem {
    pub id: ItemId,
    pub video: bool,
    pub size: Option<(u32, u32)>,
    pub lasts: Option<Duration>,
    pub sound: bool,
    pub alt: Option<String>,
    pub tags: Vec<ItemTag>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTag {
    pub pk: Option<Pk>,
    pub username: String,
    pub at: Option<Spot>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
}

impl Eq for Spot {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    CoAuthor,
    Tagged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub pk: Option<Pk>,
    pub username: String,
    pub picture_from: Option<String>,
    pub role: Role,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Music {
    pub song: bool,
    pub title: Option<String>,
    pub artist: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostShown {
    pub code: String,
    pub kind: TileKind,
    pub reel: bool,
    pub owner: String,
    pub owner_pk: Option<Pk>,
    pub taken_at: Option<Epoch>,
    pub caption: Vec<String>,
    pub caption_edited: bool,
    pub location: Option<String>,
    pub likes: Option<u64>,
    pub likes_hidden: bool,
    pub comments: Option<u64>,
    pub plays: Option<u64>,
    pub liked_by: Vec<String>,
    pub tagged: Vec<String>,
    pub with: Vec<String>,
    pub people: Vec<Person>,
    pub mentions: Vec<String>,
    pub music: Option<Music>,
    pub paid_partnership: bool,
    pub ai_label: Option<String>,
    pub pinned: bool,
    pub items: Vec<PostItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostComments {
    pub count: Option<u64>,
    pub disabled: bool,
    pub comments: Vec<CommentItem>,
    pub previews: Vec<(CommentId, Vec<CommentItem>)>,
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub post: PostShown,
    pub comments: Option<PostComments>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostsError {
    NoSession,
    Paused(Option<Epoch>),
    Gone,
    Failed(String),
}

pub trait Posts: Send + Sync + 'static {
    fn check_ffmpeg(&self) -> Result<(), String>;

    fn opener(&self) -> Arc<dyn MediaOpener>;

    fn open(&self, code: String, from: Tab, viewer: Pk) -> Answer<Result<Opened, PostsError>>;

    fn more_comments(&self) -> Answer<Result<PostComments, PostsError>>;

    fn replies(&self, comment: CommentId) -> Answer<Result<RepliesPage, PostsError>>;

    fn prepare(&self, item: ItemId) -> Answer<Result<Shown, PostsError>>;

    fn close(&self);
}
