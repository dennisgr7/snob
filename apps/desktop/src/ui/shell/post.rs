//! The post viewer's life on [`PostPage`]: a post or a reel of a profile's
//! tab opened over the page from its tile, by a press, Enter or Space.
//! Reading the post (**two requests**, the pair the web app sends: its
//! first page of comments, then its info), fetching what it shows of the
//! item it is at, playing a video through the [`Player`] Reels plays with,
//! the card easing to the shape of the item shown as its picture slides in,
//! the picture a step leaves kept until the next has its own and slid out
//! as it comes, the next page of comments as the person nears the end of
//! those read, a comment's thread on a press, the small pictures of the
//! authors of the comments read and of the post's people, the list of
//! those people and a photo's tags opened and closed, a profile on a
//! press, pausing on every cause Reels pauses on, and letting go of
//! everything as it closes.
//!
//! **Nothing here likes, comments, marks anything as seen or reports a
//! play** (the backend it asks has no such call), **the post's files are
//! kept only on a press of its download**, as Home's are
//! (`api::media::DownloadPost`), and nothing is read ahead: an item is fetched when it is the one shown, an author's
//! picture once their comment or reply is read, and a person's of the
//! post once the header stacks them or their list first opens, **each
//! once a visit**, an author and a person alike, never again when it did
//! not come. A profile opened from an author is read
//! as any way into a profile reads it, once it is shown. The recorder is
//! told what the person did (`AppAction::Post*`), **never which account
//! or post**.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, FocusHandle, RenderImage, ScrollHandle, WeakEntity, Window, point, px,
};
use snob_core::Pk;
use snob_core::telemetry::{AppAction, Event as Recorded};
use snob_engine::api::CancelToken;
use tokio::sync::mpsc;

use super::Shell;
use super::home::kept_words;
use super::pages::{ProfilePage, TabRead, eased};
use super::stories::stage;
use crate::backend::feed::FeedUnread;
use crate::backend::posts::{ItemId, Opened, PostComments, PostsError, Shown};
use crate::backend::reels::{CommentId, CommentItem, RepliesPage};
use crate::backend::{Backend, MOST_PICTURES, Tile, TileKind};
use crate::player::{Config, Ended, Player, PlayerEvent, render_image};
use crate::state::flow::Named;
use crate::state::post::{self, FromTile, KeyAction, Layout, Media, Phase, PostState, Unshown};
use crate::state::profile::{Rect, Tab};
use crate::state::reels::Step;
use crate::state::status::Status;
use crate::system::System;
use crate::theme::motion;
use crate::ui::frame::clock;
use crate::ui::input::act;
use crate::ui::look::Look;

/// The longest side a photo is drawn from, in pixels: what Instagram
/// serves a post at, so nothing of it is lost.
const PHOTO_AT_MOST: u32 = 1440;

/// How long a notice stays before it leaves.
const NOTICE_STAYS: Duration = Duration::from_millis(2800);

/// The most troubles of the player recorded in one visit, as Reels'.
const TROUBLES_A_VISIT: u16 = 64;

/// What the viewer last said, over the media's foot.
pub(crate) struct Notice {
    pub text: String,
    pub since: Instant,
}

/// The picture a carousel's step left.
pub(crate) struct Leaving {
    pub image: Arc<RenderImage>,
    pub dir: Step,
    pub stepped: Instant,
    /// Since when it slides out: none while the item stepped to has no
    /// picture yet.
    pub since: Option<Instant>,
}

impl PostPage {
    /// How long a carousel's step slides, and how far, across a stage
    /// `travels` wide: a fade and no travel under "reduce motion".
    pub(crate) fn slide(&self, travels: f32) -> motion::Move {
        motion::moved(
            self.state.reduce_motion,
            motion::PICTURE_ARRIVES,
            travels,
            1.0,
        )
    }

    /// The card's shape now, easing to the one it takes and asking for
    /// frames while it does.
    pub(crate) fn shape_now(&self, window: &mut Window) -> f32 {
        let through = eased(self.shaped_since, motion::ENTER, window);
        self.shaping.at(through)
    }

    /// The card's shape becomes the one the item shown, and its picture,
    /// say: eased from where it is.
    fn reshape(&mut self) {
        let pictured = self
            .state
            .item_id()
            .and_then(|id| self.pictured.get(&id).copied());
        let to = pictured.unwrap_or_else(|| self.shape());
        let through =
            motion::STANDARD.at(motion::progress(self.shaped_since.elapsed(), motion::ENTER));
        if self.shaping.toward(to, through, self.state.reduce_motion) {
            self.shaped_since = Instant::now();
        }
    }

    /// A picture of item `id` is drawn: it gives the card its shape where
    /// the answer's was off, kept for when the item is shown again.
    fn pictured(&mut self, id: ItemId, image: &RenderImage) {
        if self.state.item_id() != Some(id) || self.pictured.contains_key(&id) {
            return;
        }
        let size = image.size(0);
        let size = (
            u32::try_from(size.width.0).unwrap_or(0),
            u32::try_from(size.height.0).unwrap_or(0),
        );
        if let Some(own) = post::picture_shape(self.shape(), size) {
            self.pictured.insert(id, own);
        }
    }

    /// The picture a step left, let go of: at once where the item stepped
    /// to has nothing to slide in.
    fn let_go(&mut self, window: &mut Window) {
        if let Some(leaving) = self.leaving.take() {
            window.drop_image(leaving.image).ok();
            // The photo's tags come in once it stands alone.
            self.tags_since = Instant::now();
        }
    }

