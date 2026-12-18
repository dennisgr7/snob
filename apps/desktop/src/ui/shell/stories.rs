//! The story viewer's life on [`StoriesPage`]: reading the card shown (one
//! request, and those its answer brings beside it), fetching what it shows
//! of the item it is at, playing a video through the [`Player`] Reels plays
//! with, a photo's five seconds, going on by itself or staying, pausing on
//! every cause Reels pauses on, keeping copies, and letting go of
//! everything as it closes.
//!
//! **Nothing here replies to a story, and nothing marks one seen but the
//! backend told it is on screen** (`tell_looked`): once a showing, after
//! its first frame, with the window shown and active, in a viewer opened
//! from Home's tray, and sent only with Incognito off. A like goes only on
//! the person's press, and only in such a viewer
//! ([`StoriesPage::toggle_like`]), and nothing is read or fetched ahead of
//! the person: a card is read when it is the one
//! shown, an item fetched when it is the one shown. The recorder is told
//! what the person did (`AppAction::Stories*`), **never which account,
//! highlight or story**.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{
    App, Bounds, Context, FocusHandle, Pixels, RenderImage, SharedString, WeakEntity, Window,
};
use snob_core::Pk;
use snob_core::telemetry::{AppAction, Event as Recorded};
use snob_engine::actions::writes::like::HeartState;
use snob_engine::api::CancelToken;

use super::Shell;
use super::pages::whole_way;
use crate::backend::Backend;
use crate::backend::feed::FeedUnread;
use crate::backend::stories::{Open, Opened, Saved, SavedAll, Shown, StoriesError, StoryId, Whole};
use crate::player::{Config, Ended, Player, PlayerEvent, fit_column, render_image};
use crate::state::flow::Named;
use crate::state::profile::{self, Rect, Run, Way};
use crate::state::reels::{Step, WheelDelta};
use crate::state::status::Status;
use crate::state::stories::{self, Card, KeyAction, Media, Moved, Phase, StoriesState};
use crate::system::System;
use crate::theme::motion;
use crate::theme::tokens::frame;
use crate::ui::frame::clock;
use crate::ui::input::act;
use crate::ui::look::Look;

/// The longest side a photo is drawn from, in pixels: what a story is
/// posted at, so nothing of it is lost and a larger file costs no more.
/// Less on a display that is not that tall ([`photo_at_most`]).
const PHOTO_AT_MOST: u32 = 1920;
/// The least that is: a display that says nothing sensible of itself.
const PHOTO_AT_LEAST: u32 = 720;

/// What a card beside the one shown is blurred from: its cover cut to the
/// card's shape and reduced to this, then blurred by `BLUR` of its pixels.
/// Small because it is drawn dimmed and many times its size, where only
/// its colors are left to see.
const BLURRED: (u32, u32) = (54, 96);
const BLUR: usize = 5;

/// How long a notice stays before it leaves.
const NOTICE_STAYS: Duration = Duration::from_millis(2800);

/// How long a press on the card is before it holds it: shorter, it is a
/// click, which pauses or plays.
const HOLDS_AFTER: Duration = Duration::from_millis(220);

/// The most troubles of the player recorded in one visit, as Reels'.
const TROUBLES_A_VISIT: u16 = 64;

/// What the viewer last said, over the card's foot.
pub(crate) struct Notice {
    pub text: SharedString,
    pub since: Instant,
    /// Since when it leaves.
    pub leaving: Option<Instant>,
    /// Whether it offers to stop what it tells of.
    pub stops: bool,
}

/// The picture of the item before the one shown, held until the next one
/// is there to draw, and what the card left keeps while the carousel
/// slides.
pub(crate) struct Before {
    pub card: usize,
    pub image: Arc<RenderImage>,
}

/// What the viewer leaves behind as it closes, for its way back
/// (`StoriesLeaving`).
pub(crate) struct Left {
    pub image: Option<Arc<RenderImage>>,
    pub origin: Rc<Cell<Bounds<Pixels>>>,
    pub way: Way,
    pub run: Run,
    pub since: Instant,
}

/// The story viewer open over a profile.
pub(crate) struct StoriesPage {
    pub state: StoriesState,
    pub who: Named,
    /// The account's small picture, for the viewer's corner and its cards.
    pub picture: Option<PathBuf>,
    /// Each highlight's cover on disk, by its id.
    pub covers: HashMap<String, PathBuf>,
    /// Each cover blurred, for a card beside the one shown.
    pub blurs: HashMap<String, Arc<RenderImage>>,
    pub focus: FocusHandle,
    pub close_button: FocusHandle,
    pub menu_button: FocusHandle,
    pub menu_drawn: Rc<Cell<Bounds<Pixels>>>,
    pub menu_focus: FocusHandle,
    pub menu_since: Option<Instant>,
    /// The picture of the item shown, and since when it is: it crosses in
    /// over the one before.
    pub image: Option<(StoryId, Arc<RenderImage>)>,
    pub image_since: Option<Instant>,
    pub before: Option<Before>,
    /// The step last taken between cards and when: the carousel slides.
    pub stepped: Option<(Step, Instant)>,
    /// How it came from the page, and since when.
    pub way: Way,
    pub run: Run,
    pub since: Instant,
    pub origin: Rc<Cell<Bounds<Pixels>>>,
    /// The pause or the play last asked for and when: its drawing pops over
    /// the card and fades.
    pub pulse: Option<(bool, Instant)>,
    /// Whether the card is held, and since when: what is over it fades.
    pub held: (bool, Instant),
    /// How full the segment was as the video played again, and since when:
    /// it runs back.
    pub rewound: Option<(f32, Instant)>,
    pub notice: Option<Notice>,
    /// Last fitted card size in whole even physical pixels.
    pub column: (u32, u32),
    /// What had focus when it opened, where it goes back.
    pub back_to: Option<FocusHandle>,
    /// The highlight `origin` and `back_to` are of, when it opened on one.
    back_on: Option<String>,
    on: Open,
    tray: Vec<String>,
    viewer: Pk,
    opened: bool,
    player: Option<Player>,
    visit: u64,
    prepare_gen: u64,
    timer_gen: u64,
    notice_gen: u64,
    saving_all: Option<CancelToken>,
    /// Whether the card is pressed, and which press it is.
    pressed: bool,
    press_gen: u64,
    backend: Arc<dyn Backend>,
    system: Rc<dyn System>,
    shell: WeakEntity<Shell>,
    alive: bool,
    troubles: u16,
    /// Whether a story may be liked here: opened from Home's tray, whose
    /// gallery served it to snob's home tab.
    likes: bool,
    /// Each story's heart pressed in this visit.
    hearts: HashMap<StoryId, HeartState>,
    /// Whether Incognito is on, once read: what the viewer's mask says.
    pub(crate) incognito: Option<bool>,
    /// The stories of this visit marked seen.
    marked: std::collections::HashSet<StoryId>,
}

