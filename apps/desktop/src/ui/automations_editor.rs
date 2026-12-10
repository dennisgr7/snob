//! What the editor's person does with the automation it holds: puts steps
//! on the canvas, moves and joins them, undoes, configures one in a dialog,
//! and leaves, asked first when what is left cannot run.
//!
//! **Every change is kept at once** (`Shell::keep_the_copy`), and what is
//! asked on leaving is `Editing::leaving`. **A press on the rail or a
//! command that would leave the editor is held until that question is
//! answered** (`Shell::guard_the_editor`).

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, Context, Entity, FocusHandle, Pixels, Point, ScrollHandle, Subscription, Window,
};
use snob_core::automation::{NodeId, Only, Problem, Step, WebhookFormat};

use super::automations::{AutomationsPage, Edit, Grab, Item, Opened, Said};
use super::look::Look;
use super::shell::Shell;
use crate::backend::{Account, Automation};
use crate::state::editing::{Discard, Leaving, Order, suggested_place};
use crate::state::flow::Event;
use crate::state::schedule::{Advanced, Choices, MOST_COUNT, ScheduleForm};
use crate::state::steps::{
    ActionForm, MOST_SUGGESTED, SUGGESTED_AFTER, Suggestion, WebhookForm, suggested, wanted,
};
use crate::ui::input::act;
use crate::ui::parts::Select;
use snob_core::automation::VideoQuality;
use snob_core::telemetry::AppAction;

/// An arrow being drawn: from which step, to where the pointer is, in the
/// canvas's own units, and the input it sticks to
/// (`state::automations::snapped`), which a release joins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Wire {
    pub from: NodeId,
    pub to: (f32, f32),
    pub snapped: Option<NodeId>,
}

/// The small menu of a step, open where the press was. **It is kept at a
/// point of the canvas**, so it stays by its step when the canvas is
/// fitted again or the window changes size.
pub(crate) struct NodeMenu {
    pub id: NodeId,
    pub on: (f32, f32),
    pub focus: FocusHandle,
    /// Its first item's, which a key that opened it focuses.
    pub first: FocusHandle,
    /// Its items' scrolling, where the window has too little room for them.
    pub scroll: ScrollHandle,
}

/// The question asked on leaving what cannot run.
pub(crate) struct Leave {
    pub problems: Vec<Problem>,
    pub scroll: ScrollHandle,
    /// Where the person was going when the question came: done after a
    /// discard.
    pub then: Option<Event>,
    pub focus: FocusHandle,
    pub cancel: FocusHandle,
}

/// A row of a webhook's headers.
pub(crate) struct HeaderRow {
    pub name: Entity<InputState>,
    pub value: Entity<InputState>,
    _watching: [Subscription; 2],
}

/// A time of day typed in a schedule's dialog.
pub(crate) struct TimeRow {
    pub input: Entity<InputState>,
    _watching: Subscription,
}

/// `watch.toml`'s fields, typed in a schedule's Advanced.
pub(crate) struct AdvancedFields {
    pub every: Entity<InputState>,
    pub on: Entity<InputState>,
    pub at: Entity<InputState>,
    pub months: Entity<InputState>,
    pub days: Entity<InputState>,
    pub cron: Entity<InputState>,
    pub jitter: Entity<InputState>,
}

impl AdvancedFields {
    fn all(&self) -> [&Entity<InputState>; 7] {
        [
            &self.every,
            &self.on,
            &self.at,
            &self.months,
            &self.days,
            &self.cron,
            &self.jitter,
        ]
    }
}

/// A schedule's dialog: what is chosen, and the fields what is typed is
/// read from.
pub(crate) struct ScheduleFields {
    pub form: ScheduleForm,
    pub count: Entity<InputState>,
    pub times: Vec<TimeRow>,
    pub advanced: AdvancedFields,
    /// The month every few months starts from.
    pub first_month: Select,
    _watching: Vec<Subscription>,
}

/// The accounts suggested under an action's username as it is typed: what
/// the account in use already knows, **read from its database, nothing
/// sent** (`Backend::known_accounts`).
pub(crate) struct Suggesting {
    /// The accounts found for what was typed when they were asked for.
    pub found: Vec<Account>,
    pub open: bool,
    /// Where the field was last drawn: the list opens under it.
    pub field: Rc<Cell<Bounds<Pixels>>>,
    /// The focus of each row, in the order they are drawn.
    pub rows: Vec<FocusHandle>,
    /// How many times the name changed: an answer to an older change is
    /// dropped.
    pub edits: u64,
    /// The list's scrolling, where the window has too little room for it.
    pub scroll: ScrollHandle,
}

impl Suggesting {
    fn new() -> Self {
        Self {
            found: Vec::new(),
            open: false,
            field: Rc::default(),
            rows: Vec::new(),
            edits: 0,
            scroll: ScrollHandle::new(),
        }
    }

    /// The rows for `typed`, from what was found.
    pub fn rows_for(&self, typed: &str) -> Vec<Suggestion> {
        suggested(
            typed,
            self.found
                .iter()
                .map(|account| account.named.username.as_deref()),
        )
    }
}

/// What a dialog asks for, which depends on the step.
pub(crate) enum Fields {
    Schedule(Box<ScheduleFields>),
    Action {
        form: ActionForm,
        username: Entity<InputState>,
        save_to: Entity<InputState>,
        suggest: Box<Suggesting>,
    },
    Filter {
        only: Only,
    },
    Webhook {
        url: Entity<InputState>,
        format: WebhookFormat,
        heartbeat: bool,
        headers: Vec<HeaderRow>,
        /// The token and the signing key, typed hidden; kept in the
        /// keyring, never in the automation's file.
        secrets: Box<SecretFields>,
    },
}

/// A webhook's secrets as the dialog asks for them.
pub(crate) struct SecretFields {
    pub token: Entity<InputState>,
    pub signing_key: Entity<InputState>,
    /// What the keyring keeps already, once asked.
    pub kept: crate::backend::WebhookSecrets,
    /// Whether both are to be taken out of the keyring.
    pub forget: bool,
}

/// A step's configuration, open over the window.
pub(crate) struct Dialog {
    pub node: NodeId,
    pub fields: Fields,
    pub scroll: ScrollHandle,
    /// The thing asked that focus was last brought into sight in, by its
    /// place among them, and how big the dialog's body was then: brought
    /// there once, so it can be scrolled away.
    pub in_sight: Cell<Option<(usize, gpui_kit::Size<Pixels>)>>,
    pub focus: FocusHandle,
    pub cancel: FocusHandle,
    _watching: Vec<Subscription>,
}