    /// The item stepped to has its picture: the one left slides out as it
    /// comes in, or under "reduce motion" it fades in over it, and the card
    /// takes the item's shape as it does, **not before**: the picture left
    /// is never squeezed while the next is fetched.
    fn slide_in(&mut self) {
        self.reshape();
        let now = Instant::now();
        match &mut self.leaving {
            Some(leaving) if leaving.since.is_none() => {
                leaving.since = Some(now);
                self.image_since = self.state.reduce_motion.then_some(now);
            }
            _ => {
                self.image_since = Some(now);
                self.tags_since = now;
            }
        }
    }

    /// How long the list of people and a photo's tags take to open or
    /// close: a fade under "reduce motion".
    fn opens(&self) -> Duration {
        motion::moved(self.state.reduce_motion, motion::ENTER, 0.0, 1.0).lasts
    }

    /// How far open the list of the post's people is now, asking for frames
    /// while it moves.
    pub(crate) fn people_now(&self, window: &mut Window) -> f32 {
        self.state
            .people
            .at(eased(self.people_since, self.opens(), window))
    }

    /// How far the photo's tags are shown now, asking for frames while they
    /// move.
    pub(crate) fn tags_now(&self, window: &mut Window) -> f32 {
        self.state
            .tags
            .at(eased(self.tags_since, self.opens(), window))
    }

    /// Lets go of the picture left once its slide is over.
    pub(crate) fn settle(&mut self, window: &mut Window) {
        let lasts = self.slide(0.0).lasts;
        let over = self
            .leaving
            .as_ref()
            .and_then(|leaving| leaving.since)
            .is_some_and(|since| post::slide_over(since.elapsed(), lasts));
        if over {
            self.let_go(window);
        }
    }
}

/// The post viewer open over a profile.
pub(crate) struct PostPage {
    pub state: PostState,
    pub code: String,
    pub tab: Tab,
    /// What the tile knew of it: its kind shapes the card until the post is
    /// read, and its owner names it until then.
    pub kind: TileKind,
    tile_owner: String,
    /// The profile shown, and its small picture.
    pub who: Named,
    picture: Option<PathBuf>,
    pub focus: FocusHandle,
    pub close_button: FocusHandle,
    /// The ways to the item before and the one after.
    pub previous_button: FocusHandle,
    pub next_button: FocusHandle,
    pub panel_scroll: ScrollHandle,
    /// The way to the list of the post's people, the list, and how far it
    /// scrolled.
    pub people_button: FocusHandle,
    pub people_list: FocusHandle,
    pub people_scroll: ScrollHandle,
    /// Where the panel's parts were drawn, its header first: the stacked
    /// pictures fly from it.
    pub panel_parts: ScrollHandle,
    /// Since when the list of people, and the photo's tags, ease to where
    /// they go.
    people_since: Instant,
    tags_since: Instant,
    /// Every person's picture was asked for, as their list first opened.
    people_listed: bool,
    /// The picture of the item shown, and since when it fades in: none
    /// while it slides in.
    pub image: Option<(ItemId, Arc<RenderImage>)>,
    pub image_since: Option<Instant>,
    /// The picture of the item a step left, drawn until the one stepped to
    /// has its own and while it slides out.
    pub leaving: Option<Leaving>,
    /// The card's shape, and since when it eases to the one it takes.
    shaping: post::Shaping,
    shaped_since: Instant,
    /// Each item's picture's own shape, where the answer's was off.
    pictured: HashMap<ItemId, f32>,
    /// The small pictures of the comments' authors and the post's people on
    /// disk, each with since when it comes in, when it was downloaded now.
    pub authors: HashMap<Pk, (PathBuf, Option<Instant>)>,
    /// The authors and people whose picture was asked for this visit, come
    /// or not.
    asked_authors: HashSet<Pk>,
    /// Those not asked for yet, while a batch is on its way.
    authors_waiting: Vec<(Pk, String)>,
    authors_asking: bool,
    authors_stop: CancelToken,
    /// Since when it is open: it fades in.
    pub since: Instant,
    pub notice: Option<Notice>,
    /// What had focus when it opened, where it goes back.
    pub back_to: Option<FocusHandle>,
    /// The media's size in whole even physical pixels, which a video is
    /// decoded for.
    column: (u32, u32),
    from_tile: FromTile,
    viewer: Pk,
    /// Opened from Home's feed.
    from_home: bool,
    /// Its files are being kept: one download at a time.
    pub keeping: bool,
    player: Option<Player>,
    visit: u64,
    prepare_gen: u64,
    notice_gen: u64,
    backend: Arc<dyn Backend>,
    system: Rc<dyn System>,
    shell: WeakEntity<Shell>,
    alive: bool,
    troubles: u16,
}

/// What a viewer is opened with.
pub(crate) struct Opening {
    pub tile: Tile,
    pub tab: Tab,
    pub who: Named,
    pub viewer: Pk,
    pub picture: Option<PathBuf>,
    pub back_to: FocusHandle,
    pub muted: bool,
    pub reduce_motion: bool,
    pub visible: bool,
    pub looked_at: bool,
    pub visit: u64,
    /// Opened from Home's feed, over no profile: its owner is a way to
    /// their profile.
    pub from_home: bool,
}

