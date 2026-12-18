//! Home's stories tray and feed on the engine: the tray and the feed's
//! first page are `api::media::StoriesTray` and `api::content::HomeFeed`,
//! both off the one home page, so Home asks them one after the other; a
//! page after it is `api::content::HomeFeed` after the cursor the page
//! before handed out, which is held here and never given to a view, as a
//! tab's are (`profile::Cursors`). Its rest is told as the engine tells it.
//! A ring's picture is the one kept, else its address for
//! `ProfileBackend::pictures`; a post's picture, a photo's or a carousel's
//! first, is fetched with `api::media::Fetch` into scratch files beside the
//! story viewer's, and a video's shows none, the document naming no cover.
//! Suggestions are left out: the feed shows the accounts followed.
//!
//! A post's like, save and repost are `api::writes::{LikePost, SavePost,
//! Repost}`, **on a person's press alone**, the post named by the pk its
//! code spells: the engine sends them for a post its home feed served and
//! refuses any other. A repost the write bucket would hold is refused at
//! once, and said as when it could go ([`FeedUnread::Later`]).
//! A post's files are kept as `snob post -d` keeps them
//! (`api::media::DownloadPost`), on a person's press alone: the post read
//! once by its code and its items fetched into the downloads, each under
//! the name a download gives it and never over a file there. A file that
//! failed is said and never asked again.
//!
//! A test build told `--feed-fixtures` answers the invented tray and feed of
//! `feed::invented` instead, their pictures drawn once into the data
//! directory, so the harness pictures the feed against the real app.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use snob_core::doc::home::{HomeFeed, StoriesTray};
use snob_core::doc::saved::Report;
use snob_core::doc::writes::{PostVerb, PostWritten};
use snob_core::model::post::Post;
use snob_core::{Epoch, Pk};
use snob_engine::actions::fetch::To;
use snob_engine::actions::media;
use snob_engine::api::{self, Call, CancelToken, Who, Yes};
use snob_engine::foundations::host;
use snob_engine::local::paths::AppPaths;
use snob_engine::platform::system::sync::lock;
use tokio::sync::watch;

use super::profile::rest_ends;
use super::{EngineBackend, said_as};
use crate::backend::feed::{
    FeedBackend, FeedPage, FeedPost, FeedUnread, PostKept, Saved, SavedAll, Tray, TrayEntry,
};
use crate::backend::{Answer, Cursor, Tile, TileKind, Unread, answered};
use crate::state::flow::Named;

/// The engine's failure, in the feed's words.
pub(super) fn unread_of(paths: &AppPaths, viewer: Pk, failure: &api::Failure) -> FeedUnread {
    if failure.doc.reason == Some(snob_core::doc::error::Reason::BudgetWait)
        && let Some(at) = failure.doc.retry_at
    {
        return FeedUnread::Later(at);
    }
    match said_as(paths, viewer, &failure.doc, failure.error()) {
        Unread::NoSession => FeedUnread::NoSession,
        Unread::Paused(until) => FeedUnread::Paused(until),
        Unread::Failed(id) => FeedUnread::Failed(id),
        Unread::Hidden | Unread::Nobody | Unread::BlocksYou | Unread::Elsewhere => {
            FeedUnread::Failed(String::new())
        }
    }
}

/// The rest before a next page, as the engine tells it, said to Home.
struct Resting(watch::Sender<Option<Epoch>>);

