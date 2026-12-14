//! The scripted post viewer for the tests that drive the views: invented
//! posts named by the codes the scripted profile's tiles carry (a photo, a
//! carousel of photos and a video, a reel, a video), their comments read a
//! page at a time with a thread of replies, videos that are invented frames
//! (no `ffmpeg`, no network), and every call kept in order so a test reads
//! back what the viewer asked. An invented carousel names people besides
//! its owner and tags them on its items ([`PEOPLE`]). **Only a `testing`
//! build has it.**

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use snob_core::{Epoch, Pk};
use snob_engine::platform::ffmpeg::play::When;
use snob_engine::platform::system::sync;
use tokio::sync::oneshot;

use super::Scripted;
use crate::backend::posts::{
    ItemId, ItemTag, Music, Opened, Person, PostComments, PostItem, PostShown, Posts, PostsError,
    Role, Shown, Spot,
};
use crate::backend::reels::{
    CommentId, CommentItem, RepliesPage, StillAudio, StillVideo, synthetic_meta,
};
use crate::backend::{Answer, PostsBackend, TileKind};
use crate::player::{AudioStream, MediaOpener, OpenRequest, OpenedPair, OpenedVideo, ReelMeta};
use crate::state::profile::Tab;

/// How many comments an invented post has, and how many a page holds:
/// two pages, as Instagram hands out fifteen at a time.
pub const COMMENTS: u64 = 30;
pub const A_PAGE: usize = 15;

/// The comment of every invented post that has a thread of three replies,
/// one of them handed out with the page; and the one whose two replies all
/// came with it.
pub const THREAD: usize = 0;
pub const ANSWERED: usize = 1;

/// Whose every invented post is: the scripted account `someone`.
pub const OWNER: Pk = Pk::new(9001);

/// Who an invented carousel names besides its owner, in its order: a
/// co-author, two accounts tagged on its first photo, one tagged on its
/// video and named by name alone, and a commenter tagged on its last photo,
/// whose picture its comments share.
pub const PEOPLE: [(Option<Pk>, &str, Role); 5] = [
    (Some(Pk::new(700)), "partner_one", Role::CoAuthor),
    (Some(Pk::new(701)), "tagged_one", Role::Tagged),
    (Some(Pk::new(702)), "tagged_two", Role::Tagged),
    (None, "tagged_three", Role::Tagged),
    (Some(commenter(1)), "commenter_1", Role::Tagged),
];

/// A tag of an invented carousel: its item, the person's place in
/// [`PEOPLE`], and where on the photo.
pub type Tagged = (usize, usize, Option<(f32, f32)>);

/// Where on its photos an invented carousel tags [`PEOPLE`]: by its item,
/// the person's place in [`PEOPLE`] and where on the photo; the second, a
/// video, with no place.
pub const TAGS: [Tagged; 4] = [
    (0, 1, Some((0.3, 0.4))),
    (0, 2, Some((0.95, 0.97))),
    (1, 3, None),
    (2, 4, Some((0.5, 0.25))),
];

/// How long an invented video lasts.
pub const LASTS: Duration = Duration::from_secs(6);

/// Calls recorded by [`ScriptedPosts`], in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostsAsked {
    CheckFfmpeg,
    Open { code: String, from: Tab, viewer: Pk },
    MoreComments,
    Replies(CommentId),
    Prepare(ItemId),
    Close,
}

/// What an invented post's comments are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Said {
    /// Two pages of [`A_PAGE`].
    Usual,
    /// The owner turned them off.
    Off,
    None,
    /// Instagram refused the first page with the post there.
    Refused,
}

type Held = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct State {
    likes_hidden: HashSet<String>,
    said: HashMap<String, Said>,
    open_fails: Option<PostsError>,
    more_fails: Option<PostsError>,
    prepare_fails: HashMap<u64, PostsError>,
    ffmpeg_missing: Option<String>,
    photo: Option<PathBuf>,
    holding_open: bool,
    holding_prepare: bool,
    held: Vec<Held>,
    asked: Vec<PostsAsked>,
    /// The visit: its post's code, the comments read so far, and the items
    /// handed out.
    code: Option<String>,
    read: usize,
    items: HashMap<u64, PostItem>,
    made: u64,
}

