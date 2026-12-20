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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayEntry {
    pub owner: Named,
    pub picture: Option<PathBuf>,
    pub picture_at: Option<String>,
    pub seen: bool,
    pub latest_at: Option<Epoch>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tray {
    pub entries: Vec<TrayEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedPost {
    pub tile: Tile,
    pub owner: Named,
    pub owner_picture: Option<PathBuf>,
    pub size: Option<(u32, u32)>,
    pub liked: Option<bool>,
    pub likes_hidden: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedPage {
    pub posts: Vec<FeedPost>,
    pub next: Option<Cursor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostKept {
    One(Saved),
    Several(SavedAll),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedUnread {
    NotYet,
    NoSession,
    Paused(Option<Epoch>),
    Later(Epoch),
    Failed(String),
}

pub trait FeedBackend: Send + Sync + 'static {
    fn stories_tray(&self, viewer: Pk, stop: CancelToken) -> Answer<Result<Tray, FeedUnread>>;

    fn home_feed(
        &self,
        after: Option<Cursor>,
        viewer: Pk,
        resting: watch::Sender<Option<Epoch>>,
        stop: CancelToken,
    ) -> Answer<Result<FeedPage, FeedUnread>>;

    fn like_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>>;

    fn save_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>>;

    fn repost_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>>;

    fn keep_feed_post(
        &self,
        code: String,
        folder: PathBuf,
        viewer: Pk,
    ) -> Answer<Result<PostKept, FeedUnread>>;
}