impl host::Progress for Resting {
    fn event(&self, _: &snob_engine::foundations::pager::Event) {}
    fn warn(&self, text: &str) {
        host::warn(text);
    }
    fn waiting(&self, _: host::Wait, left: std::time::Duration) {
        self.0.send_replace(Some(rest_ends(left)));
    }
    fn begin(&self, _: &str) {}
    fn walking(&self, _: snob_core::model::ListKind) {}
    fn served(&self, _: &host::Served<'_>) {}
    fn finish(&self) {}
    fn paused(&self, f: &mut dyn FnMut()) {
        f();
    }
}

/// The tray's rings, in its order: a ring whose pk is not a number is left
/// out.
fn tray_of(paths: &AppPaths, viewer: Pk, tray: StoriesTray) -> Tray {
    Tray {
        entries: tray
            .reels
            .into_iter()
            .filter_map(|reel| {
                let pk = Pk::new(reel.pk.parse().ok()?);
                let picture = snob_engine::session::cache::picture(paths, viewer, pk);
                Some(TrayEntry {
                    owner: Named {
                        pk,
                        username: reel.username,
                    },
                    picture_at: reel.picture.filter(|_| picture.is_none()),
                    picture,
                    seen: reel.all_seen,
                    latest_at: reel.latest_at,
                })
            })
            .collect(),
    }
}

/// A post of the feed as a card shows it, its picture `thumb`; none whose
/// owner has no pk.
fn post_of(
    paths: &AppPaths,
    viewer: Pk,
    post: Post,
    liked: Option<bool>,
    thumb: Option<PathBuf>,
) -> Option<FeedPost> {
    let pk = Pk::new(post.owner_pk.as_deref()?.parse().ok()?);
    let first = post.items.first();
    let size = first.and_then(|item| Some((item.width?, item.height?)));
    let kind = match post.kind.as_str() {
        "video" => TileKind::Video,
        "reel" => TileKind::Reel,
        "carousel" => TileKind::Carousel(post.items.len()),
        _ => TileKind::Photo,
    };
    let caption = post
        .caption
        .lines()
        .next()
        .filter(|line| !line.is_empty())
        .map(str::to_string);
    let owner = (!post.owner.is_empty()).then(|| post.owner.clone());
    Some(FeedPost {
        tile: Tile {
            code: post.code,
            kind,
            thumb,
            caption,
            owner: owner.clone(),
            taken_at: Some(Epoch::new(post.taken_at)),
            likes: post.likes,
            comments: post.comments,
            plays: post.plays.or(post.views),
            pinned: false,
            ai_label: post.ai_label,
        },
        owner: Named {
            pk,
            username: owner,
        },
        owner_picture: snob_engine::session::cache::picture(paths, viewer, pk),
        size,
        liked,
        likes_hidden: post.likes_hidden,
    })
}

/// The address of the picture a card of `post` shows: its first item's,
/// when that is a photo.
fn picture_of(post: &Post) -> Option<&str> {
    let first = post.items.first()?;
    (first.kind == "photo").then_some(first.url.as_deref()?)
}

/// Where the pictures of the feed's posts are kept while the app runs.
fn scratch(paths: &AppPaths) -> PathBuf {
    super::scratch_dir(paths, "home")
}

/// The picture of the post `code` at `address`, fetched into `dir` once.
async fn fetched(
    engine: &snob_engine::Engine,
    viewer: Pk,
    dir: &Path,
    code: &str,
    address: &str,
    stop: &CancelToken,
) -> Option<PathBuf> {
    let to = dir.join(format!("{code}.jpg"));
    if to.is_file() {
        return Some(to);
    }
    std::fs::create_dir_all(dir).ok()?;
    let request = api::media::fetch::Request {
        url: address.to_string(),
        to: To::File(to.clone()),
        user_agent: None,
    };
    let call = Call::quiet(Who::Pk(viewer)).stopped_by(stop.clone());
    engine
        .run::<api::media::Fetch>(call, request)
        .await
        .ok()
        .map(|_| to)
}

impl EngineBackend {
    /// A person's press on the post `code`: `verb` sent through its use
    /// case, and the answer is whether the post is liked, saved or reposted
    /// after.
    fn write_feed_post(
        &self,
        code: String,
        verb: PostVerb,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>> {
        // The invented feed's posts are no one's: a press is answered as
        // asked, and nothing is sent.
        #[cfg(feature = "testing")]
        if self.feed_fixtures {
            return answered(Ok(matches!(
                verb,
                PostVerb::Like | PostVerb::Save | PostVerb::Repost
            )));
        }
        let Some(pk) = snob_engine::foundations::shortcode::pk_of(&code) else {
            return answered(Err(FeedUnread::Failed(String::new())));
        };
        let post = pk.get().to_string();
        let (engine, paths) = (self.engine.clone(), self.paths.clone());
        self.runtime.run(move || async move {
            let call = Call::quiet(Who::Pk(viewer)).with_yes(Yes::Person);
            let wanted = matches!(verb, PostVerb::Like | PostVerb::Save | PostVerb::Repost);
            let written: Result<PostWritten, api::Failure> = match verb {
                PostVerb::Like | PostVerb::Unlike => {
                    let request = api::writes::like_post::Request { verb, post };
                    engine.run::<api::writes::LikePost>(call, request).await
                }
                PostVerb::Save | PostVerb::Unsave => {
                    let request = api::writes::save_post::Request { verb, post };
                    engine.run::<api::writes::SavePost>(call, request).await
                }
                PostVerb::Repost | PostVerb::UndoRepost => {
                    let request = api::writes::repost::Request { verb, post };
                    engine.run::<api::writes::Repost>(call, request).await
                }
            };
            match written {
                Ok(done) => {
                    let said = match verb {
                        PostVerb::Like | PostVerb::Unlike => done.liked,
                        PostVerb::Save | PostVerb::Unsave => done.saved,
                        PostVerb::Repost | PostVerb::UndoRepost => done.reposted,
                    };
                    Ok(said.unwrap_or(if done.changed { wanted } else { !wanted }))
                }
                Err(failure) => Err(unread_of(&paths, viewer, &failure)),
            }
        })
    }

    /// Where the invented feed's pictures are drawn, when the test build was told
    /// to answer with them.
    #[cfg(feature = "testing")]
    fn fixture_pictures(&self) -> Option<PathBuf> {
        self.feed_fixtures
            .then(|| self.paths.data_dir().join("feed-fixtures"))
    }
}

impl FeedBackend for EngineBackend {
    fn stories_tray(&self, viewer: Pk, stop: CancelToken) -> Answer<Result<Tray, FeedUnread>> {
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
        let (engine, paths) = (self.engine.clone(), self.paths.clone());
        self.runtime.run(move || async move {
            let call = Call::quiet(Who::Pk(viewer)).stopped_by(stop);
            match engine
                .run::<api::media::StoriesTray>(call, api::media::stories_tray::Request::default())
                .await
            {
                Ok(tray) => Ok(tray_of(&paths, viewer, tray)),
                Err(failure) => Err(unread_of(&paths, viewer, &failure)),
            }
        })
    }

