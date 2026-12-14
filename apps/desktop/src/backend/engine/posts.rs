//! The post viewer on the engine: every read is `api::content::PostViewer`
//! (the post with its first page of comments, a page after, a thread), and
//! every file it shows `api::media::Fetch` into scratch files of the visit's
//! own.
//!
//! **Only use cases are called here**, and none of them likes, comments,
//! marks anything as seen or reports a play. A view is handed opaque
//! [`ItemId`]s and [`CommentId`]s, never an address or a cursor: what each
//! stands for stays in the visit. Closing the viewer, signing out or
//! switching accounts ends what is in flight and removes every scratch
//! file; a call made as an account no longer in use is refused before
//! anything is sent.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use snob_core::{Epoch, Pk};
use snob_engine::actions::fetch::To;
use snob_engine::actions::media::{Kind, USUAL_RATE};
use snob_engine::actions::posts::viewer::{Read, Viewed};
use snob_engine::actions::posts::{
    self, CommentLine, Comments, Item, MOST_COMMENT_PAGES, Post, PostKind, Thread,
};
use snob_engine::api::{self, Call, CancelToken, Who};
use snob_engine::foundations::ig::IgError;
use snob_engine::foundations::shortcode::CommentPk;
use snob_engine::local::paths::AppPaths;
use snob_engine::platform::ffmpeg::play::Source;
use snob_engine::platform::ffmpeg::{self, Ffmpeg};
use snob_engine::platform::log;
use snob_engine::platform::system::sync::lock;

use super::playing::{EngineOpener, PreparedSource, Sources, frame_rate};
use super::{Engine, acting_as, said_as};
use crate::backend::posts::{
    ItemId, ItemTag, KEPT_FILES, Music, Opened, Person, PostComments, PostItem, PostShown, Posts,
    PostsError, Role, Shown, Spot,
};
#[cfg(feature = "testing")]
use crate::backend::reels::synthetic_meta;
use crate::backend::reels::{CommentId, CommentItem, RepliesPage};
use crate::backend::{Answer, PostsBackend, TileKind, Unread, answered};
use crate::player::{FfmpegReel, MediaOpener};
use crate::runtime::Runtime;
use crate::state::profile::Tab;

/// How long a video is played for when nothing says how long it lasts: as
/// long as the story viewer's (`engine::stories`).
const LASTS_AT_MOST: Duration = Duration::from_secs(60);

/// One item of the visit's post: what an [`ItemId`] stands for, and what
/// was fetched of it.
struct Kept {
    item: Item,
    /// What its view was answered, while its files are kept.
    shown: Option<Shown>,
    /// When it was last asked for, among the visit's items.
    used: u64,
}

struct Visit {
    era: u64,
    viewer: Option<Pk>,
    code: String,
    from_reels_tab: bool,
    items: HashMap<u64, Kept>,
    made: u64,
    used: u64,
    /// Where the next page of comments is read from, and how many pages
    /// were read: no more than the use case reads.
    next: Option<String>,
    pages: u32,
    cancel: CancelToken,
    /// What stops the fetch of the item shown: one item's at a time.
    fetching: CancelToken,
    scratch: PathBuf,
}

impl Visit {
    fn new(scratch: PathBuf) -> Self {
        Self {
            era: 0,
            viewer: None,
            code: String::new(),
            from_reels_tab: false,
            items: HashMap::new(),
            made: 0,
            used: 0,
            next: None,
            pages: 0,
            cancel: CancelToken::default(),
            fetching: CancelToken::default(),
            scratch,
        }
    }

    /// A visit of its own, what the one before had in flight let go of.
    /// Its scratch files are removed by the caller, off this lock.
    fn reset(&mut self) {
        self.era += 1;
        self.cancel.cancel();
        self.cancel = CancelToken::default();
        self.fetching.cancel();
        self.fetching = CancelToken::default();
        self.viewer = None;
        self.code.clear();
        self.items.clear();
        self.next = None;
        self.pages = 0;
    }