impl PostPage {
    fn new(
        opening: Opening,
        backend: Arc<dyn Backend>,
        system: Rc<dyn System>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut state = PostState::new(opening.muted, opening.reduce_motion);
        state.set_visible(opening.visible);
        state.set_looked_at(opening.looked_at);
        let tile_owner = opening.tile.owner.clone().unwrap_or_else(|| {
            opening
                .who
                .username
                .clone()
                .unwrap_or_else(|| opening.who.pk.to_string())
        });
        let guess = if opening.tab == Tab::Reels || opening.tile.kind == TileKind::Reel {
            post::REEL
        } else {
            1.0
        };
        Self {
            state,
            code: opening.tile.code.clone(),
            tab: opening.tab,
            kind: opening.tile.kind,
            tile_owner,
            who: opening.who,
            picture: opening.picture,
            focus: cx.focus_handle(),
            close_button: cx.focus_handle(),
            previous_button: cx.focus_handle(),
            next_button: cx.focus_handle(),
            panel_scroll: ScrollHandle::new(),
            people_button: cx.focus_handle(),
            people_list: cx.focus_handle(),
            people_scroll: ScrollHandle::new(),
            panel_parts: ScrollHandle::new(),
            people_since: Instant::now(),
            tags_since: Instant::now(),
            people_listed: false,
            image: None,
            image_since: None,
            leaving: None,
            shaping: post::Shaping::new(guess),
            shaped_since: Instant::now(),
            pictured: HashMap::new(),
            authors: HashMap::new(),
            asked_authors: HashSet::new(),
            authors_waiting: Vec::new(),
            authors_asking: false,
            authors_stop: CancelToken::default(),
            since: Instant::now(),
            notice: None,
            back_to: Some(opening.back_to),
            column: (2, 2),
            from_tile: FromTile {
                pinned: opening.tile.pinned,
                ai_label: opening.tile.ai_label,
            },
            viewer: opening.viewer,
            from_home: opening.from_home,
            keeping: false,
            player: None,
            visit: opening.visit,
            prepare_gen: 0,
            notice_gen: 0,
            backend,
            system,
            shell,
            alive: true,
            troubles: 0,
        }
    }

    /// Whose post it is: as the post says once read, as its tile did until
    /// then.
    pub(crate) fn owner(&self) -> &str {
        self.state
            .post
            .as_ref()
            .map_or(self.tile_owner.as_str(), |post| post.owner.as_str())
    }

    /// The owner's small picture: the profile's, when the post is its own.
    pub(crate) fn picture(&self) -> Option<PathBuf> {
        let theirs = self.who.username.as_deref() == Some(self.owner());
        self.picture.clone().filter(|_| theirs)
    }

    /// Whose post it is, as a way to their profile: **only when it is not
    /// the profile it was opened over** (a post of the tab of those it is
    /// mentioned in, or one of Home's feed), and the answer named their id.
    pub(crate) fn owner_elsewhere(&self) -> Option<Named> {
        let post = self.state.post.as_ref()?;
        let pk = post
            .owner_pk
            .filter(|pk| self.from_home || *pk != self.who.pk)?;
        Some(Named {
            pk,
            username: Some(post.owner.clone()),
        })
    }

    /// Whether it shows a reel: the tab or the post says so.
    pub(crate) fn is_reel(&self) -> bool {
        match &self.state.post {
            Some(post) => post.reel,
            None => self.tab == Tab::Reels || self.kind == TileKind::Reel,
        }
    }

    /// How wide the media is for its height: the item shown's own once the
    /// post is read, its tile's guess until then. The card eases to it
    /// ([`Self::shape_now`]).
    fn shape(&self) -> f32 {
        match &self.state.post {
            Some(shown) => post::shape_of_item(shown, self.state.at),
            None if self.is_reel() => post::REEL,
            None => 1.0,
        }
    }