/// What the invented post `code` holds, opened from `from`: its number is
/// the one the scripted profile's tile carries.
fn kind_of(code: &str, from: Tab) -> TileKind {
    if from == Tab::Reels {
        return TileKind::Reel;
    }
    let number: usize = code
        .trim_start_matches('C')
        .trim_end_matches("invented")
        .parse()
        .unwrap_or(0);
    [
        TileKind::Photo,
        TileKind::Carousel(3),
        TileKind::Reel,
        TileKind::Video,
    ][number % 4]
}

/// How many people write an invented post's comments: comment `i` is
/// written by commenter `i % WRITERS`, so some write more than one.
pub const WRITERS: u64 = 12;

/// The comment of every invented post whose author the answer names by
/// name alone, with no id; and the one whose author keeps Instagram's
/// default picture.
pub const NO_ID: usize = 5;
pub const NO_PICTURE: usize = 6;

/// The pk of invented commenter `n`, and of the author of a reply `i`.
pub const fn commenter(n: u64) -> Pk {
    Pk::new(500 + n)
}

pub fn replier(i: u64) -> Pk {
    Pk::new(900 + i)
}

/// Where the picture of the account `pk` is on the invented CDN.
pub fn picture_of(pk: Pk) -> String {
    format!("https://cdn.test/{pk}.jpg")
}

/// The invented comments of a post, all of them, numbered from 1.
fn comments() -> Vec<CommentItem> {
    (0..COMMENTS)
        .map(|i| CommentItem {
            id: CommentId(17_000_000_000_000_000 + i + 1),
            text: format!("Invented comment on a post, number {}", i + 1),
            username: Some(format!("commenter_{}", i % WRITERS)),
            author: (i as usize != NO_ID).then(|| commenter(i % WRITERS)),
            picture_from: (i as usize != NO_ID && i as usize != NO_PICTURE)
                .then(|| picture_of(commenter(i % WRITERS))),
            is_verified: i == 2,
            created_at: Some(Epoch::new(1_789_000_000 - i as i64 * 3_600)),
            likes: Some(i * 2),
            replies: match i as usize {
                THREAD => 3,
                ANSWERED => 2,
                _ => 0,
            },
            edited: i == 3,
        })
        .collect()
}

fn reply(comment: CommentId, i: u64) -> CommentItem {
    CommentItem {
        id: CommentId(comment.get() * 10 + i + 1),
        text: format!("Invented reply number {}", i + 1),
        username: Some(format!("replier_{i}")),
        author: Some(replier(i)),
        picture_from: Some(picture_of(replier(i))),
        is_verified: false,
        created_at: Some(Epoch::new(1_789_000_000 - (i as i64 + 1) * 600)),
        likes: Some(i),
        replies: 0,
        edited: false,
    }
}

impl State {
    /// The page of comments after the `read` already handed out.
    fn page(&mut self, said: Said) -> PostComments {
        if said != Said::Usual {
            return PostComments {
                count: Some(0),
                disabled: said == Said::Off,
                ..PostComments::default()
            };
        }
        let all = comments();
        let from = self.read.min(all.len());
        let to = (from + A_PAGE).min(all.len());
        self.read = to;
        let previews = all[from..to]
            .iter()
            .enumerate()
            .filter_map(|(at, comment)| {
                let shown = match from + at {
                    THREAD => 1,
                    ANSWERED => 2,
                    _ => return None,
                };
                Some((
                    comment.id,
                    (0..shown).map(|i| reply(comment.id, i)).collect(),
                ))
            })
            .collect();
        PostComments {
            count: Some(COMMENTS),
            disabled: false,
            comments: all[from..to].to_vec(),
            previews,
            more: to < all.len(),
        }
    }

