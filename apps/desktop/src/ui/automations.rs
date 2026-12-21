use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, Context, Entity, FocusHandle, Focusable as _, Pixels, Point, Subscription, Task,
    WeakEntity, Window,
};
use snob_core::Pk;
use snob_core::automation::{Account, Only, Read, Stage as Kind, Step};

use super::assets;
use super::look::Look;
use super::shell::Shell;
use crate::backend::{Automation, Backend, Next, Problem, Run};
use crate::state::automations::{
    Canvas, Drift, Glide, Live, Stage, inputs_for, reads_again, snapped,
};
use crate::state::editing::Editing;
use crate::state::flow::Screen;
use crate::state::shelf::Shelf;
use crate::state::steps::WebhookForm;

use super::automations_editor::{Dialog, Leave, NodeMenu, Wire};
use super::automations_menu::{CardMenu, Deleting, Renaming};
use crate::ui::input::act;
use snob_core::telemetry::AppAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Steps {
    Triggers,
    Actions,
    Filters,
    Outputs,
}

impl Steps {
    pub const ALL: [Self; 4] = [Self::Triggers, Self::Actions, Self::Filters, Self::Outputs];

    pub fn at(self) -> usize {
        match self {
            Self::Triggers => 0,
            Self::Actions => 1,
            Self::Filters => 2,
            Self::Outputs => 3,
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            Self::Triggers => Kind::Trigger,
            Self::Actions => Kind::Action,
            Self::Filters => Kind::Filter,
            Self::Outputs => Kind::Output,
        }
    }

    pub fn of(kind: Kind) -> Self {
        match kind {
            Kind::Trigger => Self::Triggers,
            Kind::Action => Self::Actions,
            Kind::Filter => Self::Filters,
            Kind::Output => Self::Outputs,
        }
    }

    pub fn items(self) -> Vec<Item> {
        match self {
            Self::Triggers => vec![Item::Schedule, Item::Manual],
            Self::Actions => Read::all().into_iter().map(Item::Read).collect(),
            Self::Filters => Only::ALL
                .into_iter()
                .filter(|only| *only != Only::Changes)
                .map(Item::Filter)
                .collect(),
            Self::Outputs => vec![Item::Webhook, Item::Notify],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Schedule,
    Manual,
    Read(Read),
    Filter(Only),
    Webhook,
    Notify,
}

impl Item {
    pub fn of(step: &Step) -> Self {
        match step {
            Step::Schedule { .. } => Self::Schedule,
            Step::Manual {} => Self::Manual,
            Step::Read { what, .. } => Self::Read(what.clone()),
            Step::Filter { only } => Self::Filter(*only),
            Step::Webhook(_) => Self::Webhook,
            Step::Notify {} => Self::Notify,
        }
    }

    pub fn id(&self) -> &'static str {
        match self {
            Self::Schedule => "trigger-schedule",
            Self::Manual => "trigger-manual",
            Self::Read(read) => match read {
                Read::Lists => "read-lists",
                Read::Unfollowers => "read-unfollowers",
                Read::Fans => "read-fans",
                Read::Friends => "read-friends",
                Read::Posts { .. } => "read-posts",
                Read::Picture { .. } => "read-picture",
                Read::KnownFollowers => "read-known-followers",
                Read::FriendsInCommon => "read-friends-in-common",
            },
            Self::Filter(only) => match only {
                Only::Changes => "filter-changes",
                Only::Verified => "filter-verified",
                Only::Unverified => "filter-unverified",
                Only::Public => "filter-public",
                Only::Private => "filter-private",
            },
            Self::Webhook => "output-webhook",
            Self::Notify => "output-notify",
        }
    }

    pub fn drawing(&self) -> &'static str {
        match self {
            Self::Schedule => assets::SCHEDULE,
            Self::Manual => assets::RUN,
            Self::Read(Read::Posts { .. } | Read::Picture { .. }) => assets::PHOTO,
            Self::Read(_) => assets::FOLLOWERS,
            Self::Filter(_) => assets::CONDITION,
            Self::Webhook => assets::WEBHOOK,
            Self::Notify => assets::NOTIFY,
        }
    }