    fn announce(&self, said: String, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| shell.announce(said, cx))
            .ok();
    }

    /// Says `text` over the media's foot, and to a screen reader, for a
    /// while.
    fn say(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = Some(Notice {
            text: text.clone(),
            since: Instant::now(),
        });
        self.notice_gen += 1;
        let asked = self.notice_gen;
        self.announce(text, cx);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(NOTICE_STAYS).await;
            this.update(cx, |page, cx| {
                if page.notice_gen == asked {
                    page.notice = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// What a push-back is said as, on the band too.
    fn say_paused(
        &mut self,
        until: Option<snob_core::Epoch>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let look = Look::now(cx).clone();
        let text = match until {
            Some(at) => look.tr_with("reels-paused-until", &[("time", &clock(at))]),
            None => look.tr("reels-paused"),
        };
        if let Some(until) = until {
            self.shell
                .update(cx, |shell, cx| shell.say(Status::Paused { until }, cx))
                .ok();
        }
        self.say(text, window, cx);
    }

    /// Reads the post: **two requests**, its first page of comments, then
    /// its info.
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let opening = self
            .backend
            .posts()
            .open(self.code.clone(), self.tab, self.viewer);
        let visit = self.visit;
        cx.spawn_in(window, async move |this, cx| {
            let result = opening
                .await
                .unwrap_or_else(|_| Err(PostsError::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                page.on_opened(visit, result, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn on_opened(
        &mut self,
        visit: u64,
        result: Result<Opened, PostsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        self.state.on_opened(result, self.from_tile.clone());
        self.reshape();
        self.people_listed = false;
        self.want_people_pictures(false, cx);
        let c = &self.state.comments;
        let came: Vec<CommentItem> = c
            .list
            .iter()
            .chain(c.threads.values().flat_map(|thread| &thread.replies))
            .cloned()
            .collect();
        self.want_pictures(&came, cx);
        let look = Look::now(cx).clone();
        match self.state.phase.clone() {
            Phase::Showing => self.show_the_item(window, cx),
            Phase::Unshown(Unshown::Paused(until)) => {
                if let Some(until) = until {
                    self.shell
                        .update(cx, |shell, cx| shell.say(Status::Paused { until }, cx))
                        .ok();
                }
                self.announce(paused_words(until, &look), cx);
            }
            // Read as an account no longer in use: who is signed in is read
            // again.
            Phase::Unshown(Unshown::NoSession) => {
                self.announce(look.tr("post-no-session"), cx);
                self.shell
                    .update(cx, |shell, cx| shell.look_again(window, cx))
                    .ok();
            }
            Phase::Unshown(Unshown::Gone) => self.announce(look.tr("post-gone"), cx),
            Phase::Unshown(Unshown::Failed) => self.announce(look.tr("post-failed"), cx),
            Phase::Opening => {}
        }
        cx.notify();
    }

    /// Fetches what the item shown is drawn from: **only the item shown**.
    fn show_the_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.state.phase != Phase::Showing || self.state.media != Media::Loading {
            return;
        }
        let Some(id) = self.state.item_id() else {
            return;
        };
        self.prepare_gen += 1;
        let (visit, asked) = (self.visit, self.prepare_gen);
        let preparing = self.backend.posts().prepare(id);
        cx.spawn_in(window, async move |this, cx| {
            let result = preparing
                .await
                .unwrap_or_else(|_| Err(PostsError::Failed(String::new())));
            let file = match &result {
                Ok(Shown::Photo(file)) => Some(file.clone()),
                Ok(Shown::Cover { file, .. }) => file.clone(),
                _ => None,
            };
            let image = match file {
                Some(file) => {
                    cx.background_executor()
                        .spawn(async move { decoded(&file, PHOTO_AT_MOST) })
                        .await
                }
                None => None,
            };
            this.update_in(cx, |page, window, cx| {
                page.on_prepared(visit, asked, id, result, image, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn on_prepared(
        &mut self,
        visit: u64,
        asked: u64,
        id: ItemId,
        result: Result<Shown, PostsError>,
        image: Option<Arc<RenderImage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive
            || self.visit != visit
            || self.prepare_gen != asked
            || self.state.item_id() != Some(id)
        {
            if let Some(image) = image {
                window.drop_image(image).ok();
            }
            return;
        }
        let paused = match &result {
            Err(PostsError::Paused(until)) => Some(*until),
            _ => None,
        };
        let video = matches!(result, Ok(Shown::Video { .. }));
        self.state.on_prepared(id, result);
        // A video's picture left stays until its first frame; what cannot
        // slide in (a failure, a cover where nothing plays it) lets it go.
        let photo = self.state.media == Media::Photo && image.is_some();
        if !video && !photo {
            self.let_go(window);
            if image.is_none() {
                self.reshape();
            }
        }
        if let Some(image) = image {
            self.pictured(id, &image);
            if let Some((_, old)) = self.image.replace((id, image)) {
                window.drop_image(old).ok();
            }
            self.slide_in();
        }
        if video {
            self.ensure_player(window, cx);
            if let Some(player) = &self.player {
                player.set_loops(true);
                player.set_muted(self.state.muted);
                player.play(id.get(), None);
            }
        }
        self.sync_player();
        if let Some(until) = paused {
            self.say_paused(until, window, cx);
        } else if self.state.media == Media::Failed {
            let said = Look::now(cx).tr("post-item-failed");
            self.announce(said, cx);
        }
        cx.notify();
    }

    /// Tells the player whether to wait, as the state says, **never before
    /// a video's first frame**: a player that waits draws nothing, so the
    /// frame comes first and is held (`on_player_event`).
    fn sync_player(&self) {
        if let Some(player) = &self.player {
            let first_to_come = matches!(self.state.media, Media::Video { frame_shown: false });
            player.set_paused(self.state.player_paused() && !first_to_come);
        }
    }

    /// Starts the player once a video is to play: a post of photos starts
    /// no thread and opens no sound.
    fn ensure_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.player.is_some() {
            return;
        }
        let visit = self.visit;
        let config = Config {
            column: self.column,
            muted: self.state.muted,
            loops: true,
            ..Config::default()
        };
        let (player, mut events) =
            Player::start(config, self.backend.posts().opener(), self.system.audio());
        self.player = Some(player);
        let backend = self.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut gone = false;
            while let Some(event) = events.recv().await {
                // What the recorder keeps of a play on this computer: **never
                // reported to Instagram**, as Reels reports its own.
                if let PlayerEvent::Played(played) = &event {
                    backend.record(crate::state::telemetry::played(played));
                    continue;
                }
                if gone {
                    continue;
                }
                let kept = this.update_in(cx, |page, window, cx| {
                    page.on_player_event(visit, event, window, cx)
                });
                gone = !matches!(kept, Ok(true));
            }
        })
        .detach();
    }

    fn on_player_event(
        &mut self,
        visit: u64,
        event: PlayerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.alive || self.visit != visit {
            return false;
        }
        let shown = self.state.item_id().map(|id| id.0);
        if let Some(what) = crate::state::telemetry::trouble(&event, shown)
            && self.troubles < TROUBLES_A_VISIT
        {
            self.troubles += 1;
            self.backend.record(Recorded::Player { what });
        }
        match event {
            PlayerEvent::Frame(shown) => {
                let id = ItemId(shown.reel);
                if self.state.item_id() != Some(id) {
                    window.drop_image(shown.image).ok();
                    return true;
                }
                let first = matches!(self.state.media, Media::Video { frame_shown: false });
                self.state
                    .on_frame(id, Duration::from_secs_f64(shown.time.max(0.0)));
                // A video that starts while the viewer waits holds its first
                // frame.
                if self.state.player_paused()
                    && let Some(player) = &self.player
                {
                    player.set_paused(true);
                }
                if first {
                    self.pictured(id, &shown.image);
                    self.slide_in();
                }
                let previous = self.image.replace((id, shown.image)).map(|(_, old)| old);
                crate::ui::frames::present(window, previous, cx);
            }
            PlayerEvent::Failed { reel, message } => {
                if self.state.item_id() != Some(ItemId(reel)) {
                    tracing::debug!(reel, %message, "a video left behind was not played");
                    return true;
                }
                tracing::warn!(reel, %message, "a post's video failed");
                self.state.on_player_failed(ItemId(reel));
                if self.state.media == Media::Failed {
                    self.let_go(window);
                    self.reshape();
                }
                let said = Look::now(cx).tr("post-item-failed");
                self.announce(said, cx);
                cx.notify();
            }
            PlayerEvent::Peek { image, .. } => {
                window.drop_image(image).ok();
            }
            PlayerEvent::Ended { .. }
            | PlayerEvent::State { .. }
            | PlayerEvent::Released { .. }
            | PlayerEvent::AudioReopened { .. }
            | PlayerEvent::AudioFailed
            | PlayerEvent::Silent
            | PlayerEvent::Played(_) => {}
        }
        true
    }

    /// One item of a carousel on or back: **none past either end**.
    pub(crate) fn step(&mut self, dir: Step, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.state.step(dir) {
            return;
        }
        act!(cx, self.backend, AppAction::PostStep, ?dir);
        // The way taken is gone at an end: focus goes to the way back, never
        // out of the viewer.
        let (taken, back) = match dir {
            Step::Next => (&self.next_button, &self.previous_button),
            Step::Previous => (&self.previous_button, &self.next_button),
        };
        if !self.state.can_step(dir) && taken.is_focused(window) {
            window.focus(&back.clone(), cx);
        }
        if let Some(player) = &self.player {
            player.close(match dir {
                Step::Next => Ended::Next,
                Step::Previous => Ended::Previous,
            });
            // What comes may be a photo: the one left is never heard over it.
            player.stop();
        }
        // The picture drawn stays until the next has its own; one still
        // waiting turns to leave the other way.
        let now = Instant::now();
        match self.image.take() {
            Some((_, image)) => {
                self.let_go(window);
                self.leaving = Some(Leaving {
                    image,
                    dir,
                    stepped: now,
                    since: None,
                });
            }
            None => {
                if let Some(leaving) = &mut self.leaving {
                    leaving.dir = dir;
                    leaving.stepped = now;
                    leaving.since = None;
                }
            }
        }
        self.image_since = None;
        if self.leaving.is_some() {
            // The waiting ring shows over it once it is due.
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(post::WAIT_UNSAID).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
        if let Some(said) = self.item_words(cx) {
            self.announce(said, cx);
        }
        self.show_the_item(window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_pause(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(paused) = self.state.toggle_pause() else {
            return;
        };
        act!(cx, self.backend, AppAction::PostTogglePause, paused);
        self.sync_player();
        let said = Look::now(cx).tr(if paused {
            "reels-announced-paused"
        } else {
            "reels-announced-playing"
        });
        self.announce(said, cx);
        cx.notify();
    }

    /// Turns the sound on or off, here and in Reels, and remembers it.
    pub(crate) fn toggle_mute(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.has_sound() {
            return;
        }
        let muted = self.state.toggle_mute();
        act!(cx, self.backend, AppAction::PostToggleMute, muted);
        if let Some(player) = &self.player {
            player.set_muted(muted);
        }
        self.backend.remember_reels_muted(muted);
        let said = Look::now(cx).tr(if muted {
            "reels-announced-muted"
        } else {
            "reels-announced-unmuted"
        });
        self.shell
            .update(cx, |shell, cx| {
                shell.reels_muted = muted;
                shell.announce(said, cx);
            })
            .ok();
        cx.notify();
    }

    /// Whether the item shown is a video with sound.
    pub(crate) fn has_sound(&self) -> bool {
        self.state.is_video() && self.state.item().is_some_and(|item| item.sound)
    }

    pub(crate) fn key(&mut self, action: KeyAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            KeyAction::Next => self.step(Step::Next, window, cx),
            KeyAction::Previous => self.step(Step::Previous, window, cx),
            KeyAction::TogglePause => self.toggle_pause(window, cx),
            KeyAction::ToggleMute => self.toggle_mute(window, cx),
        }
    }

    /// Asks again for the post, or for the item shown, after it could not
    /// be shown.
    pub(crate) fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        if self.state.retry() {
            act!(cx, self.backend, AppAction::PostRetry, what = "post");
            self.open(window, cx);
        } else if self.state.retry_item() {
            act!(cx, self.backend, AppAction::PostRetry, what = "item");
            self.show_the_item(window, cx);
        }
    }

    /// Asks again for the page of comments that failed.
    pub(crate) fn retry_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.state.retry_comments() {
            return;
        }
        act!(cx, self.backend, AppAction::PostRetry, what = "comments");
        self.read_more_comments(window, cx);
    }

    /// The panel moved: the next page of comments is read when the end of
    /// those read is near. **Once**, and never again after one that failed
    /// until the person asks.
    pub(crate) fn check_more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.state.comments.list.is_empty() {
            return;
        }
        let most = f32::from(self.panel_scroll.max_offset().y);
        let scrolled = -f32::from(self.panel_scroll.offset().y);
        if !crate::state::comments::near_the_end(scrolled, most) {
            return;
        }
        let at = self.state.comments.list.len() - 1;
        if self.state.wants_more_comments(at) {
            self.read_more_comments(window, cx);
        }
    }

    fn read_more_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.backend.posts().more_comments();
        let visit = self.visit;
        cx.spawn_in(window, async move |this, cx| {
            let result = reading
                .await
                .unwrap_or_else(|_| Err(PostsError::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                page.on_more_comments(visit, result, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn on_more_comments(
        &mut self,
        visit: u64,
        result: Result<PostComments, PostsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        let paused = match &result {
            Err(PostsError::Paused(until)) => Some(*until),
            _ => None,
        };
        if let Ok(page) = &result {
            let came: Vec<CommentItem> = page
                .comments
                .iter()
                .chain(page.previews.iter().flat_map(|(_, replies)| replies))
                .cloned()
                .collect();
            self.want_pictures(&came, cx);
        }
        if self.state.on_more_comments(result) {
            match paused {
                Some(until) => self.say_paused(until, window, cx),
                None => {
                    let said = Look::now(cx).tr("post-comments-failed");
                    self.announce(said, cx);
                }
            }
        }
        cx.notify();
    }

    /// Opens or closes the replies under `comment`, read whole on the first
    /// press.
    pub(crate) fn toggle_replies(
        &mut self,
        comment: CommentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive {
            return;
        }
        act!(cx, self.backend, AppAction::PostReplies);
        if !self.state.toggle_replies(comment) {
            cx.notify();
            return;
        }
        let reading = self.backend.posts().replies(comment);
        let visit = self.visit;
        cx.spawn_in(window, async move |this, cx| {
            let result = reading
                .await
                .unwrap_or_else(|_| Err(PostsError::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                page.on_replies(visit, comment, result, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn on_replies(
        &mut self,
        visit: u64,
        comment: CommentId,
        result: Result<RepliesPage, PostsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        let paused = match &result {
            Err(PostsError::Paused(until)) => Some(*until),
            _ => None,
        };
        if let Ok(thread) = &result {
            self.want_pictures(&thread.replies, cx);
        }
        if self.state.on_replies(comment, result) {
            match paused {
                Some(until) => self.say_paused(until, window, cx),
                None => {
                    let said = Look::now(cx).tr("post-replies-failed");
                    self.say(said, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// The list of the post's people opens or closes, from where it is: the
    /// first time it opens, every person's picture is asked for.
    pub(crate) fn toggle_people(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let through = through(self.people_since, self.opens());
        let Some(open) = self.state.toggle_people(through) else {
            return;
        };
        self.people_since = Instant::now();
        self.people_scroll.set_offset(point(px(0.), px(0.)));
        if open && !self.people_listed {
            self.people_listed = true;
            self.want_people_pictures(true, cx);
        }
        cx.notify();
    }

    /// Escape: the list of the post's people closes before the viewer does,
    /// focus back on its way where it was in the list. Whether it closed.
    pub(crate) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let inside = self.people_list.contains_focused(window, cx);
        let through = through(self.people_since, self.opens());
        if !self.alive || !self.state.escape(through) {
            return false;
        }
        self.people_since = Instant::now();
        self.people_scroll.set_offset(point(px(0.), px(0.)));
        if inside {
            window.focus(&self.people_button.clone(), cx);
        }
        cx.notify();
        true
    }

    /// The tags of the photo shown are shown or hidden, by a press on their
    /// way or on the photo: the choice holds for the next photos.
    pub(crate) fn toggle_tags(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let through = through(self.tags_since, self.opens());
        if self.state.toggle_tags(through).is_some() {
            self.tags_since = Instant::now();
            cx.notify();
        }
    }

    /// The small pictures of the post's people: those the header stacks, or
    /// every one once `listed`, through the same batches and the same once a
    /// visit as the authors'.
    fn want_people_pictures(&mut self, listed: bool, cx: &mut Context<Self>) {
        let Some(shown) = self.state.post.as_ref() else {
            return;
        };
        let wanted = post::people_pictures_wanted(shown, listed, &mut self.asked_authors);
        self.authors_waiting.extend(wanted);
        self.ask_for_pictures(cx);
    }

    /// The small pictures of the authors of `came`, just read: each author's
    /// once a visit (`state::comments::pictures_wanted`), from the CDN
    /// alone (`ProfileBackend::pictures`), **one batch at a time** so no
    /// more than the engine's own few downloads run at once.
    fn want_pictures(&mut self, came: &[CommentItem], cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let wanted = crate::state::comments::pictures_wanted(came, &mut self.asked_authors);
        self.authors_waiting.extend(wanted);
        self.ask_for_pictures(cx);
    }

    fn ask_for_pictures(&mut self, cx: &mut Context<Self>) {
        if !self.alive || self.authors_asking || self.authors_waiting.is_empty() {
            return;
        }
        let take = self.authors_waiting.len().min(MOST_PICTURES);
        let wanted: Vec<(Pk, String)> = self.authors_waiting.drain(..take).collect();
        self.authors_asking = true;
        let (came, mut heard) = mpsc::unbounded_channel();
        let answer = self
            .backend
            .pictures(wanted, self.viewer, came, self.authors_stop.clone());
        let visit = self.visit;
        cx.spawn(async move |this, cx| {
            while let Some((pk, picture, fetched)) = heard.recv().await {
                let told = this.update(cx, |page, cx| {
                    page.picture_came(visit, pk, picture, fetched, cx);
                });
                if told.is_err() {
                    return;
                }
            }
            let _ = answer.await;
            this.update(cx, |page, cx| {
                if page.visit == visit {
                    page.authors_asking = false;
                    page.ask_for_pictures(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// An author's picture is on disk: it comes in when it was downloaded
    /// now, and is there at once when it was kept.
    fn picture_came(
        &mut self,
        visit: u64,
        pk: Pk,
        picture: PathBuf,
        fetched: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        let since = fetched.then(Instant::now);
        self.authors.insert(pk, (picture, since));
        cx.notify();
    }

    /// The address Instagram shows the post at.
    pub(crate) fn address(&self) -> Option<String> {
        crate::system::post_address(&self.code, self.is_reel())
    }

    pub(crate) fn copy_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(address) = self.address() else {
            return;
        };
        act!(cx, self.backend, AppAction::PostCopyLink);
        self.system.copy(&address, cx);
        let said = Look::now(cx).tr("reels-link-copied");
        self.say(said, window, cx);
    }

    /// Keeps the post's files in the system's downloads, as `snob post -d`
    /// does and Home's download: **only on a press**, one at a time, the
    /// post read by its code and its files fetched, none of them asked
    /// again when one fails. Nothing is sent in a pause.
    pub(crate) fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.keeping {
            return;
        }
        let look = Look::now(cx).clone();
        let paused = self
            .shell
            .upgrade()
            .and_then(|shell| shell.read(cx).band.paused_until());
        if paused.is_some() {
            return self.say_paused(paused, window, cx);
        }
        let Some(folder) = self.system.downloads() else {
            return self.say(look.tr("reels-no-downloads"), window, cx);
        };
        self.keeping = true;
        self.say(look.tr("home-post-saving"), window, cx);
        let saving = self
            .backend
            .keep_feed_post(self.code.clone(), folder, self.viewer);
        cx.spawn_in(window, async move |this, cx| {
            let saved = saving
                .await
                .unwrap_or_else(|_| Err(FeedUnread::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                page.keeping = false;
                if !page.alive {
                    return;
                }
                let look = Look::now(cx).clone();
                match saved {
                    Ok(kept) => page.say(kept_words(&kept, &look), window, cx),
                    Err(FeedUnread::Paused(until)) => page.say_paused(until, window, cx),
                    Err(FeedUnread::NoSession) => {
                        page.say(look.tr("profile-no-session"), window, cx);
                    }
                    Err(_) => page.say(look.tr("stories-save-failed"), window, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Hands the person's own browser the post's address on Instagram,
    /// **where Instagram counts the visit**: the button's tooltip says so.
    pub(crate) fn open_in_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(address) = self.address() else {
            return;
        };
        act!(cx, self.backend, AppAction::PostOpenInBrowser);
        self.system.open_url(&address, cx);
        self.pause(window, cx);
        let said = Look::now(cx).tr("profile-opened-browser");
        self.say(said, window, cx);
    }

    /// "Photo, 2 of 3", for a screen reader, as each item of a carousel is
    /// shown; none for a post of one.
    pub(crate) fn item_words(&self, cx: &App) -> Option<String> {
        let item = self.state.item()?;
        let count = self.state.count();
        let look = Look::now(cx);
        let what = look.tr(if item.video {
            "post-video"
        } else {
            "post-photo"
        });
        Some(if count > 1 {
            look.tr_with(
                "post-item-of",
                &[
                    ("what", &what),
                    ("n", &(self.state.at + 1).to_string()),
                    ("m", &count.to_string()),
                ],
            )
        } else {
            what
        })
    }

    /// The media's size changed: a video is decoded for it from now.
    pub(crate) fn column_measured(&mut self, column: (u32, u32)) {
        if !self.alive || self.column == column || column.0 < 2 || column.1 < 2 {
            return;
        }
        self.column = column;
        if let Some(player) = &self.player {
            player.resize(column);
        }
    }

    /// Pauses what plays.
    fn pause(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.state.pause() {
            self.sync_player();
            cx.notify();
        }
    }

    fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.state.set_looked_at(active) {
            self.sync_player();
            cx.notify();
        }
    }

    fn set_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.state.set_visible(visible) {
            self.sync_player();
            cx.notify();
        }
    }

    /// Lets go of everything: the player, the picture, what is in flight
    /// (the backend stops it) and every scratch file.
    fn leave(&mut self, window: &mut Window) {
        self.alive = false;
        self.state.pause();
        if let Some(player) = self.player.take() {
            player.close(Ended::Left);
            player.shutdown();
        }
        if let Some((_, image)) = self.image.take() {
            window.drop_image(image).ok();
        }
        self.let_go(window);
        self.authors_stop.cancel();
        self.authors.clear();
        self.authors_waiting.clear();
        self.backend.posts().close();
    }
}

impl Drop for PostPage {
    fn drop(&mut self) {
        self.alive = false;
        if let Some(player) = self.player.take() {
            player.shutdown();
        }
    }
}

/// How far an ease of `lasts` begun at `since` is now, on its curve.
fn through(since: Instant, lasts: Duration) -> f32 {
    motion::STANDARD.at(motion::progress(since.elapsed(), lasts))
}

/// What a push-back is said as.
pub(crate) fn paused_words(until: Option<snob_core::Epoch>, look: &Look) -> String {
    match until {
        Some(at) => look.tr_with("reels-paused-until", &[("time", &clock(at))]),
        None => look.tr("reels-paused"),
    }
}

/// The picture in `file` as the window draws it, its longest side
/// `at_most`; none of a file that is no picture.
fn decoded(file: &std::path::Path, at_most: u32) -> Option<Arc<RenderImage>> {
    let picture = image::load_from_memory(&std::fs::read(file).ok()?).ok()?;
    let picture = if picture.width().max(picture.height()) > at_most {
        picture.thumbnail(at_most, at_most)
    } else {
        picture
    };
    let mut rgba = picture.into_rgba8();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    render_image(rgba.width(), rgba.height(), rgba.into_raw())
}

/// Where the viewer draws `page` in `window`: the stage under the band, and
/// the card's parts in it.
pub(crate) fn placed(page: &PostPage, window: &mut Window, look: &Look) -> (Rect, Layout) {
    let stage = stage(window);
    let shape = page.shape_now(window);
    let layout = post::layout(stage.w, stage.h, look.settings.text_scale(), shape);
    (stage, layout)
}

/// The media's size in whole even physical pixels, which a video is
/// decoded for.
pub(crate) fn column_of(layout: &Layout, window: &Window) -> (u32, u32) {
    let scale = window.scale_factor();
    let even = |v: f32| ((v * scale).round().max(2.0) as u32) & !1;
    (even(layout.media.w), even(layout.media.h))
}

/// The tile at `at` of `tab` as the page shows it: the tab read, or what
/// the cache kept of it while it is read again.
fn tile_at(page: &ProfilePage, tab: Tab, at: usize) -> Option<Tile> {
    let tiles = match page.tabs.get(&tab) {
        Some(TabRead::Read(tiles)) => tiles,
        _ => page.kept_tabs.get(&tab)?,
    };
    tiles.tiles.get(at).cloned()
}

impl Shell {
    /// Label passed to the frame meter while a post's video plays.
    pub(crate) fn post_frame_label(&self, cx: &App) -> Option<&'static str> {
        self.post
            .as_ref()
            .filter(|page| {
                let state = &page.read(cx).state;
                state.is_video() && !state.player_paused()
            })
            .map(|_| "video")
    }

    /// Opens the post at `at` of the profile shown's `tab`: two requests as
    /// the account the page was opened as. Its tile's focus is where focus
    /// goes back.
    pub(crate) fn open_the_post(
        &mut self,
        tab: Tab,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.profile_page() else {
            return;
        };
        let opening = {
            let page = page.read(cx);
            let Some(tile) = tile_at(page, tab, at) else {
                return;
            };
            let look = Look::now(cx);
            Opening {
                back_to: page.tile_button(tab, &tile.code, cx),
                tile,
                tab,
                who: page.who.clone(),
                viewer: page.viewer,
                picture: page
                    .profile
                    .as_ref()
                    .and_then(|profile| profile.picture.clone()),
                muted: self.reels_muted,
                reduce_motion: look.settings.reduce_motion,
                visible: self.window_visible,
                looked_at: window.is_window_active(),
                visit: self.post_visit + 1,
                from_home: false,
            }
        };
        self.open_post_with(opening, window, cx);
    }

    /// Opens the viewer `opening` says: two requests as its viewer.
    pub(crate) fn open_post_with(
        &mut self,
        opening: Opening,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = opening.tab;
        act!(cx, self.backend, AppAction::OpenPost, ?tab);
        self.leave_post(window, cx);
        self.post_visit += 1;
        let backend = self.backend.clone();
        let system = Rc::clone(&self.system);
        let shell = cx.entity().downgrade();
        let page = cx.new(|cx| PostPage::new(opening, backend, system, shell, cx));
        self._post_obs = Some(cx.observe(&page, |_, _, cx| cx.notify()));
        let focus = page.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.backend.record(Recorded::Screen {
            screen: snob_core::telemetry::Screen::Post,
        });
        self.post = Some(page.clone());
        page.update(cx, |page, cx| page.open(window, cx));
        cx.notify();
    }

    /// Closes the viewer, focus back on the tile that opened it: **it is gone
    /// at once**, with everything it held.
    pub(crate) fn close_the_post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.post.take() else {
            return;
        };
        self._post_obs = None;
        act!(cx, self.backend, AppAction::PostClose);
        let back_to = page.update(cx, |page, _| {
            page.leave(window);
            page.back_to.take()
        });
        if let Some(back) = back_to {
            window.focus(&back, cx);
        }
        cx.notify();
    }

    /// Opens the profile of `who`, an author of the post or of one of its
    /// comments, the viewer closed first as its way out closes it: the
    /// band's way back returns to the profile it was opened over.
    pub(crate) fn open_from_the_post(
        &mut self,
        who: Named,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.post.is_none() {
            return;
        }
        self.close_the_post(window, cx);
        self.open_profile(who, window, cx);
    }

    /// Lets go of the viewer with nothing said and no focus moved: the
    /// account changed, the session ended, or the screen under it did.
    pub(crate) fn leave_post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._post_obs = None;
        if let Some(page) = self.post.take() {
            page.update(cx, |page, _| page.leave(window));
            cx.notify();
        }
    }

    /// Pauses a post's video (the window lost, hidden or locked, sleep,
    /// rest, the session ending). Only a window hidden and shown again
    /// plays it again (`state::away`).
    pub(crate) fn pause_post(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &self.post {
            page.update(cx, |page, cx| page.pause(window, cx));
        }
    }

    pub(crate) fn post_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if let Some(page) = &self.post {
            page.update(cx, |page, cx| page.set_window_active(active, cx));
        }
    }

    pub(crate) fn post_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if let Some(page) = &self.post {
            page.update(cx, |page, cx| page.set_window_visible(visible, cx));
        }
    }

    pub(crate) fn post_reduce_motion_changed(&mut self, reduce: bool, cx: &mut App) {
        if let Some(page) = &self.post {
            page.update(cx, |page, _| page.state.reduce_motion = reduce);
        }
    }

    /// Closes the list of the post's people when it is open, and the viewer
    /// otherwise: whether there was one.
    pub(crate) fn dismiss_the_post(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.post.clone() else {
            return false;
        };
        if !page.update(cx, |page, cx| page.escape(window, cx)) {
            self.close_the_post(window, cx);
        }
        true
    }

    /// The people of the open post and the authors of its comments whose
    /// small picture came.
    #[cfg(feature = "testing")]
    pub fn post_pictured(&self, cx: &App) -> Vec<Pk> {
        let mut pictured: Vec<Pk> = self
            .post
            .as_ref()
            .map(|page| page.read(cx).authors.keys().copied().collect())
            .unwrap_or_default();
        pictured.sort_unstable();
        pictured
    }

    /// The post open, by its tab and its code.
    #[cfg(feature = "testing")]
    pub fn post_open(&self, cx: &App) -> Option<(Tab, String)> {
        self.post.as_ref().map(|page| {
            let page = page.read(cx);
            (page.tab, page.code.clone())
        })
    }
}