    fn item(&mut self, video: bool, size: (u32, u32), alt: &str) -> PostItem {
        self.made += 1;
        let item = PostItem {
            id: ItemId(self.made),
            video,
            size: Some(size),
            lasts: video.then_some(LASTS),
            sound: video,
            alt: (!alt.is_empty()).then(|| alt.to_string()),
            tags: Vec::new(),
        };
        self.items.insert(self.made, item.clone());
        item
    }

    fn post(&mut self, code: &str, from: Tab) -> PostShown {
        let kind = kind_of(code, from);
        let carousel = matches!(kind, TileKind::Carousel(_));
        let mut items = match kind {
            TileKind::Photo => vec![self.item(false, (1080, 1350), "An invented photo")],
            TileKind::Carousel(_) => vec![
                self.item(false, (1080, 1080), "The first invented photo"),
                self.item(true, (1080, 1080), ""),
                self.item(false, (1080, 1080), "The last invented photo"),
            ],
            TileKind::Reel => vec![self.item(true, (1080, 1920), "")],
            TileKind::Video => vec![self.item(true, (1920, 1080), "")],
        };
        let people: Vec<Person> = if carousel {
            PEOPLE
                .iter()
                .map(|&(pk, username, role)| Person {
                    pk,
                    username: username.into(),
                    picture_from: pk.map(picture_of),
                    role,
                })
                .collect()
        } else {
            Vec::new()
        };
        if carousel {
            for &(item, person, at) in &TAGS {
                let (pk, username, _) = PEOPLE[person];
                let tag = ItemTag {
                    pk,
                    username: username.into(),
                    at: at.map(|(x, y)| Spot { x, y }),
                };
                items[item].tags.push(tag.clone());
                if let Some(kept) = self.items.get_mut(&items[item].id.get()) {
                    kept.tags.push(tag);
                }
            }
        }
        let names = |role: Role| -> Vec<String> {
            people
                .iter()
                .filter(|p| p.role == role)
                .map(|p| p.username.clone())
                .collect()
        };
        let hidden = self.likes_hidden.contains(code);
        let video = matches!(kind, TileKind::Reel | TileKind::Video);
        PostShown {
            code: code.to_string(),
            kind,
            reel: kind == TileKind::Reel,
            owner: "someone".into(),
            owner_pk: Some(OWNER),
            taken_at: Some(Epoch::new(1_789_000_000)),
            caption: vec![
                format!("An invented caption of {code}"),
                "and a second line of it".into(),
            ],
            caption_edited: false,
            location: Some("Invented Beach".into()),
            likes: (!hidden).then_some(1_234),
            likes_hidden: hidden,
            comments: Some(COMMENTS),
            plays: video.then_some(25_000),
            liked_by: vec!["a_friend".into()],
            tagged: names(Role::Tagged),
            with: names(Role::CoAuthor),
            people,
            mentions: Vec::new(),
            music: video.then(|| Music {
                song: true,
                title: Some("Night Drive".into()),
                artist: Some("The Invented".into()),
            }),
            paid_partnership: false,
            ai_label: None,
            pinned: false,
            items,
        }
    }
}

/// Scripted implementation of [`Posts`]. Clones share the same state.
#[derive(Clone, Default)]
pub struct ScriptedPosts {
    state: Arc<Mutex<State>>,
    /// What each video prepared plays, by its item's number.
    prepared: Arc<Mutex<HashMap<u64, ReelMeta>>>,
}