    /// `post`'s items as a view shows them, kept under ids of this visit.
    fn take_in(&mut self, post: &Post) -> Vec<PostItem> {
        post.items
            .iter()
            .map(|item| {
                self.made += 1;
                self.items.insert(
                    self.made,
                    Kept {
                        item: item.clone(),
                        shown: None,
                        used: 0,
                    },
                );
                item_of(ItemId(self.made), item, post.duration)
            })
            .collect()
    }

    /// A page of comments read: the cursor of the one after it.
    fn took_a_page(&mut self, comments: &Comments) {
        self.pages += 1;
        self.next = comments.next.clone();
    }

    /// The read of the page of comments after the last one, when there is
    /// one the viewer reads.
    fn next_page(&self) -> Option<Read> {
        let page = self.pages + 1;
        let after = self.next.clone()?;
        (self.pages > 0 && page <= MOST_COMMENT_PAGES).then_some(Read::Comments { after, page })
    }

    /// The items whose files go so that at most [`KEPT_FILES`] are kept,
    /// the ones asked for longest ago first, `but` never among them.
    fn let_go_of_the_oldest(&mut self, but: u64) -> Vec<u64> {
        let mut kept: Vec<(u64, u64)> = self
            .items
            .iter()
            .filter(|(id, item)| **id != but && item.shown.is_some())
            .map(|(id, item)| (item.used, *id))
            .collect();
        kept.sort_unstable();
        let spare = (kept.len() + 1).saturating_sub(KEPT_FILES);
        let gone: Vec<u64> = kept.into_iter().take(spare).map(|(_, id)| id).collect();
        for id in &gone {
            if let Some(item) = self.items.get_mut(id) {
                item.shown = None;
            }
        }
        gone
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        self.cancel.cancel();
        let _ = std::fs::remove_dir_all(&self.scratch);
    }
}

/// A length in seconds as a duration, when it is one.
fn seconds(at: Option<f64>) -> Option<Duration> {
    at.filter(|s| s.is_finite() && *s > 0.0)
        .map(Duration::from_secs_f64)
}

/// What a view shows of `item`, under `id`; `lasts` is the post's length,
/// for a video whose item does not say its own.
fn item_of(id: ItemId, item: &Item, lasts: Option<f64>) -> PostItem {
    let video = item.kind == Kind::Video;
    PostItem {
        id,
        video,
        size: item
            .width
            .zip(item.height)
            .filter(|(w, h)| *w > 0 && *h > 0),
        lasts: video
            .then(|| seconds(item.duration).or_else(|| seconds(lasts)))
            .flatten(),
        sound: video && item.sound.unwrap_or(true),
        alt: item.alt.clone(),
        tags: item
            .tags
            .iter()
            .map(|tag| ItemTag {
                pk: tag.pk.as_deref().and_then(|pk| pk.parse().ok()),
                username: tag.username.clone(),
                at: tag.at.map(|(x, y)| Spot {
                    x: x as f32,
                    y: y as f32,
                }),
            })
            .collect(),
    }
}

/// What a view shows of `post`, opened from the reels tab or not, its items
/// `items`.
fn shown_of(post: &Post, from_reels_tab: bool, items: Vec<PostItem>) -> PostShown {
    let kind = match post.kind {
        PostKind::Photo => TileKind::Photo,
        PostKind::Video => TileKind::Video,
        PostKind::Reel => TileKind::Reel,
        PostKind::Carousel(n) => TileKind::Carousel(n),
    };
    let mut liked_by: Vec<String> = post
        .likers_known
        .iter()
        .map(|account| account.username.clone())
        .collect();
    if liked_by.is_empty()
        && let Some(by) = &post.liked_by
    {
        liked_by.push(by.name.clone());
    }
    PostShown {
        code: post.code.clone(),
        kind,
        reel: kind == TileKind::Reel || from_reels_tab,
        owner: post.owner.clone(),
        owner_pk: post.owner_pk.as_deref().and_then(|pk| pk.parse().ok()),
        taken_at: (post.taken_at != Epoch::default()).then_some(post.taken_at),
        caption: post.caption.clone(),
        caption_edited: post.caption_edited,
        location: post.location.clone(),
        likes: post.likes.filter(|_| !post.likes_hidden),
        likes_hidden: post.likes_hidden,
        comments: post.comments,
        plays: post.plays.or(post.views),
        liked_by,
        tagged: post.tagged.clone(),
        with: post.with.clone(),
        people: post
            .people
            .iter()
            .map(|person| Person {
                pk: person.pk.as_deref().and_then(|pk| pk.parse().ok()),
                username: person.username.clone(),
                picture_from: person.picture.clone(),
                role: match person.role {
                    posts::Role::CoAuthor => Role::CoAuthor,
                    posts::Role::Tagged => Role::Tagged,
                },
            })
            .collect(),
        mentions: post.mentions.clone(),
        music: post.music.as_ref().map(|music| Music {
            song: music.kind == "song",
            title: music.title.clone(),
            artist: music.artist.clone(),
        }),
        paid_partnership: post.paid_partnership,
        ai_label: post.ai_label.clone(),
        pinned: post.pinned,
        items,
    }
}

