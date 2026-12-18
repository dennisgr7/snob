//! The automations section while it is shown: what its stages hold between
//! two frames (the list's search, an automation's page, the editor's canvas
//! and what is open over it, where the grid behind the introduction has
//! drifted to and its buffers), and what the person does there. What is
//! shown is decided in `state::automations`, the editor's copy and its undo
//! in `state::editing`; this keeps them and acts on them, and
//! `screens::automations` draws it.
//!
//! **The editor saves instantly**: every change asks the backend to keep
//! the copy (`Shell::keep_the_copy`), **one request at a time**
//! (`state::editing::Saves`, held by the shell so that what is asked
//! while the section is left still goes out in order). **Nothing here
//! runs an automation but "Run now"**, which starts `snob watch once` as
//! the engine does.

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

/// The editor's four kinds of steps, in the order its panel lists them.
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

    /// The kind of step these are.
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

    /// What the panel offers of this kind.
    pub fn items(self) -> Vec<Item> {
        match self {
            Self::Triggers => vec![Item::Schedule, Item::Manual],
            Self::Actions => Read::all().into_iter().map(Item::Read).collect(),
            // "Only what changed" is the action's setting: a filter of it,
            // drawn before, is still shown and can be taken off.
            Self::Filters => Only::ALL
                .into_iter()
                .filter(|only| *only != Only::Changes)
                .map(Item::Filter)
                .collect(),
            Self::Outputs => vec![Item::Webhook, Item::Notify],
        }
    }
}

/// What the panel offers, and what a step on the canvas is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Schedule,
    Manual,
    Read(Read),
    Filter(Only),
    Webhook,
    /// A notification on this computer: offered and marked as not available
    /// where the system shows none snob can send (`Editor::notifies`).
    Notify,
}

impl Item {
    /// The item a step is.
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

    /// The message of its name; its note is the same with `-note`.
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

    /// The step it puts on the canvas, as good as it can be before
    /// anything is said: a schedule every day, a manual trigger, an action as
    /// the account in use unless it is about another. None for what is not
    /// there yet.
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

/// How often an open page reads its runs again while one goes.
pub const LIVE_READ_EVERY: Duration = Duration::from_secs(2);

/// How long a run started by "Run now" is waited for in the history before
/// the page says it never showed up.
pub const START_SEEN_WITHIN: Duration = Duration::from_secs(30);

/// What an automation's page holds while it is open.
pub(crate) struct Opened {
    pub id: String,
    /// Its history, newest first: none until it is read.
    pub runs: Option<Vec<Run>>,
    /// When it is next due, once asked.
    pub next: Option<Next>,
    /// What keeps it from running, once asked: "Run now" is offered only
    /// when nothing does.
    pub problems: Option<Vec<Problem>>,
    /// Whether "Run now" was pressed, and how it went: said until its run
    /// shows up.
    pub started: Option<Result<(), crate::backend::RunRefused>>,
    /// The run "Run now" started, until it shows up in the history.
    pub awaited: Option<Awaited>,
    /// Whether the run "Run now" started never showed up.
    pub unseen: bool,
    /// The next read of its runs, while one goes or is awaited: dropped
    /// with the page.
    pub live: Option<Task<()>>,
    /// What scrolls its history and its flow.
    pub scroll: gpui_kit::ScrollHandle,
    /// What it kept of its runs, once read: `Some(None)` when it could not
    /// be.
    pub library: Option<Option<crate::backend::Library>>,
    /// Whether anything runs the schedules now, once asked: a run due
    /// without one waits until snob is running.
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

/// A run "Run now" started, not yet in the history: the newest run kept
/// when it was pressed, and when, by the executor's clock.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Awaited {
    pub after: Option<i64>,
    /// When it was pressed before the history was read: then a run that
    /// started since is the one awaited.
    pub pressed: Option<snob_core::Epoch>,
    pub since: Instant,
}

impl Awaited {
    /// Whether `run` is the one awaited.
    fn is(&self, run: &Run) -> bool {
        match self.pressed {
            Some(pressed) => run.started_at >= pressed,
            None => self.after.is_none_or(|after| run.id > after),
        }
    }
}

/// The section while it is shown. **Goes with the screen**: what was typed
/// in the search and the canvas of an automation not created go with it.
pub(crate) struct AutomationsPage {
    pub(crate) backend: Arc<dyn Backend>,
    shell: WeakEntity<Shell>,
    pub search: Entity<InputState>,
    /// The automations listed, once read.
    pub automations: Vec<Automation>,
    pub loaded: bool,
    /// How an automation's library is shown: a grid of squares with their
    /// pictures, or a list, as chosen last in this run.
    pub library_showing: crate::state::profile::Showing,
    /// Those of them with a run going when they were read, by id.
    pub running: Vec<String>,
    /// The automations whose runs no notification tells of
    /// (`state::notices`): the menu of a card shows which, and changes it.
    pub quiet: Vec<String>,
    /// The automation whose page is open.
    pub open: Option<Opened>,
    /// The automation the editor holds, when it is open.
    pub edit: Option<Edit>,
    /// The stage drawn on the last frame, the one before it, and since when
    /// the one drawn is, by the executor's clock: a stage comes in as a
    /// screen does.
    pub shown: Option<Stage>,
    pub left: Option<Stage>,
    pub since: Instant,
    /// The grid behind the introduction: how far it has drifted, on a
    /// clock that starts with the page, and its strokes kept between frames.
    pub drift: Drift,
    pub born: Instant,
    pub grid: Rc<RefCell<crate::state::automations::DriftingGrid>>,
    pub editor: Editor,
    /// What scrolls the list of automations.
    pub list_scroll: gpui_kit::ScrollHandle,
    /// The radii of the panel's top corners on the frame being drawn, which
    /// the heading over the top of a stage takes.
    pub panel_top: [f32; 2],
    /// The menu of a card, the question deleting asks and the dialog that
    /// renames, while one is open (`automations_menu`).
    pub card_menu: Option<CardMenu>,
    pub deleting: Option<Deleting>,
    pub renaming: Option<Renaming>,
    /// Where each card was last drawn, by its automation's id: what a menu
    /// opened by a key opens under.
    pub cards_drawn: Rc<std::cell::RefCell<std::collections::HashMap<String, Bounds<Pixels>>>>,
    _watching: Subscription,
}

/// The automation the editor holds, and what is going on over its canvas.
pub(crate) struct Edit {
    pub state: Editing,
    /// The name's field: what is typed in it renames the automation.
    pub name: Entity<InputState>,
    pub selected: Option<snob_core::automation::NodeId>,
    /// A step being moved, and an arrow being drawn.
    pub grab: Option<Grab>,
    pub wire: Option<Wire>,
    /// Why the last arrow was refused, or the last save failed.
    pub said: Option<Said>,
    pub menu: Option<NodeMenu>,
    pub dialog: Option<Dialog>,
    pub leaving: Option<Leave>,
    pub _naming: Subscription,
}

/// What the editor says under the canvas: a refusal, or a failure to keep,
/// whose why is in the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    Unjoined(snob_core::automation::Unjoined),
    NotKept,
}