    pub fn step(&self, in_use: Option<Pk>) -> Option<Step> {
        Some(match self {
            Self::Schedule => Step::Schedule {
                when: snob_core::watch::schedule::Spec {
                    every: Some(Duration::from_secs(86_400)),
                    ..Default::default()
                },
            },
            Self::Manual => Step::Manual {},
            Self::Read(what) => Step::Read {
                account: (!what.is_about_another()).then(|| Account::own(in_use)),
                what: what.clone(),
                changes: what.changes_is_a_setting().then_some(true),
            },
            Self::Filter(only) => Step::Filter { only: *only },
            Self::Webhook => WebhookForm::default().step(),
            Self::Notify => Step::Notify {},
        })
    }
}

pub const LIVE_READ_EVERY: Duration = Duration::from_secs(2);

pub const START_SEEN_WITHIN: Duration = Duration::from_secs(30);

pub(crate) struct Opened {
    pub id: String,
    pub runs: Option<Vec<Run>>,
    pub next: Option<Next>,
    pub problems: Option<Vec<Problem>>,
    pub started: Option<Result<(), crate::backend::RunRefused>>,
    pub awaited: Option<Awaited>,
    pub unseen: bool,
    pub live: Option<Task<()>>,
    pub scroll: gpui_kit::ScrollHandle,
    pub library: Option<Option<crate::backend::Library>>,
    pub scheduler_alive: Option<bool>,
}