/// What a viewer is opened with.
pub(crate) struct Opening {
    pub who: Named,
    pub viewer: Pk,
    pub picture: Option<PathBuf>,
    pub on: Open,
    /// Every highlight of the account's page, in its order: its id, its
    /// title and its cover.
    pub tray: Vec<(String, String, Option<PathBuf>)>,
    pub origin: Rc<Cell<Bounds<Pixels>>>,
    pub way: Way,
    pub back_to: Option<FocusHandle>,
    pub muted: bool,
    pub advance: bool,
    pub reduce_motion: bool,
    pub visible: bool,
    pub looked_at: bool,
    pub visit: u64,
    pub column: (u32, u32),
    /// Whether its stories may be liked: opened from Home's tray.
    pub likes: bool,
}

impl StoriesPage {
    fn new(
        opening: Opening,
        backend: Arc<dyn Backend>,
        system: Rc<dyn System>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (cards, at) = match &opening.on {
            Open::Stories => (vec![Card::unread(opening.who.pk.to_string(), "")], 0),
            Open::Highlight(id) => (
                opening
                    .tray
                    .iter()
                    .map(|(id, title, _)| Card::unread(id.clone(), title.clone()))
                    .collect(),
                opening
                    .tray
                    .iter()
                    .position(|(each, _, _)| each == id)
                    .unwrap_or(0),
            ),
        };
        let mut state = StoriesState::new(
            cards,
            at,
            opening.muted,
            opening.advance,
            opening.reduce_motion,
        );
        state.visible = opening.visible;
        state.looked_at = opening.looked_at;
        if !opening.visible || !opening.looked_at {
            state.pause();
        }
        let now = Instant::now();
        Self {
            state,
            who: opening.who,
            picture: opening.picture,
            covers: opening
                .tray
                .iter()
                .filter_map(|(id, _, cover)| Some((id.clone(), cover.clone()?)))
                .collect(),
            blurs: HashMap::new(),
            focus: cx.focus_handle(),
            close_button: cx.focus_handle(),
            menu_button: cx.focus_handle(),
            menu_drawn: Rc::new(Cell::new(Bounds::default())),
            menu_focus: cx.focus_handle(),
            menu_since: None,
            image: None,
            image_since: None,
            before: None,
            stepped: None,
            way: opening.way,
            run: Run::OPENING,
            since: now,
            origin: opening.origin,
            pulse: None,
            held: (false, now.checked_sub(motion::FADE).unwrap_or(now)),
            rewound: None,
            notice: None,
            column: opening.column,
            back_to: opening.back_to,
            back_on: match &opening.on {
                Open::Highlight(id) => Some(id.clone()),
                Open::Stories => None,
            },
            on: opening.on,
            likes: opening.likes,
            hearts: HashMap::new(),
            incognito: None,
            marked: std::collections::HashSet::new(),
            tray: opening.tray.into_iter().map(|(id, _, _)| id).collect(),
            viewer: opening.viewer,
            opened: false,
            player: None,
            visit: opening.visit,
            prepare_gen: 0,
            timer_gen: 0,
            notice_gen: 0,
            saving_all: None,
            pressed: false,
            press_gen: 0,
            backend,
            system,
            shell,
            alive: true,
            troubles: 0,
        }
    }

    /// Where it is along its way from the page (0) to its place (1), and
    /// whether it has arrived.
    pub(crate) fn along(&self, look: &Look) -> (f32, bool) {
        let (elapsed, whole) = (self.since.elapsed(), whole_way(true, look));
        (
            self.run.at(elapsed, whole, motion::STANDARD),
            self.run.arrived(elapsed, whole),
        )
    }

    /// When it arrives, or arrived.
    pub(crate) fn arrives(&self, look: &Look) -> Instant {
        self.since + self.run.lasts(whole_way(true, look))
    }

    /// The moment a photo's time is counted by: the executor's, which a
    /// test moves.
    fn now(cx: &App) -> Instant {
        cx.background_executor().now()
    }