/// A step being moved: where it was picked up, in its own units, and
/// where it is now.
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

/// The editor's canvas and its panel of steps.
pub(crate) struct Editor {
    /// Whether this computer shows the notifications of "Notify me": the
    /// panel marks it as not available where it does not.
    pub notifies: bool,
    /// Where the canvas is, and where a button sent it from and when.
    pub glide: Glide,
    pub glide_since: Instant,
    /// Where the pointer was while the canvas is dragged.
    pub dragging: Option<Point<Pixels>>,
    /// Whether the space bar is held, or Ctrl was under the pointer when it
    /// last moved: either way a drag with the left button moves the canvas.
    pub space: bool,
    pub ctrl: bool,
    /// The canvas, focused by a click on it so that its keys reach it.
    pub focus: FocusHandle,
    /// Where the canvas was last drawn, which the pointer is measured from.
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The panel of steps: what it shows, and since when it shows it.
    pub shelf: Shelf,
    pub shelf_since: Option<Instant>,
    /// The search in the steps of one kind, while it is open, over the
    /// panel's title; and when it last closed, which gives the title back.
    pub search: Option<Search>,
    pub search_closed: Option<Instant>,
    /// Each kind's way in, the way back to them and the magnifier: where
    /// focus goes as the panel moves.
    pub kinds: [FocusHandle; 4],
    pub shelf_back: FocusHandle,
    pub shelf_search: FocusHandle,
    /// The panel's scrolling, where the window is too low for it whole.
    pub shelf_scroll: gpui_kit::ScrollHandle,
    /// **Whether the canvas still shows what it was fitted to**: it is
    /// fitted again when the window changes size, until the person moves
    /// or zooms it.
    pub fitted: bool,
    /// How big the canvas was when it was last fitted.
    pub fitted_for: Cell<gpui_kit::Size<Pixels>>,
}

/// The search in the panel's steps: its field, and since when it is open.
pub(crate) struct Search {
    pub input: Entity<InputState>,
    pub since: Instant,
    _typing: Subscription,
}

impl Editor {
    /// **Held at the triggers** for an automation that has none
    /// (`state::shelf`).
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

