use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{
    App, BackgroundExecutor, Bounds, Context, FocusHandle, Pixels, RenderImage, SharedString,
    WeakEntity, Window,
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
use crate::system::chosen::{Chosen, Saving};
use crate::theme::motion;
use crate::theme::tokens::frame;
use crate::ui::frame::clock;
use crate::ui::input::act;
use crate::ui::look::Look;

const PHOTO_AT_MOST: u32 = 1920;
const PHOTO_AT_LEAST: u32 = 720;

const BLURRED: (u32, u32) = (54, 96);
const BLUR: usize = 5;

const NOTICE_STAYS: Duration = Duration::from_millis(2800);

const HOLDS_AFTER: Duration = Duration::from_millis(220);

const TROUBLES_A_VISIT: u16 = 64;

pub(crate) struct Notice {
    pub text: SharedString,
    pub since: Instant,
    pub leaving: Option<Instant>,
    pub stops: bool,
}

pub(crate) struct Before {
    pub card: usize,
    pub image: Arc<RenderImage>,
}

pub(crate) struct Left {
    pub image: Option<Arc<RenderImage>>,
    pub origin: Rc<Cell<Bounds<Pixels>>>,
    pub way: Way,
    pub run: Run,
    pub since: Instant,
}

pub(crate) struct StoriesPage {
    pub state: StoriesState,
    pub who: Named,
    pub picture: Option<PathBuf>,
    pub covers: HashMap<String, PathBuf>,
    pub blurs: HashMap<String, Arc<RenderImage>>,
    pub focus: FocusHandle,
    pub close_button: FocusHandle,
    pub menu_button: FocusHandle,
    pub menu_drawn: Rc<Cell<Bounds<Pixels>>>,
    pub menu_focus: FocusHandle,
    pub menu_since: Option<Instant>,
    pub image: Option<(StoryId, Arc<RenderImage>)>,
    pub image_since: Option<Instant>,
    pub before: Option<Before>,
    pub stepped: Option<(Step, Instant)>,
    pub way: Way,
    pub run: Run,
    pub since: Instant,
    pub origin: Rc<Cell<Bounds<Pixels>>>,
    pub pulse: Option<(bool, Instant)>,
    pub held: (bool, Instant),
    pub rewound: Option<(f32, Instant)>,
    pub notice: Option<Notice>,
    pub column: (u32, u32),
    pub back_to: Option<FocusHandle>,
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
    pressed: bool,
    press_gen: u64,
    backend: Arc<dyn Backend>,
    system: Rc<dyn System>,
    shell: WeakEntity<Shell>,
    alive: bool,
    troubles: u16,
    likes: bool,
    hearts: HashMap<StoryId, HeartState>,
    pub(crate) incognito: Option<bool>,
    marked: std::collections::HashSet<StoryId>,
}

pub(crate) struct Opening {
    pub who: Named,
    pub viewer: Pk,
    pub picture: Option<PathBuf>,
    pub on: Open,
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

    pub(crate) fn along(&self, look: &Look) -> (f32, bool) {
        let (elapsed, whole) = (self.since.elapsed(), whole_way(true, look));
        (
            self.run.at(elapsed, whole, motion::STANDARD),
            self.run.arrived(elapsed, whole),
        )
    }

    pub(crate) fn arrives(&self, look: &Look) -> Instant {
        self.since + self.run.lasts(whole_way(true, look))
    }

    fn now(cx: &App) -> Instant {
        cx.background_executor().now()
    }

    fn announce(&self, said: String, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| shell.announce(said, cx))
            .ok();
    }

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

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blur_the_covers(window, cx);
        self.read_if_due(window, cx);
    }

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
        self.opened |= first && result.is_ok();
        self.state.on_read(id, result);
        match self.state.phase.clone() {
            Phase::PausedUntil(Some(until)) => {
                self.shell
                    .update(cx, |shell, cx| shell.say(Status::Paused { until }, cx))
                    .ok();
            }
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
        self.read_if_due(window, cx);
        cx.notify();
    }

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

    fn put_the_image(&mut self, id: StoryId, image: Arc<RenderImage>, window: &mut Window) {
        if let Some((_, old)) = self.image.replace((id, image)) {
            window.drop_image(old).ok();
        }
        self.image_since = Some(Instant::now());
    }

    fn turn_the_image(&mut self, card: usize, window: &mut Window) {
        crate::ui::frames::release_held(window);
        let held = self.image.take().map(|(_, image)| Before { card, image });
        self.image_since = None;
        self.rewound = None;
        if let Some(held) = held
            && let Some(old) = self.before.replace(held)
        {
            window.drop_image(old.image).ok();
        }
    }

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

    pub(crate) fn incognito_changed(&mut self, on: bool, cx: &mut Context<Self>) {
        self.incognito = Some(on);
        cx.notify();
    }

    pub(crate) fn mask(&self) -> Option<(bool, &'static str)> {
        Some(match self.incognito? {
            true => (false, "stories-incognito-on"),
            false if self.likes => (true, "stories-incognito-off"),
            false => (false, "stories-incognito-not-here"),
        })
    }

    pub(crate) fn open_incognito(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            shell
                .update(cx, |shell, cx| {
                    shell.show_settings(Some(crate::state::settings::Section::App), window, cx);
                })
                .ok();
        });
    }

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

    fn ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.advance && self.state.is_running() {
            self.step_story(Step::Next, true, window, cx);
        }
    }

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
                crate::ui::frames::release_held(window);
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

    pub(crate) fn is_highlights(&self) -> bool {
        matches!(self.on, Open::Highlight(_))
    }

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

    pub(crate) fn heart(&self) -> Option<bool> {
        if !self.likes {
            return None;
        }
        let item = self.state.item()?;
        let said = item.liked?;
        Some(self.hearts.get(&item.id).map_or(said, HeartState::shows))
    }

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
                let failed = answer.is_err();
                let heart = page.hearts.entry(id).or_default();
                let next = heart.answered(answer.as_ref().ok().copied().ok_or(()));
                cx.notify();
                if failed {
                    page.say(said, false, window, cx);
                } else {
                    page.announce(said, cx);
                }
                if let Some(wanted) = next {
                    page.send_like(id, wanted, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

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
        match what {
            Some(what) => self.save_all_into(what, folder, window, cx),
            None => {
                if let Some(id) = self.state.item_id() {
                    self.save_one(id, Chosen::Folder(folder), window, cx);
                }
            }
        }
    }

    fn proposed(&self) -> Option<(StoryId, String)> {
        let card = self.state.card()?;
        let item = card.item()?;
        let kind = if card.id.starts_with("highlight:") {
            "highlight"
        } else {
            "story"
        };
        let owner = self.who.username.as_deref().unwrap_or(kind);
        let extension = if item.video { "mp4" } else { "jpg" };
        Some((
            item.id,
            format!("{owner}-{kind}-{}.{extension}", item.media),
        ))
    }

    pub(crate) fn choose_save_folder(
        &mut self,
        what: Option<Whole>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive {
            return;
        }
        let visit = self.visit;
        let button = Look::now(cx).tr("save-here");
        let Some(what) = what else {
            let Some((id, proposed)) = self.proposed() else {
                return;
            };
            let choosing =
                crate::system::choose_where(&*self.system, &proposed, button, window, cx);
            cx.spawn_in(window, async move |this, cx| {
                let Ok(Some(chosen)) = choosing.await else {
                    return;
                };
                this.update_in(cx, |page, window, cx| {
                    if page.alive && page.visit == visit {
                        page.close_menu(window, cx);
                        page.save_one(id, chosen, window, cx);
                    }
                })
                .ok();
            })
            .detach();
            return;
        };
        let choosing = self.system.choose_folder(Some(button), cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(folder)) = choosing.await else {
                return;
            };
            this.update_in(cx, |page, window, cx| {
                if page.alive && page.visit == visit {
                    page.close_menu(window, cx);
                    page.save_all_into(what, folder, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn save_one(
        &mut self,
        id: StoryId,
        chosen: Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.saving {
            return;
        }
        let visit = self.visit;
        let Some(into) = chosen.began() else {
            let failed = Err(StoriesError::Failed(String::new()));
            self.on_saved(visit, failed, window, cx);
            return;
        };
        self.state.saving = true;
        act!(cx, self.backend, AppAction::StoriesSave);
        self.say(Look::now(cx).tr("stories-saving"), false, window, cx);
        let saving = self.backend.stories().save(id, into.folder());
        cx.spawn_in(window, async move |this, cx| {
            let result = saving
                .await
                .unwrap_or_else(|_| Err(StoriesError::Failed(String::new())));
            let result = settled(into, result, cx.background_executor()).await;
            this.update_in(cx, |page, window, cx| {
                page.on_saved(visit, result, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn save_all_into(
        &mut self,
        what: Whole,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let visit = self.visit;
        let look = Look::now(cx).clone();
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

    pub(crate) fn stop_saving(&mut self, cx: &mut Context<Self>) {
        if let Some(stop) = &self.saving_all {
            act!(cx, self.backend, AppAction::StoriesStopSaving);
            stop.cancel();
            cx.notify();
        }
    }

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

    pub(crate) fn column_measured(&mut self, column: (u32, u32)) {
        if !self.alive || self.column == column || column.0 < 2 || column.1 < 2 {
            return;
        }
        self.column = column;
        if let Some(player) = &self.player {
            player.resize(column);
        }
    }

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
        crate::ui::frames::release_held(window);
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

fn photo_at_most(window: &Window, cx: &App) -> u32 {
    window.display(cx).map_or(PHOTO_AT_MOST, |display| {
        let tall = f32::from(display.bounds().size.height) * window.scale_factor();
        (tall.round() as u32).clamp(PHOTO_AT_LEAST, PHOTO_AT_MOST)
    })
}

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

pub(crate) struct StoriesLeaving {
    pub image: Option<Arc<RenderImage>>,
    pub origin: Rc<Cell<Bounds<Pixels>>>,
    pub way: Way,
    pub run: Run,
    pub since: Instant,
    pub done: bool,
}

impl StoriesLeaving {
    pub(crate) fn along(&self, look: &Look) -> (f32, bool) {
        let (elapsed, whole) = (self.since.elapsed(), whole_way(false, look));
        (
            self.run.at(elapsed, whole, motion::STANDARD),
            self.run.arrived(elapsed, whole),
        )
    }
}

pub(crate) fn place_of(origin: &Rc<Cell<Bounds<Pixels>>>) -> Rect {
    let bounds = origin.get();
    Rect {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        w: f32::from(bounds.size.width),
        h: f32::from(bounds.size.height),
    }
}

pub(crate) fn stage(window: &Window) -> Rect {
    let size = window.viewport_size();
    Rect {
        x: 0.0,
        y: frame::BAND,
        w: f32::from(size.width),
        h: (f32::from(size.height) - frame::BAND).max(0.0),
    }
}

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

pub(crate) fn column_in(window: &Window) -> (u32, u32) {
    let (card, _) = card_place(window);
    let scale = window.scale_factor();
    let (_, _, w, h) = fit_column((
        (card.w * scale).round().max(2.0) as u32,
        (card.h * scale).round().max(2.0) as u32,
    ));
    (w, h)
}

fn way_from(origin: &Rc<Cell<Bounds<Pixels>>>, window: &Window, look: &Look) -> Way {
    let seen = stage(window);
    profile::way(place_of(origin), seen, seen, look.settings.reduce_motion)
}

impl Shell {
    pub(crate) fn stories_frame_label(&self, cx: &App) -> Option<&'static str> {
        self.stories
            .as_ref()
            .filter(|page| {
                let state = &page.read(cx).state;
                state.is_running() && matches!(state.media, Media::Video { .. })
            })
            .map(|_| "video")
    }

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

    pub(crate) fn leave_stories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._stories_obs = None;
        if let Some(leaving) = self.stories_leaving.take()
            && let Some(image) = leaving.image
        {
            window.drop_image(image).ok();
        }
        crate::ui::frames::release_held(window);
        if let Some(page) = self.stories.take() {
            let left = page.update(cx, |page, _| page.leave(window));
            if let Some(image) = left.image {
                window.drop_image(image).ok();
            }
            cx.notify();
        }
    }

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

    pub(crate) fn stories_menu_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.stories.as_ref().and_then(|page| {
            let page = page.read(cx);
            page.state.menu_open.then(|| page.menu_focus.clone())
        })
    }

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

async fn settled(
    into: Saving,
    result: Result<Saved, StoriesError>,
    executor: &BackgroundExecutor,
) -> Result<Saved, StoriesError> {
    let place = |name: String| {
        executor.spawn(async move {
            into.settled(&name)
                .ok_or_else(|| StoriesError::Failed(String::new()))
        })
    };
    match result? {
        Saved::Saved { name } => Ok(Saved::Saved {
            name: place(name).await?,
        }),
        Saved::AlreadySaved { name } => Ok(Saved::AlreadySaved {
            name: place(name).await?,
        }),
    }
}
