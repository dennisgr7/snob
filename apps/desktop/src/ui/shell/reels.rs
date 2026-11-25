//! Reels section lifecycle on [`Shell`]: checking ffmpeg, entering the feed,
//! driving the [`Player`], presenting video frames through `ui::frames::present`,
//! reporting play starts, pausing on every focus/visibility/sleep/rest/leave
//! cause, and clearing scratch on exit.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, FocusHandle, RenderImage, Window};

use super::Shell;
use crate::backend::reels::{FeedUpdate, ReelId, ReelsError};
use crate::player::{Config, Player, PlayerEvent, fit_column};
use crate::state::flow::Screen;
use crate::state::reels::{KeyAction, PauseCause, Phase, ReelStatus, ReelsState, Step, WheelDelta};
use crate::state::status::Status;
use crate::ui::look::Look;

/// How long a resized column must settle before asking the backend for a
/// larger DASH track.
const RESIZE_SETTLE: Duration = Duration::from_millis(500);

/// Active Reels screen state owned by [`Shell`] while on [`Screen::Reels`].
pub(crate) struct ReelsPage {
    pub state: ReelsState,
    pub focus: FocusHandle,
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
        if !matches!(page.state.phase, Phase::Loading) {
            // No ffmpeg: announce and stop before touching browser or network.
            let said = Look::now(cx).tr("reels-no-ffmpeg");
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
        if let Some(player) = &page.player {
            player.resize(column);
        }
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

    /// Handles a Reels key action (Space, j/k, arrows, PageUp/PageDown, m).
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
        }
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