impl ScriptedPosts {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        sync::lock(&self.state)
    }

    /// The owner of the post `code` hid its counts.
    pub fn likes_hidden(&self, code: &str) -> &Self {
        self.state().likes_hidden.insert(code.into());
        self
    }

    /// What the post `code`'s comments are.
    pub fn comments_of(&self, code: &str, said: Said) -> &Self {
        self.state().said.insert(code.into(), said);
        self
    }

    /// Makes every `open` fail with `err`.
    pub fn open_fails(&self, err: Option<PostsError>) -> &Self {
        self.state().open_fails = err;
        self
    }

    /// Makes every `more_comments` and `replies` fail with `err`.
    pub fn more_fails(&self, err: Option<PostsError>) -> &Self {
        self.state().more_fails = err;
        self
    }

    /// Makes the next `prepare` of the item numbered `id` fail with `err`.
    pub fn prepare_fails(&self, id: u64, err: PostsError) -> &Self {
        self.state().prepare_fails.insert(id, err);
        self
    }

    /// Simulates missing `ffmpeg` with `command` as install instruction.
    pub fn no_ffmpeg(&self, command: impl Into<String>) -> &Self {
        self.state().ffmpeg_missing = Some(command.into());
        self
    }

    /// Every photo is shown from `file`.
    pub fn photo(&self, file: PathBuf) -> &Self {
        self.state().photo = Some(file);
        self
    }

    /// Holds `open`, `more_comments` and `replies` answers until
    /// [`Self::release`].
    pub fn hold_open(&self, hold: bool) -> &Self {
        self.state().holding_open = hold;
        self
    }

    /// Holds `prepare` answers until [`Self::release`].
    pub fn hold_prepare(&self, hold: bool) -> &Self {
        self.state().holding_prepare = hold;
        self
    }

    /// Releases every held answer in order.
    pub fn release(&self) {
        let held: Vec<Held> = std::mem::take(&mut self.state().held);
        for run in held {
            run();
        }
    }

    /// Everything asked so far, in order.
    pub fn asked(&self) -> Vec<PostsAsked> {
        self.state().asked.clone()
    }

    /// Forgets what was asked so far.
    pub fn forget_asked(&self) {
        self.state().asked.clear();
    }

    /// Answers through `produce`, at once or when the test lets it.
    fn answer<T: Send + 'static>(
        &self,
        hold: bool,
        produce: impl FnOnce(&mut State, &Mutex<HashMap<u64, ReelMeta>>) -> T + Send + 'static,
    ) -> Answer<T> {
        let (tx, rx) = oneshot::channel();
        let this = self.clone();
        let run = move || {
            let value = produce(&mut this.state(), &this.prepared);
            let _ = tx.send(value);
        };
        if hold {
            self.state().held.push(Box::new(run));
        } else {
            run();
        }
        rx
    }
}

struct ScriptedOpener {
    prepared: Arc<Mutex<HashMap<u64, ReelMeta>>>,
}

impl ScriptedOpener {
    fn meta_for(&self, id: u64) -> Result<ReelMeta> {
        sync::lock(&self.prepared)
            .get(&id)
            .copied()
            .ok_or_else(|| anyhow!("unknown scripted post item {id}"))
    }
}

impl MediaOpener for ScriptedOpener {
    fn meta(&self, reel: u64) -> Option<ReelMeta> {
        self.meta_for(reel).ok()
    }

    fn open_pair(&self, req: OpenRequest) -> Result<OpenedPair> {
        let meta = self.meta_for(req.reel)?;
        let video = StillVideo::opened(req.reel, req.decode, req.from, meta);
        let audio = req
            .sound
            .map(|rate| StillAudio::opened(rate, req.from, meta));
        Ok(OpenedPair { video, audio, meta })
    }

    fn open_video(
        &self,
        reel: u64,
        from: u64,
        decode: (u32, u32),
        _when: When,
    ) -> Result<OpenedVideo> {
        Ok(StillVideo::opened(reel, decode, from, self.meta_for(reel)?))
    }

    fn open_audio(&self, reel: u64, from: u64, rate: u32) -> Result<AudioStream> {
        Ok(StillAudio::opened(rate, from, self.meta_for(reel)?))
    }
}