    /// Where the canvas is now, asking for the next frame while a button's
    /// glide goes on.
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

    /// Where the canvas is now, without asking for a frame.
    pub fn canvas_here(&self, cx: &gpui_kit::App) -> Canvas {
        let reduce = Look::now(cx).settings.reduce_motion;
        self.glide.at(self.since_glide(cx), reduce)
    }

    /// The center of the canvas on the window.
    pub(crate) fn middle(&self) -> Point<Pixels> {
        self.bounds.get().center()
    }

    /// The point of the canvas under `at`, a point of the window.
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

    /// "Get started": the introduction is not shown to the account in use
    /// again, here or after a restart.
    pub(crate) fn begin_the_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| shell.begin_the_automations(window, cx))
            .ok();
    }

    /// Reads the automations kept, for the list, and which of them have a
    /// run going: all from files, nothing sent.
    pub(crate) fn load_the_automations(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        let reading = backend.automations();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(all) = reading.await else {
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
                this.running = running;
                this.quiet = quiet;
                this.loaded = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Refreshes the list and any open automation page from local files alone
    /// (zero Instagram requests), for example after waking from sleep or
    /// reconnecting to the network.
    pub(crate) fn refresh_from_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_the_automations(window, cx);
        if let Some(open) = &self.open {
            let id = open.id.clone();
            let automation = self.automations.iter().find(|one| one.id == id).cloned();
            self.read_the_history(id, automation, window, cx);
        }
    }

    /// Opens a result of the open automation's library in the system's
    /// viewer, or with `folder` the folder that holds it.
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

    /// A press on an automation of the list: its page, its history read.
    pub(crate) fn open_an_automation(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        act!(cx, self.backend, AppAction::AutomationOpen);
        self.show_the_automation(id, window, cx);
    }

    /// The page of the automation `id`, its history read.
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

    /// Reads an open automation's runs, and when it is next due when
    /// `automation` is handed in; and reads them again shortly while one
    /// goes (`state::automations::reads_again`). **Drawn again only when
    /// something changed**, so a run that goes on keeps nothing moving.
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

    /// What decides whether the open page reads its runs again.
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

    /// Reads the open page's runs again in [`LIVE_READ_EVERY`], once, while
    /// one goes or is awaited; each read decides on the next.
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

    /// The window looked at again: the open page reads its runs, which a
    /// run started meanwhile, here or by the command line, shows in.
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

    /// The app rests: no read of the runs waits on a timer.
    pub(crate) fn stop_reading_the_runs(&mut self) {
        if let Some(open) = self.open.as_mut() {
            open.live = None;
        }
    }

    /// Closes an open automation's page without touching `Shell`.
    pub(crate) fn close_open_automation(&mut self, cx: &mut Context<Self>) -> bool {
        if self.open.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    /// The way back from an automation's page to the list.
    pub(crate) fn close_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_open_automation(cx) {
            self.shell
                .update(cx, |shell, cx| window.focus(&shell.title, cx))
                .ok();
        }
    }

    /// "Run now": the engine starts the automation apart from this program.
    pub(crate) fn run_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|open| open.id.clone()) else {
            return;
        };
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

    /// "Create": a new automation, named as the editor names one, open on
    /// an empty canvas at its own size. **Nothing is kept until something
    /// is done to it.**
    pub(crate) fn create_an_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::AutomationCreate);
        let asking = self.backend.new_automation_id();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(id) = asking.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let name = crate::state::automations::UNNAMED;
                this.open_the_editor(Automation::new(id, name), true, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// The pencil of an automation's page: its editor.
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

    /// Whether the editor is open: what Escape closes when nothing else
    /// is.
    pub(crate) fn is_editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Whether an automation's page is open: what Escape closes when the
    /// editor is not.
    pub(crate) fn has_an_automation_open(&self) -> bool {
        self.open.is_some() && self.edit.is_none()
    }
}

