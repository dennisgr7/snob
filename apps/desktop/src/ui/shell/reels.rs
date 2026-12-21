use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::prelude::*;
use gpui_kit::{
    App, BackgroundExecutor, Bounds, Context, Entity, FocusHandle, Pixels, RenderImage,
    ScrollHandle, WeakEntity, Window, point, px,
};
use snob_core::Pk;

use super::Shell;
use crate::backend::Backend;
use crate::backend::reels::{
    CommentId, CommentsPage, FeedUpdate, KEPT_BEHIND, Liked, ReelId, ReelsError, RepliesPage, Saved,
};
use crate::player::{Config, Ended, Player, PlayerEvent, RESIZE_SETTLE, fit_column};
use crate::state::flow::Screen;
use crate::state::reels::{
    KeyAction, LikeOutcome, PauseCause, Phase, ReelStatus, ReelsState, Step, WheelDelta,
};
use crate::state::status::Status;
use crate::system::System;
use crate::system::chosen::{Chosen, Saving};
use crate::theme::tokens::frame;
use crate::ui::frame::clock;
use crate::ui::input::act;
use crate::ui::look::Look;
use snob_core::telemetry::{AppAction, Event as Recorded, ReelEvent};

const TROUBLES_A_VISIT: u16 = 64;

enum VisitStart {
    NoFfmpeg { command: String },
    Entering,
    Inactive,
}

pub(crate) struct ReelsPage {
    pub state: ReelsState,
    pub focus: FocusHandle,
    pub like_button: FocusHandle,
    pub comments_button: FocusHandle,
    pub share_button: FocusHandle,
    pub share_drawn: Rc<Cell<Bounds<Pixels>>>,
    pub share_menu_focus: FocusHandle,
    pub share_menu_since: Option<Instant>,
    pub comments_focus: FocusHandle,
    pub comments_close: FocusHandle,
    pub comments_scroll: ScrollHandle,
    pub frame: Option<Arc<RenderImage>>,
    pub frame_reel: Option<ReelId>,
    peeks: Vec<(ReelId, Arc<RenderImage>)>,
    pub stepped: Option<(Step, Instant)>,
    pub column: (u32, u32),
    player: Option<Player>,
    visit: u64,
    prepare_gen: u64,
    resize_gen: u64,
    backend: Arc<dyn Backend>,
    system: Rc<dyn System>,
    shell: WeakEntity<Shell>,
    alive: bool,
    troubles: u16,
}

impl ReelsPage {
    #[allow(clippy::too_many_arguments)]
    fn new(
        muted: bool,
        reduce_motion: bool,
        visible: bool,
        visit: u64,
        column: (u32, u32),
        backend: Arc<dyn Backend>,
        system: Rc<dyn System>,
        shell: WeakEntity<Shell>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut state = ReelsState::new(muted, reduce_motion);
        state.visible = visible;
        if !visible {
            state.pause(PauseCause::WindowHidden);
        }
        Self {
            state,
            focus: cx.focus_handle(),
            like_button: cx.focus_handle(),
            comments_button: cx.focus_handle(),
            share_button: cx.focus_handle(),
            share_drawn: Rc::new(Cell::new(Bounds::default())),
            share_menu_focus: cx.focus_handle(),
            share_menu_since: None,
            comments_focus: cx.focus_handle(),
            comments_close: cx.focus_handle(),
            comments_scroll: ScrollHandle::new(),
            frame: None,
            frame_reel: None,
            peeks: Vec::new(),
            stepped: None,
            column,
            player: None,
            visit,
            prepare_gen: 0,
            resize_gen: 0,
            backend,
            system,
            shell,
            alive: true,
            troubles: 0,
        }
    }

    fn record(&self, what: ReelEvent) {
        self.backend.record(Recorded::Reel { what });
    }

    pub(crate) fn peek(&self, id: ReelId) -> Option<Arc<RenderImage>> {
        self.peeks
            .iter()
            .find(|(each, _)| *each == id)
            .map(|(_, image)| Arc::clone(image))
    }

    fn keep_peek(&mut self, id: ReelId, image: Arc<RenderImage>, window: &mut Window) {
        self.forget_peek(id, window);
        self.peeks.push((id, image));
    }

    fn forget_peek(&mut self, id: ReelId, window: &mut Window) {
        if let Some(at) = self.peeks.iter().position(|(each, _)| *each == id) {
            let (_, old) = self.peeks.swap_remove(at);
            window.drop_image(old).ok();
        }
    }

    fn forget_peeks(&mut self, window: &mut Window) {
        for (_, old) in self.peeks.drain(..) {
            window.drop_image(old).ok();
        }
    }