impl Posts for ScriptedPosts {
    fn check_ffmpeg(&self) -> Result<(), String> {
        let mut s = self.state();
        s.asked.push(PostsAsked::CheckFfmpeg);
        match &s.ffmpeg_missing {
            Some(command) => Err(command.clone()),
            None => Ok(()),
        }
    }

    fn opener(&self) -> Arc<dyn MediaOpener> {
        Arc::new(ScriptedOpener {
            prepared: Arc::clone(&self.prepared),
        })
    }

    fn open(&self, code: String, from: Tab, viewer: Pk) -> Answer<Result<Opened, PostsError>> {
        let hold = {
            let mut s = self.state();
            s.asked.push(PostsAsked::Open {
                code: code.clone(),
                from,
                viewer,
            });
            s.code = Some(code.clone());
            s.read = 0;
            s.items.clear();
            s.holding_open
        };
        sync::lock(&self.prepared).clear();
        self.answer(hold, move |s, _| {
            if let Some(err) = s.open_fails.clone() {
                return Err(err);
            }
            if s.code.as_deref() != Some(code.as_str()) {
                return Err(PostsError::Failed(String::new()));
            }
            let post = s.post(&code, from);
            let said = s.said.get(&code).copied().unwrap_or(Said::Usual);
            let comments = (said != Said::Refused).then(|| s.page(said));
            Ok(Opened { post, comments })
        })
    }

    fn more_comments(&self) -> Answer<Result<PostComments, PostsError>> {
        let hold = {
            let mut s = self.state();
            s.asked.push(PostsAsked::MoreComments);
            s.holding_open
        };
        self.answer(hold, |s, _| {
            if let Some(err) = s.more_fails.clone() {
                return Err(err);
            }
            Ok(s.page(Said::Usual))
        })
    }

    fn replies(&self, comment: CommentId) -> Answer<Result<RepliesPage, PostsError>> {
        let hold = {
            let mut s = self.state();
            s.asked.push(PostsAsked::Replies(comment));
            s.holding_open
        };
        self.answer(hold, move |s, _| {
            if let Some(err) = s.more_fails.clone() {
                return Err(err);
            }
            Ok(RepliesPage {
                comment,
                replies: (0..3).map(|i| reply(comment, i)).collect(),
                more: false,
            })
        })
    }

    fn prepare(&self, item: ItemId) -> Answer<Result<Shown, PostsError>> {
        let hold = {
            let mut s = self.state();
            s.asked.push(PostsAsked::Prepare(item));
            s.holding_prepare
        };
        self.answer(hold, move |s, prepared| {
            if let Some(err) = s.prepare_fails.remove(&item.get()) {
                return Err(err);
            }
            let Some(shown) = s.items.get(&item.get()).cloned() else {
                return Err(PostsError::Failed("missing".into()));
            };
            if !shown.video {
                let file = s
                    .photo
                    .clone()
                    .unwrap_or_else(|| PathBuf::from(format!("post-{}.pic", item.get())));
                return Ok(Shown::Photo(file));
            }
            if let Some(command) = s.ffmpeg_missing.clone() {
                return Ok(Shown::Cover {
                    file: s.photo.clone(),
                    command,
                });
            }
            sync::lock(prepared).insert(item.get(), synthetic_meta(shown.lasts, shown.size));
            Ok(Shown::Video {
                has_audio: shown.sound,
            })
        })
    }

    fn close(&self) {
        let mut s = self.state();
        s.asked.push(PostsAsked::Close);
        s.code = None;
        s.read = 0;
        s.items.clear();
        sync::lock(&self.prepared).clear();
    }
}

impl Scripted {
    /// The scripted post viewer, so a test can say what a post holds, make
    /// calls fail, or read back what the viewer asked.
    pub fn posts_script(&self) -> Arc<ScriptedPosts> {
        Arc::clone(&self.state().posts)
    }
}

impl PostsBackend for Scripted {
    fn posts(&self) -> Arc<dyn Posts> {
        Arc::clone(&self.state().posts) as Arc<dyn Posts>
    }
}