/// What a view shows of a comment or a reply. One with no id it can be
/// asked under has no thread to open, and one whose author's id the answer
/// did not name no way to their profile.
fn comment_of(line: &CommentLine) -> CommentItem {
    let pk = line.comment_pk();
    CommentItem {
        id: CommentId(pk.map_or(0, CommentPk::get)),
        text: line.text.clone(),
        username: Some(line.author.clone()).filter(|name| !name.is_empty()),
        author: line.author_pk.as_deref().and_then(|pk| pk.parse().ok()),
        picture_from: line.author_picture.clone(),
        is_verified: false,
        created_at: (line.at != Epoch::default()).then_some(line.at),
        likes: Some(line.likes),
        replies: if pk.is_some() { line.replies_count } else { 0 },
        edited: line.edited.unwrap_or(false),
    }
}

/// A page of comments as a view shows it.
fn page_of(comments: &Comments) -> PostComments {
    PostComments {
        count: comments.total,
        disabled: false,
        comments: comments.lines.iter().map(comment_of).collect(),
        previews: comments
            .lines
            .iter()
            .filter(|line| !line.replies.is_empty())
            .filter_map(|line| {
                let id = CommentId(line.comment_pk()?.get());
                Some((id, line.replies.iter().map(comment_of).collect()))
            })
            .collect(),
        more: comments.next.is_some(),
    }
}

fn replies_of(thread: &Thread) -> RepliesPage {
    RepliesPage {
        comment: CommentId(thread.comment.get()),
        replies: thread.replies.iter().map(comment_of).collect(),
        more: thread.more,
    }
}

/// Whether `error` says the post is not there for this account: Instagram
/// answered that it found nothing, or refused the code itself, which is
/// how a post taken down or not shown to the account is answered
/// (`400 Media not found or unavailable`, the capture of 2026-11-21).
fn gone(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<IgError>(),
            Some(
                IgError::NotFound { .. }
                    | IgError::Unexpected {
                        status: 400 | 404 | 410,
                        ..
                    }
            )
        )
    })
}

/// What a failed read is said as: its code logged, never its words.
fn said(paths: &AppPaths, viewer: Pk, failure: &api::Failure) -> PostsError {
    match said_as(paths, viewer, &failure.doc, failure.error()) {
        Unread::NoSession => PostsError::NoSession,
        Unread::Paused(until) => PostsError::Paused(until),
        Unread::Nobody | Unread::Hidden | Unread::BlocksYou | Unread::Elsewhere => PostsError::Gone,
        Unread::Failed(_) if gone(failure.error()) => PostsError::Gone,
        Unread::Failed(id) => PostsError::Failed(id),
    }
}

/// The engine-backed post viewer.
#[derive(Clone)]
pub(super) struct EnginePosts {
    runtime: Arc<Runtime>,
    engine: snob_engine::Engine,
    paths: AppPaths,
    visit: Arc<Mutex<Visit>>,
    sources: Sources,
    #[cfg(feature = "testing")]
    still: bool,
}

impl EnginePosts {
    pub(super) fn new(runtime: Arc<Runtime>, engine: snob_engine::Engine) -> Self {
        let paths = engine.paths().clone();
        let scratch = paths
            .stories_root()
            .join(format!("posts-{}", std::process::id()));
        Self {
            runtime,
            engine,
            paths,
            visit: Arc::new(Mutex::new(Visit::new(scratch))),
            sources: Sources::default(),
            #[cfg(feature = "testing")]
            still: false,
        }
    }