    fn home_feed(
        &self,
        after: Option<Cursor>,
        viewer: Pk,
        resting: watch::Sender<Option<Epoch>>,
        stop: CancelToken,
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
        let held = Arc::clone(&self.feed_cursors);
        let (at, era) = match after {
            None => (None, lock(&held).era),
            Some(cursor) => match lock(&held).take(cursor, viewer) {
                Some((at, era)) => (Some((cursor, at)), era),
                // Spent by the page it led to, let go of, being read, or
                // handed to another account: nothing is sent from it.
                None => {
                    tracing::debug!("a page of the feed was asked from a cursor not held");
                    return answered(Err(FeedUnread::Failed(String::new())));
                }
            },
        };
        let (engine, paths) = (self.engine.clone(), self.paths.clone());
        self.runtime.run(move || async move {
            let mut call = Call::quiet(Who::Pk(viewer)).stopped_by(stop.clone());
            call.front.progress = Arc::new(Resting(resting.clone()));
            let request = api::content::home_feed::Request {
                after: at.as_ref().map(|(_, at)| at.clone()),
                ..Default::default()
            };
            let read = engine.run::<api::content::HomeFeed>(call, request).await;
            resting.send_replace(None);
            let page: HomeFeed = match read {
                Ok(page) => page,
                Err(failure) => {
                    if let Some((cursor, at)) = at {
                        lock(&held).put_back(era, cursor, viewer, at);
                    }
                    return Err(unread_of(&paths, viewer, &failure));
                }
            };
            let next = page
                .next
                .clone()
                .and_then(|next| lock(&held).hand_out(era, viewer, next));
            let dir = scratch(&paths);
            let mut posts = Vec::with_capacity(page.posts.len());
            for one in page.posts.into_iter().filter(|one| !one.suggested) {
                let thumb = match picture_of(&one.post) {
                    Some(address) if !stop.is_canceled() => {
                        fetched(&engine, viewer, &dir, &one.post.code, address, &stop).await
                    }
                    _ => None,
                };
                posts.extend(post_of(&paths, viewer, one.post, one.liked, thumb));
            }
            Ok(FeedPage { posts, next })
        })
    }

    fn like_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>> {
        let verb = if wanted {
            PostVerb::Like
        } else {
            PostVerb::Unlike
        };
        self.write_feed_post(code, verb, viewer)
    }

    fn save_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>> {
        let verb = if wanted {
            PostVerb::Save
        } else {
            PostVerb::Unsave
        };
        self.write_feed_post(code, verb, viewer)
    }