    fn announce(&self, said: String, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| shell.announce(said, cx))
            .ok();
    }

    /// Says `text` over the card's foot, and to a screen reader: it rises,
    /// stays and leaves, unless it `stops` something, which it stays for.
    fn say(&mut self, text: String, stops: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = Some(Notice {
            text: text.clone().into(),
            since: Instant::now(),
            leaving: None,
            stops,
        });
        self.notice_gen += 1;
        let asked = self.notice_gen;
        self.announce(text, cx);
        if !stops {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(NOTICE_STAYS).await;
                let leaves = this.update(cx, |page, cx| {
                    let ours = page.notice_gen == asked;
                    if ours && let Some(notice) = &mut page.notice {
                        notice.leaving = Some(Instant::now());
                        cx.notify();
                    }
                    ours
                });
                if !matches!(leaves, Ok(true)) {
                    return;
                }
                cx.background_executor().timer(motion::EXIT).await;
                this.update(cx, |page, cx| {
                    if page.notice_gen == asked {
                        page.notice = None;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
        }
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
        self.say(text, false, window, cx);
    }

    /// Starts the visit: the read of the card it was opened on.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blur_the_covers(window, cx);
        self.read_if_due(window, cx);
    }

    /// Blurs each highlight's cover, off the window's thread, for the cards
    /// beside the one shown.
    fn blur_the_covers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let visit = self.visit;
        for (id, cover) in self.covers.clone() {
            let blurring = cx
                .background_executor()
                .spawn(async move { blurred(&cover) });
            cx.spawn_in(window, async move |this, cx| {
                let Some(image) = blurring.await else {
                    return;
                };
                this.update_in(cx, |page, window, cx| {
                    if page.alive && page.visit == visit {
                        page.blurs.insert(id, image);
                        cx.notify();
                    } else {
                        window.drop_image(image).ok();
                    }
                })
                .ok();
            })
            .detach();
        }
    }

    /// Reads the card shown when nothing was read of it: **one request**,
    /// the first of a visit opening it and each one after reading on.
    fn read_if_due(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(id) = self.state.wants_read() else {
            self.show_the_item(window, cx);
            return;
        };
        self.state.reading(&id);
        let stories = self.backend.stories();
        let first = !self.opened;
        let reading = if self.opened {
            stories.more(id.clone())
        } else {
            stories.open(
                self.who.clone(),
                self.viewer,
                self.on.clone(),
                self.tray.clone(),
            )
        };
        let visit = self.visit;
        cx.spawn_in(window, async move |this, cx| {
            let result = reading
                .await
                .unwrap_or_else(|_| Err(StoriesError::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                page.on_read(visit, first, &id, result, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn on_read(
        &mut self,
        visit: u64,
        first: bool,
        id: &str,
        result: Result<Opened, StoriesError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        // A visit that did not open is opened again, not read on.
        self.opened |= first && result.is_ok();
        self.state.on_read(id, result);
        match self.state.phase.clone() {
            Phase::PausedUntil(Some(until)) => {
                self.shell
                    .update(cx, |shell, cx| shell.say(Status::Paused { until }, cx))
                    .ok();
            }
            // Read as an account no longer in use: who is signed in is read
            // again.
            Phase::NoSession => {
                self.shell
                    .update(cx, |shell, cx| shell.look_again(window, cx))
                    .ok();
            }
            Phase::Failed => {
                let said = Look::now(cx).tr("stories-failed");
                self.announce(said, cx);
            }
            Phase::Empty => {
                let said = Look::now(cx).tr("stories-empty");
                self.announce(said, cx);
            }
            _ => {}
        }
        // The card shown may be another by now, and unread.
        self.read_if_due(window, cx);
        cx.notify();
    }

    /// Fetches what the item shown is drawn from.
    fn show_the_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.state.phase != Phase::Showing || self.state.media != Media::Loading {
            return;
        }
        let Some(id) = self.state.item_id() else {
            return;
        };
        self.prepare_gen += 1;
        let (visit, asked) = (self.visit, self.prepare_gen);
        let preparing = self.backend.stories().prepare(id);
        let at_most = photo_at_most(window, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = preparing
                .await
                .unwrap_or_else(|_| Err(StoriesError::Failed(String::new())));
            // A photo is decoded before it is said ready: its time starts
            // with it drawn.
            let file = match &result {
                Ok(Shown::Photo(file)) => Some(file.clone()),
                Ok(Shown::Cover { file, .. }) => file.clone(),
                _ => None,
            };
            let image = match file {
                Some(file) => {
                    cx.background_executor()
                        .spawn(async move { decoded(&file, at_most) })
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
        if let Some(said) = self.item_announcement(cx) {
            self.announce(said, cx);
        }
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn on_prepared(
        &mut self,
        visit: u64,
        asked: u64,
        id: StoryId,
        result: Result<Shown, StoriesError>,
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
            Err(StoriesError::Paused(until)) => Some(*until),
            _ => None,
        };
        let video = matches!(result, Ok(Shown::Video { .. }));
        self.state.on_prepared(id, result);
        if let Some(image) = image {
            self.put_the_image(id, image, window);
        }
        if video {
            self.ensure_player(window, cx);
            if let Some(player) = &self.player {
                player.set_loops(!self.state.advance);
                player.set_muted(self.state.muted);
                player.play(id.get(), None);
            }
        }
        if let Some(until) = paused {
            self.say_paused(until, window, cx);
        } else if self.state.media == Media::Failed {
            let said = Look::now(cx).tr("stories-item-failed");
            self.announce(said, cx);
        }
        self.arm(window, cx);
        cx.notify();
    }

    /// `image` is the picture of the item shown from now.
    fn put_the_image(&mut self, id: StoryId, image: Arc<RenderImage>, window: &mut Window) {
        if let Some((_, old)) = self.image.replace((id, image)) {
            window.drop_image(old).ok();
        }
        self.image_since = Some(Instant::now());
    }

    /// The item shown changed: its picture is held as the one before until
    /// the next is drawn, in the card it was of.
    fn turn_the_image(&mut self, card: usize, window: &mut Window) {
        let held = self.image.take().map(|(_, image)| Before { card, image });
        self.image_since = None;
        self.rewound = None;
        if let Some(held) = held
            && let Some(old) = self.before.replace(held)
        {
            window.drop_image(old.image).ok();
        }
    }

    /// Starts or stops the item's time as the state says, tells the player
    /// the same, and sets the end of a photo's time.
    fn arm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tell_looked(cx);
        let now = Self::now(cx);
        self.state.sync(now);
        if let Some(player) = &self.player {
            player.set_paused(self.state.player_paused());
        }
        self.timer_gen += 1;
        let Some(left) = self.state.photo_left(now) else {
            return;
        };
        let (visit, asked) = (self.visit, self.timer_gen);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(left).await;
            this.update_in(cx, |page, window, cx| {
                if page.alive && page.visit == visit && page.timer_gen == asked {
                    page.ended(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Reads whether Incognito is on, for the mask.
    fn read_incognito(&mut self, cx: &mut Context<Self>) {
        let reading = self.backend.incognito();
        cx.spawn(async move |this, cx| {
            if let Ok(on) = reading.await {
                this.update(cx, |page, cx| page.incognito_changed(on, cx))
                    .ok();
            }
        })
        .detach();
    }

    /// Incognito was turned on or off in the settings.
    pub(crate) fn incognito_changed(&mut self, on: bool, cx: &mut Context<Self>) {
        self.incognito = Some(on);
        cx.notify();
    }

    /// What the mask says: whether what is shown here is said, and the
    /// words of it. `None` until Incognito is read.
    pub(crate) fn mask(&self) -> Option<(bool, &'static str)> {
        Some(match self.incognito? {
            true => (false, "stories-incognito-on"),
            false if self.likes => (true, "stories-incognito-off"),
            false => (false, "stories-incognito-not-here"),
        })
    }

    /// Opens the settings where Incognito is turned on or off.
    pub(crate) fn open_incognito(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Once this page is let go of: the settings, opening, pause it.
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.show_settings(Some(crate::state::settings::Section::App), window, cx);
                })
                .ok();
        });
    }

    /// Tells the backend the item shown is on screen for the person, once a
    /// showing, for a story of Home's tray alone (`likes`): with Incognito
    /// off, it is marked seen there.
    fn tell_looked(&mut self, cx: &mut Context<Self>) {
        if !self.alive || !self.likes {
            return;
        }
        let Some((id, played)) = self.state.to_say() else {
            return;
        };
        let sending = self.backend.stories().looked_at(id, played);
        let visit = self.visit;
        cx.spawn(async move |this, cx| {
            if sending.await != Ok(true) {
                return;
            }
            this.update(cx, |page, cx| {
                if page.alive && page.visit == visit {
                    page.marked_seen(id, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// `id` was marked seen: once every story of its account is, its ring
    /// in Home loses its color here, as Instagram's would.
    fn marked_seen(&mut self, id: StoryId, cx: &mut Context<Self>) {
        self.marked.insert(id);
        let Some(card) = self
            .state
            .cards
            .iter()
            .find(|card| card.items.iter().any(|item| item.id == id))
        else {
            return;
        };
        if card.id.starts_with("highlight:")
            || !card.items.iter().all(|item| self.marked.contains(&item.id))
        {
            return;
        }
        let Ok(owner) = card.id.parse::<u64>() else {
            return;
        };
        self.shell
            .update(cx, |shell, cx| {
                shell
                    .home
                    .update(cx, |home, cx| home.seen_here(Pk::new(owner), cx));
            })
            .ok();
    }

    /// The item shown played to its end: the viewer goes on, when it does.
    fn ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.advance && self.state.is_running() {
            self.step_story(Step::Next, true, window, cx);
        }
    }

    /// Starts the player once a video is to play: a visit of photos starts
    /// no thread and opens no sound.
    fn ensure_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.player.is_some() {
            return;
        }
        let visit = self.visit;
        let config = Config {
            column: self.column,
            muted: self.state.muted,
            loops: !self.state.advance,
            ..Config::default()
        };
        let (player, mut events) =
            Player::start(config, self.backend.stories().opener(), self.system.audio());
        self.player = Some(player);
        let backend = self.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut gone = false;
            while let Some(event) = events.recv().await {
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
                let id = StoryId(shown.reel);
                if self.state.item_id() != Some(id) {
                    window.drop_image(shown.image).ok();
                    return true;
                }
                let first = !self.state.is_ready();
                let now = Self::now(cx);
                let before = self.state.progress(now);
                let time = Duration::from_secs_f64(shown.time.max(0.0));
                if self.state.on_frame(id, time, now) {
                    self.rewound = Some((before, Instant::now()));
                }
                if first {
                    self.tell_looked(cx);
                }
                // A video that starts while the viewer waits holds its
                // first frame.
                if self.state.player_paused()
                    && let Some(player) = &self.player
                {
                    player.set_paused(true);
                }
                let previous = self.image.replace((id, shown.image)).map(|(_, old)| old);
                if first {
                    self.image_since = Some(Instant::now());
                }
                crate::ui::frames::present(window, previous, cx);
            }
            PlayerEvent::Ended { reel } => {
                if self.state.item_id() == Some(StoryId(reel)) {
                    self.ended(window, cx);
                }
            }
            PlayerEvent::Failed { reel, message } => {
                if self.state.item_id() != Some(StoryId(reel)) {
                    tracing::debug!(reel, %message, "a story left behind was not played");
                    return true;
                }
                tracing::warn!(reel, %message, "a story's video failed");
                self.state.on_player_failed(StoryId(reel));
                let said = Look::now(cx).tr("stories-item-failed");
                self.announce(said, cx);
                cx.notify();
            }
            PlayerEvent::Peek { image, .. } => {
                window.drop_image(image).ok();
            }
            PlayerEvent::State { .. }
            | PlayerEvent::Released { .. }
            | PlayerEvent::AudioReopened { .. }
            | PlayerEvent::AudioFailed
            | PlayerEvent::Silent
            | PlayerEvent::Played(_) => {}
        }
        true
    }

    /// What became of a step, done: the play closed, the picture turned,
    /// the next item or card shown, or the viewer closed.
    fn moved(
        &mut self,
        moved: Moved,
        from: usize,
        dir: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if moved == Moved::Nowhere {
            return;
        }
        if let Some(player) = &self.player {
            player.close(match dir {
                Step::Next => Ended::Next,
                Step::Previous => Ended::Previous,
            });
            // What comes may be a photo, or a video still to be fetched:
            // the one left is never heard over it.
            player.stop();
        }
        match moved {
            Moved::Close => {
                let shell = self.shell.clone();
                cx.spawn_in(window, async move |_, cx| {
                    shell
                        .update_in(cx, |shell, window, cx| shell.close_the_stories(window, cx))
                        .ok();
                })
                .detach();
                return;
            }
            Moved::Card(dir) => {
                self.close_the_menu_quietly();
                self.stepped = Some((dir, Instant::now()));
            }
            _ => {}
        }
        self.turn_the_image(from, window);
        self.read_if_due(window, cx);
        self.arm(window, cx);
        cx.notify();
    }

    /// One item on or back; `by_itself` when its time ended.
    pub(crate) fn step_story(
        &mut self,
        dir: Step,
        by_itself: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive {
            return;
        }
        let from = self.state.at;
        let moved = self.state.step_story(dir);
        if !by_itself && moved != Moved::Nowhere {
            act!(cx, self.backend, AppAction::StoriesStep, ?dir);
        }
        self.moved(moved, from, dir, window, cx);
    }

    /// One card on or back.
    pub(crate) fn step_card(&mut self, dir: Step, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let from = self.state.at;
        let moved = self.state.step_card(dir);
        if moved != Moved::Nowhere {
            act!(cx, self.backend, AppAction::StoriesStepCard, ?dir);
        }
        self.moved(moved, from, dir, window, cx);
    }

    /// To the card `to`, by a press on it.
    pub(crate) fn go_to_card(&mut self, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let from = self.state.at;
        let moved = self.state.go_to_card(to);
        if let Moved::Card(dir) = moved {
            act!(cx, self.backend, AppAction::StoriesStepCard, ?dir);
            self.moved(moved, from, dir, window, cx);
        }
    }

    pub(crate) fn toggle_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(paused) = self.state.toggle_pause() else {
            return;
        };
        act!(cx, self.backend, AppAction::StoriesTogglePause, paused);
        self.pulse = Some((paused, Instant::now()));
        self.arm(window, cx);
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
        if !self.alive {
            return;
        }
        let muted = self.state.toggle_mute();
        act!(cx, self.backend, AppAction::StoriesToggleMute, muted);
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

    /// Turns going on by itself on or off, and remembers it: off, a video
    /// plays again at its end and a photo stays.
    pub(crate) fn toggle_advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let advance = self.state.toggle_advance();
        act!(cx, self.backend, AppAction::StoriesToggleAdvance, advance);
        if let Some(player) = &self.player {
            player.set_loops(!advance);
        }
        self.backend.remember_stories_advance(advance);
        self.shell
            .update(cx, |shell, _| shell.stories_advance = advance)
            .ok();
        let said = Look::now(cx).tr(if advance {
            "stories-advance-on"
        } else {
            "stories-advance-off"
        });
        self.say(said, false, window, cx);
        self.arm(window, cx);
    }

    /// Whether it shows highlights, and not what the account has up now.
    pub(crate) fn is_highlights(&self) -> bool {
        matches!(self.on, Open::Highlight(_))
    }

    /// The card is pressed: held once the press has lasted.
    pub(crate) fn press(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.pressed {
            return;
        }
        self.pressed = true;
        self.press_gen += 1;
        let (visit, asked) = (self.visit, self.press_gen);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HOLDS_AFTER).await;
            this.update_in(cx, |page, window, cx| {
                if page.alive && page.visit == visit && page.pressed && page.press_gen == asked {
                    page.hold(true, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The press ended: what it held goes on, and one too short to hold
    /// anything, ended over the card (`click`), pauses or plays.
    pub(crate) fn release(&mut self, click: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.pressed {
            return;
        }
        self.pressed = false;
        if self.state.held {
            self.hold(false, window, cx);
        } else if click {
            self.toggle_pause(window, cx);
        }
    }

    /// Holds the card under the pointer, or lets it go.
    fn hold(&mut self, held: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.state.hold(held) {
            return;
        }
        self.held = (held, Instant::now());
        self.arm(window, cx);
        cx.notify();
    }

    pub(crate) fn wheel(&mut self, delta: WheelDelta, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let now = Self::now(cx);
        if let Some(dir) = self.state.wheel.on_scroll(delta, now) {
            crate::ui::input::acted_by(snob_core::telemetry::How::Wheel, cx);
            self.step_card(dir, window, cx);
        }
    }

    pub(crate) fn key(&mut self, action: KeyAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            KeyAction::NextStory => self.step_story(Step::Next, false, window, cx),
            KeyAction::PreviousStory => self.step_story(Step::Previous, false, window, cx),
            KeyAction::NextCard => self.step_card(Step::Next, window, cx),
            KeyAction::PreviousCard => self.step_card(Step::Previous, window, cx),
            KeyAction::TogglePause => self.toggle_pause(window, cx),
            KeyAction::ToggleMute => self.toggle_mute(window, cx),
            KeyAction::ToggleAdvance => self.toggle_advance(window, cx),
            KeyAction::OpenMenu => self.toggle_menu(window, cx),
            KeyAction::ToggleLike => self.toggle_like(window, cx),
        }
    }

    /// What the heart of the story shown shows: `None` where none is
    /// offered, a highlight's item, or a viewer not opened from Home's
    /// tray.
    pub(crate) fn heart(&self) -> Option<bool> {
        if !self.likes {
            return None;
        }
        let item = self.state.item()?;
        let said = item.liked?;
        Some(self.hearts.get(&item.id).map_or(said, HeartState::shows))
    }

    /// A press on the heart of the story shown: **one like in flight at a
    /// time**, a press meanwhile changing only what is wanted.
    pub(crate) fn toggle_like(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.heart().is_none() {
            return;
        }
        let Some(item) = self.state.item() else {
            return;
        };
        let (id, said) = (item.id, item.liked);
        let heart = self
            .hearts
            .entry(id)
            .or_insert_with(|| HeartState::new(said));
        let wanted = !heart.shows();
        let send = heart.press(wanted);
        cx.notify();
        if let Some(wanted) = send {
            self.send_like(id, wanted, window, cx);
        }
    }

    fn send_like(
        &mut self,
        id: StoryId,
        wanted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sending = self.backend.stories().like(id, wanted);
        cx.spawn_in(window, async move |this, cx| {
            let answer = sending
                .await
                .unwrap_or_else(|_| Err(FeedUnread::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                if !page.alive {
                    return;
                }
                let look = Look::now(cx).clone();
                let said = match &answer {
                    Ok(true) => look.tr("reels-liked"),
                    Ok(false) => look.tr("reels-unliked"),
                    Err(why @ (FeedUnread::Paused(_) | FeedUnread::Later(_))) => {
                        super::unread_words(why, &look)
                    }
                    Err(FeedUnread::NoSession) => look.tr("profile-no-session"),
                    Err(_) => look.tr("reels-like-failed"),
                };
                let heart = page.hearts.entry(id).or_default();
                let next = heart.answered(answer.as_ref().ok().copied().ok_or(()));
                cx.notify();
                page.shell
                    .update(cx, |shell, cx| shell.announce(said, cx))
                    .ok();
                if let Some(wanted) = next {
                    page.send_like(id, wanted, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks again for the card shown, or for the item shown, after it
    /// failed.
    pub(crate) fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        if self.state.retry() || self.state.retry_item() {
            act!(cx, self.backend, AppAction::StoriesRetry);
            self.read_if_due(window, cx);
            cx.notify();
        }
    }

    /// Opens or closes the options, the item waiting meanwhile.
    pub(crate) fn toggle_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        if self.state.menu_open {
            self.close_menu(window, cx);
            return;
        }
        if self.state.phase != Phase::Showing {
            return;
        }
        self.state.menu_open = true;
        self.state.no_downloads = false;
        self.menu_since = Some(Instant::now());
        window.focus(&self.menu_focus, cx);
        act!(cx, self.backend, AppAction::StoriesOpenMenu);
        self.backend.record(Recorded::Screen {
            screen: snob_core::telemetry::Screen::StoriesMenu,
        });
        self.arm(window, cx);
        cx.notify();
    }

    /// Closes the options, focus back on their button.
    pub(crate) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.state.menu_open {
            return false;
        }
        self.close_the_menu_quietly();
        window.focus(&self.menu_button, cx);
        act!(cx, self.backend, AppAction::StoriesCloseMenu);
        self.arm(window, cx);
        cx.notify();
        true
    }

    fn close_the_menu_quietly(&mut self) {
        self.state.menu_open = false;
        self.menu_since = None;
    }

    /// The address Instagram shows the item at: the story's own, or its
    /// highlight's.
    pub(crate) fn address(&self) -> Option<String> {
        let (card, item) = (self.state.card()?, self.state.item()?);
        match &self.on {
            Open::Stories => {
                crate::system::story_address(self.who.username.as_deref()?, &item.media)
            }
            Open::Highlight(_) => crate::system::highlight_address(&card.id),
        }
    }

    pub(crate) fn copy_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(address) = self.address() else {
            return;
        };
        act!(cx, self.backend, AppAction::StoriesCopyLink);
        self.system.copy(&address, cx);
        self.close_menu(window, cx);
        let said = Look::now(cx).tr("reels-link-copied");
        self.say(said, false, window, cx);
    }

    /// Hands the person's own browser the item's address on Instagram,
    /// **where Instagram counts the visit**: the row says so.
    pub(crate) fn open_in_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(address) = self.address() else {
            return;
        };
        act!(cx, self.backend, AppAction::StoriesOpenInBrowser);
        self.system.open_url(&address, cx);
        self.close_menu(window, cx);
        let said = Look::now(cx).tr("profile-opened-browser");
        self.say(said, false, window, cx);
    }

    /// Keeps a copy of `what` in the Downloads folder, or offers to choose
    /// one where the machine has none.
    pub(crate) fn save_to_downloads(
        &mut self,
        what: Option<Whole>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive {
            return;
        }
        let Some(folder) = self.system.downloads() else {
            self.state.no_downloads = true;
            let said = Look::now(cx).tr("reels-no-downloads");
            self.announce(said, cx);
            cx.notify();
            return;
        };
        self.close_menu(window, cx);
        self.save_into(what, folder, window, cx);
    }

    /// Asks where, and keeps a copy of `what` there.
    pub(crate) fn choose_save_folder(
        &mut self,
        what: Option<Whole>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive {
            return;
        }
        let choosing = self.system.choose_folder(cx);
        let visit = self.visit;
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(folder)) = choosing.await else {
                return;
            };
            this.update_in(cx, |page, window, cx| {
                if page.alive && page.visit == visit {
                    page.close_menu(window, cx);
                    page.save_into(what, folder, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Keeps the item shown (`None`), or everything `what` names, in
    /// `folder`.
    fn save_into(
        &mut self,
        what: Option<Whole>,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let visit = self.visit;
        let look = Look::now(cx).clone();
        let Some(what) = what else {
            let Some(id) = self.state.item_id() else {
                return;
            };
            if self.state.saving {
                return;
            }
            self.state.saving = true;
            act!(cx, self.backend, AppAction::StoriesSave);
            self.say(look.tr("stories-saving"), false, window, cx);
            let saving = self.backend.stories().save(id, folder);
            cx.spawn_in(window, async move |this, cx| {
                let result = saving
                    .await
                    .unwrap_or_else(|_| Err(StoriesError::Failed(String::new())));
                this.update_in(cx, |page, window, cx| {
                    page.on_saved(visit, result, window, cx)
                })
                .ok();
            })
            .detach();
            return;
        };
        if self.state.saving_all {
            return;
        }
        self.state.saving_all = true;
        let stop = CancelToken::default();
        self.saving_all = Some(stop.clone());
        let tray = what == Whole::Tray;
        act!(cx, self.backend, AppAction::StoriesSaveAll, tray);
        self.say(
            look.tr(if tray {
                "stories-saving-tray"
            } else {
                "stories-saving-all"
            }),
            true,
            window,
            cx,
        );
        let saving = self.backend.stories().save_all(what, folder, stop);
        cx.spawn_in(window, async move |this, cx| {
            let result = saving
                .await
                .unwrap_or_else(|_| Err(StoriesError::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                page.on_saved_all(visit, result, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn on_saved(
        &mut self,
        visit: u64,
        result: Result<Saved, StoriesError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        self.state.saving = false;
        let look = Look::now(cx).clone();
        match result {
            Ok(Saved::Saved { name }) => {
                self.say(
                    look.tr_with("stories-saved", &[("name", &name)]),
                    false,
                    window,
                    cx,
                );
            }
            Ok(Saved::AlreadySaved { .. }) => {
                self.say(look.tr("stories-already-saved"), false, window, cx);
            }
            Err(StoriesError::Paused(until)) => self.say_paused(until, window, cx),
            Err(_) => self.say(look.tr("stories-save-failed"), false, window, cx),
        }
    }

    fn on_saved_all(
        &mut self,
        visit: u64,
        result: Result<SavedAll, StoriesError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        self.state.saving_all = false;
        let stopped = self
            .saving_all
            .take()
            .is_some_and(|stop| stop.is_canceled());
        let look = Look::now(cx).clone();
        let count = |count: usize| count.to_string();
        match result {
            Ok(all) if all.failed > 0 => self.say(
                look.tr_with(
                    "stories-saved-some",
                    &[
                        ("saved", &count(all.saved + all.already)),
                        ("failed", &count(all.failed)),
                    ],
                ),
                false,
                window,
                cx,
            ),
            Ok(all) => self.say(
                look.tr_with(
                    "stories-saved-all",
                    &[("saved", &count(all.saved + all.already))],
                ),
                false,
                window,
                cx,
            ),
            Err(_) if stopped => self.say(look.tr("stories-saving-stopped"), false, window, cx),
            Err(StoriesError::Paused(until)) => self.say_paused(until, window, cx),
            Err(_) => self.say(look.tr("stories-save-failed"), false, window, cx),
        }
    }

    /// Stops the download of more than one item going.
    pub(crate) fn stop_saving(&mut self, cx: &mut Context<Self>) {
        if let Some(stop) = &self.saving_all {
            act!(cx, self.backend, AppAction::StoriesStopSaving);
            stop.cancel();
            cx.notify();
        }
    }

    /// "Story 2 of 5", for a screen reader, as each item is shown.
    pub(crate) fn item_announcement(&self, cx: &App) -> Option<String> {
        let card = self.state.card()?;
        card.item()?;
        let look = Look::now(cx);
        let (n, m) = ((card.at + 1).to_string(), card.items.len().to_string());
        Some(if card.title.is_empty() {
            look.tr_with("stories-story-of", &[("n", &n), ("m", &m)])
        } else {
            look.tr_with(
                "stories-highlight-story-of",
                &[("title", &card.title), ("n", &n), ("m", &m)],
            )
        })
    }

    /// The card's size changed: a video is decoded for it from now.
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
    fn pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.pause() {
            self.arm(window, cx);
            cx.notify();
        }
    }

    fn set_window_active(&mut self, active: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.set_looked_at(active) {
            self.arm(window, cx);
            cx.notify();
        }
    }

    fn set_window_visible(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.set_visible(visible) {
            self.arm(window, cx);
            cx.notify();
        }
    }

    /// Lets go of everything: the player, every picture, what is in flight
    /// and every scratch file. What it was showing is handed back for the
    /// way out.
    fn leave(&mut self, window: &mut Window) -> Left {
        self.alive = false;
        self.state.pause();
        if let Some(stop) = self.saving_all.take() {
            stop.cancel();
        }
        if let Some(player) = self.player.take() {
            player.close(Ended::Left);
            player.shutdown();
        }
        for (_, image) in self.blurs.drain() {
            window.drop_image(image).ok();
        }
        if let Some(before) = self.before.take() {
            window.drop_image(before.image).ok();
        }
        self.backend.stories().close();
        Left {
            image: self.image.take().map(|(_, image)| image),
            origin: self.origin.clone(),
            way: self.way,
            run: self.run,
            since: self.since,
        }
    }
}

impl Drop for StoriesPage {
    fn drop(&mut self) {
        self.alive = false;
        if let Some(player) = self.player.take() {
            player.shutdown();
        }
    }
}

/// The longest side a photo is drawn from in `window`: the height of its
/// display in the display's own pixels, which is the tallest its card
/// gets. A photo kept larger is a texture four times the size on a 1080p
/// display, drawn at half of it with nothing between its pixels.
fn photo_at_most(window: &Window, cx: &App) -> u32 {
    window.display(cx).map_or(PHOTO_AT_MOST, |display| {
        let tall = f32::from(display.bounds().size.height) * window.scale_factor();
        (tall.round() as u32).clamp(PHOTO_AT_LEAST, PHOTO_AT_MOST)
    })
}

/// The picture in `file` as the window draws it, its longest side
/// `at_most`; none of a file that is no picture.
fn decoded(file: &Path, at_most: u32) -> Option<Arc<RenderImage>> {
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

/// The cover in `file` cut to a card's shape, reduced and blurred.
fn blurred(file: &Path) -> Option<Arc<RenderImage>> {
    let picture = image::load_from_memory(&std::fs::read(file).ok()?).ok()?;
    let (wide, tall) = (picture.width(), picture.height());
    let cut_wide = wide.min(tall * 9 / 16).max(1);
    let cut_tall = tall.min(cut_wide * 16 / 9).max(1);
    let cut = picture.crop_imm(
        (wide - cut_wide) / 2,
        (tall - cut_tall) / 2,
        cut_wide,
        cut_tall,
    );
    let small = cut.resize_exact(BLURRED.0, BLURRED.1, image::imageops::FilterType::Triangle);
    let mut bgra = small.into_rgba8().into_raw();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    stories::blurred(BLURRED.0 as usize, BLURRED.1 as usize, &mut bgra, BLUR);
    render_image(BLURRED.0, BLURRED.1, bgra)
}

/// The viewer on its way back to the page once closed: what it showed,
/// shrinking to where the page draws what opened it, or fading where it
/// was, the veil lifting with it. **Nothing to act on and nothing a screen
/// reader is told**: focus is already back on the page.
pub(crate) struct StoriesLeaving {
    pub image: Option<Arc<RenderImage>>,
    pub origin: Rc<Cell<Bounds<Pixels>>>,
    pub way: Way,
    pub run: Run,
    pub since: Instant,
    /// Drawn at its end once: the next frame draws none of it.
    pub done: bool,
}

impl StoriesLeaving {
    /// Where it is along its way back, and whether it is there.
    pub(crate) fn along(&self, look: &Look) -> (f32, bool) {
        let (elapsed, whole) = (self.since.elapsed(), whole_way(false, look));
        (
            self.run.at(elapsed, whole, motion::STANDARD),
            self.run.arrived(elapsed, whole),
        )
    }
}

/// Where the page drew what opened the viewer, `origin`.
pub(crate) fn place_of(origin: &Rc<Cell<Bounds<Pixels>>>) -> Rect {
    let bounds = origin.get();
    Rect {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    }
}

/// The viewer's stage in `window`: everything under the band.
pub(crate) fn stage(window: &Window) -> Rect {
    let size = window.viewport_size();
    Rect {
        x: 0.0,
        y: frame::BAND,
        w: f32::from(size.width),
        h: (f32::from(size.height) - frame::BAND).max(0.0),
    }
}

/// Where the card shown is drawn in `window`, and the carousel it is of.
pub(crate) fn card_place(window: &Window) -> (Rect, stories::Carousel) {
    let stage = stage(window);
    let carousel = stories::carousel(stage.w, stage.h);
    let (w, h) = carousel.card;
    (
        Rect {
            x: stage.x + (stage.w - w) / 2.0,
            y: stage.y + (stage.h - h) / 2.0,
            w,
            h,
        },
        carousel,
    )
}

/// The card's size in whole even physical pixels, which a video is decoded
/// for.
pub(crate) fn column_in(window: &Window) -> (u32, u32) {
    let (card, _) = card_place(window);
    let scale = window.scale_factor();
    let (_, _, w, h) = fit_column((
        (card.w * scale).round().max(2.0) as u32,
        (card.h * scale).round().max(2.0) as u32,
    ));
    (w, h)
}

/// How the viewer goes between what opened it, drawn at `origin`, and its
/// place: it moves only from and to a place all in sight, and never under
/// "reduce motion".
fn way_from(origin: &Rc<Cell<Bounds<Pixels>>>, window: &Window, look: &Look) -> Way {
    let seen = stage(window);
    profile::way(place_of(origin), seen, seen, look.settings.reduce_motion)
}

impl Shell {
    /// Label passed to the frame meter while a story's video plays.
    pub(crate) fn stories_frame_label(&self, cx: &App) -> Option<&'static str> {
        self.stories
            .as_ref()
            .filter(|page| {
                let state = &page.read(cx).state;
                state.is_running() && matches!(state.media, Media::Video { .. })
            })
            .map(|_| "video")
    }

    /// Opens what the account of the profile shown has up now: one request
    /// as the account the page was opened as, and **nothing of it is marked
    /// as seen**.
    pub(crate) fn open_the_story(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.profile_page() else {
            return;
        };
        let (origin, back_to) = {
            let page = page.read(cx);
            (page.picture_drawn.clone(), page.picture_button.clone())
        };
        act!(cx, self.backend, AppAction::OpenStory);
        self.pages.popup = None;
        self.open_the_stories(Open::Stories, origin, back_to, window, cx);
    }

    /// Opens the highlight `id` of the profile shown, in the carousel of
    /// every highlight of its tray.
    pub(crate) fn open_a_highlight(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.profile_page() else {
            return;
        };
        let (origin, back_to) = {
            let page = page.read(cx);
            (page.highlight_drawn(&id), page.highlight_button(&id, cx))
        };
        act!(cx, self.backend, AppAction::OpenHighlight);
        self.open_the_stories(Open::Highlight(id), origin, back_to, window, cx);
    }

    fn open_the_stories(
        &mut self,
        on: Open,
        origin: Rc<Cell<Bounds<Pixels>>>,
        back_to: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.profile_page() else {
            return;
        };
        let (profile, viewer) = {
            let page = page.read(cx);
            let Some(profile) = page.profile.clone() else {
                return;
            };
            (profile, page.viewer)
        };
        let tray = profile
            .highlights
            .iter()
            .map(|highlight| {
                (
                    highlight.id.clone(),
                    highlight.title.clone(),
                    highlight.cover.clone(),
                )
            })
            .collect();
        self.open_stories_of(
            profile.named.clone(),
            viewer,
            profile.picture.clone(),
            tray,
            on,
            false,
            (origin, back_to),
            window,
            cx,
        );
    }

    /// Opens a viewer of `who`'s stories as `viewer`, `tray` its highlights
    /// in their order: from a profile, or from Home's tray with none, where
    /// alone a story may be liked (`likes`) and, with Incognito off, is
    /// marked seen as it is shown (`tell_looked`). It grows from `opener`'s
    /// place, whose focus is where focus goes back.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn open_stories_of(
        &mut self,
        who: Named,
        viewer: Pk,
        picture: Option<PathBuf>,
        tray: Vec<(String, String, Option<PathBuf>)>,
        on: Open,
        likes: bool,
        opener: (Rc<Cell<Bounds<Pixels>>>, FocusHandle),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (origin, back_to) = opener;
        self.leave_stories(window, cx);
        self.stories_visit += 1;
        let look = Look::now(cx).clone();
        let opening = Opening {
            who,
            viewer,
            picture,
            on,
            tray,
            way: way_from(&origin, window, &look),
            origin,
            back_to: Some(back_to),
            muted: self.reels_muted,
            advance: self.stories_advance,
            reduce_motion: look.settings.reduce_motion,
            visible: self.window_visible,
            looked_at: window.is_window_active(),
            visit: self.stories_visit,
            column: column_in(window),
            likes,
        };
        let backend = self.backend.clone();
        let system = Rc::clone(&self.system);
        let shell = cx.entity().downgrade();
        let page = cx.new(|cx| {
            let mut page = StoriesPage::new(opening, backend, system, shell, cx);
            page.read_incognito(cx);
            page
        });
        self._stories_obs = Some(cx.observe(&page, |shell, _, cx| {
            shell.follow_the_highlight(cx);
            cx.notify();
        }));
        let focus = page.read(cx).focus.clone();
        window.focus(&focus, cx);
        self.backend.record(Recorded::Screen {
            screen: snob_core::telemetry::Screen::Stories,
        });
        self.stories = Some(page.clone());
        page.update(cx, |page, cx| page.start(window, cx));
        cx.notify();
    }

    /// Keeps the viewer's way back on the highlight it shows: its cover
    /// brought in sight in the page's row, where the viewer goes as it
    /// closes and what takes focus then.
    fn follow_the_highlight(&mut self, cx: &mut Context<Self>) {
        let (Some(stories), Some(profile)) = (self.stories.clone(), self.profile_page()) else {
            return;
        };
        let id = {
            let stories = stories.read(cx);
            match stories.state.card() {
                Some(card) if stories.back_on.as_ref().is_some_and(|on| *on != card.id) => {
                    card.id.clone()
                }
                _ => return,
            }
        };
        let (origin, back_to) = {
            let page = profile.read(cx);
            let at = page
                .profile
                .as_ref()
                .and_then(|profile| profile.highlights.iter().position(|one| one.id == id));
            let Some(at) = at else {
                return;
            };
            page.highlights.scroll_to_item(at);
            (page.highlight_drawn(&id), page.highlight_button(&id, cx))
        };
        stories.update(cx, |stories, _| {
            stories.origin = origin;
            stories.back_to = Some(back_to);
            stories.back_on = Some(id);
        });
    }

    /// Closes the viewer, focus back on what opened it or on the highlight
    /// it went to: **it is gone at once**, with everything it held, and
    /// what it showed goes back to where the page draws that.
    pub(crate) fn close_the_stories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.stories.take() else {
            return;
        };
        self._stories_obs = None;
        act!(cx, self.backend, AppAction::StoriesClose);
        let look = Look::now(cx).clone();
        let (left, back_to) = page.update(cx, |page, _| (page.leave(window), page.back_to.take()));
        if let Some(back) = back_to {
            window.focus(&back, cx);
        }
        let at = left.run.at(
            left.since.elapsed(),
            whole_way(true, &look),
            motion::STANDARD,
        );
        // One that faded in and is turned back on its way fades out; one
        // that arrived goes to where its highlight is drawn now, which may
        // be another than the one it opened on.
        let arrived = left
            .run
            .arrived(left.since.elapsed(), whole_way(true, &look));
        let way = match left.way {
            Way::Fades if !arrived => Way::Fades,
            _ => way_from(&left.origin, window, &look),
        };
        self.stories_leaving = Some(StoriesLeaving {
            image: left.image,
            origin: left.origin,
            way,
            run: left.run.turned(at),
            since: Instant::now(),
            done: false,
        });
        cx.notify();
    }

    /// Lets go of the viewer with no way back: the account changed, the
    /// session ended, or the screen under it did.
    pub(crate) fn leave_stories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._stories_obs = None;
        if let Some(leaving) = self.stories_leaving.take()
            && let Some(image) = leaving.image
        {
            window.drop_image(image).ok();
        }
        if let Some(page) = self.stories.take() {
            let left = page.update(cx, |page, _| page.leave(window));
            if let Some(image) = left.image {
                window.drop_image(image).ok();
            }
            cx.notify();
        }
    }

    /// Pauses a story playing (the window lost, hidden or locked, sleep,
    /// rest, the session ending). Only a window hidden and shown again
    /// plays it again (`state::away`).
    pub(crate) fn pause_stories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &self.stories {
            page.update(cx, |page, cx| page.pause(window, cx));
        }
    }

    pub(crate) fn stories_window_active(
        &mut self,
        active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = &self.stories {
            page.update(cx, |page, cx| page.set_window_active(active, window, cx));
        }
    }

    pub(crate) fn stories_window_visible(
        &mut self,
        visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = &self.stories {
            page.update(cx, |page, cx| page.set_window_visible(visible, window, cx));
        }
    }

    pub(crate) fn stories_reduce_motion_changed(&mut self, reduce: bool, cx: &mut App) {
        if let Some(page) = &self.stories {
            page.update(cx, |page, _| page.state.reduce_motion = reduce);
        }
    }

    /// Focus of the viewer's open options, so the arrows walk them.
    pub(crate) fn stories_menu_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.stories.as_ref().and_then(|page| {
            let page = page.read(cx);
            page.state.menu_open.then(|| page.menu_focus.clone())
        })
    }

    /// Closes the viewer's options with no word and no focus moved: the
    /// palette opens over them.
    pub(crate) fn stories_close_menu_quiet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = &self.stories {
            page.update(cx, |page, cx| {
                if page.state.menu_open {
                    page.close_the_menu_quietly();
                    page.arm(window, cx);
                    cx.notify();
                }
            });
        }
    }

    /// Closes the viewer's options, or the viewer: whether there was one.
    pub(crate) fn dismiss_the_stories(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.stories.clone() else {
            return false;
        };
        if !page.update(cx, |page, cx| page.close_menu(window, cx)) {
            self.close_the_stories(window, cx);
        }
        true
    }
}