    /// Plays invented frames and shows invented photos, with no `ffmpeg`
    /// and whatever the CDN's bytes are: the files are fetched all the same.
    #[cfg(feature = "testing")]
    pub(super) fn still(mut self) -> Self {
        self.still = true;
        self
    }

    fn is_still(&self) -> bool {
        #[cfg(feature = "testing")]
        return self.still;
        #[cfg(not(feature = "testing"))]
        false
    }

    /// One read of the visit `era` (the open's two requests, or one), as
    /// the account the visit was opened as.
    async fn read(&self, era: u64, read: Read) -> Result<Viewed, PostsError> {
        let (viewer, code, from_reels_tab, cancel) = {
            let v = lock(&self.visit);
            if v.era != era {
                return Err(PostsError::Failed(String::new()));
            }
            (v.viewer, v.code.clone(), v.from_reels_tab, v.cancel.clone())
        };
        let viewer = viewer
            .and_then(|viewer| acting_as(&self.paths, viewer))
            .ok_or(PostsError::NoSession)?;
        let request = api::content::post_viewer::Request {
            code,
            from_reels_tab,
            read,
        };
        let call = Call::quiet(Who::Pk(viewer)).stopped_by(cancel);
        self.engine
            .run::<api::content::PostViewer>(call, request)
            .await
            .map_err(|failure| said(&self.paths, viewer, &failure))
    }

    async fn opened(&self, era: u64) -> Result<Opened, PostsError> {
        let Viewed::Opened { post, comments } = self.read(era, Read::Open).await? else {
            return Err(PostsError::Failed(String::new()));
        };
        let mut v = lock(&self.visit);
        if v.era != era {
            return Err(PostsError::Failed(String::new()));
        }
        let items = v.take_in(&post);
        if let Some(comments) = &comments {
            v.took_a_page(comments);
        }
        Ok(Opened {
            post: shown_of(&post, v.from_reels_tab, items),
            comments: comments.as_ref().map(page_of),
        })
    }

    async fn more(&self) -> Result<PostComments, PostsError> {
        let (era, read) = {
            let v = lock(&self.visit);
            (v.era, v.next_page())
        };
        let Some(read) = read else {
            return Ok(PostComments::default());
        };
        let Viewed::Comments(comments) = self.read(era, read).await? else {
            return Err(PostsError::Failed(String::new()));
        };
        let mut v = lock(&self.visit);
        if v.era != era {
            return Err(PostsError::Failed(String::new()));
        }
        v.took_a_page(&comments);
        let mut page = page_of(&comments);
        page.more = v.next_page().is_some();
        Ok(page)
    }

    async fn thread(&self, comment: CommentId) -> Result<RepliesPage, PostsError> {
        let era = lock(&self.visit).era;
        let Some(pk) = CommentPk::parse(&comment.get().to_string()) else {
            return Err(PostsError::Failed(String::new()));
        };
        match self.read(era, Read::Replies { comment: pk }).await? {
            Viewed::Replies(thread) => Ok(replies_of(&thread)),
            _ => Err(PostsError::Failed(String::new())),
        }
    }

    /// The file at `url` fetched into `to`, as `viewer`, until `cancel`.
    async fn fetch(
        &self,
        viewer: Pk,
        url: &str,
        to: PathBuf,
        cancel: &CancelToken,
    ) -> Result<PathBuf, PostsError> {
        let request = api::media::fetch::Request {
            url: url.to_string(),
            to: To::File(to.clone()),
            user_agent: None,
        };
        let call = Call::quiet(Who::Pk(viewer)).stopped_by(cancel.clone());
        self.engine
            .run::<api::media::Fetch>(call, request)
            .await
            .map(|_| to)
            .map_err(|failure| {
                // The visit ended or the person went past the item, and what
                // was being written may have gone with it: nothing failed.
                if cancel.is_canceled() {
                    PostsError::Failed(String::new())
                } else {
                    said(&self.paths, viewer, &failure)
                }
            })
    }