impl Dialog {
    /// The schedule as chosen, with what is typed in its fields.
    pub fn schedule_form(&self, cx: &gpui_kit::App) -> Option<ScheduleForm> {
        let Fields::Schedule(fields) = &self.fields else {
            return None;
        };
        let text = |field: &Entity<InputState>| field.read(cx).value().to_string();
        let advanced = &fields.advanced;
        let mut form = fields.form.clone();
        form.typed.count = text(&fields.count);
        form.typed.times = fields.times.iter().map(|row| text(&row.input)).collect();
        form.typed.advanced = Advanced {
            every: text(&advanced.every),
            on: text(&advanced.on),
            at: text(&advanced.at),
            months: text(&advanced.months),
            days: text(&advanced.days),
            cron: text(&advanced.cron),
            jitter: text(&advanced.jitter),
        };
        Some(form)
    }

    pub fn action_form(&self, cx: &gpui_kit::App) -> Option<ActionForm> {
        let Fields::Action {
            form,
            username,
            save_to,
            ..
        } = &self.fields
        else {
            return None;
        };
        Some(form.typed(
            username.read(cx).value().to_string(),
            save_to.read(cx).value().to_string(),
        ))
    }

    pub fn webhook_form(&self, cx: &gpui_kit::App) -> Option<WebhookForm> {
        let Fields::Webhook {
            url,
            format,
            heartbeat,
            headers,
            ..
        } = &self.fields
        else {
            return None;
        };
        Some(WebhookForm {
            url: url.read(cx).value().to_string(),
            format: *format,
            heartbeat: *heartbeat,
            headers: headers
                .iter()
                .map(|row| {
                    (
                        row.name.read(cx).value().to_string(),
                        row.value.read(cx).value().to_string(),
                    )
                })
                .collect(),
        })
    }

    /// The step the dialog would make of what is typed, with the moment
    /// and the reader an action needs.
    pub fn step(
        &self,
        before: &Step,
        in_use: Option<snob_core::Pk>,
        now: snob_core::Epoch,
        cx: &gpui_kit::App,
    ) -> Option<Step> {
        if let Some(form) = self.schedule_form(cx) {
            return form.spec().ok().map(|when| Step::Schedule { when });
        }
        if let Some(form) = self.action_form(cx) {
            let account = match before {
                Step::Read { account, .. } => account.as_ref(),
                _ => None,
            };
            return Some(form.step(account, in_use, now));
        }
        if let Fields::Filter { only } = &self.fields {
            return Some(Step::Filter { only: *only });
        }
        self.webhook_form(cx).map(|form| form.step())
    }
}

/// A time of day to type, with `text` in it.
fn time_row(
    text: &str,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<AutomationsPage>,
) -> TimeRow {
    let (input, watching) = field(text, look.tr("schedule-time-hint"), window, cx);
    TimeRow {
        input,
        _watching: watching,
    }
}

/// The fields of a schedule's dialog, holding what `form` has typed, and
/// the field focus goes to first: the one its frequency starts with.
fn schedule_fields(
    form: ScheduleForm,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<AutomationsPage>,
) -> (ScheduleFields, Entity<InputState>) {
    use crate::state::schedule::{DayMode, Frequency};
    let mut watching = Vec::new();
    let mut text = |text: &str,
                    placeholder: String,
                    window: &mut Window,
                    cx: &mut Context<AutomationsPage>| {
        let (input, sub) = field(text, placeholder, window, cx);
        watching.push(sub);
        input
    };
    let typed = form.typed.clone();
    let typed_in = &typed.advanced;
    let count = text(&typed.count, String::new(), window, cx);
    let advanced = AdvancedFields {
        every: text(&typed_in.every, look.tr("schedule-every-hint"), window, cx),
        on: text(&typed_in.on, look.tr("schedule-on-hint"), window, cx),
        at: text(&typed_in.at, look.tr("schedule-at-hint"), window, cx),
        months: text(
            &typed_in.months,
            look.tr("schedule-months-hint"),
            window,
            cx,
        ),
        days: text(&typed_in.days, look.tr("schedule-days-hint"), window, cx),
        cron: text(&typed_in.cron, look.tr("schedule-cron-hint"), window, cx),
        jitter: text(
            &typed_in.jitter,
            look.tr("schedule-jitter-hint"),
            window,
            cx,
        ),
    };
    let times: Vec<TimeRow> = typed
        .times
        .iter()
        .map(|time| time_row(time, look, window, cx))
        .collect();
    let choices = &form.choices;
    let first = match choices.frequency {
        Frequency::Advanced => advanced.every.clone(),
        Frequency::Week => count.clone(),
        Frequency::Day if choices.day_mode == DayMode::Repeating => count.clone(),
        Frequency::Day | Frequency::Month | Frequency::Year => times
            .first()
            .map_or_else(|| count.clone(), |row| row.input.clone()),
    };
    let fields = ScheduleFields {
        form,
        count,
        times,
        advanced,
        first_month: Select::new(12, cx),
        _watching: watching,
    };
    (fields, first)
}

/// A text field that redraws the window as it is typed in.
fn field(
    text: &str,
    placeholder: String,
    window: &mut Window,
    cx: &mut Context<AutomationsPage>,
) -> (Entity<InputState>, Subscription) {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(text.to_string())
    });
    let watching = cx.subscribe_in(&input, window, |_, _, event: &InputEvent, _, cx| {
        if let InputEvent::Change = event {
            cx.notify();
        }
    });
    (input, watching)
}

impl Shell {
    /// Asks the backend to keep `copy`.
    pub(crate) fn keep_automation(&mut self, copy: Automation, cx: &mut Context<Self>) {
        self.order_automation(Order::Keep(copy), cx);
    }

    /// Asks the backend for `order`: sent when nothing is on its way, else
    /// after what is.
    pub(crate) fn order_automation(&mut self, order: Order, cx: &mut Context<Self>) {
        if let Some(order) = self.automation_saves.ask(order) {
            self.send_automation_order(order, cx);
        }
    }

