//! Scripted stories tray and home feed: **not read yet**, as the engine's,
//! until a script says [`Script::feed`], and then the invented ones of
//! `feed::invented`, a page at a time, with likes, saves and copies
//! answered as a script says.

use std::path::PathBuf;

use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;
use tokio::sync::watch;

use super::{Asked, Script, Scripted};
use crate::backend::feed::{FeedBackend, FeedPage, FeedUnread, PostKept, Saved, Tray, invented};
use crate::backend::{Answer, Cursor};

/// What a script says of Home's feed.
#[derive(Debug, Clone, Default)]
pub(super) struct FeedScript {
    /// The tray and the feed are answered: else they are not read yet.
    pub(super) on: bool,
    /// Where their pictures are, when a test drew them.
    pub(super) pictures: Option<PathBuf>,
    /// How many of the next pages past the first fail.
    pub(super) fails: u32,
    /// Why a like is refused, when it is.
    pub(super) like_refused: Option<FeedUnread>,
    /// Why a save is refused, when it is.
    pub(super) save_refused: Option<FeedUnread>,
    /// Why a repost is refused, when it is.
    pub(super) repost_refused: Option<FeedUnread>,
    /// What a post's files kept come to, when not its one file saved.
    pub(super) kept: Option<Result<PostKept, FeedUnread>>,
    /// The posts liked now, by their codes.
    pub(super) liked: Vec<String>,
    /// The posts saved now, by their codes.
    pub(super) saved: Vec<String>,
    /// The posts reposted now, by their codes.
    pub(super) reposted: Vec<String>,
}

/// A cursor of the feed: the page it leads to, past those of a tab.
const FEED_CURSORS: u64 = 1 << 40;

impl Script<'_> {
    /// From now on the tray and the feed are the invented ones, their pictures
    /// in `pictures` when given.
    pub fn feed(&mut self, pictures: Option<PathBuf>) -> &mut Self {
        self.0.feed.on = true;
        self.0.feed.pictures = pictures;
        self.0.feed.liked = (1..=invented::PAGES)
            .flat_map(|page| invented::page(page, None).0)
            .filter(|post| post.liked == Some(true))
            .map(|post| post.tile.code)
            .collect();
        self
    }

    /// The next `count` pages of the feed past its first fail.
    pub fn feed_pages_fail(&mut self, count: u32) -> &mut Self {
        self.0.feed.fails = count;
        self
    }

    /// From now on a like of the feed is refused so.
    pub fn feed_likes_refused(&mut self, why: FeedUnread) -> &mut Self {
        self.0.feed.like_refused = Some(why);
        self
    }

    /// From now on a save of the feed is refused so.
    pub fn feed_saves_refused(&mut self, why: FeedUnread) -> &mut Self {
        self.0.feed.save_refused = Some(why);
        self
    }

    /// From now on a repost of the feed is refused so.
    pub fn feed_reposts_refused(&mut self, why: FeedUnread) -> &mut Self {
        self.0.feed.repost_refused = Some(why);
        self
    }

    /// From now on a post's files kept come to `kept`.
    pub fn feed_posts_kept(&mut self, kept: Result<PostKept, FeedUnread>) -> &mut Self {
        self.0.feed.kept = Some(kept);
        self
    }
}

impl FeedBackend for Scripted {
    fn stories_tray(&self, viewer: Pk, _stop: CancelToken) -> Answer<Result<Tray, FeedUnread>> {
        self.answer(Asked::StoriesTray, move |state| {
            if !state.feed.on {
                return Err(FeedUnread::NotYet);
            }
            if state.viewer() != viewer {
                return Err(FeedUnread::NoSession);
            }
            Ok(invented::tray(state.feed.pictures.as_deref()))
        })
    }

    fn home_feed(
        &self,
        after: Option<Cursor>,
        viewer: Pk,
        resting: watch::Sender<Option<Epoch>>,
        _stop: CancelToken,
    ) -> Answer<Result<FeedPage, FeedUnread>> {
        let page = after.map_or(1, |cursor| (cursor.0 - FEED_CURSORS) as u32);
        self.answer(Asked::HomeFeed(page), move |state| {
            resting.send_replace(None);
            if !state.feed.on {
                return Err(FeedUnread::NotYet);
            }
            if state.viewer() != viewer {
                return Err(FeedUnread::NoSession);
            }
            if page > 1 && state.feed.fails > 0 {
                state.feed.fails -= 1;
                return Err(FeedUnread::Failed("7K2Q-FEED".to_string()));
            }
            let (mut posts, more) = invented::page(page, state.feed.pictures.as_deref());
            for post in &mut posts {
                post.liked = Some(state.feed.liked.contains(&post.tile.code));
            }
            Ok(FeedPage {
                posts,
                next: more.then_some(Cursor(FEED_CURSORS + u64::from(page) + 1)),
            })
        })
    }

    fn like_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>> {
        self.answer(Asked::LikeFeedPost(code.clone(), wanted), move |state| {
            if state.viewer() != viewer {
                return Err(FeedUnread::NoSession);
            }
            if let Some(why) = state.feed.like_refused.clone() {
                return Err(why);
            }
            state.feed.liked.retain(|liked| *liked != code);
            if wanted {
                state.feed.liked.push(code);
            }
            Ok(wanted)
        })
    }

    fn save_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>> {
        self.answer(Asked::SaveFeedPost(code.clone(), wanted), move |state| {
            if state.viewer() != viewer {
                return Err(FeedUnread::NoSession);
            }
            if let Some(why) = state.feed.save_refused.clone() {
                return Err(why);
            }
            state.feed.saved.retain(|saved| *saved != code);
            if wanted {
                state.feed.saved.push(code);
            }
            Ok(wanted)
        })
    }

    fn repost_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>> {
        self.answer(Asked::RepostFeedPost(code.clone(), wanted), move |state| {
            if state.viewer() != viewer {
                return Err(FeedUnread::NoSession);
            }
            if let Some(why) = state.feed.repost_refused.clone() {
                return Err(why);
            }
            state.feed.reposted.retain(|reposted| *reposted != code);
            if wanted {
                state.feed.reposted.push(code);
            }
            Ok(wanted)
        })
    }

    fn keep_feed_post(
        &self,
        code: String,
        _folder: PathBuf,
        viewer: Pk,
    ) -> Answer<Result<PostKept, FeedUnread>> {
        self.answer(Asked::KeepFeedPost(code.clone()), move |state| {
            if state.viewer() != viewer {
                return Err(FeedUnread::NoSession);
            }
            state.feed.kept.clone().unwrap_or_else(|| {
                Ok(PostKept::One(Saved::Saved {
                    name: format!("{code}.jpg"),
                }))
            })
        })
    }
}