    /// What `id` is shown from, fetched into the visit's scratch files when
    /// it is not kept there.
    async fn prepared(&self, id: ItemId) -> Result<Shown, PostsError> {
        let (era, viewer, cancel, item, scratch) = {
            let mut v = lock(&self.visit);
            v.used += 1;
            let used = v.used;
            let Some(kept) = v.items.get_mut(&id.get()) else {
                return Err(PostsError::Failed(String::new()));
            };
            kept.used = used;
            if let Some(shown) = &kept.shown {
                return Ok(shown.clone());
            }
            let item = kept.item.clone();
            // Only the item shown is fetched: what was coming for one the
            // person went past stops here.
            v.fetching.cancel();
            v.fetching = CancelToken::default();
            (v.era, v.viewer, v.fetching.clone(), item, v.scratch.clone())
        };
        let viewer = viewer
            .and_then(|viewer| acting_as(&self.paths, viewer))
            .ok_or(PostsError::NoSession)?;
        std::fs::create_dir_all(&scratch)
            .map_err(|e| PostsError::Failed(log::failed(&anyhow::Error::from(e))))?;
        let n = id.get();
        let nothing = || PostsError::Failed(log::failed(&anyhow::anyhow!("an item with no file")));
        let playable = self.is_still() || Ffmpeg::find(None).is_some();

        let shown = if item.kind != Kind::Video {
            let url = item.url.as_deref().ok_or_else(nothing)?;
            let file = self
                .fetch(viewer, url, scratch.join(format!("{n}.pic")), &cancel)
                .await?;
            let size = item_of(id, &item, None).size;
            Shown::Photo(self.drawn(era, n, size, file, &scratch)?)
        } else if !playable {
            let file = match item.thumb.as_deref() {
                Some(url) => self
                    .fetch(viewer, url, scratch.join(format!("{n}-cover.pic")), &cancel)
                    .await
                    .ok(),
                None => None,
            };
            let command = ffmpeg::install_command().to_string();
            Shown::Cover { file, command }
        } else {
            // Its one file, which holds its sound; a video offered none
            // plays its widest track and that track's sound.
            let (video, audio, size) = match (&item.url, &item.best) {
                (Some(url), _) => {
                    let file = self
                        .fetch(viewer, url, scratch.join(format!("{n}.mp4")), &cancel)
                        .await?;
                    (file, None, None)
                }
                (None, Some(best)) => {
                    let video = self
                        .fetch(
                            viewer,
                            &best.video.url,
                            scratch.join(format!("{n}-video.mp4")),
                            &cancel,
                        )
                        .await?;
                    let audio = match &best.audio {
                        Some(audio) => Some(
                            self.fetch(
                                viewer,
                                &audio.url,
                                scratch.join(format!("{n}-audio.mp4")),
                                &cancel,
                            )
                            .await?,
                        ),
                        None => None,
                    };
                    (video, audio, best.video.width.zip(best.video.height))
                }
                (None, None) => return Err(nothing()),
            };
            let shown = item_of(id, &item, None);
            let has_audio = shown.sound;
            let (width, height) = shown.size.or(size).unwrap_or((1080, 1080));
            let duration = shown.lasts.unwrap_or(LASTS_AT_MOST);
            let rate = frame_rate(USUAL_RATE);
            let played = FfmpegReel {
                source: Source {
                    // A video's one file is where its sound is read from.
                    audio: audio.unwrap_or_else(|| video.clone()),
                    video,
                    width: width.max(2),
                    height: height.max(2),
                    rate,
                },
                duration,
                bt709: true,
            };
            #[cfg(feature = "testing")]
            let source = if self.still {
                let mut meta = synthetic_meta(Some(duration), Some((width, height)));
                meta.rate = rate;
                PreparedSource::Still { meta, has_audio }
            } else {
                PreparedSource::Ffmpeg {
                    reel: played,
                    has_audio,
                }
            };
            #[cfg(not(feature = "testing"))]
            let source = PreparedSource::Ffmpeg {
                reel: played,
                has_audio,
            };
            if lock(&self.visit).era == era {
                lock(&self.sources).insert(n, source);
            }
            Shown::Video { has_audio }
        };

        let gone = {
            let mut v = lock(&self.visit);
            if v.era != era {
                return Err(PostsError::Failed(String::new()));
            }
            let Some(kept) = v.items.get_mut(&n) else {
                return Err(PostsError::Failed(String::new()));
            };
            kept.shown = Some(shown.clone());
            let gone = v.let_go_of_the_oldest(n);
            let mut sources = lock(&self.sources);
            for id in &gone {
                sources.remove(id);
            }
            gone
        };
        for id in gone {
            for file in files_of(&scratch, id) {
                let _ = std::fs::remove_file(file);
            }
        }
        Ok(shown)
    }