impl AutomationsPage {
    /// Moves the canvas to `to`: at once, or with `glides` from where it
    /// is, as a button does.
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
        // The canvas moved under a still pointer: an arrow being drawn
        // sticks again only once the pointer moves.
        if let Some(wire) = self.edit.as_mut().and_then(|edit| edit.wire.as_mut()) {
            wire.snapped = None;
        }
        cx.notify();
    }

    /// The canvas moved and zoomed to show every step in what the panel
    /// leaves, at once or gliding. Nothing happens before the canvas has
    /// been drawn once, which is what tells how big it is.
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

    /// Brings a step just put at `at` into sight, gliding: the canvas fitted
    /// again when it is still as it was fitted, and otherwise moved the
    /// least that shows the step. **A step is never put where it cannot be
    /// seen**: the first of an empty automation goes a column and a half
    /// left of the middle, past the edge of a narrow window.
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

    /// Fits the canvas again when it is still as it was fitted: what a
    /// first drawing and a window that changed size ask for.
    pub(crate) fn fit_the_canvas_if_untouched(&mut self, cx: &mut Context<Self>) {
        if self.editor.fitted {
            self.fit_the_canvas(false, cx);
        }
    }

    /// A press of one of the zoom's buttons.
    pub(crate) fn zoom_the_canvas(&mut self, change: fn(Canvas) -> Canvas, cx: &mut Context<Self>) {
        self.place_the_canvas(|canvas, _| change(canvas), true, cx);
    }

    /// The wheel turned by `by` logical pixels over the canvas at `at`, on
    /// the window.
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

    /// Moves the canvas by `by` logical pixels, at once or gliding.
    pub(crate) fn pan_the_canvas(&mut self, by: (f32, f32), glides: bool, cx: &mut Context<Self>) {
        self.place_the_canvas(|canvas, _| canvas.panned(by), glides, cx);
    }

    /// A press on the canvas itself: focus comes to it, nothing is chosen
    /// any more, and a drag starts when it is one that moves it.
    pub(crate) fn press_on_the_canvas(
        &mut self,
        at: Point<Pixels>,
        moves: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A press on a step, or on the handle an arrow starts from, has
        // been taken by it already.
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

    /// The pointer moved over the canvas to `at`, with Ctrl held or not:
    /// the canvas moves with it, or the step or the arrow that is held.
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

    /// The button was let go over, or away from, the canvas at `at`: the
    /// canvas stops moving, a step is put where it was dropped, and an
    /// arrow is drawn to the input it sticks to, else to the step it was
    /// let go on.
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

    /// The space bar held or let go over the canvas.
    pub(crate) fn hold_space_on_the_canvas(&mut self, held: bool, cx: &mut Context<Self>) {
        if self.editor.space != held {
            self.editor.space = held;
            cx.notify();
        }
    }

    /// Into a kind of step in the panel, its way back focused.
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

    /// Back to the kinds of step, the one just left focused. Whether it
    /// went: never while the panel is held at the triggers.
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

    /// The search in the steps shown, opened and focused, or closed and
    /// emptied.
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

    /// Closes the search in the panel, focus back on its magnifier. Whether
    /// there was one open.
    pub(crate) fn close_the_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.forget_the_search(cx) {
            return false;
        }
        window.focus(&self.editor.shelf_search, cx);
        true
    }

    /// Closes the search in the panel after a press elsewhere, **leaving
    /// focus to what was pressed**, or on the magnifier when what was
    /// pressed takes none. Whether there was one open.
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
        // Once the press has given focus to what takes it.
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

    /// The search in the panel closed, and when, which gives the title
    /// back. Whether there was one open.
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
    /// "Get started": the introduction is not shown to the account in use
    /// again, here or after a restart.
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

    /// The window looked at again: the open page reads its runs, which a
    /// run started meanwhile, here or by the command line, shows in.
    pub(crate) fn look_at_the_runs_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.automations.clone() else {
            return;
        };
        let on_screen = *self.shown() == Screen::Automations;
        page.update(cx, |page, cx| {
            page.look_at_the_runs_again(on_screen, window, cx)
        });
    }

    /// The app rests: no read of the runs waits on a timer.
    pub(crate) fn stop_reading_the_runs(&mut self, cx: &mut gpui_kit::App) {
        if let Some(page) = &self.automations {
            page.update(cx, |page, _| page.stop_reading_the_runs());
        }
    }

    /// Reads the open page's runs again while one goes or is awaited.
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

    /// The way back from an automation's page to the list.
    pub(crate) fn close_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.automations.clone() else {
            return;
        };
        if page.update(cx, |page, cx| page.close_open_automation(cx)) {
            self.sync_automations_flags(cx);
            window.focus(&self.title, cx);
        }
    }

    /// Closes the search in the panel, focus back on its magnifier. Whether
    /// there was one open.
    pub(crate) fn close_the_search(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.automations.clone() else {
            return false;
        };
        page.update(cx, |page, cx| page.close_the_search(window, cx))
    }

    /// Back to the kinds of step, the one just left focused.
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

    /// Whether the editor is open: what Escape closes when nothing else
    /// is.
    pub(crate) fn is_editing(&self) -> bool {
        self.automations_editing
    }

    /// Whether an automation's page is open: what Escape closes when the
    /// editor is not.
    pub(crate) fn has_an_automation_open(&self) -> bool {
        self.automations_open
    }
}