    fn send_automation_order(&mut self, order: Order, cx: &mut Context<Self>) {
        let backend = self.backend().clone();
        let (id, kept, removed, judging, copy) = match order {
            Order::Keep(copy) => (
                copy.id.clone(),
                Some(backend.save_automation(copy.clone())),
                None,
                Some(backend.automation_problems(copy.clone())),
                Some(copy),
            ),
            Order::Forget(id) => (
                id.clone(),
                None,
                Some(backend.remove_automation(id)),
                None,
                None,
            ),
        };
        cx.spawn(async move |this, cx| {
            let kept = match kept {
                Some(kept) => Some(kept.await.unwrap_or(Err(crate::backend::NotKept))),
                None => None,
            };
            let gone = match removed {
                Some(removed) => removed.await.is_ok(),
                None => false,
            };
            let judged = match judging {
                Some(judging) => judging.await.unwrap_or_default(),
                None => Vec::new(),
            };
            this.update(cx, |this, cx| {
                if let Some(page) = this.automations.clone() {
                    page.update(cx, |page, cx| {
                        page.applied_order(&id, gone, kept, copy, judged, cx);
                    });
                }
                if let Some(next) = this.automation_saves.done() {
                    this.send_automation_order(next, cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl AutomationsPage {
    pub(crate) fn edit_mut(&mut self) -> Option<&mut Edit> {
        self.edit.as_mut()
    }

    fn applied_order(
        &mut self,
        id: &str,
        gone: bool,
        kept: Option<Result<(), crate::backend::NotKept>>,
        copy: Option<Automation>,
        judged: Vec<Problem>,
        cx: &mut Context<Self>,
    ) {
        if gone {
            self.automations.retain(|one| one.id != id);
        }
        match (kept, copy) {
            (Some(Ok(())), Some(copy)) => {
                match self.automations.iter_mut().find(|one| one.id == copy.id) {
                    Some(one) => *one = copy.clone(),
                    None => self.automations.push(copy.clone()),
                }
                if let Some(edit) = &mut self.edit {
                    if matches!(edit.said, Some(Said::NotKept)) {
                        edit.said = None;
                    }
                    edit.state.judged(copy, judged);
                }
            }
            (Some(Err(_)), _) => {
                if let Some(edit) = &mut self.edit {
                    edit.said = Some(Said::NotKept);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// The editor, open on `automation`, a canvas at its own size.
    pub(crate) fn open_the_editor(
        &mut self,
        automation: Automation,
        new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.backend().record(snob_core::telemetry::Event::Screen {
            screen: snob_core::telemetry::Screen::AutomationEditor,
        });
        let has_a_trigger = crate::state::shelf::has_a_trigger(&automation);
        let name = {
            let said = super::screens::words::stored_name(&automation.name, Look::now(cx));
            cx.new(|cx| InputState::new(window, cx).default_value(said))
        };
        let naming = cx.subscribe_in(&name, window, |page, input, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                let typed = input.read(cx).value().to_string();
                page.rename_the_automation(&typed, cx);
            }
        });
        self.edit = Some(Edit {
            state: crate::state::editing::Editing::open(automation, new),
            name,
            selected: None,
            grab: None,
            wire: None,
            said: None,
            menu: None,
            dialog: None,
            leaving: None,
            _naming: naming,
        });
        self.editor = super::automations::Editor::new(has_a_trigger, cx);
        self.editor.notifies = self.backend.notifications_available();
        self.shell()
            .update(cx, |shell, cx| window.focus(&shell.title, cx))
            .ok();
        // Fitted once it has been drawn, which is what tells how big the
        // canvas is.
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(40))
                .await;
            this.update(cx, |this, cx| this.fit_the_canvas_if_untouched(cx))
                .ok();
        })
        .detach();
        cx.notify();
    }

    /// Asks the backend to keep the automation the editor holds.
    pub(crate) fn keep_the_copy(&self, cx: &mut Context<Self>) {
        let Some(copy) = self
            .edit
            .as_ref()
            .map(|edit| edit.state.automation().clone())
        else {
            return;
        };
        self.shell()
            .update(cx, |shell, cx| shell.keep_automation(copy, cx))
            .ok();
    }

    /// Does `change` to the automation, and keeps it when it changed.
    fn change_the_automation(
        &mut self,
        change: impl FnOnce(&mut crate::state::editing::Editing) -> bool,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.edit_mut() else {
            return;
        };
        edit.said = None;
        if change(&mut edit.state) {
            self.keep_the_copy(cx);
        }
        cx.notify();
    }

    /// What was typed in the name's field: the default name, as the app
    /// says it, is kept as the default, in no language.
    fn rename_the_automation(&mut self, typed: &str, cx: &mut Context<Self>) {
        let default = Look::now(cx).tr("automation-new-name");
        let name = if typed == default {
            crate::state::automations::UNNAMED
        } else {
            typed
        };
        self.change_the_automation(|state| state.rename(name), cx);
    }

    /// Puts the field's text back to the automation's name, after an undo.
    fn show_the_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.edit_mut() else {
            return;
        };
        let (name, input) = (edit.state.automation().name.clone(), edit.name.clone());
        let name = super::screens::words::stored_name(&name, Look::now(cx));
        if input.read(cx).value() != name {
            input.update(cx, |input, cx| input.set_value(name, window, cx));
        }
    }

    pub(crate) fn undo_the_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undo_or_redo(true, window, cx);
    }

    pub(crate) fn redo_the_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.undo_or_redo(false, window, cx);
    }

    fn undo_or_redo(&mut self, undo: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.edit_mut() else {
            return;
        };
        if edit.dialog.is_some() || edit.leaving.is_some() {
            return;
        }
        let done = if undo {
            edit.state.undo()
        } else {
            edit.state.redo()
        };
        if !done {
            return;
        }
        edit.said = None;
        edit.menu = None;
        let present = edit.state.automation().nodes.iter().map(|node| node.id);
        let gone = edit
            .selected
            .is_some_and(|id| !present.clone().any(|there| there == id));
        if gone {
            edit.selected = None;
        }
        act!(
            cx,
            self.backend(),
            if undo {
                AppAction::AutomationUndo
            } else {
                AppAction::AutomationRedo
            }
        );
        self.show_the_name(window, cx);
        self.keep_the_copy(cx);
        cx.notify();
    }

    /// A press on an item of the panel: its step is put on the canvas. The
    /// first trigger lets the panel go: it shows the kinds of step, the
    /// first of them focused.
    pub(crate) fn insert_a_step(
        &mut self,
        item: Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let in_use = self
            .shell()
            .read_with(cx, |shell, _| {
                shell.active().map(|account| account.named.pk)
            })
            .ok()
            .flatten();
        let Some(step) = item.step(in_use) else {
            return;
        };
        let now = cx.background_executor().now();
        let Some(edit) = &mut self.edit else {
            return;
        };
        let at = suggested_place(edit.state.automation(), step.stage());
        edit.said = None;
        edit.selected = edit.state.insert(step, at);
        let has_a_trigger = crate::state::shelf::has_a_trigger(edit.state.automation());
        let editor = &mut self.editor;
        if editor.shelf.follow(has_a_trigger) {
            editor.shelf_since = Some(now);
            editor.search = None;
            window.focus(&editor.kinds[0], cx);
        }
        act!(cx, self.backend(), AppAction::AutomationInsert);
        self.keep_the_copy(cx);
        cx.notify();
    }
}

impl AutomationsPage {
    /// A press on a step: it is chosen, and moves with the pointer until
    /// the button is let go.
    pub(crate) fn grab_a_step(&mut self, id: NodeId, at: Point<Pixels>, cx: &mut Context<Self>) {
        let world = self.editor.under(at, cx);
        let Some(edit) = &mut self.edit else {
            return;
        };
        let Some(node) = edit.state.automation().node(id) else {
            return;
        };
        if edit.wire.is_some() {
            return;
        }
        edit.selected = Some(id);
        edit.said = None;
        edit.grab = Some(Grab {
            id,
            offset: (world.0 - node.at.0 as f32, world.1 - node.at.1 as f32),
            from: node.at,
            at: node.at,
        });
        cx.notify();
    }

    /// A press on a step's output handle: an arrow starts there.
    pub(crate) fn begin_a_wire(&mut self, id: NodeId, at: Point<Pixels>, cx: &mut Context<Self>) {
        let world = self.editor.under(at, cx);
        if let Some(edit) = &mut self.edit {
            edit.said = None;
            edit.selected = Some(id);
            edit.wire = Some(Wire {
                from: id,
                to: world,
                snapped: None,
            });
            cx.notify();
        }
    }

    /// The small menu of a step, where the press was, or under the step
    /// when a key opened it.
    pub(crate) fn open_the_node_menu(
        &mut self,
        id: NodeId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = self.editor.under(at, cx);
        self.open_the_node_menu_on(id, on, false, window, cx);
    }

    fn open_the_node_menu_on(
        &mut self,
        id: NodeId,
        on: (f32, f32),
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        let first = cx.focus_handle();
        let inside = if by_key { first.clone() } else { focus.clone() };
        window.focus(&inside, cx);
        // Once the press that opened it has given focus to the step.
        cx.defer_in(window, move |_, window, cx| window.focus(&inside, cx));
        if let Some(edit) = self.edit_mut() {
            edit.selected = Some(id);
            edit.grab = None;
            edit.wire = None;
            edit.menu = Some(NodeMenu {
                id,
                on,
                focus,
                first,
                scroll: ScrollHandle::new(),
            });
            cx.notify();
        }
    }

    /// The menu of a step opened by a key: under the step.
    pub(crate) fn open_the_node_menu_below(
        &mut self,
        id: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self
            .edit
            .as_ref()
            .and_then(|edit| edit.state.automation().node(id))
        else {
            return;
        };
        let on = (
            node.at.0 as f32,
            node.at.1 as f32 + crate::state::automations::NODE_H,
        );
        self.open_the_node_menu_on(id, on, true, window, cx);
    }

    /// Whether the space bar is held over the canvas, which makes a drag
    /// move the canvas rather than a step.
    pub(crate) fn space_is_held(&self) -> bool {
        self.editor.space
    }

    pub(crate) fn close_the_node_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.editor.focus.clone();
        if let Some(edit) = self.edit_mut()
            && edit.menu.take().is_some()
        {
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    /// The next item of the step's menu, or the one before, around its
    /// ends: what the arrows do.
    pub(crate) fn move_in_the_node_menu(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inside = self
            .edit_mut()
            .and_then(|edit| edit.menu.as_ref().map(|menu| menu.focus.clone()));
        if let Some(inside) = inside {
            crate::ui::parts::walk_focus(&inside, forward, window, cx);
        }
    }

    /// "Disable" or "Enable" of the step the menu is about.
    pub(crate) fn enable_the_step(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self
            .edit_mut()
            .and_then(|edit| edit.menu.as_ref().map(|menu| menu.id))
        else {
            return;
        };
        self.close_the_node_menu(window, cx);
        self.change_the_automation(|state| state.set_enabled(id, enabled), cx);
    }

    /// "Remove" of the step the menu is about.
    pub(crate) fn remove_the_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .edit_mut()
            .and_then(|edit| edit.menu.as_ref().map(|menu| menu.id))
        else {
            return;
        };
        self.close_the_node_menu(window, cx);
        if let Some(edit) = self.edit_mut()
            && edit.selected == Some(id)
        {
            edit.selected = None;
        }
        self.change_the_automation(|state| state.remove(id), cx);
    }

    /// An arrow from the step the menu is about to `to`, or one taken off.
    pub(crate) fn join_the_steps(
        &mut self,
        to: NodeId,
        join: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self
            .edit_mut()
            .and_then(|edit| edit.menu.as_ref().map(|menu| menu.id))
        else {
            return;
        };
        self.close_the_node_menu(window, cx);
        let Some(edit) = self.edit_mut() else {
            return;
        };
        edit.said = None;
        let saves = if join {
            match edit.state.connect(from, to) {
                Ok(()) => true,
                Err(why) => {
                    edit.said = Some(Said::Unjoined(why));
                    false
                }
            }
        } else {
            edit.state.disconnect(from, to)
        };
        if saves {
            self.keep_the_copy(cx);
        }
        cx.notify();
    }
}

impl AutomationsPage {
    /// "Configure" of the step the menu is about: its dialog, over the
    /// window, on what the step holds now.
    pub(crate) fn open_the_configuration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self
            .edit_mut()
            .and_then(|edit| edit.menu.as_ref().map(|menu| menu.id))
        else {
            return;
        };
        self.close_the_node_menu(window, cx);
        let look = Look::now(cx).clone();
        let Some((step, told)) = self.edit_mut().and_then(|edit| {
            let automation = edit.state.automation();
            automation
                .node(id)
                .map(|node| (node.step.clone(), automation.tells_changes(id)))
        }) else {
            return;
        };
        let mut watching = Vec::new();
        let mut text = |text: &str,
                        placeholder: &str,
                        window: &mut Window,
                        cx: &mut Context<AutomationsPage>| {
            let (input, sub) = field(text, look.tr(placeholder), window, cx);
            watching.push(sub);
            input
        };
        let (fields, first) = match &step {
            Step::Schedule { when } => {
                let (fields, first) = schedule_fields(ScheduleForm::of(when), &look, window, cx);
                (Fields::Schedule(Box::new(fields)), Some(first))
            }
            Step::Read {
                account,
                what,
                changes,
            } => {
                let form = ActionForm::of(account.as_ref(), what, *changes, told);
                let save_to = text(&form.save_to, "action-folder-hint", window, cx);
                let username = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(look.tr("action-username-hint"))
                        .default_value(form.username.clone())
                });
                watching.push(cx.subscribe_in(
                    &username,
                    window,
                    |page, _, event: &InputEvent, window, cx| match event {
                        InputEvent::Change => page.the_name_changed(window, cx),
                        InputEvent::Blur => page.the_name_left(window, cx),
                        _ => {}
                    },
                ));
                (
                    Fields::Action {
                        form,
                        username,
                        save_to,
                        suggest: Box::new(Suggesting::new()),
                    },
                    None,
                )
            }
            Step::Webhook(webhook) => {
                let form = WebhookForm::of(webhook);
                let url = text(&form.url, "webhook-url-hint", window, cx);
                let headers = form
                    .headers
                    .iter()
                    .map(|(name, value)| header_row(name, value, &look, window, cx))
                    .collect();
                let hidden =
                    |hint: &str, window: &mut Window, cx: &mut Context<AutomationsPage>| {
                        cx.new(|cx| {
                            InputState::new(window, cx)
                                .masked(true)
                                .placeholder(look.tr(hint))
                        })
                    };
                let secrets = Box::new(SecretFields {
                    token: hidden("webhook-token-hint", window, cx),
                    signing_key: hidden("webhook-signing-key-hint", window, cx),
                    kept: crate::backend::WebhookSecrets::default(),
                    forget: false,
                });
                self.ask_what_the_keyring_keeps(id, window, cx);
                let fields = Fields::Webhook {
                    url: url.clone(),
                    format: form.format,
                    heartbeat: form.heartbeat,
                    headers,
                    secrets,
                };
                (fields, Some(url))
            }
            Step::Filter { only } => (Fields::Filter { only: *only }, None),
            // Nothing to say of either: one runs when somebody runs it, the
            // other shows what a run found.
            Step::Manual {} | Step::Notify {} => return,
        };
        let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
        match first {
            Some(first) => first.update(cx, |input, cx| input.focus(window, cx)),
            None => window.focus(&cancel, cx),
        }
        if let Some(edit) = self.edit_mut() {
            edit.dialog = Some(Dialog {
                node: id,
                fields,
                scroll: ScrollHandle::new(),
                in_sight: Cell::new(None),
                focus,
                cancel,
                _watching: watching,
            });
        }
        cx.notify();
    }

    /// "Save" of the dialog: what it holds is the step now.
    pub(crate) fn apply_the_configuration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let in_use = self
            .shell()
            .read_with(cx, |shell, _| {
                shell.active().map(|account| account.named.pk)
            })
            .ok()
            .flatten();
        let now = snob_core::clock::now();
        let Some(edit) = self.edit_mut() else {
            return;
        };
        let Some(dialog) = &edit.dialog else {
            return;
        };
        let id = dialog.node;
        let Some(before) = edit
            .state
            .automation()
            .node(id)
            .map(|node| node.step.clone())
        else {
            return;
        };
        let Some(step) = dialog.step(&before, in_use, now, cx) else {
            return;
        };
        if let Fields::Webhook { secrets, .. } = &dialog.fields {
            let typed = |field: &Entity<InputState>| {
                let value = field.read(cx).value().to_string();
                (!value.trim().is_empty()).then(|| snob_core::secret::Secret::new(value))
            };
            let typed = crate::backend::TypedWebhookSecrets {
                token: typed(&secrets.token),
                signing_key: typed(&secrets.signing_key),
                forget: secrets.forget,
            };
            if typed.forget || typed.token.is_some() || typed.signing_key.is_some() {
                let automation = edit.state.automation().id.clone();
                // Kept on its own: what the dialog typed never waits for the
                // automation's file, which holds none of it.
                drop(self.backend.keep_webhook_secrets(automation, id, typed));
            }
        }
        act!(cx, self.backend(), AppAction::AutomationConfigure);
        self.close_the_configuration(window, cx);
        self.change_the_automation(|state| state.configure(id, step), cx);
    }