    /// The picture a photo fetched into `file` is drawn from: the file
    /// itself, or in a test build that shows invented photos one of its own,
    /// of the photo's `size`.
    fn drawn(
        &self,
        era: u64,
        n: u64,
        size: Option<(u32, u32)>,
        file: PathBuf,
        scratch: &Path,
    ) -> Result<PathBuf, PostsError> {
        #[cfg(feature = "testing")]
        if self.still {
            let still = scratch.join(format!("{n}-still.png"));
            let made = match size {
                Some(size) => super::stories::still_photo_shaped(n, size, &still),
                None => super::stories::still_photo(n, &still),
            };
            made.map_err(|e| {
                // The visit ended while its file came, and its scratch
                // files went with it: nothing failed.
                if lock(&self.visit).era == era {
                    PostsError::Failed(log::failed(&anyhow::Error::from(e)))
                } else {
                    PostsError::Failed(String::new())
                }
            })?;
            return Ok(still);
        }
        let _ = (era, n, size, scratch);
        Ok(file)
    }
}

/// The files an item's copy may be in, in `scratch`.
fn files_of(scratch: &Path, id: u64) -> [PathBuf; 6] {
    [
        scratch.join(format!("{id}.pic")),
        scratch.join(format!("{id}.mp4")),
        scratch.join(format!("{id}-video.mp4")),
        scratch.join(format!("{id}-audio.mp4")),
        scratch.join(format!("{id}-cover.pic")),
        scratch.join(format!("{id}-still.png")),
    ]
}

impl Posts for EnginePosts {
    fn check_ffmpeg(&self) -> Result<(), String> {
        if self.is_still() || Ffmpeg::find(None).is_some() {
            return Ok(());
        }
        Err(ffmpeg::install_command().to_string())
    }

    fn opener(&self) -> Arc<dyn MediaOpener> {
        Arc::new(EngineOpener {
            sources: Arc::clone(&self.sources),
        })
    }

    fn open(&self, code: String, from: Tab, viewer: Pk) -> Answer<Result<Opened, PostsError>> {
        if acting_as(&self.paths, viewer).is_none() {
            return answered(Err(PostsError::NoSession));
        }
        let (era, scratch) = {
            let mut v = lock(&self.visit);
            v.reset();
            v.viewer = Some(viewer);
            v.code = code;
            v.from_reels_tab = from == Tab::Reels;
            (v.era, v.scratch.clone())
        };
        lock(&self.sources).clear();
        let this = self.clone();
        self.runtime.run(move || async move {
            let _ = std::fs::remove_dir_all(&scratch);
            this.opened(era).await
        })
    }

    fn more_comments(&self) -> Answer<Result<PostComments, PostsError>> {
        let this = self.clone();
        self.runtime.run(move || async move { this.more().await })
    }

    fn replies(&self, comment: CommentId) -> Answer<Result<RepliesPage, PostsError>> {
        let this = self.clone();
        self.runtime
            .run(move || async move { this.thread(comment).await })
    }

    fn prepare(&self, item: ItemId) -> Answer<Result<Shown, PostsError>> {
        let this = self.clone();
        self.runtime
            .run(move || async move { this.prepared(item).await })
    }

    fn close(&self) {
        let scratch = {
            let mut v = lock(&self.visit);
            v.reset();
            v.scratch.clone()
        };
        lock(&self.sources).clear();
        // What a fetch in flight was writing goes too, once it lets go.
        drop(self.runtime.run(move || async move {
            let _ = std::fs::remove_dir_all(&scratch);
        }));
    }
}