    fn repost_feed_post(
        &self,
        code: String,
        wanted: bool,
        viewer: Pk,
    ) -> Answer<Result<bool, FeedUnread>> {
        let verb = if wanted {
            PostVerb::Repost
        } else {
            PostVerb::UndoRepost
        };
        self.write_feed_post(code, verb, viewer)
    }

    fn keep_feed_post(
        &self,
        code: String,
        folder: PathBuf,
        viewer: Pk,
    ) -> Answer<Result<PostKept, FeedUnread>> {
        // The invented feed's posts are no one's: nothing is sent.
        #[cfg(feature = "testing")]
        if self.feed_fixtures {
            return answered(Ok(PostKept::One(Saved::Saved {
                name: format!("{code}.jpg"),
            })));
        }
        let (engine, paths) = (self.engine.clone(), self.paths.clone());
        self.runtime.run(move || async move {
            let viewer = super::acting_as(&paths, viewer).ok_or(FeedUnread::NoSession)?;
            let request = api::media::download_post::Request {
                link: code,
                items: media::Selection::All,
                videos: media::VideosAsked::default(),
                into: folder,
                bounds: media::Bounds::default(),
                mode: media::SaveMode::Directory,
            };
            let saved = engine
                .run::<api::media::DownloadPost>(Call::quiet(Who::Pk(viewer)), request)
                .await
                .map_err(|failure| unread_of(&paths, viewer, &failure))?;
            for failed in &saved.report.failed {
                tracing::info!(item = failed.item, why = %failed.why, "a post's file was not kept");
            }
            kept_of(&saved.report).ok_or(FeedUnread::Failed(String::new()))
        })
    }
}

/// What a download of a post's files came to, told to Home: none when no
/// file is there.
fn kept_of(report: &Report) -> Option<PostKept> {
    let not_kept = report.failed.len() + report.left.len();
    match report.saved.as_slice() {
        [] => None,
        [one] if not_kept == 0 => {
            let name = one.file.clone().unwrap_or_default();
            Some(PostKept::One(if one.already {
                Saved::AlreadySaved { name }
            } else {
                Saved::Saved { name }
            }))
        }
        files => {
            let already = files.iter().filter(|file| file.already).count();
            Some(PostKept::Several(SavedAll {
                saved: files.len() - already,
                already,
                failed: not_kept,
            }))
        }
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::saved::{FailedFile, SavedFile};

    use super::*;

    fn file(item: usize, name: &str, already: bool) -> SavedFile {
        SavedFile {
            item,
            pk: None,
            kind: None,
            file: Some(name.into()),
            bytes: 1,
            already,
            note: None,
        }
    }

    fn report(saved: Vec<SavedFile>, failed: usize) -> Report {
        Report {
            directory: String::new(),
            saved,
            failed: (1..=failed)
                .map(|item| FailedFile {
                    item,
                    why: "refused".into(),
                })
                .collect(),
            left: Vec::new(),
            bytes: 0,
        }
    }

    /// A post's one file is named; a carousel's files are counted, those
    /// that failed apart; none kept is a failure.
    #[test]
    fn a_posts_files_kept_are_told_as_home_says_them() {
        assert_eq!(
            kept_of(&report(vec![file(1, "me-ABC.jpg", false)], 0)),
            Some(PostKept::One(Saved::Saved {
                name: "me-ABC.jpg".into()
            }))
        );
        assert_eq!(
            kept_of(&report(vec![file(1, "me-ABC.jpg", true)], 0)),
            Some(PostKept::One(Saved::AlreadySaved {
                name: "me-ABC.jpg".into()
            }))
        );
        assert_eq!(
            kept_of(&report(
                vec![
                    file(1, "me-ABC-1.jpg", false),
                    file(2, "me-ABC-2.mp4", true)
                ],
                0
            )),
            Some(PostKept::Several(SavedAll {
                saved: 1,
                already: 1,
                failed: 0,
            }))
        );
        assert_eq!(
            kept_of(&report(vec![file(1, "me-ABC-1.jpg", false)], 2)),
            Some(PostKept::Several(SavedAll {
                saved: 1,
                already: 0,
                failed: 2,
            }))
        );
        assert_eq!(kept_of(&report(Vec::new(), 3)), None);
    }
}
