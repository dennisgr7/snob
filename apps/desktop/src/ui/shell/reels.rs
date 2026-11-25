//! Reels section lifecycle on [`Shell`]: checking ffmpeg, entering the feed,
//! driving the [`Player`], presenting video frames through `ui::frames::present`,
//! reporting play starts, pausing on every focus/visibility/sleep/rest/leave
//! cause, and clearing scratch on exit.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::{
    Bounds, Context, FocusHandle, Pixels, RenderImage, ScrollHandle, Window, point, px,
};

use super::Shell;
use crate::backend::reels::{
    CommentId, CommentsPage, FeedUpdate, Liked, ReelId, ReelsError, RepliesPage, Saved,
};
use crate::player::{Config, Player, PlayerEvent, fit_column};
use crate::state::flow::Screen;
use crate::state::reels::{
    KeyAction, LikeOutcome, PauseCause, Phase, ReelStatus, ReelsState, Step, WheelDelta,
};
use crate::state::status::Status;
use crate::ui::frame::clock;
use crate::ui::look::Look;

/// How long a resized column must settle before asking the backend for a
/// larger DASH track.
const RESIZE_SETTLE: Duration = Duration::from_millis(500);

/// Active Reels screen state owned by [`Shell`] while on [`Screen::Reels`].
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
    /// Last fitted 9:16 column size in whole even physical pixels.
    pub column: (u32, u32),
    player: Option<Player>,
    visit: u64,
    prepare_gen: u64,
    resize_gen: u64,
}

impl ReelsPage {
    fn new(
        muted: bool,
        reduce_motion: bool,
        visible: bool,
        looked_at: bool,
        visit: u64,
        column: (u32, u32),
        cx: &mut Context<Shell>,
    ) -> Self {
        let mut state = ReelsState::new(muted, reduce_motion);
        state.visible = visible;
        state.looked_at = looked_at;
        if !visible {
            state.pause(PauseCause::WindowHidden);
        } else if !looked_at {
            state.pause(PauseCause::WindowInactive);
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
            column,
            player: None,
            visit,
            prepare_gen: 0,
            resize_gen: 0,
        }
    }

    fn shutdown_player(&mut self) {
        if let Some(player) = self.player.take() {
            player.shutdown();
        }
    }
}

impl Drop for ReelsPage {
    fn drop(&mut self) {
        self.shutdown_player();
    }
}

/// Computes the 9:16 column size in physical pixels for the current window.
pub(crate) fn initial_column(window: &Window) -> (u32, u32) {
    let vp = window.viewport_size();
    let scale = window.scale_factor();
    // Leave room for the rail, top band, screen header, action rail, and edge arrows.
    let avail_w = (f32::from(vp.width) - 220.0).max(180.0);
    let avail_h = (f32::from(vp.height) - 132.0).max(240.0);
    let (_, _, w, h) = fit_column((
        (avail_w * scale).round().max(2.0) as u32,
        (avail_h * scale).round().max(2.0) as u32,
    ));
    (w, h)
}