impl PostsBackend for Engine {
    fn posts(&self) -> Arc<dyn Posts> {
        Arc::clone(&self.posts) as Arc<dyn Posts>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pk: Option<&str>, replies: Vec<CommentLine>, count: u64) -> CommentLine {
        CommentLine {
            author: "someone".into(),
            text: "words".into(),
            at: Epoch::new(1_790_000_000),
            likes: 3,
            replies_count: count,
            replies,
            pk: pk.map(str::to_string),
            author_pk: None,
            author_picture: None,
            more_replies: None,
            edited: Some(true),
        }
    }

    fn item(kind: Kind) -> Item {
        Item {
            kind,
            url: Some("https://cdn.test/a".into()),
            width: Some(1080),
            height: Some(1350),
            pk: None,
            alt: Some("a beach".into()),
            duration: None,
            best: None,
            thumb: None,
            sound: Some(false),
            tags: Vec::new(),
        }
    }

    /// A photo as Instagram answers one, holding `items`.
    fn post(items: Vec<Item>) -> Post {
        let media: snob_engine::foundations::ig::PostMedia = serde_json::from_value(
            serde_json::json!({ "pk": 3_600_000_000_000_000_001u64, "code": "DYflVZABgAL" }),
        )
        .expect("a post's answer");
        let mut post = Post::from_media(&media, "someone");
        post.items = items;
        post
    }

    #[test]
    fn each_item_of_a_post_takes_an_id_of_its_own_and_a_new_visit_starts_none_over() {
        let mut visit = Visit::new(PathBuf::from("scratch"));
        let post = post(vec![item(Kind::Photo), item(Kind::Video)]);
        let items = visit.take_in(&post);
        let ids: Vec<u64> = items.iter().map(|item| item.id.get()).collect();
        assert_eq!(ids, [1, 2]);
        assert!(!items[0].video && items[1].video);
        assert!(!items[1].sound, "its answer said it has none");
        assert_eq!(items[0].size, Some((1080, 1350)));
        assert_eq!(items[0].alt.as_deref(), Some("a beach"));

        visit.reset();
        assert!(visit.items.is_empty());
        let again = visit.take_in(&post);
        assert_eq!(again[0].id.get(), 3, "an id is never handed out twice");
    }

    #[test]
    fn a_posts_people_and_an_items_tags_reach_the_view_with_their_places() {
        let mut photo = item(Kind::Photo);
        photo.tags = vec![
            posts::Tag {
                pk: Some("12".into()),
                username: "friend".into(),
                at: Some((0.25, 0.75)),
            },
            posts::Tag {
                pk: None,
                username: "nameless".into(),
                at: None,
            },
        ];
        let mut post = post(vec![photo]);
        post.people = vec![
            posts::Person {
                pk: Some("11".into()),
                username: "partner".into(),
                picture: Some("https://cdn.test/11.jpg".into()),
                role: posts::Role::CoAuthor,
            },
            posts::Person {
                pk: Some("12".into()),
                username: "friend".into(),
                picture: None,
                role: posts::Role::Tagged,
            },
        ];
        let item = item_of(ItemId(1), &post.items[0], None);
        assert_eq!(
            item.tags,
            [
                ItemTag {
                    pk: Some(Pk::new(12)),
                    username: "friend".into(),
                    at: Some(Spot { x: 0.25, y: 0.75 }),
                },
                ItemTag {
                    pk: None,
                    username: "nameless".into(),
                    at: None,
                },
            ]
        );
        let shown = shown_of(&post, false, vec![item]);
        assert_eq!(shown.people.len(), 2);
        assert_eq!(shown.people[0].pk, Some(Pk::new(11)));
        assert_eq!(shown.people[0].role, Role::CoAuthor);
        assert_eq!(
            shown.people[0].picture_from.as_deref(),
            Some("https://cdn.test/11.jpg")
        );
        assert_eq!(shown.people[1].role, Role::Tagged);
    }