impl Opened {
    pub fn new(id: String) -> Self {
        Self {
            id,
            runs: None,
            next: None,
            problems: None,
            started: None,
            awaited: None,
            unseen: false,
            live: None,
            scroll: gpui_kit::ScrollHandle::new(),
            library: None,
            scheduler_alive: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Awaited {
    pub after: Option<i64>,
    pub pressed: Option<snob_core::Epoch>,
    pub since: Instant,
}

impl Awaited {
    fn is(&self, run: &Run) -> bool {
        match self.pressed {
            Some(pressed) => run.started_at >= pressed,
            None => self.after.is_none_or(|after| run.id > after),
        }
    }
}

pub(crate) struct AutomationsPage {
    pub(crate) backend: Arc<dyn Backend>,
    shell: WeakEntity<Shell>,
    pub search: Entity<InputState>,
    pub automations: Vec<Automation>,
    pub loaded: bool,
    pub unreadable: bool,
    pub library_showing: crate::state::profile::Showing,
    pub running: Vec<String>,
    pub quiet: Vec<String>,
    pub open: Option<Opened>,
    pub edit: Option<Edit>,
    pub shown: Option<Stage>,
    pub left: Option<Stage>,
    pub since: Instant,
    pub drift: Drift,
    pub born: Instant,
    pub grid: Rc<RefCell<crate::state::automations::DriftingGrid>>,
    pub editor: Editor,
    pub list_scroll: gpui_kit::ScrollHandle,
    pub panel_top: [f32; 2],
    pub card_menu: Option<CardMenu>,
    pub deleting: Option<Deleting>,
    pub renaming: Option<Renaming>,
    pub cards_drawn: Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>,
    _watching: Subscription,
}

pub(crate) struct Edit {
    pub state: Editing,
    pub name: Entity<InputState>,
    pub selected: Option<snob_core::automation::NodeId>,
    pub grab: Option<Grab>,
    pub wire: Option<Wire>,
    pub said: Option<Said>,
    pub menu: Option<NodeMenu>,
    pub dialog: Option<Dialog>,
    pub leaving: Option<Leave>,
    pub _naming: Subscription,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    Unjoined(snob_core::automation::Unjoined),
    NotKept,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Grab {
    pub id: snob_core::automation::NodeId,
    pub offset: (f32, f32),
    pub from: (i32, i32),
    pub at: (i32, i32),
}

impl Grab {
    pub fn moved(&self) -> bool {
        self.at != self.from
    }
}

pub(crate) struct Editor {
    pub notifies: bool,
    pub glide: Glide,
    pub glide_since: Instant,
    pub dragging: Option<Point<Pixels>>,
    pub space: bool,
    pub ctrl: bool,
    pub focus: FocusHandle,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    pub shelf: Shelf,
    pub shelf_since: Option<Instant>,
    pub search: Option<Search>,
    pub search_closed: Option<Instant>,
    pub kinds: [FocusHandle; 4],
    pub shelf_back: FocusHandle,
    pub shelf_search: FocusHandle,
    pub shelf_scroll: gpui_kit::ScrollHandle,
    pub fitted: bool,
    pub fitted_for: Cell<gpui_kit::Size<Pixels>>,
}

pub(crate) struct Search {
    pub input: Entity<InputState>,
    pub since: Instant,
    _typing: Subscription,
}

impl Editor {
    pub(crate) fn new(has_a_trigger: bool, cx: &mut Context<AutomationsPage>) -> Self {
        let now = cx.background_executor().now();
        Self {
            glide: Glide::still(Canvas::default()),
            glide_since: now,
            dragging: None,
            space: false,
            ctrl: false,
            focus: cx.focus_handle().tab_stop(true),
            bounds: Rc::default(),
            shelf: Shelf::new(has_a_trigger),
            shelf_since: None,
            search: None,
            search_closed: None,
            kinds: std::array::from_fn(|_| cx.focus_handle()),
            shelf_back: cx.focus_handle(),
            shelf_search: cx.focus_handle(),
            shelf_scroll: gpui_kit::ScrollHandle::new(),
            fitted: true,
            fitted_for: Cell::default(),
            notifies: true,
        }
    }

    pub fn canvas_now(&self, window: &mut Window, cx: &gpui_kit::App) -> Canvas {
        let reduce = Look::now(cx).settings.reduce_motion;
        let elapsed = self.since_glide(cx);
        if self.glide.moving(elapsed, reduce) {
            crate::ui::frames::ask(window);
        }
        self.glide.at(elapsed, reduce)
    }

    fn since_glide(&self, cx: &gpui_kit::App) -> Duration {
        cx.background_executor()
            .now()
            .saturating_duration_since(self.glide_since)
    }

    pub fn canvas_here(&self, cx: &gpui_kit::App) -> Canvas {
        let reduce = Look::now(cx).settings.reduce_motion;
        self.glide.at(self.since_glide(cx), reduce)
    }

    pub(crate) fn middle(&self) -> Point<Pixels> {
        self.bounds.get().center()
    }

    pub fn under(&self, at: Point<Pixels>, cx: &gpui_kit::App) -> (f32, f32) {
        let from = at - self.middle();
        self.canvas_here(cx)
            .in_the_canvas((f32::from(from.x), f32::from(from.y)))
    }
}

impl AutomationsPage {
    pub(crate) fn new(
        backend: Arc<dyn Backend>,
        shell: WeakEntity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = Look::now(cx).tr("automations-search");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let watching = cx.subscribe_in(&search, window, |_, _, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        });
        let now = cx.background_executor().now();
        Self {
            backend,
            shell,
            search,
            automations: Vec::new(),
            loaded: false,
            unreadable: false,
            library_showing: crate::state::profile::Showing::Grid,
            running: Vec::new(),
            quiet: Vec::new(),
            open: None,
            edit: None,
            shown: None,
            left: None,
            since: now,
            drift: Drift::default(),
            born: now,
            grid: Rc::default(),
            editor: Editor::new(true, cx),
            list_scroll: gpui_kit::ScrollHandle::new(),
            panel_top: [0.0; 2],
            card_menu: None,
            deleting: None,
            renaming: None,
            cards_drawn: Rc::default(),
            _watching: watching,
        }
    }

    pub(crate) fn backend(&self) -> &Arc<dyn Backend> {
        &self.backend
    }

    pub(crate) fn shell(&self) -> &WeakEntity<Shell> {
        &self.shell
    }

    pub(crate) fn begin_the_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| shell.begin_the_automations(window, cx))
            .ok();
    }

    pub(crate) fn load_the_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        let reading = backend.automations();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(all)) = reading.await else {
                this.update(cx, |this, cx| {
                    this.unreadable = true;
                    this.loaded = true;
                    cx.notify();
                })
                .ok();
                return;
            };
            let mut running = Vec::new();
            for automation in &all {
                let runs = backend.automation_runs(automation.id.clone()).await;
                if runs.is_ok_and(|runs| runs.iter().any(|run| run.running)) {
                    running.push(automation.id.clone());
                }
            }
            let quiet = backend.quiet_automations().await.unwrap_or_default();
            this.update(cx, |this, cx| {
                this.automations = all;
                this.unreadable = false;
                this.running = running;
                this.quiet = quiet;
                this.loaded = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn refresh_from_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_the_automations(window, cx);
        if let Some(open) = &self.open {
            let id = open.id.clone();
            let automation = self.automations.iter().find(|one| one.id == id).cloned();
            self.read_the_history(id, automation, window, cx);
        }
    }

    pub(crate) fn open_a_result(
        &mut self,
        path: std::path::PathBuf,
        folder: bool,
        cx: &mut Context<Self>,
    ) {
        let target = if folder {
            path.parent().map(std::path::Path::to_path_buf)
        } else {
            Some(path)
        };
        let Some(target) = target else {
            return;
        };
        self.shell
            .update(cx, |shell, cx| shell.system.open_folder(&target, cx))
            .ok();
    }

    pub(crate) fn open_an_automation(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        act!(cx, self.backend, AppAction::AutomationOpen);
        self.show_the_automation(id, window, cx);
    }

    pub(crate) fn show_the_automation(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open = Some(Opened::new(id.clone()));
        let automation = self.automations.iter().find(|one| one.id == id).cloned();
        self.shell
            .update(cx, |shell, cx| window.focus(&shell.title, cx))
            .ok();
        self.read_the_history(id, automation, window, cx);
        cx.notify();
    }

    fn shell_live_state(&self, cx: &gpui_kit::App) -> (bool, bool) {
        self.shell
            .read_with(cx, |shell, _| {
                (*shell.shown() == Screen::Automations, shell.is_resting())
            })
            .unwrap_or((false, false))
    }

    pub(crate) fn read_the_history(
        &mut self,
        id: String,
        automation: Option<Automation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backend = self.backend.clone();
        let runs = backend.automation_runs(id.clone());
        let library = backend.automation_library(id.clone());
        let alive = backend.scheduler_alive();
        let problems = automation
            .clone()
            .map(|automation| backend.automation_problems(automation));
        let next = automation.map(|automation| backend.next_automation_run(automation));
        cx.spawn_in(window, async move |this, cx| {
            let runs = runs.await.unwrap_or_default();
            let library = library.await.ok().flatten();
            let alive = alive.await.ok();
            let next = match next {
                Some(next) => Some(next.await.ok()),
                None => None,
            };
            let problems = match problems {
                Some(problems) => problems.await.ok(),
                None => None,
            };
            this.update_in(cx, |this, window, cx| {
                let now = cx.background_executor().now();
                let Some(open) = this.open.as_mut() else {
                    return;
                };
                if open.id != id {
                    return;
                }
                let mut changed = open.runs.as_ref() != Some(&runs);
                changed |= open.library.as_ref() != Some(&library);
                open.library = Some(library);
                changed |= open.scheduler_alive != alive;
                open.scheduler_alive = alive;
                if let Some(next) = next {
                    changed |= open.next != next;
                    open.next = next;
                }
                if let Some(problems) = problems {
                    changed |= open.problems.as_ref() != Some(&problems);
                    open.problems = Some(problems);
                }
                if let Some(awaited) = open.awaited {
                    let came = runs.iter().any(|run| awaited.is(run));
                    let late = now.saturating_duration_since(awaited.since) >= START_SEEN_WITHIN;
                    if came || late {
                        open.awaited = None;
                        open.started = None;
                        open.unseen = !came;
                        changed = true;
                    }
                }
                open.runs = Some(runs);
                if changed {
                    cx.notify();
                }
                let (on_screen, resting) = this.shell_live_state(cx);
                this.keep_reading_while_live(on_screen, resting, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn live(&self, on_screen: bool, resting: bool, cx: &gpui_kit::App) -> Live {
        let open = self.open.as_ref();
        Live {
            running: open
                .and_then(|open| open.runs.as_ref())
                .is_some_and(|runs| runs.iter().any(|run| run.running)),
            waiting: open.is_some_and(|open| open.awaited.is_some()),
            shown: on_screen && self.edit.is_none() && self.open.is_some(),
            resting,
            pinned: crate::ui::now::is_fixed(cx),
        }
    }

    pub(crate) fn keep_reading_while_live(
        &mut self,
        on_screen: bool,
        resting: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reads = reads_again(self.live(on_screen, resting, cx));
        let Some(open) = self.open.as_mut() else {
            return;
        };
        if !reads {
            open.live = None;
            return;
        }
        if open.live.is_some() {
            return;
        }
        let id = open.id.clone();
        open.live = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(LIVE_READ_EVERY).await;
            this.update_in(cx, |this, window, cx| {
                let (on_screen, resting) = this.shell_live_state(cx);
                let reads = reads_again(this.live(on_screen, resting, cx));
                let Some(open) = this.open.as_mut() else {
                    return;
                };
                if open.id != id {
                    return;
                }
                if let Some(live) = open.live.take() {
                    live.detach();
                }
                if reads {
                    this.read_the_history(id, None, window, cx);
                }
            })
            .ok();
        }));
    }

    pub(crate) fn look_at_the_runs_again(
        &mut self,
        on_screen: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = on_screen && self.edit.is_none() && self.open.is_some();
        let Some(id) = self.open.as_ref().map(|open| open.id.clone()) else {
            return;
        };
        if shown {
            self.read_the_history(id, None, window, cx);
        }
    }

    pub(crate) fn stop_reading_the_runs(&mut self) {
        if let Some(open) = self.open.as_mut() {
            open.live = None;
        }
    }

    pub(crate) fn close_open_automation(&mut self, cx: &mut Context<Self>) -> bool {
        if self.open.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(crate) fn close_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_open_automation(cx) {
            self.shell
                .update(cx, |shell, cx| window.focus(&shell.title, cx))
                .ok();
        }
    }

    pub(crate) fn run_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|open| open.id.clone()) else {
            return;
        };
        let going = self.running.contains(&id)
            || self
                .open
                .as_ref()
                .and_then(|open| open.runs.as_ref())
                .is_some_and(|runs| runs.first().is_some_and(|run| run.running));
        if going {
            return;
        }
        act!(cx, self.backend, AppAction::AutomationRun);
        let runs = self.open.as_ref().and_then(|open| open.runs.as_ref());
        let awaited = Awaited {
            after: runs.and_then(|runs| runs.iter().map(|run| run.id).max()),
            pressed: runs.is_none().then(snob_core::clock::now),
            since: cx.background_executor().now(),
        };
        let starting = self.backend.run_automation(id.clone());
        cx.spawn_in(window, async move |this, cx| {
            let started = starting
                .await
                .unwrap_or(Err(crate::backend::RunRefused::Failed));
            this.update_in(cx, |this, window, cx| {
                let Some(open) = this.open.as_mut() else {
                    return;
                };
                if open.id != id {
                    return;
                }
                if started.is_ok() {
                    open.awaited = Some(awaited);
                }
                open.unseen = false;
                open.started = Some(started);
                cx.notify();
                this.read_the_history(id, None, window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn create_an_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::AutomationCreate);
        let asking = self.backend.new_automation_id();
        cx.spawn_in(window, async move |this, cx| {
            let id = asking.await.unwrap_or_default();
            this.update_in(cx, |this, window, cx| {
                if id.is_empty() {
                    let said = Look::now(cx).tr("automation-not-created");
                    this.shell.update(cx, |shell, cx| shell.tell(said, cx)).ok();
                    return;
                }
                let name = crate::state::automations::UNNAMED;
                this.open_the_editor(Automation::new(id, name), true, window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn edit_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(automation) = self
            .open
            .as_ref()
            .and_then(|open| self.automations.iter().find(|one| one.id == open.id))
            .cloned()
        else {
            return;
        };
        act!(cx, self.backend, AppAction::AutomationEdit);
        self.open_the_editor(automation, false, window, cx);
    }

    pub(crate) fn is_editing(&self) -> bool {
        self.edit.is_some()
    }

    pub(crate) fn has_an_automation_open(&self) -> bool {
        self.open.is_some() && self.edit.is_none()
    }
}

impl AutomationsPage {
    fn place_the_canvas(
        &mut self,
        to: impl FnOnce(Canvas, Point<Pixels>) -> Canvas,
        glides: bool,
        cx: &mut Context<Self>,
    ) {
        let reduce = Look::now(cx).settings.reduce_motion;
        let now = cx.background_executor().now();
        let editor = &mut self.editor;
        let elapsed = now.saturating_duration_since(editor.glide_since);
        let from = editor.glide.at(elapsed, reduce);
        editor.fitted = false;
        let to = to(from, editor.middle());
        editor.glide = if glides {
            Glide { from, to }
        } else {
            Glide::still(to)
        };
        editor.glide_since = now;
        if let Some(wire) = self.edit.as_mut().and_then(|edit| edit.wire.as_mut()) {
            wire.snapped = None;
        }
        cx.notify();
    }

    pub(crate) fn fit_the_canvas(&mut self, glides: bool, cx: &mut Context<Self>) {
        let bounds = self.editor.bounds.get();
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return;
        }
        let content = self
            .edit
            .as_ref()
            .and_then(|edit| crate::state::automations::content_of(edit.state.automation()));
        let scale = Look::now(cx).settings.text_scale();
        let target = crate::state::automations::fitting(content, size, scale);
        self.editor.fitted_for.set(bounds.size);
        self.place_the_canvas(|_, _| target, glides, cx);
        self.editor.fitted = true;
    }

    pub(crate) fn show_a_step_put(&mut self, at: (i32, i32), cx: &mut Context<Self>) {
        if self.editor.fitted {
            self.fit_the_canvas(true, cx);
            return;
        }
        let bounds = self.editor.bounds.get();
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        if size.0 <= 0.0 || size.1 <= 0.0 {
            return;
        }
        let scale = Look::now(cx).settings.text_scale();
        let shown = |canvas, _| crate::state::automations::showing(canvas, at, size, scale);
        self.place_the_canvas(shown, true, cx);
    }

    pub(crate) fn fit_the_canvas_if_untouched(&mut self, cx: &mut Context<Self>) {
        if self.editor.fitted {
            self.fit_the_canvas(false, cx);
        }
    }

    pub(crate) fn zoom_the_canvas(&mut self, change: fn(Canvas) -> Canvas, cx: &mut Context<Self>) {
        self.place_the_canvas(|canvas, _| change(canvas), true, cx);
    }

    pub(crate) fn wheel_the_canvas(&mut self, by: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
        let factor = crate::state::automations::wheel_factor(by);
        self.place_the_canvas(
            |canvas, middle| {
                let from = at - middle;
                canvas.zoomed_at(factor, (f32::from(from.x), f32::from(from.y)))
            },
            false,
            cx,
        );
    }

    pub(crate) fn pan_the_canvas(&mut self, by: (f32, f32), glides: bool, cx: &mut Context<Self>) {
        self.place_the_canvas(|canvas, _| canvas.panned(by), glides, cx);
    }

    pub(crate) fn press_on_the_canvas(
        &mut self,
        at: Point<Pixels>,
        moves: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .edit
            .as_ref()
            .is_some_and(|edit| edit.grab.is_some() || edit.wire.is_some())
        {
            return;
        }
        window.focus(&self.editor.focus, cx);
        let moves = moves || self.editor.space;
        if moves {
            self.editor.dragging = Some(at);
        }
        if let Some(edit) = &mut self.edit {
            edit.selected = None;
            edit.said = None;
        }
        cx.notify();
    }

    pub(crate) fn point_on_the_canvas(
        &mut self,
        at: Point<Pixels>,
        ctrl: bool,
        cx: &mut Context<Self>,
    ) {
        let world = self.editor.under(at, cx);
        let zoom = self.editor.canvas_here(cx).zoom();
        let editor = &mut self.editor;
        let changed = editor.ctrl != ctrl;
        editor.ctrl = ctrl;
        if let Some(was) = editor.dragging {
            editor.dragging = Some(at);
            let by = at - was;
            self.pan_the_canvas((f32::from(by.x), f32::from(by.y)), false, cx);
            return;
        }
        let mut moved = changed;
        if let Some(edit) = &mut self.edit {
            if let Some(grab) = &mut edit.grab {
                let next = (
                    (world.0 - grab.offset.0).round() as i32,
                    (world.1 - grab.offset.1).round() as i32,
                );
                moved |= next != grab.at;
                grab.at = next;
            }
            if let Some(from) = edit.wire.map(|wire| wire.from) {
                let inputs = inputs_for(edit.state.automation(), from);
                if let Some(wire) = &mut edit.wire {
                    wire.to = world;
                    wire.snapped = snapped(world, &inputs, wire.snapped, zoom);
                    moved = true;
                }
            }
        }
        if moved {
            cx.notify();
        }
    }

    pub(crate) fn let_go_of_the_canvas(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let mut changed = self.editor.dragging.take().is_some();
        let world = self.editor.under(at, cx);
        let Some(edit) = &mut self.edit else {
            if changed {
                cx.notify();
            }
            return;
        };
        let (grab, wire) = (edit.grab.take(), edit.wire.take());
        changed |= grab.is_some() || wire.is_some();
        let mut saves = false;
        if let Some(grab) = grab.filter(Grab::moved) {
            saves |= edit.state.move_to(grab.id, grab.at);
        }
        if let Some(wire) = wire
            && let Some(to) = wire.snapped.or_else(|| {
                crate::state::automations::step_at(edit.state.automation(), world, Some(wire.from))
            })
        {
            match edit.state.connect(wire.from, to) {
                Ok(()) => saves = true,
                Err(why) => edit.said = Some(Said::Unjoined(why)),
            }
        }
        if saves {
            self.keep_the_copy(cx);
        }
        if changed {
            cx.notify();
        }
    }

    pub(crate) fn hold_space_on_the_canvas(&mut self, held: bool, cx: &mut Context<Self>) {
        if self.editor.space != held {
            self.editor.space = held;
            cx.notify();
        }
    }

    pub(crate) fn enter_the_steps(
        &mut self,
        steps: Steps,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let editor = &mut self.editor;
        if editor.shelf.enter(steps.kind()) {
            editor.shelf_since = Some(now);
            editor.search = None;
            window.focus(&editor.shelf_back, cx);
            cx.notify();
        }
    }

    pub(crate) fn back_to_the_kinds(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = cx.background_executor().now();
        let editor = &mut self.editor;
        let left = match editor.shelf.at() {
            crate::state::shelf::At::In(kind) => Steps::of(kind),
            crate::state::shelf::At::Kinds => return false,
        };
        if !editor.shelf.back() {
            return false;
        }
        editor.shelf_since = Some(now);
        editor.search = None;
        window.focus(&editor.kinds[left.at()], cx);
        cx.notify();
        true
    }

    pub(crate) fn toggle_the_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.search.is_some() {
            self.close_the_search(window, cx);
            return;
        }
        let placeholder = Look::now(cx).tr("editor-shelf-search-hint");
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let typing = cx.subscribe_in(&input, window, |_, _, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                cx.notify();
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let now = cx.background_executor().now();
        self.editor.search = Some(Search {
            input,
            since: now,
            _typing: typing,
        });
        cx.notify();
    }

    pub(crate) fn close_the_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.forget_the_search(cx) {
            return false;
        }
        window.focus(&self.editor.shelf_search, cx);
        true
    }

    pub(crate) fn close_the_search_away(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let field = self
            .editor
            .search
            .as_ref()
            .map(|search| search.input.read(cx).focus_handle(cx));
        if !self.forget_the_search(cx) {
            return false;
        }
        cx.defer_in(window, move |page, window, cx| {
            let lost = window
                .focused(cx)
                .is_none_or(|now| field.as_ref() == Some(&now));
            if lost {
                window.focus(&page.editor.shelf_search, cx);
            }
        });
        true
    }

    fn forget_the_search(&mut self, cx: &mut Context<Self>) -> bool {
        let now = cx.background_executor().now();
        if self.editor.search.take().is_none() {
            return false;
        }
        self.editor.search_closed = Some(now);
        cx.notify();
        true
    }
}

impl Shell {
    pub(crate) fn begin_the_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pk) = self.active().map(|account| account.named.pk) else {
            return;
        };
        act!(cx, self.backend(), AppAction::AutomationsBegin);
        if self.introduced.begun(pk) {
            self.backend().remember_introduced(pk);
        }
        window.focus(&self.title, cx);
        cx.notify();
    }

    pub(crate) fn look_at_the_runs_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.automations.clone() else {
            return;
        };
        let on_screen = *self.shown() == Screen::Automations;
        page.update(cx, |page, cx| {
            page.look_at_the_runs_again(on_screen, window, cx)
        });
    }

    pub(crate) fn stop_reading_the_runs(&mut self, cx: &mut gpui_kit::App) {
        if let Some(page) = &self.automations {
            page.update(cx, |page, _| page.stop_reading_the_runs());
        }
    }

    pub(crate) fn keep_reading_while_live(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.automations.clone() else {
            return;
        };
        let on_screen = *self.shown() == Screen::Automations;
        let resting = self.is_resting();
        page.update(cx, |page, cx| {
            page.keep_reading_while_live(on_screen, resting, window, cx);
        });
    }

    pub(crate) fn close_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.automations.clone() else {
            return;
        };
        if page.update(cx, |page, cx| page.close_open_automation(cx)) {
            self.sync_automations_flags(cx);
            window.focus(&self.title, cx);
        }
    }

    pub(crate) fn close_the_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.automations.clone() else {
            return false;
        };
        page.update(cx, |page, cx| page.close_the_search(window, cx))
    }

    pub(crate) fn back_to_the_kinds(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.automations.clone() else {
            return false;
        };
        page.update(cx, |page, cx| page.back_to_the_kinds(window, cx))
    }

    pub(crate) fn is_editing(&self) -> bool {
        self.automations_editing
    }

    pub(crate) fn has_an_automation_open(&self) -> bool {
        self.automations_open
    }
}