impl Shell {
    /// Label passed to [`FrameMeter::drew_as`] while a reel is actively
    /// playing video frames.
    pub(crate) fn reels_frame_label(&self) -> Option<&'static str> {
        self.reels
            .as_ref()
            .filter(|page| page.state.is_playing())
            .map(|_| "video")
    }

    /// Enters the Reels section: checks ffmpeg first (sending nothing if
    /// missing), then starts the player and enters the feed.
    pub(crate) fn enter_reels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_reels(PauseCause::LeaveSection, window, cx);
        self.reels_visit += 1;
        let visit = self.reels_visit;
        let reduce = Look::now(cx).settings.reduce_motion;
        let column = initial_column(window);
        let page = ReelsPage::new(
            self.reels_muted,
            reduce,
            self.window_visible,
            window.is_window_active(),
            visit,
            column,
            cx,
        );
        self.reels = Some(page);
        self.start_reels_visit(window, cx);
    }

    /// Re-checks ffmpeg (after clicking "Look again") or retries entering the
    /// feed.
    pub(crate) fn retry_reels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_reel_error = self
            .reels
            .as_ref()
            .is_some_and(|p| matches!(p.state.phase, Phase::Showing(ReelStatus::Failed { .. })));
        if is_reel_error {
            tracing::info!(action = "reels_retry_item", "action");
            if let Some(page) = &mut self.reels {
                page.state.phase = Phase::Showing(ReelStatus::Loading);
                page.frame = None;
                page.frame_reel = None;
            }
            self.prepare_current_reel(window, cx);
            cx.notify();
            return;
        }
        tracing::info!(action = "reels_retry", "action");
        self.reels_visit += 1;
        let visit = self.reels_visit;
        let reduce = Look::now(cx).settings.reduce_motion;
        let column = self
            .reels
            .as_ref()
            .map(|p| p.column)
            .unwrap_or_else(|| initial_column(window));
        if let Some(mut old) = self.reels.take() {
            old.shutdown_player();
        }
        self.backend.reels().leave();
        self.reels = Some(ReelsPage::new(
            self.reels_muted,
            reduce,
            self.window_visible,
            window.is_window_active(),
            visit,
            column,
            cx,
        ));
        self.start_reels_visit(window, cx);
    }

    fn start_reels_visit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reels_backend = self.backend.reels();
        let checked = reels_backend.check_ffmpeg();
        let Some(page) = &mut self.reels else {
            return;
        };
        let visit = page.visit;
        page.state.on_ffmpeg_checked(checked);
        if let Phase::NoFfmpeg { command } = &page.state.phase {
            // No ffmpeg: announce and stop before touching browser or network.
            let said = Look::now(cx).tr_with("reels-no-ffmpeg", &[("command", command.as_str())]);
            self.announce(said, cx);
            cx.notify();
            return;
        }

        self.engine_asked(cx);
        self.say(Status::Loading, cx);
        let entering = reels_backend.enter();
        cx.spawn_in(window, async move |this, cx| {
            let result = entering
                .await
                .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
            this.update_in(cx, |this, window, cx| {
                this.on_reels_entered(visit, result, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Starts the playback pacing thread lazily once the feed has a reel to
    /// show, so empty, failed, or paused visits start no thread or audio sink.
    fn ensure_reels_player(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reels_backend = self.backend.reels();
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.player.is_some() {
            return;
        }
        let visit = page.visit;
        let config = Config {
            column: page.column,
            muted: page.state.muted,
            // `reels_column_measured` already debounces `RESIZE_SETTLE` before
            // re-preparing tracks and notifying the player.
            resize_settle: Duration::ZERO,
            ..Config::default()
        };
        let (player, mut events) =
            Player::start(config, reels_backend.opener(), self.system.audio());
        page.player = Some(player);

        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.recv().await {
                let kept = this.update_in(cx, |this, window, cx| {
                    this.on_reels_player_event(visit, event, window, cx)
                });
                if !matches!(kept, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// Leaves the Reels section cleanly: pauses, shuts down the player
    /// synchronously, drops the current frame, and clears every scratch file.
    pub(crate) fn leave_reels(
        &mut self,
        cause: PauseCause,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(mut page) = self.reels.take() {
            page.state.pause(cause);
            page.shutdown_player();
            if let Some(prev) = page.frame.take() {
                window.drop_image(prev).ok();
            }
            self.backend.reels().leave();
            self.quiet(|band| band.clear_kind(&Status::Loading), cx);
        }
    }

    /// Pauses a playing reel without leaving the section (focus lost, window
    /// hidden, sleep, shutdown, rest). Never auto-resumes.
    pub(crate) fn pause_reels(&mut self, cause: PauseCause, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.state.pause(cause) {
            if let Some(player) = &page.player {
                player.set_paused(true);
            }
            cx.notify();
        }
    }

    /// Updates window activation on the Reels state.
    pub(crate) fn reels_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.state.set_looked_at(active) {
            if let Some(player) = &page.player {
                player.set_paused(true);
            }
            cx.notify();
        }
    }

    /// Updates window visibility on the Reels state.
    pub(crate) fn reels_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.window_visible = visible;
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.state.set_visible(visible) {
            if let Some(player) = &page.player {
                player.set_paused(true);
            }
            cx.notify();
        }
    }

    /// Updates `reduce_motion` when system settings change mid-visit.
    pub(crate) fn reels_reduce_motion_changed(&mut self, reduce: bool) {
        if let Some(page) = &mut self.reels {
            page.state.set_reduce_motion(reduce);
        }
    }

    /// Updates the fitted physical column size when the stage resizes.
    pub(crate) fn reels_column_measured(
        &mut self,
        column: (u32, u32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.column == column || column.0 < 2 || column.1 < 2 {
            return;
        }
        page.column = column;
        page.resize_gen += 1;
        let resize_gen = page.resize_gen;
        let visit = page.visit;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(RESIZE_SETTLE).await;
            this.update_in(cx, |this, window, cx| {
                let should_reprepare = this
                    .reels
                    .as_ref()
                    .is_some_and(|p| p.visit == visit && p.resize_gen == resize_gen);
                if should_reprepare {
                    this.reprepare_for_resize(window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn reprepare_for_resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.reels else {
            return;
        };
        if !matches!(page.state.phase, Phase::Showing(_)) {
            return;
        }
        let at = page.state.at;
        let column = page.column;
        let visit = page.visit;
        let preparing = self.backend.reels().prepare(at, column);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(prepared)) = preparing.await else {
                return;
            };
            this.update_in(cx, |this, _, _| {
                if let Some(page) = &mut this.reels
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

    fn on_reels_entered(
        &mut self,
        visit: u64,
        result: Result<FeedUpdate, ReelsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.engine_answered(cx);
        self.quiet(|band| band.clear_kind(&Status::Loading), cx);
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.visit != visit || self.shown != Screen::Reels {
            return;
        }
        page.state.on_entered(result);
        match &page.state.phase {
            Phase::PausedUntil(Some(until)) => {
                let until = *until;
                self.say(Status::Paused { until }, cx);
            }
            Phase::Showing(_) => {
                self.ensure_reels_player(window, cx);
                self.activate_current_reel(window, cx);
            }
            Phase::End => {
                let said = Look::now(cx).tr("reels-end");
                self.announce(said, cx);
            }
            Phase::Failed { .. } => {
                let said = Look::now(cx).tr("reels-feed-failed");
                self.announce(said, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn activate_current_reel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current_label = self.reels_current_announcement(cx);
        let Some(page) = &mut self.reels else {
            return;
        };
        let visit = page.visit;
        let at = page.state.at;
        if let Some(prev) = page.frame.take() {
            window.drop_image(prev).ok();
        }
        page.frame_reel = None;

        // Tell the engine which reel is current (mints ShownReel, trims
        // scratch, and pages automatically when <= 2 reels remain).
        let making = self.backend.reels().make_current(at);
        cx.spawn_in(window, async move |this, cx| {
            let result = making.await.unwrap_or(Ok(None));
            this.update_in(cx, |this, window, cx| {
                this.on_reels_page(visit, result, window, cx);
            })
            .ok();
        })
        .detach();

        self.prepare_current_reel(window, cx);
        if let Some(said) = current_label {
            self.announce(said, cx);
        }
    }

    fn prepare_current_reel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        let Some(current) = page.state.current() else {
            return;
        };
        let id = current.id;
        let at = page.state.at;
        let column = page.column;
        let visit = page.visit;
        page.prepare_gen += 1;
        let seq = page.prepare_gen;

        let preparing = self.backend.reels().prepare(at, column);
        cx.spawn_in(window, async move |this, cx| {
            let result = preparing
                .await
                .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
            this.update_in(cx, |this, window, cx| {
                this.on_reel_prepared(visit, seq, id, result.map(|_| ()), window, cx);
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
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.visit != visit || page.prepare_gen != seq || page.state.current_id() != Some(id) {
            return;
        }
        let next_id = page.state.next_reel().map(|r| r.id.get());
        page.state.on_prepared(id, result);
        match &page.state.phase {
            Phase::Showing(ReelStatus::Ready { .. }) => {
                if let Some(player) = &page.player {
                    player.play(id.get(), None);
                }
                if next_id.is_some() {
                    self.preprepare_next_reel(window, cx);
                }
            }
            Phase::PausedUntil(Some(until)) => {
                let until = *until;
                self.say(Status::Paused { until }, cx);
            }
            Phase::Showing(ReelStatus::Failed { .. }) => {
                let said = Look::now(cx).tr("reels-failed");
                self.announce(said, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    fn preprepare_next_reel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &self.reels else {
            return;
        };
        let next_at = page.state.at + 1;
        let Some(next) = page.state.items.get(next_at) else {
            return;
        };
        let next_id = next.id;
        let visit = page.visit;
        let column = page.column;
        let preparing = self.backend.reels().prepare(next_at, column);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(_)) = preparing.await else {
                return;
            };
            this.update_in(cx, |this, _, _| {
                if let Some(page) = &this.reels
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

    fn on_reels_page(
        &mut self,
        visit: u64,
        result: Result<Option<FeedUpdate>, ReelsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.visit != visit {
            return;
        }
        let had_next = page.state.next_reel().is_some();
        let pause_notice = match &result {
            Err(ReelsError::Paused(Some(until))) => Some(*until),
            _ => None,
        };
        page.state.on_page(result);
        let has_next_now = page.state.next_reel().is_some();
        if let Some(until) = pause_notice {
            self.say(Status::Paused { until }, cx);
        }
        if !had_next && has_next_now {
            self.preprepare_next_reel(window, cx);
        }
        cx.notify();
    }

    fn on_reels_player_event(
        &mut self,
        visit: u64,
        event: PlayerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = &mut self.reels else {
            return false;
        };
        if page.visit != visit {
            return false;
        }
        match event {
            PlayerEvent::Frame(frame) => {
                let id = ReelId(frame.reel);
                if page.state.current_id() != Some(id) {
                    window.drop_image(frame.image).ok();
                    return true;
                }
                let elapsed = if page.state.paused && frame.first {
                    Duration::ZERO
                } else {
                    Duration::from_secs_f64(frame.time.max(0.0))
                };
                page.state.on_frame(id, elapsed);
                // If we should stay paused (e.g. reduce_motion on frame 0, or
                // window became inactive/hidden while starting), pause the
                // player immediately while holding frame 0 on screen.
                if page.state.paused
                    && let Some(player) = &page.player
                {
                    player.set_paused(true);
                }
                let prev = page.frame.replace(frame.image);
                page.frame_reel = Some(id);
                crate::ui::frames::present(window, prev, cx);
                self.maybe_report_play_start(id, window, cx);
            }
            PlayerEvent::Failed { reel, message } => {
                tracing::warn!(reel, %message, "reel player failed");
                let id = ReelId(reel);
                page.state.on_player_failed(id);
                let said = Look::now(cx).tr("reels-failed");
                self.announce(said, cx);
                cx.notify();
            }
            PlayerEvent::State { .. }
            | PlayerEvent::Released { .. }
            | PlayerEvent::AudioReopened { .. } => {}
        }
        true
    }

    fn maybe_report_play_start(&mut self, id: ReelId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        let Some(start) = page.state.take_play_report(id) else {
            return;
        };
        let visit = page.visit;
        let reporting = self.backend.reels().played(id, start);
        cx.spawn_in(window, async move |this, cx| {
            let result = reporting.await.unwrap_or(Ok(()));
            this.update_in(cx, |this, _, cx| {
                let pause_notice = match &result {
                    Err(ReelsError::Paused(Some(until))) => Some(*until),
                    _ => None,
                };
                if let Some(page) = &mut this.reels
                    && page.visit == visit
                {
                    page.state.on_play_report_result(result);
                }
                if let Some(until) = pause_notice {
                    this.say(Status::Paused { until }, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Moves to the next or previous reel.
    pub(crate) fn reels_step(&mut self, dir: Step, window: &mut Window, cx: &mut Context<Self>) {
        let moved = self.reels.as_mut().is_some_and(|p| p.state.step(dir));
        if !moved {
            return;
        }
        tracing::info!(action = "reels_step", ?dir, "action");
        let is_end = self
            .reels
            .as_ref()
            .is_some_and(|p| matches!(p.state.phase, Phase::End));
        if is_end {
            if let Some(page) = &mut self.reels {
                if let Some(player) = &page.player {
                    player.set_paused(true);
                }
                if let Some(prev) = page.frame.take() {
                    window.drop_image(prev).ok();
                }
                page.frame_reel = None;
            }
            let said = Look::now(cx).tr("reels-end");
            self.announce(said, cx);
            cx.notify();
            return;
        }
        self.activate_current_reel(window, cx);
        cx.notify();
    }

    /// Jumps back to the first reel from the end screen.
    pub(crate) fn reels_back_to_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let moved = self.reels.as_mut().is_some_and(|p| p.state.back_to_first());
        if !moved {
            return;
        }
        tracing::info!(action = "reels_back_to_first", "action");
        self.activate_current_reel(window, cx);
        cx.notify();
    }

    /// Toggles pause/play via keyboard or button.
    pub(crate) fn reels_toggle_pause(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if !page.state.toggle_pause() {
            return;
        }
        let paused = page.state.paused;
        let current_id = page.state.current_id();
        tracing::info!(action = "reels_toggle_pause", paused, "action");
        if let Some(player) = &page.player {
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
        self.announce(said, cx);
        cx.notify();
    }

    /// Toggles mute via keyboard or button and persists it in preferences.
    pub(crate) fn reels_toggle_mute(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        let muted = page.state.toggle_mute();
        self.reels_muted = muted;
        tracing::info!(action = "reels_toggle_mute", muted, "action");
        if let Some(player) = &page.player {
            player.set_muted(muted);
        }
        self.backend.remember_reels_muted(muted);
        let key = if muted {
            "reels-announced-muted"
        } else {
            "reels-announced-unmuted"
        };
        let said = Look::now(cx).tr(key);
        self.announce(said, cx);
        cx.notify();
    }

    /// Handles a wheel/touchpad scroll delta on the Reels viewer.
    pub(crate) fn reels_wheel(
        &mut self,
        delta: WheelDelta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let step = self
            .reels
            .as_mut()
            .and_then(|page| page.state.wheel.on_scroll(delta, now));
        if let Some(dir) = step {
            self.reels_step(dir, window, cx);
        }
    }

    /// Handles a Reels key action (Space, j/k, arrows, PageUp/PageDown, m, l, c, s).
    pub(crate) fn reels_key(
        &mut self,
        action: KeyAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            KeyAction::Next => self.reels_step(Step::Next, window, cx),
            KeyAction::Previous => self.reels_step(Step::Previous, window, cx),
            KeyAction::TogglePause => self.reels_toggle_pause(window, cx),
            KeyAction::ToggleMute => self.reels_toggle_mute(window, cx),
            KeyAction::ToggleLike => self.reels_toggle_like(window, cx),
            KeyAction::ToggleComments => self.reels_toggle_comments(window, cx),
            KeyAction::OpenShare => self.reels_toggle_share(window, cx),
        }
    }

    /// Focus handle for the open Reels share menu, so `SnobMenu` arrows walk it.
    pub(crate) fn reels_share_menu_focus(&self) -> Option<FocusHandle> {
        self.reels
            .as_ref()
            .filter(|page| page.state.share_open)
            .map(|page| page.share_menu_focus.clone())
    }

    /// Whether the Reels share menu is open (so overlays renders its backdrop).
    pub(crate) fn reels_share_is_open(&self) -> bool {
        self.reels
            .as_ref()
            .is_some_and(|page| page.state.share_open)
    }

    /// Closes the share menu without moving focus (e.g. when the command palette opens).
    pub(crate) fn reels_close_share_quiet(&mut self) {
        if let Some(page) = &mut self.reels {
            page.state.close_share();
            page.share_menu_since = None;
        }
    }

    /// Dismisses an open Reels overlay (share menu first, then comments panel),
    /// returning focus to the button that opened it.
    pub(crate) fn dismiss_reels_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.reels_share_is_open() {
            self.reels_close_share(window, cx);
            return true;
        }
        if self
            .reels
            .as_ref()
            .is_some_and(|page| page.state.comments.open)
        {
            self.reels_close_comments(window, cx);
            return true;
        }
        false
    }

    /// Likes or takes back the like on the current reel, coalescing presses
    /// while one request is in flight.
    pub(crate) fn reels_toggle_like(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if !page.state.can_like() {
            return;
        }
        let visit = page.visit;
        let send = page.state.press_like();
        tracing::info!(action = "reels_toggle_like", "action");
        if let Some((id, wanted)) = send {
            self.dispatch_reel_like(visit, id, wanted, window, cx);
        }
        cx.notify();
    }

    fn dispatch_reel_like(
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
            this.update_in(cx, |this, window, cx| {
                this.on_reel_liked(visit, id, result, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn on_reel_liked(
        &mut self,
        visit: u64,
        id: ReelId,
        result: Result<Liked, ReelsError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.visit != visit {
            return;
        }
        match page.state.on_liked(id, result) {
            LikeOutcome::Settled { liked, next } => {
                if let Some(next_wanted) = next {
                    self.dispatch_reel_like(visit, id, next_wanted, window, cx);
                } else {
                    let key = if liked {
                        "reels-liked"
                    } else {
                        "reels-unliked"
                    };
                    let said = Look::now(cx).tr(key);
                    self.announce(said, cx);
                }
            }
            LikeOutcome::Paused(until) => {
                let look = Look::now(cx).clone();
                if let Some(at) = until {
                    self.say(Status::Paused { until: at }, cx);
                    self.announce(
                        look.tr_with("reels-paused-until", &[("time", &clock(at))]),
                        cx,
                    );
                } else {
                    self.announce(look.tr("reels-paused"), cx);
                }
            }
            LikeOutcome::Failed => {
                let said = Look::now(cx).tr("reels-like-failed");
                self.announce(said, cx);
            }
        }
        cx.notify();
    }

    /// Opens or closes the comments panel beside the current reel.
    pub(crate) fn reels_toggle_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        let was_open = page.state.comments.open;
        let fetch_id = page.state.toggle_comments();
        let now_open = page.state.comments.open;
        let visit = page.visit;
        if now_open {
            page.share_menu_since = None;
            page.comments_scroll.set_offset(point(px(0.), px(0.)));
            let close_focus = page.comments_close.clone();
            window.focus(&close_focus, cx);
            tracing::info!(action = "reels_open_comments", "action");
        } else if was_open {
            let back = page.comments_button.clone();
            window.focus(&back, cx);
            tracing::info!(action = "reels_close_comments", "action");
        }
        if let Some(id) = fetch_id {
            let loading = self.backend.reels().comments(id);
            cx.spawn_in(window, async move |this, cx| {
                let result = loading
                    .await
                    .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
                this.update_in(cx, |this, _, cx| {
                    this.on_reel_comments(visit, id, result, cx);
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    /// Closes the comments panel and returns focus to the Comments button.
    pub(crate) fn reels_close_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.state.close_comments() {
            let back = page.comments_button.clone();
            window.focus(&back, cx);
            cx.notify();
        }
    }

    fn on_reel_comments(
        &mut self,
        visit: u64,
        id: ReelId,
        result: Result<CommentsPage, ReelsError>,
        cx: &mut Context<Self>,
    ) {
        let pause_notice = match &result {
            Err(ReelsError::Paused(Some(until))) => Some(*until),
            _ => None,
        };
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.visit != visit {
            return;
        }
        page.state.on_comments_loaded(id, result);
        if let Some(until) = pause_notice {
            self.say(Status::Paused { until }, cx);
        }
        cx.notify();
    }

    /// Checks whether the comments scroll offset is near the bottom of the
    /// loaded list and fetches the next page if so.
    pub(crate) fn reels_comments_check_more(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &self.reels else {
            return;
        };
        if !page.state.comments.open || page.state.comments.comments.is_empty() {
            return;
        }
        let max_y = f32::from(page.comments_scroll.max_offset().y);
        let cur_y = -f32::from(page.comments_scroll.offset().y);
        let near_end = max_y <= 0.0 || cur_y >= (max_y - 240.0);
        if !near_end {
            return;
        }
        let at = page.state.comments.comments.len().saturating_sub(1);
        self.reels_comments_nearing(at, window, cx);
    }

    /// Requests the next comments page when scrolled near comment index `at`.
    pub(crate) fn reels_comments_nearing(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.reels else {
            return;
        };
        let visit = page.visit;
        let Some((id, at)) = page.state.request_more_comments(at) else {
            return;
        };
        let loading = self.backend.reels().more_comments(id, at);
        cx.spawn_in(window, async move |this, cx| {
            let result = loading.await.unwrap_or(Ok(None));
            this.update_in(cx, |this, _, cx| {
                this.on_reel_more_comments(visit, id, result, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn on_reel_more_comments(
        &mut self,
        visit: u64,
        id: ReelId,
        result: Result<Option<CommentsPage>, ReelsError>,
        cx: &mut Context<Self>,
    ) {
        let pause_notice = match &result {
            Err(ReelsError::Paused(Some(until))) => Some(*until),
            _ => None,
        };
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.visit != visit {
            return;
        }
        page.state.on_more_comments(id, result);
        if let Some(until) = pause_notice {
            self.say(Status::Paused { until }, cx);
        }
        cx.notify();
    }

    /// Expands or collapses replies under `comment`, fetching the thread's
    /// first page on first open.
    pub(crate) fn reels_toggle_replies(
        &mut self,
        comment: CommentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = &mut self.reels else {
            return;
        };
        let visit = page.visit;
        let fetch = page.state.toggle_replies(comment);
        if let Some((id, cid)) = fetch {
            let loading = self.backend.reels().replies(id, cid);
            cx.spawn_in(window, async move |this, cx| {
                let result = loading
                    .await
                    .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
                this.update_in(cx, |this, _, cx| {
                    this.on_reel_replies(visit, id, cid, result, cx);
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    fn on_reel_replies(
        &mut self,
        visit: u64,
        id: ReelId,
        comment: CommentId,
        result: Result<RepliesPage, ReelsError>,
        cx: &mut Context<Self>,
    ) {
        let pause_notice = match &result {
            Err(ReelsError::Paused(Some(until))) => Some(*until),
            _ => None,
        };
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.visit != visit {
            return;
        }
        page.state.on_replies_loaded(id, comment, result);
        if let Some(until) = pause_notice {
            self.say(Status::Paused { until }, cx);
        }
        cx.notify();
    }

    /// Opens or closes the share menu anchored to the Share button.
    pub(crate) fn reels_toggle_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        let opened = page.state.toggle_share();
        if opened {
            page.share_menu_since = Some(Instant::now());
            let focus = page.share_menu_focus.clone();
            window.focus(&focus, cx);
            tracing::info!(action = "reels_open_share", "action");
        } else {
            page.share_menu_since = None;
            let back = page.share_button.clone();
            window.focus(&back, cx);
            tracing::info!(action = "reels_close_share", "action");
        }
        cx.notify();
    }

    /// Closes the share menu and hands focus back to the Share button.
    pub(crate) fn reels_close_share(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        if page.state.close_share() {
            page.share_menu_since = None;
            let back = page.share_button.clone();
            window.focus(&back, cx);
            cx.notify();
        }
    }

    /// Copies the current reel's canonical `https://www.instagram.com/reel/<code>/`
    /// link to the clipboard without sending any network request.
    pub(crate) fn reels_copy_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self
            .reels
            .as_ref()
            .and_then(|page| page.state.current().map(|item| item.code.clone()));
        let Some(code) = code else {
            return;
        };
        let Some(url) = crate::system::reel_address(&code) else {
            return;
        };
        tracing::info!(action = "reels_copy_link", "action");
        self.system.copy(&url, cx);
        self.reels_close_share(window, cx);
        let said = Look::now(cx).tr("reels-link-copied");
        self.announce(said, cx);
    }

    /// Saves the current reel into the person's Downloads folder, or asks to
    /// choose a folder when the machine reports none.
    pub(crate) fn reels_save_to_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.system.downloads() else {
            if let Some(page) = &mut self.reels {
                page.state.share_no_downloads = true;
            }
            let said = Look::now(cx).tr("reels-no-downloads");
            self.announce(said, cx);
            cx.notify();
            return;
        };
        self.reels_close_share(window, cx);
        self.reels_save_into(folder, window, cx);
    }

    /// Opens the system folder picker and saves the current reel there.
    pub(crate) fn reels_choose_save_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choosing = self.system.choose_folder(cx);
        let visit = self.reels.as_ref().map(|p| p.visit);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(folder)) = choosing.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                if this.reels.as_ref().map(|p| p.visit) == visit {
                    this.reels_close_share(window, cx);
                    this.reels_save_into(folder, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn reels_save_into(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.reels else {
            return;
        };
        let Some(id) = page.state.current_id() else {
            return;
        };
        if page.state.saving {
            return;
        }
        page.state.saving = true;
        let visit = page.visit;
        tracing::info!(action = "reels_save", "action");
        let saving_msg = Look::now(cx).tr("reels-saving");
        self.announce(saving_msg, cx);
        let saving = self.backend.reels().save(id, folder);
        cx.spawn_in(window, async move |this, cx| {
            let result = saving
                .await
                .unwrap_or_else(|_| Err(ReelsError::Failed(String::new())));
            this.update_in(cx, |this, _, cx| {
                this.on_reel_saved(visit, result, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn on_reel_saved(
        &mut self,
        visit: u64,
        result: Result<Saved, ReelsError>,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = &mut self.reels
            && page.visit == visit
        {
            page.state.saving = false;
        }
        let look = Look::now(cx).clone();
        match result {
            Ok(Saved::Saved { name, .. }) => {
                self.announce(look.tr_with("reels-saved", &[("name", &name)]), cx);
            }
            Ok(Saved::AlreadySaved { .. }) => {
                self.announce(look.tr("reels-already-saved"), cx);
            }
            Err(ReelsError::Paused(until)) => {
                if let Some(page) = &mut self.reels
                    && page.visit == visit
                {
                    page.state.feed_paused = true;
                    page.state.feed_paused_until = until;
                }
                if let Some(at) = until {
                    self.say(Status::Paused { until: at }, cx);
                    self.announce(
                        look.tr_with("reels-paused-until", &[("time", &clock(at))]),
                        cx,
                    );
                } else {
                    self.announce(look.tr("reels-paused"), cx);
                }
            }
            Err(_) => {
                self.announce(look.tr("reels-save-failed"), cx);
            }
        }
        cx.notify();
    }

    /// Human-readable label for the current reel ("Reel by @user, 1 of 2").
    pub(crate) fn reels_current_announcement(&self, cx: &Context<Self>) -> Option<String> {
        let page = self.reels.as_ref()?;
        let item = page.state.current()?;
        let look = Look::now(cx);
        let n = (page.state.at + 1).to_string();
        let m = page.state.items.len().to_string();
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