    pub(crate) fn close_the_configuration(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.editor.focus.clone();
        if let Some(edit) = self.edit_mut()
            && edit.dialog.take().is_some()
        {
            window.focus(&focus, cx);
            cx.notify();
        }
    }
}

impl AutomationsPage {
    fn fields_mut(&mut self) -> Option<&mut Fields> {
        self.edit_mut()?
            .dialog
            .as_mut()
            .map(|dialog| &mut dialog.fields)
    }

    fn schedule_mut(&mut self) -> Option<&mut ScheduleFields> {
        match self.fields_mut()? {
            Fields::Schedule(fields) => Some(fields),
            _ => None,
        }
    }

    /// A choice of a schedule's dialog changed.
    pub(crate) fn change_the_schedule(
        &mut self,
        change: impl FnOnce(&mut Choices),
        cx: &mut Context<Self>,
    ) {
        if let Some(fields) = self.schedule_mut() {
            change(&mut fields.form.choices);
            cx.notify();
        }
    }

    /// How often a schedule repeats. Advanced's fields are filled from the
    /// choices when they make a schedule (`ScheduleForm::choose`).
    pub(crate) fn choose_the_frequency(
        &mut self,
        frequency: crate::state::schedule::Frequency,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut form) = self
            .edit_mut()
            .and_then(|edit| edit.dialog.as_ref())
            .and_then(|dialog| dialog.schedule_form(cx))
        else {
            return;
        };
        form.choose(frequency);
        let Some(fields) = self.schedule_mut() else {
            return;
        };
        let typed = &form.typed.advanced;
        let wanted = [
            &typed.every,
            &typed.on,
            &typed.at,
            &typed.months,
            &typed.days,
            &typed.cron,
            &typed.jitter,
        ];
        let inputs: Vec<(Entity<InputState>, String)> = fields
            .advanced
            .all()
            .into_iter()
            .zip(wanted)
            .map(|(input, text)| (input.clone(), text.clone()))
            .collect();
        fields.form = form;
        for (input, text) in inputs {
            if input.read(cx).value() != text {
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
        cx.notify();
    }

    /// One more or one less in a schedule's count, never under one.
    pub(crate) fn step_the_count(&mut self, by: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.schedule_mut() else {
            return;
        };
        let input = fields.count.clone();
        let now = input.read(cx).value().trim().parse::<u64>().unwrap_or(1);
        let next = now
            .saturating_add_signed(i64::from(by))
            .clamp(1, MOST_COUNT)
            .to_string();
        input.update(cx, |input, cx| input.set_value(next, window, cx));
        cx.notify();
    }

    /// "Add a time": an empty time of day, focused.
    pub(crate) fn add_a_time(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = Look::now(cx).clone();
        let row = time_row("", &look, window, cx);
        row.input.update(cx, |input, cx| input.focus(window, cx));
        if let Some(fields) = self.schedule_mut() {
            fields.times.push(row);
            cx.notify();
        }
    }

    pub(crate) fn remove_a_time(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(fields) = self.schedule_mut()
            && at < fields.times.len()
        {
            fields.times.remove(at);
            cx.notify();
        }
    }

    /// Opens or closes the months every few months may start from, focus
    /// on the one chosen while they are open.
    pub(crate) fn toggle_the_first_months(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.schedule_mut() else {
            return;
        };
        let select = &mut fields.first_month;
        select.open = !select.open;
        let chosen = fields.form.choices.first_month.clamp(1, 12) as usize - 1;
        let focus = if select.open {
            select.options.get(chosen).cloned()
        } else {
            Some(select.field.clone())
        };
        if let Some(focus) = focus {
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    pub(crate) fn choose_the_first_month(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(fields) = self.schedule_mut() {
            fields.form.choices.first_month = at as u32 + 1;
        }
        self.close_the_first_months(window, cx);
    }

    /// Closes the months every few months may start from, focus back on
    /// the field. Whether they were open.
    pub(crate) fn close_the_first_months(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(fields) = self.schedule_mut() else {
            return false;
        };
        if !fields.first_month.open {
            return false;
        }
        fields.first_month.open = false;
        let field = fields.first_month.field.clone();
        window.focus(&field, cx);
        cx.notify();
        true
    }

    /// Whose account an action reads: the viewer's own, or another's.
    pub(crate) fn read_as_mine(&mut self, mine: bool, cx: &mut Context<Self>) {
        if let Some(Fields::Action { form, suggest, .. }) = self.fields_mut() {
            form.mine = mine;
            suggest.open = false;
            cx.notify();
        }
    }

    /// The yes to walking another account's lists, ticked or not, for the
    /// name typed now.
    pub(crate) fn consent_to_the_lists(&mut self, consent: bool, cx: &mut Context<Self>) {
        if let Some(Fields::Action { form, username, .. }) = self.fields_mut() {
            let typed = username.read(cx).value().to_string();
            form.rename(&typed);
            form.consent_to(consent);
            cx.notify();
        }
    }

    /// The username typed changed: a yes given for another name goes, and
    /// the accounts known are asked for once the typing stays still.
    fn the_name_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Fields::Action {
            form,
            username,
            suggest,
            ..
        }) = self.fields_mut()
        else {
            return;
        };
        let typed = username.read(cx).value().to_string();
        form.rename(&typed);
        suggest.edits += 1;
        let edits = suggest.edits;
        suggest.open = wanted(&typed).is_some();
        cx.notify();
        if !suggest.open {
            suggest.found.clear();
            return;
        }
        // "Another person" is reached by the arrows before any answer comes.
        if suggest.rows.is_empty() {
            suggest.rows.push(cx.focus_handle());
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SUGGESTED_AFTER).await;
            this.update_in(cx, |page, window, cx| {
                page.ask_the_known_accounts(edits, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Asks for the accounts known whose name begins with what is typed,
    /// unless the name changed again meanwhile or the app rests.
    fn ask_the_known_accounts(&mut self, edits: u64, window: &mut Window, cx: &mut Context<Self>) {
        let resting = self
            .shell()
            .read_with(cx, |shell, _| shell.is_resting())
            .unwrap_or(false);
        if resting {
            return;
        }
        let backend = self.backend().clone();
        let Some(Fields::Action {
            username, suggest, ..
        }) = self.fields_mut()
        else {
            return;
        };
        let typed = wanted(&username.read(cx).value());
        let Some(typed) = typed.filter(|_| suggest.edits == edits) else {
            return;
        };
        let asking = backend.known_accounts(typed, MOST_SUGGESTED);
        cx.spawn_in(window, async move |this, cx| {
            let found = asking.await.unwrap_or_default();
            this.update(cx, |page, cx| {
                let Some(Fields::Action { suggest, .. }) = page.fields_mut() else {
                    return;
                };
                if suggest.edits != edits {
                    return;
                }
                suggest.found = found;
                let rows = suggest.found.len() + 1;
                if suggest.rows.len() < rows {
                    suggest.rows.resize_with(rows, || cx.focus_handle());
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// A row of the suggestions chosen: its name is the field's, focus goes
    /// back to the field, and the list closes.
    pub(crate) fn take_the_suggestion(
        &mut self,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Fields::Action {
            form,
            username,
            suggest,
            ..
        }) = self.fields_mut()
        else {
            return;
        };
        form.rename(&name);
        suggest.open = false;
        suggest.edits += 1;
        let username = username.clone();
        username.update(cx, |input, cx| {
            input.set_value(name, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Closes the suggestions, focus back on the field when it was in the
    /// list. Whether they were open.
    pub(crate) fn close_the_suggestions(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Fields::Action {
            username, suggest, ..
        }) = self.fields_mut()
        else {
            return false;
        };
        if !suggest.open {
            return false;
        }
        suggest.open = false;
        let in_the_list = suggest.rows.iter().any(|row| row.is_focused(window));
        if in_the_list {
            let username = username.clone();
            username.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
        true
    }

    /// Focus left the username field: the suggestions close unless it went
    /// into them, so they never lie over the control Tab came to.
    fn the_name_left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Fields::Action { suggest, .. }) = self.fields_mut() else {
            return;
        };
        if suggest.open && !suggest.rows.iter().any(|row| row.is_focused(window)) {
            suggest.open = false;
            cx.notify();
        }
    }

    /// Up or down the suggestions: from the field to the first row, from a
    /// row to the next, and from the first back to the field.
    pub(crate) fn move_in_the_suggestions(
        &mut self,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Fields::Action {
            username, suggest, ..
        }) = self.fields_mut()
        else {
            return;
        };
        let typed = username.read(cx).value().to_string();
        let count = suggest.rows_for(&typed).len().min(suggest.rows.len());
        if !suggest.open || count == 0 {
            return;
        }
        let at = suggest.rows[..count]
            .iter()
            .position(|row| row.is_focused(window));
        let next = match (at, down) {
            (None, true) => Some(0),
            (None, false) => return,
            (Some(at), true) => Some((at + 1).min(count - 1)),
            (Some(0), false) => None,
            (Some(at), false) => Some(at - 1),
        };
        match next {
            Some(next) => {
                let row = suggest.rows[next].clone();
                window.focus(&row, cx);
            }
            None => {
                let username = username.clone();
                username.update(cx, |input, cx| input.focus(window, cx));
            }
        }
        cx.notify();
    }

    pub(crate) fn choose_the_quality(
        &mut self,
        quality: Option<VideoQuality>,
        cx: &mut Context<Self>,
    ) {
        if let Some(Fields::Action { form, .. }) = self.fields_mut() {
            form.quality = quality;
            cx.notify();
        }
    }

    pub(crate) fn tell_only_the_changes(&mut self, yes: bool, cx: &mut Context<Self>) {
        if let Some(Fields::Action { form, .. }) = self.fields_mut() {
            form.tell_changes(yes);
            cx.notify();
        }
    }

    pub(crate) fn choose_the_format(&mut self, format: WebhookFormat, cx: &mut Context<Self>) {
        if let Some(Fields::Webhook { format: chosen, .. }) = self.fields_mut() {
            *chosen = format;
            cx.notify();
        }
    }

    pub(crate) fn choose_the_filter(&mut self, only: Only, cx: &mut Context<Self>) {
        if let Some(Fields::Filter { only: chosen }) = self.fields_mut() {
            *chosen = only;
            cx.notify();
        }
    }

    /// Asks which of the webhook `node`'s secrets the keyring keeps, for
    /// its dialog to say.
    fn ask_what_the_keyring_keeps(
        &mut self,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(automation) = self
            .edit_mut()
            .map(|edit| edit.state.automation().id.clone())
        else {
            return;
        };
        let asking = self.backend.webhook_secrets(automation, node);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(kept) = asking.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if let Some(Fields::Webhook { secrets, .. }) = this.fields_mut() {
                    secrets.kept = kept;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// "Remove the stored secrets" of a webhook's dialog, or taking that back.
    pub(crate) fn forget_the_secrets(&mut self, cx: &mut Context<Self>) {
        if let Some(Fields::Webhook { secrets, .. }) = self.fields_mut() {
            secrets.forget = !secrets.forget;
            cx.notify();
        }
    }

    pub(crate) fn toggle_the_heartbeat(&mut self, cx: &mut Context<Self>) {
        if let Some(Fields::Webhook { heartbeat, .. }) = self.fields_mut() {
            *heartbeat = !*heartbeat;
            cx.notify();
        }
    }

    pub(crate) fn add_a_header(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let look = Look::now(cx).clone();
        let row = header_row("", "", &look, window, cx);
        row.name.update(cx, |input, cx| input.focus(window, cx));
        if let Some(Fields::Webhook { headers, .. }) = self.fields_mut() {
            headers.push(row);
            cx.notify();
        }
    }

    pub(crate) fn remove_a_header(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(Fields::Webhook { headers, .. }) = self.fields_mut()
            && at < headers.len()
        {
            headers.remove(at);
            cx.notify();
        }
    }

    /// "Choose": the folder files are saved in, from the system's picker.
    pub(crate) fn choose_the_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(system) = self
            .shell()
            .read_with(cx, |shell, _| Rc::clone(&shell.system))
        else {
            return;
        };
        let Some(Fields::Action { save_to, .. }) = self.fields_mut() else {
            return;
        };
        let save_to = save_to.clone();
        let choosing = system.choose_folder(cx);
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Some(folder)) = choosing.await else {
                return;
            };
            let shown = folder.display().to_string();
            cx.update(|window, cx| {
                save_to.update(cx, |input, cx| input.set_value(shown, window, cx));
            })
            .ok();
        })
        .detach();
    }
}

/// A row of headers, with the name and the value typed in.
fn header_row(
    name: &str,
    value: &str,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<AutomationsPage>,
) -> HeaderRow {
    let (name, one) = field(name, look.tr("webhook-header-name-hint"), window, cx);
    let (value, other) = field(value, look.tr("webhook-header-value-hint"), window, cx);
    HeaderRow {
        name,
        value,
        _watching: [one, other],
    }
}

/// What leaving the editor asks `Shell` to do after `AutomationsPage` updates itself.
pub(crate) struct LeaveOutcome {
    pub order: Option<Order>,
    pub focus_title: bool,
    pub then: Option<Event>,
    pub editing: bool,
    pub open: bool,
}

impl AutomationsPage {
    fn leave_outcome(
        &self,
        order: Option<Order>,
        focus_title: bool,
        then: Option<Event>,
    ) -> LeaveOutcome {
        LeaveOutcome {
            order,
            focus_title,
            then,
            editing: self.is_editing(),
            open: self.has_an_automation_open(),
        }
    }

    /// The way back from the editor (its button): at once when what is left
    /// can run, else after the question.
    pub(crate) fn leave_the_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let outcome = self.try_to_leave(None, window, cx);
        self.shell()
            .update(cx, |shell, cx| {
                shell.apply_leave_outcome(outcome, window, cx)
            })
            .ok();
    }

    /// Leaves, or asks. `then` is where the person was going.
    pub(crate) fn try_to_leave(
        &mut self,
        then: Option<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LeaveOutcome {
        let Some(edit) = self.edit_mut() else {
            return self.leave_outcome(None, false, None);
        };
        let kept = edit.state.automation().clone();
        match edit.state.leaving() {
            Leaving::Quietly => self.finish_leaving(Some(kept), then, window, cx),
            Leaving::Forget(id) => {
                let mut outcome = self.finish_leaving(None, then, window, cx);
                outcome.order = Some(Order::Forget(id));
                outcome
            }
            Leaving::Ask(problems) => {
                let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
                window.focus(&cancel, cx);
                if let Some(edit) = self.edit_mut() {
                    edit.menu = None;
                    edit.dialog = None;
                    edit.leaving = Some(Leave {
                        problems,
                        scroll: ScrollHandle::new(),
                        then,
                        focus,
                        cancel,
                    });
                }
                cx.notify();
                self.leave_outcome(None, false, None)
            }
        }
    }

    /// The editor closes: the page of `kept` when there is one, else the
    /// list; and the way out goes on to `then`.
    fn finish_leaving(
        &mut self,
        kept: Option<Automation>,
        then: Option<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> LeaveOutcome {
        let Some(edit) = self.edit.take() else {
            return self.leave_outcome(None, false, None);
        };
        let id = edit.state.automation().id.clone();
        // A new automation that runs on a schedule needs snob running when
        // it is due: starting with the system is offered (once ever).
        let scheduled = kept.as_ref().is_some_and(|kept| {
            kept.nodes
                .iter()
                .any(|node| matches!(node.step, Step::Schedule { .. }))
        });
        if edit.state.is_new() && scheduled {
            self.shell()
                .update(cx, |shell, cx| shell.offer_start_with_system(window, cx))
                .ok();
        }
        self.editor = super::automations::Editor::new(true, cx);
        self.editor.notifies = self.backend.notifications_available();
        match &kept {
            Some(_) if self.open.as_ref().is_some_and(|open| open.id == id) => {}
            Some(_) => {
                self.open = Some(Opened::new(id.clone()));
            }
            None => self.open = None,
        }
        if let Some(copy) = &kept {
            match self.automations.iter_mut().find(|one| one.id == id) {
                Some(one) => *one = copy.clone(),
                None => self.automations.push(copy.clone()),
            }
        }
        if kept.is_some() {
            self.read_the_history(id, kept, window, cx);
        }
        cx.notify();
        self.leave_outcome(None, true, then)
    }

    /// "Discard changes": what the editor opened with is put back, a new
    /// automation is removed, and the way out goes on.
    pub(crate) fn discard_the_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.edit_mut() else {
            return;
        };
        let then = edit.leaving.take().and_then(|leave| leave.then);
        let discarding = edit.state.discarding();
        act!(cx, self.backend(), AppAction::AutomationDiscard);
        let (order, kept) = match discarding {
            Discard::Remove(id) => (Order::Forget(id), None),
            Discard::Restore(before) => (Order::Keep(before.clone()), Some(before)),
        };
        let mut outcome = self.finish_leaving(kept, then, window, cx);
        outcome.order = Some(order);
        self.shell()
            .update(cx, |shell, cx| {
                shell.apply_leave_outcome(outcome, window, cx)
            })
            .ok();
    }

    /// "Keep editing": the question is dropped, and so is where the person
    /// was going.
    pub(crate) fn keep_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.editor.focus.clone();
        if let Some(edit) = self.edit_mut()
            && edit.leaving.take().is_some()
        {
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    /// Holds `event` while the editor holds an automation that cannot run:
    /// returns `(guarded, order)` without touching `Shell`.
    pub(crate) fn guard_leaving(
        &mut self,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (bool, Option<Order>) {
        let Some(edit) = self.edit_mut() else {
            return (false, None);
        };
        match edit.state.leaving() {
            Leaving::Quietly => (false, None),
            Leaving::Forget(id) => (false, Some(Order::Forget(id))),
            Leaving::Ask(_) => {
                let _ = self.try_to_leave(Some(event.clone()), window, cx);
                (true, None)
            }
        }
    }

    /// Closes what is open over the editor, the innermost first: the menu,
    /// the dialog, the question. Whether something was.
    pub(crate) fn dismiss_an_editor_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = self.edit_mut() else {
            return false;
        };
        let (leaving, dialog, menu) = (
            edit.leaving.is_some(),
            edit.dialog.is_some(),
            edit.menu.is_some(),
        );
        if leaving {
            self.keep_editing(window, cx);
        } else if dialog {
            // Escape closes an open list before the dialog.
            if !self.close_the_first_months(window, cx) && !self.close_the_suggestions(window, cx) {
                self.close_the_configuration(window, cx);
            }
        } else if menu {
            self.close_the_node_menu(window, cx);
        } else {
            return false;
        }
        true
    }
}

impl Shell {
    pub(crate) fn apply_leave_outcome(
        &mut self,
        outcome: LeaveOutcome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.automations_editing = outcome.editing;
        self.automations_open = outcome.open;
        if let Some(order) = outcome.order {
            self.order_automation(order, cx);
        }
        if outcome.focus_title {
            window.focus(&self.title, cx);
        }
        if let Some(then) = outcome.then {
            self.happened(then, window, cx);
        }
    }

    /// The way back from the editor (Escape, back button): at once when
    /// what is left can run, else after the question.
    pub(crate) fn leave_the_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.automations.clone() else {
            return;
        };
        let outcome = page.update(cx, |page, cx| page.try_to_leave(None, window, cx));
        self.apply_leave_outcome(outcome, window, cx);
    }

    /// Holds `event` while the editor holds an automation that cannot run:
    /// the question comes first, and `event` goes on after a discard.
    pub(crate) fn guard_the_editor(
        &mut self,
        event: &Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let leaves = matches!(
            event,
            Event::Go(_)
                | Event::OpenSettings
                | Event::AddAccount
                | Event::OpenProfile(_)
                | Event::OpenList { .. }
                | Event::OpenSet { .. }
        );
        if !leaves || !self.is_editing() {
            return false;
        }
        let Some(page) = self.automations.clone() else {
            return false;
        };
        let (guarded, order) = page.update(cx, |page, cx| page.guard_leaving(event, window, cx));
        if let Some(order) = order {
            self.order_automation(order, cx);
        }
        guarded
    }

    /// Closes what is open over the editor, the innermost first: the menu,
    /// the dialog, the question. Whether something was.
    pub(crate) fn dismiss_an_editor_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.automations.clone() else {
            return false;
        };
        page.update(cx, |page, cx| page.dismiss_an_editor_overlay(window, cx))
    }
}