    #[test]
    fn past_the_most_files_kept_the_item_asked_for_longest_ago_goes() {
        let mut visit = Visit::new(PathBuf::from("scratch"));
        visit.take_in(&post(vec![item(Kind::Photo); KEPT_FILES + 1]));
        for id in 1..=KEPT_FILES as u64 {
            let kept = visit.items.get_mut(&id).unwrap();
            kept.shown = Some(Shown::Photo(PathBuf::from("a")));
            kept.used = id;
        }
        assert!(visit.let_go_of_the_oldest(KEPT_FILES as u64).is_empty());

        let last = KEPT_FILES as u64 + 1;
        visit.items.get_mut(&last).unwrap().shown = Some(Shown::Photo(PathBuf::from("b")));
        assert_eq!(visit.let_go_of_the_oldest(last), [1]);
        assert!(visit.items[&1].shown.is_none());
        assert!(visit.items[&2].shown.is_some());
    }

    #[test]
    fn a_page_of_comments_is_read_after_the_last_and_never_past_the_most() {
        let mut visit = Visit::new(PathBuf::from("scratch"));
        assert_eq!(visit.next_page(), None, "nothing before the open");
        let comments = |next: Option<&str>| Comments {
            lines: Vec::new(),
            next: next.map(str::to_string),
            total: Some(40),
        };
        visit.took_a_page(&comments(Some("after-1")));
        assert_eq!(
            visit.next_page(),
            Some(Read::Comments {
                after: "after-1".into(),
                page: 2
            })
        );
        for _ in 2..MOST_COMMENT_PAGES {
            visit.took_a_page(&comments(Some("after")));
        }
        assert!(visit.next_page().is_some());
        visit.took_a_page(&comments(Some("after")));
        assert_eq!(visit.next_page(), None, "the use case reads no more");

        visit.reset();
        visit.took_a_page(&comments(None));
        assert_eq!(visit.next_page(), None, "the last page");
    }

    #[test]
    fn a_comment_keeps_its_id_its_replies_and_a_thread_only_with_an_id() {
        let preview = line(Some("18000000000000002"), Vec::new(), 0);
        let comments = Comments {
            lines: vec![
                line(Some("18000000000000001"), vec![preview], 3),
                line(None, Vec::new(), 4),
            ],
            next: Some("after".into()),
            total: Some(2),
        };
        let page = page_of(&comments);
        assert!(page.more);
        assert_eq!(page.count, Some(2));
        assert_eq!(page.comments[0].id, CommentId(18_000_000_000_000_001));
        assert_eq!(page.comments[0].replies, 3);
        assert!(page.comments[0].edited);
        assert_eq!(page.comments[1].replies, 0, "no id to ask its thread under");
        assert_eq!(page.previews.len(), 1);
        assert_eq!(page.previews[0].0, CommentId(18_000_000_000_000_001));
        assert_eq!(page.previews[0].1[0].id, CommentId(18_000_000_000_000_002));
    }

    #[test]
    fn hidden_likes_are_none_a_reel_tab_post_is_a_reel_and_plays_are_views_otherwise() {
        let mut post = post(vec![item(Kind::Photo)]);
        post.kind = PostKind::Video;
        post.likes = Some(10);
        post.likes_hidden = true;
        post.plays = None;
        post.views = Some(77);
        let shown = shown_of(&post, false, Vec::new());
        assert_eq!(shown.likes, None);
        assert!(shown.likes_hidden);
        assert_eq!(shown.plays, Some(77));
        assert!(!shown.reel);
        assert!(shown_of(&post, true, Vec::new()).reel);
        post.kind = PostKind::Reel;
        assert!(shown_of(&post, false, Vec::new()).reel);
    }

    #[test]
    fn a_post_not_there_is_told_from_any_other_failure() {
        let not_found = anyhow::Error::from(IgError::NotFound { what: None });
        assert!(gone(&not_found));
        let refused = anyhow::Error::from(IgError::Unexpected {
            status: 400,
            body: "Media not found or unavailable".into(),
        })
        .context("reading the post");
        assert!(gone(&refused), "through the context it was given");
        let broken = anyhow::Error::from(IgError::Unexpected {
            status: 500,
            body: String::new(),
        });
        assert!(!gone(&broken));
        assert!(!gone(&anyhow::anyhow!("anything else")));
    }
}