    fn turn_the_frame(&mut self, window: &mut Window) {
        crate::ui::frames::release_held(window);
        match (self.frame.take(), self.frame_reel.take()) {
            (Some(image), Some(id)) => self.keep_peek(id, image, window),
            (Some(image), None) => {
                window.drop_image(image).ok();
            }
            _ => {}
        }
        if let Some(id) = self.state.current_id()
            && let Some(at) = self.peeks.iter().position(|(each, _)| *each == id)
        {
            let (_, image) = self.peeks.swap_remove(at);
            self.frame = Some(image);
            self.frame_reel = Some(id);
        }
        let at = self.state.at;
        let near: Vec<ReelId> = (at.saturating_sub(KEPT_BEHIND)..=at.saturating_add(1))
            .filter(|each| *each != at)
            .filter_map(|each| self.state.items.get(each).map(|item| item.id))
            .collect();
        let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.peeks)
            .into_iter()
            .partition(|(id, _)| near.contains(id));
        self.peeks = kept;
        for (_, old) in gone {
            window.drop_image(old).ok();
        }
    }

    fn close_the_play(&self, ended: Ended) {
        if let Some(player) = &self.player {
            player.close(ended);
        }
    }

    fn shutdown_player(&mut self) {
        if let Some(player) = self.player.take() {
            player.shutdown();
        }
    }

    fn announce_on_shell(&self, said: String, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| {
                shell.announce(said, cx);
            })
            .ok();
    }

    fn tell_on_shell(&self, said: String, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| {
                shell.tell(said, cx);
            })
            .ok();
    }

    fn say_on_shell(&self, status: Status, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| {
                shell.say(status, cx);
            })
            .ok();
    }

    fn start_visit(
        &mut self,
        viewer: Option<Pk>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> VisitStart {
        if !self.alive {
            return VisitStart::Inactive;
        }
        let reels_backend = self.backend.reels();
        let checked = reels_backend.check_ffmpeg();
        let visit = self.visit;
        self.state.on_ffmpeg_checked(checked);
        if let Phase::NoFfmpeg { command } = &self.state.phase {
            let command = command.clone();
            cx.notify();
            return VisitStart::NoFfmpeg { command };
        }

        let Some(viewer) = viewer else {
            return VisitStart::Inactive;
        };
        let shell = self.shell.clone();
        let entering = reels_backend.enter(viewer);
        cx.spawn_in(window, async move |this, cx| {
            let result = entering
                .await
                .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
            let updated = this.update_in(cx, |page, window, cx| {
                page.on_entered(visit, result, window, cx);
            });
            if updated.is_err() {
                shell
                    .update(cx, |shell, cx| {
                        shell.engine_answered(cx);
                        shell.quiet(|band| band.clear_kind(&Status::LoadingReels), cx);
                    })
                    .ok();
            }
        })
        .detach();
        cx.notify();
        VisitStart::Entering
    }

    fn retry_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        self.record(ReelEvent::Retried);
        self.state.phase = Phase::Showing(ReelStatus::Loading);
        if let Some(prev) = self.frame.take() {
            window.drop_image(prev).ok();
        }
        crate::ui::frames::release_held(window);
        self.frame_reel = None;
        self.prepare_current_reel(window, cx);
        cx.notify();
    }

    fn leave(&mut self, cause: PauseCause, window: &mut Window) {
        self.alive = false;
        self.state.pause(cause);
        self.close_the_play(Ended::Left);
        self.shutdown_player();
        if let Some(prev) = self.frame.take() {
            window.drop_image(prev).ok();
        }
        crate::ui::frames::release_held(window);
        self.frame_reel = None;
        self.forget_peeks(window);
        self.stepped = None;
        self.backend.reels().leave();
    }

    fn pause(&mut self, cause: PauseCause, cx: &mut Context<Self>) {
        if self.state.pause(cause) {
            if let Some(player) = &self.player {
                player.set_paused(true);
            }
            cx.notify();
        }
    }

    fn set_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.state.set_visible(visible) {
            if let Some(player) = &self.player {
                player.set_paused(self.state.paused);
            }
            cx.notify();
        }
    }

    fn set_reduce_motion(&mut self, reduce: bool) {
        self.state.set_reduce_motion(reduce);
    }

    fn ensure_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || self.player.is_some() {
            return;
        }
        let reels_backend = self.backend.reels();
        let visit = self.visit;
        let config = Config {
            column: self.column,
            muted: self.state.muted,
            resize_settle: Duration::ZERO,
            ..Config::default()
        };
        let (player, mut events) =
            Player::start(config, reels_backend.opener(), self.system.audio());
        self.player = Some(player);

        let backend = self.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let mut page_gone = false;
            while let Some(event) = events.recv().await {
                if let PlayerEvent::Played(played) = &event {
                    backend.record(crate::state::telemetry::played(played));
                    continue;
                }
                if page_gone {
                    continue;
                }
                let kept = this.update_in(cx, |page, window, cx| {
                    page.on_player_event(visit, event, window, cx)
                });
                page_gone = !matches!(kept, Ok(true));
            }
        })
        .detach();
    }

    pub(crate) fn column_measured(
        &mut self,
        column: (u32, u32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.column == column || column.0 < 2 || column.1 < 2 {
            return;
        }
        self.column = column;
        self.resize_gen += 1;
        let resize_gen = self.resize_gen;
        let visit = self.visit;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(RESIZE_SETTLE).await;
            this.update_in(cx, |page, window, cx| {
                if page.alive && page.visit == visit && page.resize_gen == resize_gen {
                    page.reprepare_for_resize(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn reprepare_for_resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !matches!(self.state.phase, Phase::Showing(_)) {
            return;
        }
        let at = self.state.at;
        let column = self.column;
        let visit = self.visit;
        let preparing = self.backend.reels().prepare(at, column);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(prepared)) = preparing.await else {
                return;
            };
            this.update_in(cx, |page, _, _| {
                if page.alive
                    && page.visit == visit
                    && page.state.current_id() == Some(prepared.id)
                    && let Some(player) = &page.player
                {
                    player.resize(column);
                }
            })
            .ok();
        })
        .detach();
    }

    fn on_entered(
        &mut self,
        visit: u64,
        result: Result<FeedUpdate, ReelsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let still_on_reels = self
            .shell
            .update(cx, |shell, cx| {
                shell.engine_answered(cx);
                shell.quiet(|band| band.clear_kind(&Status::LoadingReels), cx);
                shell.shown == Screen::Reels
            })
            .unwrap_or(false);
        if !self.alive || self.visit != visit || !still_on_reels {
            return;
        }
        self.state.on_entered(result);
        match &self.state.phase {
            Phase::PausedUntil(Some(until)) => {
                let until = *until;
                self.say_on_shell(Status::Paused { until }, cx);
            }
            Phase::Showing(_) => {
                self.ensure_player(window, cx);
                self.activate_current_reel(window, cx);
            }
            Phase::End => {
                self.record(ReelEvent::EndOfFeed);
                let said = Look::now(cx).tr("reels-end");
                self.announce_on_shell(said, cx);
            }
            Phase::Failed { .. } => {
                let said = Look::now(cx).tr("reels-feed-failed");
                self.announce_on_shell(said, cx);
            }
            Phase::NoSession => {
                self.shell
                    .update(cx, |shell, cx| shell.look_again(window, cx))
                    .ok();
            }
            _ => {}
        }
        cx.notify();
    }

    fn activate_current_reel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let current_label = self.current_announcement(cx);
        let visit = self.visit;
        let at = self.state.at;
        self.record(ReelEvent::Shown);
        self.turn_the_frame(window);

        let making = self.backend.reels().make_current(at);
        cx.spawn_in(window, async move |this, cx| {
            let result = making.await.unwrap_or(Ok(None));
            this.update_in(cx, |page, window, cx| {
                page.on_page(visit, result, window, cx);
            })
            .ok();
        })
        .detach();

        self.prepare_current_reel(window, cx);
        if let Some(said) = current_label {
            self.announce_on_shell(said, cx);
        }
    }

    fn prepare_current_reel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(current) = self.state.current() else {
            return;
        };
        let id = current.id;
        let at = self.state.at;
        let column = self.column;
        let visit = self.visit;
        self.prepare_gen += 1;
        let seq = self.prepare_gen;

        let preparing = self.backend.reels().prepare(at, column);
        cx.spawn_in(window, async move |this, cx| {
            let result = preparing
                .await
                .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                page.on_reel_prepared(visit, seq, id, result.map(|_| ()), window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn on_reel_prepared(
        &mut self,
        visit: u64,
        seq: u64,
        id: ReelId,
        result: Result<(), ReelsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive
            || self.visit != visit
            || self.prepare_gen != seq
            || self.state.current_id() != Some(id)
        {
            return;
        }
        let next_id = self.state.next_reel().map(|r| r.id.get());
        let behind = self
            .state
            .at
            .checked_sub(1)
            .and_then(|at| self.state.items.get(at));
        let behind = behind.map(|reel| reel.id.get());
        self.state.on_prepared(id, result);
        match &self.state.phase {
            Phase::Showing(ReelStatus::Ready { .. }) => {
                if let Some(player) = &self.player {
                    player.play(id.get(), None);
                    player.keep_behind(behind);
                }
                if next_id.is_some() {
                    self.preprepare_next_reel(window, cx);
                }
            }
            Phase::PausedUntil(Some(until)) => {
                let until = *until;
                self.say_on_shell(Status::Paused { until }, cx);
            }
            Phase::Showing(ReelStatus::Failed { .. }) => {
                self.record(ReelEvent::Failed);
                let said = Look::now(cx).tr("reels-failed");
                self.announce_on_shell(said, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn preprepare_next_reel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let next_at = self.state.at + 1;
        let Some(next) = self.state.items.get(next_at) else {
            return;
        };
        let next_id = next.id;
        let visit = self.visit;
        let column = self.column;
        let preparing = self.backend.reels().prepare(next_at, column);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(_)) = preparing.await else {
                return;
            };
            this.update_in(cx, |page, _, _| {
                if page.alive
                    && page.visit == visit
                    && page.state.next_reel().map(|r| r.id) == Some(next_id)
                    && let Some(player) = &page.player
                {
                    player.prestart(Some(next_id.get()));
                }
            })
            .ok();
        })
        .detach();
    }

    fn on_page(
        &mut self,
        visit: u64,
        result: Result<Option<FeedUpdate>, ReelsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        let had_next = self.state.next_reel().is_some();
        let pause_notice = match &result {
            Err(ReelsError::Paused(Some(until))) => Some(*until),
            _ => None,
        };
        self.state.on_page(result);
        let has_next_now = self.state.next_reel().is_some();
        if let Some(until) = pause_notice {
            self.say_on_shell(Status::Paused { until }, cx);
        }
        if !had_next && has_next_now {
            self.preprepare_next_reel(window, cx);
        }
        cx.notify();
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
        let shown = self.state.current_id().map(|id| id.0);
        if let Some(what) = crate::state::telemetry::trouble(&event, shown)
            && self.troubles < TROUBLES_A_VISIT
        {
            self.troubles += 1;
            self.backend.record(Recorded::Player { what });
        }
        match event {
            PlayerEvent::Frame(frame) => {
                let id = ReelId(frame.reel);
                if self.state.current_id() != Some(id) {
                    window.drop_image(frame.image).ok();
                    return true;
                }
                let elapsed = if self.state.paused && frame.first {
                    Duration::ZERO
                } else {
                    Duration::from_secs_f64(frame.time.max(0.0))
                };
                self.state.on_frame(id, elapsed);
                if self.state.paused
                    && let Some(player) = &self.player
                {
                    player.set_paused(true);
                }
                let prev = self.frame.replace(frame.image);
                self.frame_reel = Some(id);
                crate::ui::frames::present(window, prev, cx);
                self.maybe_report_play_start(id, window, cx);
            }
            PlayerEvent::Peek { reel, image } => {
                let id = ReelId(reel);
                if self.state.next_reel().map(|next| next.id) == Some(id) {
                    self.keep_peek(id, image, window);
                    cx.notify();
                }
            }
            PlayerEvent::Failed { reel, message } => {
                let id = ReelId(reel);
                if self.state.current_id() != Some(id) {
                    tracing::debug!(reel, %message, "a reel left behind was not played");
                    return true;
                }
                tracing::warn!(reel, %message, "reel player failed");
                crate::ui::frames::release_held(window);
                self.record(ReelEvent::Failed);
                self.state.on_player_failed(id);
                let said = Look::now(cx).tr("reels-failed");
                self.announce_on_shell(said, cx);
                cx.notify();
            }
            PlayerEvent::State { .. }
            | PlayerEvent::Released { .. }
            | PlayerEvent::AudioReopened { .. }
            | PlayerEvent::AudioFailed
            | PlayerEvent::Silent
            | PlayerEvent::Played(_)
            | PlayerEvent::Ended { .. } => {}
        }
        true
    }

    fn maybe_report_play_start(&mut self, id: ReelId, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(start) = self.state.take_play_report(id) else {
            return;
        };
        let visit = self.visit;
        let shell = self.shell.clone();
        let reporting = self.backend.reels().played(id, start);
        cx.spawn_in(window, async move |this, cx| {
            let result = reporting.await.unwrap_or(Ok(()));
            let pause_notice = match &result {
                Err(ReelsError::Paused(Some(until))) => Some(*until),
                _ => None,
            };
            let updated = this.update_in(cx, |page, _, cx| {
                if page.alive && page.visit == visit {
                    page.state.on_play_report_result(result);
                }
                if let Some(until) = pause_notice {
                    page.say_on_shell(Status::Paused { until }, cx);
                }
                cx.notify();
            });
            if updated.is_err()
                && let Some(until) = pause_notice
            {
                shell
                    .update(cx, |shell, cx| shell.say(Status::Paused { until }, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub(crate) fn step(&mut self, dir: Step, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.state.step(dir) {
            return;
        }
        act!(cx, self.backend, AppAction::ReelsStep, ?dir);
        self.close_the_play(match dir {
            Step::Next => Ended::Next,
            Step::Previous => Ended::Previous,
        });
        if matches!(self.state.phase, Phase::End) {
            self.record(ReelEvent::EndOfFeed);
            if let Some(player) = &self.player {
                player.set_paused(true);
            }
            if let Some(prev) = self.frame.take() {
                window.drop_image(prev).ok();
            }
            crate::ui::frames::release_held(window);
            self.frame_reel = None;
            self.forget_peeks(window);
            self.stepped = None;
            let said = Look::now(cx).tr("reels-end");
            self.announce_on_shell(said, cx);
            cx.notify();
            return;
        }
        self.stepped = Some((dir, Instant::now()));
        self.activate_current_reel(window, cx);
        cx.notify();
    }

    pub(crate) fn back_to_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.state.back_to_first() {
            return;
        }
        act!(cx, self.backend, AppAction::ReelsBackToFirst);
        self.close_the_play(Ended::Previous);
        self.stepped = None;
        self.activate_current_reel(window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.state.toggle_pause() {
            return;
        }
        let paused = self.state.paused;
        let current_id = self.state.current_id();
        act!(cx, self.backend, AppAction::ReelsTogglePause, paused);
        if let Some(player) = &self.player {
            player.set_paused(paused);
        }
        if !paused && let Some(id) = current_id {
            self.maybe_report_play_start(id, window, cx);
        }
        let key = if paused {
            "reels-announced-paused"
        } else {
            "reels-announced-playing"
        };
        let said = Look::now(cx).tr(key);
        self.announce_on_shell(said, cx);
        cx.notify();
    }

    pub(crate) fn toggle_mute(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let muted = self.state.toggle_mute();
        act!(cx, self.backend, AppAction::ReelsToggleMute, muted);
        if let Some(player) = &self.player {
            player.set_muted(muted);
        }
        self.backend.remember_reels_muted(muted);
        let key = if muted {
            "reels-announced-muted"
        } else {
            "reels-announced-unmuted"
        };
        let said = Look::now(cx).tr(key);
        self.shell
            .update(cx, |shell, cx| {
                shell.reels_muted = muted;
                shell.announce(said, cx);
            })
            .ok();
        cx.notify();
    }

    pub(crate) fn wheel(&mut self, delta: WheelDelta, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let now = cx.background_executor().now();
        if let Some(dir) = self.state.wheel.on_scroll(delta, now) {
            crate::ui::input::acted_by(snob_core::telemetry::How::Wheel, cx);
            self.step(dir, window, cx);
        }
    }

    pub(crate) fn key(&mut self, action: KeyAction, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        match action {
            KeyAction::Next => self.step(Step::Next, window, cx),
            KeyAction::Previous => self.step(Step::Previous, window, cx),
            KeyAction::TogglePause => self.toggle_pause(window, cx),
            KeyAction::ToggleMute => self.toggle_mute(window, cx),
            KeyAction::ToggleLike => self.toggle_like(window, cx),
            KeyAction::ToggleComments => self.toggle_comments(window, cx),
            KeyAction::OpenShare => self.toggle_share(window, cx),
        }
    }

    fn close_share_quiet(&mut self) {
        self.state.close_share();
        self.share_menu_since = None;
    }

    fn dismiss_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.state.share_open {
            self.close_share(window, cx);
            return true;
        }
        if self.state.comments.open {
            self.close_comments(window, cx);
            return true;
        }
        false
    }

    pub(crate) fn toggle_like(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.state.can_like() {
            return;
        }
        let visit = self.visit;
        let send = self.state.press_like();
        act!(cx, self.backend, AppAction::ReelsToggleLike);
        if let Some((id, wanted)) = send {
            self.dispatch_like(visit, id, wanted, window, cx);
        }
        cx.notify();
    }

    fn dispatch_like(
        &mut self,
        visit: u64,
        id: ReelId,
        wanted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let liking = self.backend.reels().like(id, wanted);
        cx.spawn_in(window, async move |this, cx| {
            let result = liking
                .await
                .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
            this.update_in(cx, |page, window, cx| {
                page.on_liked(visit, id, result, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn on_liked(
        &mut self,
        visit: u64,
        id: ReelId,
        result: Result<Liked, ReelsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        match self.state.on_liked(id, result) {
            LikeOutcome::Settled { liked, next } => {
                if let Some(next_wanted) = next {
                    self.dispatch_like(visit, id, next_wanted, window, cx);
                } else {
                    self.record(if liked {
                        ReelEvent::Liked
                    } else {
                        ReelEvent::Unliked
                    });
                    let key = if liked {
                        "reels-liked"
                    } else {
                        "reels-unliked"
                    };
                    let said = Look::now(cx).tr(key);
                    self.announce_on_shell(said, cx);
                }
            }
            LikeOutcome::Paused(until) => {
                let look = Look::now(cx).clone();
                self.shell
                    .update(cx, |shell, cx| {
                        if let Some(at) = until {
                            shell.say(Status::Paused { until: at }, cx);
                            shell.tell(
                                look.tr_with("reels-paused-until", &[("time", &clock(at))]),
                                cx,
                            );
                        } else {
                            shell.tell(look.tr("reels-paused"), cx);
                        }
                    })
                    .ok();
            }
            LikeOutcome::Failed => {
                let said = Look::now(cx).tr("reels-like-failed");
                self.tell_on_shell(said, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn toggle_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let was_open = self.state.comments.open;
        let fetch_id = self.state.toggle_comments();
        let now_open = self.state.comments.open;
        let visit = self.visit;
        if now_open {
            self.share_menu_since = None;
            self.comments_scroll.set_offset(point(px(0.), px(0.)));
            let close_focus = self.comments_close.clone();
            window.focus(&close_focus, cx);
            act!(cx, self.backend, AppAction::ReelsOpenComments);
            self.backend.record(Recorded::Screen {
                screen: snob_core::telemetry::Screen::Comments,
            });
            self.record(ReelEvent::CommentsOpened);
        } else if was_open {
            let back = self.comments_button.clone();
            window.focus(&back, cx);
            act!(cx, self.backend, AppAction::ReelsCloseComments);
        }
        if let Some(id) = fetch_id {
            let loading = self.backend.reels().comments(id);
            cx.spawn_in(window, async move |this, cx| {
                let result = loading
                    .await
                    .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
                this.update_in(cx, |page, _, cx| {
                    page.on_comments(visit, id, result, cx);
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    pub(crate) fn close_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.close_comments() {
            let back = self.comments_button.clone();
            window.focus(&back, cx);
            cx.notify();
        }
    }

    fn on_comments(
        &mut self,
        visit: u64,
        id: ReelId,
        result: Result<CommentsPage, ReelsError>,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        let pause_notice = match &result {
            Err(ReelsError::Paused(Some(until))) => Some(*until),
            _ => None,
        };
        self.state.on_comments_loaded(id, result);
        if let Some(until) = pause_notice {
            self.say_on_shell(Status::Paused { until }, cx);
        }
        cx.notify();
    }

    pub(crate) fn comments_check_more(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive || !self.state.comments.open || self.state.comments.comments.is_empty() {
            return;
        }
        let max_y = f32::from(self.comments_scroll.max_offset().y);
        let cur_y = -f32::from(self.comments_scroll.offset().y);
        if !crate::state::comments::near_the_end(cur_y, max_y) {
            return;
        }
        let at = self.state.comments.comments.len().saturating_sub(1);
        self.comments_nearing(at, window, cx);
    }

    fn comments_nearing(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let visit = self.visit;
        let Some((id, at)) = self.state.request_more_comments(at) else {
            return;
        };
        let loading = self.backend.reels().more_comments(id, at);
        cx.spawn_in(window, async move |this, cx| {
            let result = loading.await.unwrap_or(Ok(None));
            this.update_in(cx, |page, _, cx| {
                page.on_more_comments(visit, id, result, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn on_more_comments(
        &mut self,
        visit: u64,
        id: ReelId,
        result: Result<Option<CommentsPage>, ReelsError>,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        let pause_notice = match &result {
            Err(ReelsError::Paused(Some(until))) => Some(*until),
            _ => None,
        };
        self.state.on_more_comments(id, result);
        if let Some(until) = pause_notice {
            self.say_on_shell(Status::Paused { until }, cx);
        }
        cx.notify();
    }

    pub(crate) fn toggle_replies(
        &mut self,
        comment: CommentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive {
            return;
        }
        let visit = self.visit;
        let fetch = self.state.toggle_replies(comment);
        if let Some((id, cid)) = fetch {
            let loading = self.backend.reels().replies(id, cid);
            cx.spawn_in(window, async move |this, cx| {
                let result = loading
                    .await
                    .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
                this.update_in(cx, |page, _, cx| {
                    page.on_replies(visit, id, cid, result, cx);
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn on_replies(
        &mut self,
        visit: u64,
        id: ReelId,
        comment: CommentId,
        result: Result<RepliesPage, ReelsError>,
        cx: &mut Context<Self>,
    ) {
        if !self.alive || self.visit != visit {
            return;
        }
        let pause_notice = match &result {
            Err(ReelsError::Paused(Some(until))) => Some(*until),
            _ => None,
        };
        self.state.on_replies_loaded(id, comment, result);
        if let Some(until) = pause_notice {
            self.say_on_shell(Status::Paused { until }, cx);
        }
        cx.notify();
    }

    pub(crate) fn toggle_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let opened = self.state.toggle_share();
        if opened {
            self.share_menu_since = Some(Instant::now());
            let focus = self.share_menu_focus.clone();
            window.focus(&focus, cx);
            act!(cx, self.backend, AppAction::ReelsOpenShare);
            self.backend.record(Recorded::Screen {
                screen: snob_core::telemetry::Screen::Share,
            });
        } else {
            self.share_menu_since = None;
            let back = self.share_button.clone();
            window.focus(&back, cx);
            act!(cx, self.backend, AppAction::ReelsCloseShare);
        }
        cx.notify();
    }

    pub(crate) fn close_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.close_share() {
            self.share_menu_since = None;
            let back = self.share_button.clone();
            window.focus(&back, cx);
            cx.notify();
        }
    }

    pub(crate) fn copy_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(code) = self.state.current().map(|item| item.code.clone()) else {
            return;
        };
        let Some(url) = crate::system::reel_address(&code) else {
            return;
        };
        act!(cx, self.backend, AppAction::ReelsCopyLink);
        self.record(ReelEvent::LinkCopied);
        self.system.copy(&url, cx);
        self.close_share(window, cx);
        let said = Look::now(cx).tr("reels-link-copied");
        self.tell_on_shell(said, cx);
    }

    pub(crate) fn save_to_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some(folder) = self.system.downloads() else {
            self.state.share_no_downloads = true;
            let said = Look::now(cx).tr("reels-no-downloads");
            self.announce_on_shell(said, cx);
            cx.notify();
            return;
        };
        let Some(id) = self.state.current_id() else {
            return;
        };
        self.close_share(window, cx);
        self.save_into(id, Chosen::Folder(folder), window, cx);
    }

    pub(crate) fn choose_save_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.alive {
            return;
        }
        let Some((id, proposed)) = self.state.current().map(|reel| {
            (
                reel.id,
                format!("{}-reel-{}.mp4", reel.author, reel.id.get()),
            )
        }) else {
            return;
        };
        let button = Look::now(cx).tr("save-here");
        let choosing = crate::system::choose_where(&*self.system, &proposed, button, window, cx);
        let visit = self.visit;
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(chosen)) = choosing.await else {
                return;
            };
            this.update_in(cx, |page, window, cx| {
                if page.alive && page.visit == visit {
                    page.close_share(window, cx);
                    page.save_into(id, chosen, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn save_into(
        &mut self,
        id: ReelId,
        chosen: Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.alive {
            return;
        }
        if self.state.saving {
            return;
        }
        let visit = self.visit;
        let Some(into) = chosen.began() else {
            self.on_saved(visit, Err(ReelsError::Failed(String::new())), cx);
            return;
        };
        self.state.saving = true;
        act!(cx, self.backend, AppAction::ReelsSave);
        let saving_msg = Look::now(cx).tr("reels-saving");
        self.tell_on_shell(saving_msg, cx);
        let saving = self.backend.reels().save(id, into.folder());
        cx.spawn_in(window, async move |this, cx| {
            let result = saving
                .await
                .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
            let result = settled(into, result, cx.background_executor()).await;
            this.update_in(cx, |page, _, cx| {
                page.on_saved(visit, result, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn on_saved(&mut self, visit: u64, result: Result<Saved, ReelsError>, cx: &mut Context<Self>) {
        if !self.alive || self.visit != visit {
            return;
        }
        self.state.saving = false;
        let look = Look::now(cx).clone();
        if result.is_ok() {
            self.record(ReelEvent::Saved);
        }
        match result {
            Ok(Saved::Saved { name }) => {
                self.tell_on_shell(look.tr_with("reels-saved", &[("name", &name)]), cx);
            }
            Ok(Saved::AlreadySaved { .. }) => {
                self.tell_on_shell(look.tr("reels-already-saved"), cx);
            }
            Err(ReelsError::Paused(until)) => {
                self.state.feed_paused = true;
                self.state.feed_paused_until = until;
                self.shell
                    .update(cx, |shell, cx| {
                        if let Some(at) = until {
                            shell.say(Status::Paused { until: at }, cx);
                            shell.tell(
                                look.tr_with("reels-paused-until", &[("time", &clock(at))]),
                                cx,
                            );
                        } else {
                            shell.tell(look.tr("reels-paused"), cx);
                        }
                    })
                    .ok();
            }
            Err(_) => {
                self.tell_on_shell(look.tr("reels-save-failed"), cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn current_announcement(&self, cx: &App) -> Option<String> {
        let item = self.state.current()?;
        let look = Look::now(cx);
        let n = (self.state.at + 1).to_string();
        let m = self.state.items.len().to_string();
        if item.author.is_empty() {
            Some(look.tr_with("reels-reel-unnamed", &[("n", &n), ("m", &m)]))
        } else {
            Some(look.tr_with(
                "reels-reel-by",
                &[("user", &item.author), ("n", &n), ("m", &m)],
            ))
        }
    }
}

impl Drop for ReelsPage {
    fn drop(&mut self) {
        self.alive = false;
        self.shutdown_player();
    }
}

pub(crate) fn initial_column(window: &Window, text_scale: f32) -> (u32, u32) {
    let vp = window.viewport_size();
    let scale = window.scale_factor();
    let (avail_w, avail_h) = crate::state::reels::column_room(
        f32::from(vp.width) - frame::RAIL,
        f32::from(vp.height) - frame::BAND,
        0.0,
        text_scale,
    );
    let (_, _, w, h) = fit_column((
        (avail_w * scale).round().max(2.0) as u32,
        (avail_h * scale).round().max(2.0) as u32,
    ));
    (w, h)
}

impl Shell {
    pub(crate) fn reels_frame_label(&self, cx: &App) -> Option<&'static str> {
        self.reels
            .as_ref()
            .filter(|page| page.read(cx).state.is_playing())
            .map(|_| "video")
    }

    pub(crate) fn enter_reels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_reels(PauseCause::LeaveSection, window, cx);
        let column = initial_column(window, Look::now(cx).settings.text_scale);
        self.open_reels_page(column, window, cx);
    }

    pub(crate) fn retry_reels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_reel_error = self.reels.as_ref().is_some_and(|p| {
            matches!(
                p.read(cx).state.phase,
                Phase::Showing(ReelStatus::Failed { .. })
            )
        });
        if is_reel_error {
            act!(cx, self.backend, AppAction::ReelsRetryItem);
            if let Some(page) = &self.reels {
                page.update(cx, |page, cx| page.retry_item(window, cx));
            }
            cx.notify();
            return;
        }
        act!(cx, self.backend, AppAction::ReelsRetry);
        let text_scale = Look::now(cx).settings.text_scale;
        let column = self
            .reels
            .as_ref()
            .map(|p| p.read(cx).column)
            .unwrap_or_else(|| initial_column(window, text_scale));
        self._reels_obs = None;
        if let Some(old) = self.reels.take() {
            old.update(cx, |page, _| {
                page.leave(PauseCause::LeaveSection, window);
            });
        } else {
            self.backend.reels().leave();
        }
        self.open_reels_page(column, window, cx);
    }

    fn open_reels_page(&mut self, column: (u32, u32), window: &mut Window, cx: &mut Context<Self>) {
        self.reels_visit += 1;
        let visit = self.reels_visit;
        let reduce = Look::now(cx).settings.reduce_motion;
        let backend = self.backend.clone();
        let system = Rc::clone(&self.system);
        let shell = cx.entity().downgrade();
        let muted = self.reels_muted;
        let visible = self.window_visible;
        let page = cx.new(|cx| {
            ReelsPage::new(
                muted, reduce, visible, visit, column, backend, system, shell, cx,
            )
        });
        self._reels_obs = Some(cx.observe(&page, |_, _, cx| cx.notify()));
        self.reels = Some(page.clone());
        self.start_reels_visit(&page, window, cx);
    }

    fn start_reels_visit(
        &mut self,
        page: &Entity<ReelsPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewer = self.active().map(|account| account.named.pk);
        match page.update(cx, |page, cx| page.start_visit(viewer, window, cx)) {
            VisitStart::NoFfmpeg { command } => {
                let said =
                    Look::now(cx).tr_with("reels-no-ffmpeg", &[("command", command.as_str())]);
                self.announce(said, cx);
                cx.notify();
            }
            VisitStart::Entering => {
                self.engine_asked(cx);
                self.say(Status::LoadingReels, cx);
            }
            VisitStart::Inactive => {}
        }
    }

    pub(crate) fn leave_reels(
        &mut self,
        cause: PauseCause,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._reels_obs = None;
        if let Some(page) = self.reels.take() {
            page.update(cx, |page, _| page.leave(cause, window));
            self.quiet(|band| band.clear_kind(&Status::LoadingReels), cx);
        }
    }

    pub(crate) fn pause_reels(&mut self, cause: PauseCause, cx: &mut Context<Self>) {
        if let Some(page) = &self.reels {
            page.update(cx, |page, cx| page.pause(cause, cx));
        }
    }

    pub(crate) fn reels_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.window_visible = visible;
        if let Some(page) = &self.reels {
            page.update(cx, |page, cx| page.set_window_visible(visible, cx));
        }
    }

    pub(crate) fn reels_reduce_motion_changed(&mut self, reduce: bool, cx: &mut App) {
        if let Some(page) = &self.reels {
            page.update(cx, |page, _| page.set_reduce_motion(reduce));
        }
    }

    pub(crate) fn reels_share_menu_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.reels.as_ref().and_then(|page| {
            let page = page.read(cx);
            page.state.share_open.then(|| page.share_menu_focus.clone())
        })
    }

    pub(crate) fn reels_share_is_open(&self, cx: &App) -> bool {
        self.reels
            .as_ref()
            .is_some_and(|page| page.read(cx).state.share_open)
    }

    pub(crate) fn reels_close_share_quiet(&mut self, cx: &mut App) {
        if let Some(page) = &self.reels {
            page.update(cx, |page, _| page.close_share_quiet());
        }
    }

    pub(crate) fn dismiss_reels_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = &self.reels else {
            return false;
        };
        page.update(cx, |page, cx| page.dismiss_overlay(window, cx))
    }
}

async fn settled(
    into: Saving,
    result: Result<Saved, ReelsError>,
    executor: &BackgroundExecutor,
) -> Result<Saved, ReelsError> {
    let place = |name: String| {
        executor.spawn(async move {
            into.settled(&name)
                .ok_or_else(|| ReelsError::Failed(String::new()))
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
