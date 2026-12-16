//! Home's stories tray and feed on the engine: **not read yet**. The engine
//! has no use case for either (nor a like of a post that is not a reel, nor
//! a post's files kept from the app), so every call answers
//! [`FeedUnread::NotYet`] at once, sending nothing, and Home shows its
//! summary alone.
//!
//! A test build told `--feed-fixtures` answers the invented tray and feed of
//! `feed::invented` instead, their pictures drawn once into the data
//! directory, so the harness pictures the feed against the real app.

use std::path::PathBuf;

use snob_core::{Epoch, Pk};
use snob_engine::api::CancelToken;
use tokio::sync::watch;

use super::EngineBackend;
use crate::backend::feed::{FeedBackend, FeedPage, FeedUnread, Saved, Tray};
use crate::backend::{Answer, Cursor, answered};

impl EngineBackend {
    /// Where the invented feed's pictures are drawn, when the test build was told
    /// to answer with them.
    #[cfg(feature = "testing")]
    fn fixture_pictures(&self) -> Option<PathBuf> {
        self.feed_fixtures
            .then(|| self.paths.data_dir().join("feed-fixtures"))
    }
}

impl FeedBackend for EngineBackend {
    fn stories_tray(&self, _viewer: Pk) -> Answer<Result<Tray, FeedUnread>> {
        #[cfg(feature = "testing")]
        if let Some(dir) = self.fixture_pictures() {
            return self.runtime.run(move || async move {
                use crate::backend::feed::invented;
                if let Err(error) = invented::draw(&dir) {
                    tracing::warn!(%error, "the invented feed's pictures were not drawn");
                }
                Ok(invented::tray(Some(&dir)))
            });
        }
        answered(Err(FeedUnread::NotYet))
    }

    fn home_feed(
        &self,
        after: Option<Cursor>,
        _viewer: Pk,
        _resting: watch::Sender<Option<Epoch>>,
        _stop: CancelToken,
    ) -> Answer<Result<FeedPage, FeedUnread>> {
        #[cfg(feature = "testing")]
        if let Some(dir) = self.fixture_pictures() {
            return self.runtime.run(move || async move {
                use crate::backend::feed::invented;
                if let Err(error) = invented::draw(&dir) {
                    tracing::warn!(%error, "the invented feed's pictures were not drawn");
                }
                // A fixture's cursor is the number of the page it leads to.
                let page = after.map_or(1, |cursor| cursor.0 as u32);
                let (posts, more) = invented::page(page, Some(&dir));
                Ok(FeedPage {
                    posts,
                    next: more.then_some(Cursor(u64::from(page) + 1)),
                })
            });
        }
        let _ = after;
        answered(Err(FeedUnread::NotYet))
    }

    fn like_feed_post(
        &self,
        _code: String,
        _wanted: bool,
        _viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>> {
        answered(Err(FeedUnread::NotYet))
    }

    fn save_feed_post(
        &self,
        _code: String,
        _folder: PathBuf,
        _viewer: Pk,
    ) -> Answer<Result<Saved, FeedUnread>> {
        answered(Err(FeedUnread::NotYet))
    }
}
