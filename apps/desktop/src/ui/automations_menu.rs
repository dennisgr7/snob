//! What is done to one automation from the menu of its card and from its
//! page: run now, rename, open the editor, whether its runs are told by a
//! notification, and delete, **always asked first**.
//! `screens::automation_menu` draws them.
//!
//! **The menu and the dialogs keep focus inside them, close on Escape or a
//! press outside, and hand focus back to where it was** (`Shell::dismiss`);
//! the arrows walk the menu. Renaming and deleting are the editor's own
//! orders to the backend (`Shell::order_automation`), sent in turn with
//! its saves. `watch.toml`'s automation is neither renamed nor deleted
//! here: it is the person's file.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    Context, Entity, FocusHandle, Pixels, Point, ScrollHandle, Subscription, Window, point, px,
};
use snob_core::automation::WATCH_TOML;
use snob_core::telemetry::AppAction;

use super::automations::AutomationsPage;
use super::look::Look;
use super::parts;
use super::shell::Shell;
use crate::state::editing::Order;
use crate::ui::input::act;

/// The menu of a card, where the press was or under the card.
pub(crate) struct CardMenu {
    pub id: String,
    pub at: Point<Pixels>,
    pub focus: FocusHandle,
    /// Its first item's, which a key that opened it focuses.
    pub first: FocusHandle,
    /// What had focus before it opened, given it back.
    pub back: Option<FocusHandle>,
}

/// The question deleting an automation asks first.
pub(crate) struct Deleting {
    pub id: String,
    pub focus: FocusHandle,
    /// The answer focus starts on: the one that changes nothing.
    pub cancel: FocusHandle,
    pub back: Option<FocusHandle>,
}

/// The dialog that renames an automation: its field, the name as it is.
pub(crate) struct Renaming {
    pub id: String,
    pub input: Entity<InputState>,
    pub focus: FocusHandle,
    pub scroll: ScrollHandle,
    pub back: Option<FocusHandle>,
    _typing: Subscription,
}

/// Whether the automation `id` can be renamed and deleted from the app.
pub(crate) fn is_the_persons_own(id: &str) -> bool {
    id != WATCH_TOML
}

impl AutomationsPage {
    /// Whether the menu, the question or the dialog is open.
    pub(crate) fn is_asking(&self) -> bool {
        self.card_menu.is_some() || self.deleting.is_some() || self.renaming.is_some()
    }

    /// The menu of the card of `id`: where the pointer pressed, or under
    /// the card with its first item focused when a key opened it.
    pub(crate) fn open_the_card_menu(
        &mut self,
        id: String,
        at: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by_key = at.is_none();
        let Some(at) = at.or_else(|| {
            let drawn = self.cards_drawn.borrow();
            drawn
                .get(&id)
                .map(|card| point(card.origin.x + px(12.), card.bottom() - px(8.)))
        }) else {
            return;
        };
        let (focus, first) = (cx.focus_handle(), cx.focus_handle());
        let back = window.focused(cx);
        let inside = if by_key { first.clone() } else { focus.clone() };
        window.focus(&inside, cx);
        // Once the press that opened it has given focus to the card.
        cx.defer_in(window, move |_, window, cx| window.focus(&inside, cx));
        self.card_menu = Some(CardMenu {
            id,
            at,
            focus,
            first,
            back,
        });
        cx.notify();
    }

    /// Closes the card's menu, focus back where it was. Whether it was open.
    pub(crate) fn close_the_card_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.card_menu.take() else {
            return false;
        };
        self.give_focus_back(menu.back, window, cx);
        cx.notify();
        true
    }

    /// The next item of the card's menu, or the one before, around its
    /// ends: what the arrows do.
    pub(crate) fn move_in_the_card_menu(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(inside) = self.card_menu.as_ref().map(|menu| menu.focus.clone()) else {
            return;
        };
        parts::walk_focus(&inside, forward, window, cx);
    }

    /// Focus to `back` when there is something to give it to, else to the
    /// screen's title.
    fn give_focus_back(
        &self,
        back: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match back {
            Some(back) => window.focus(&back, cx),
            None => {
                self.shell()
                    .update(cx, |shell, cx| window.focus(&shell.title, cx))
                    .ok();
            }
        }
    }

    /// The menu's item taken: the menu closes, and what it was about.
    fn take_the_card_menu(&mut self, cx: &mut Context<Self>) -> Option<CardMenu> {
        let menu = self.card_menu.take();
        cx.notify();
        menu
    }

    /// "Run now" of the menu: the automation's page, where its run is
    /// started and shows.
    pub(crate) fn run_from_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.take_the_card_menu(cx) else {
            return;
        };
        self.show_the_automation(menu.id, window, cx);
        self.run_the_automation(window, cx);
    }

    /// "Notifications" of the menu: whether the system's notifications tell
    /// of this automation's runs, set to what the item offered and
    /// remembered (`state::notices`). The menu stays open on what it now
    /// says, as a switch does. It is told the state and does not turn it, so
    /// a press that reaches it twice changes it once.
    pub(crate) fn tell_or_not_from_the_menu(&mut self, quiet: bool, cx: &mut Context<Self>) {
        let Some(id) = self.card_menu.as_ref().map(|menu| menu.id.clone()) else {
            return;
        };
        if self.quiet.contains(&id) == quiet {
            return;
        }
        crate::state::notices::quieted(&mut self.quiet, &id, quiet);
        self.backend().remember_quiet_automation(id, quiet);
        cx.notify();
    }

    /// "Open editor" of the menu: the editor, which goes back to the
    /// automation's page.
    pub(crate) fn edit_from_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.take_the_card_menu(cx) else {
            return;
        };
        self.show_the_automation(menu.id, window, cx);
        self.edit_the_automation(window, cx);
    }

    /// "Rename" of the menu: the dialog, on the name as the list says it.
    pub(crate) fn rename_from_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.take_the_card_menu(cx) else {
            return;
        };
        let Some(automation) = self.automations.iter().find(|one| one.id == menu.id) else {
            return;
        };
        if !is_the_persons_own(&automation.id) {
            return;
        }
        let said = super::screens::words::stored_name(&automation.name, Look::now(cx));
        let input = cx.new(|cx| InputState::new(window, cx).default_value(said));
        let typing =
            cx.subscribe_in(
                &input,
                window,
                |page, _, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => page.keep_the_name_typed(window, cx),
                    _ => {}
                },
            );
        input.update(cx, |input, cx| input.focus(window, cx));
        self.renaming = Some(Renaming {
            id: menu.id,
            input,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            back: menu.back,
            _typing: typing,
        });
        cx.notify();
    }

    /// The name typed in the dialog, as it would be kept: none while it is
    /// empty. The default name, as the app says it, is kept as the default.
    pub(crate) fn name_typed(&self, cx: &gpui_kit::App) -> Option<String> {
        let renaming = self.renaming.as_ref()?;
        let typed = renaming.input.read(cx).value().trim().to_string();
        if typed.is_empty() {
            return None;
        }
        if typed == Look::now(cx).tr("automation-new-name") {
            return Some(crate::state::automations::UNNAMED.to_string());
        }
        Some(typed)
    }

    /// "Rename" of the dialog: the automation is kept under the name typed.
    pub(crate) fn keep_the_name_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.name_typed(cx) else {
            return;
        };
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        let copy = self
            .automations
            .iter()
            .find(|one| one.id == renaming.id)
            .filter(|one| one.name != name)
            .cloned();
        if let Some(mut copy) = copy {
            act!(cx, self.backend(), AppAction::AutomationRename);
            copy.name = name;
            self.shell()
                .update(cx, |shell, cx| shell.keep_automation(copy, cx))
                .ok();
        }
        self.give_focus_back(renaming.back, window, cx);
        cx.notify();
    }

    /// "Cancel" of the dialog: the name stays.
    pub(crate) fn keep_the_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(renaming) = self.renaming.take() {
            self.give_focus_back(renaming.back, window, cx);
            cx.notify();
        }
    }

    /// "Delete" of the menu: the question.
    pub(crate) fn delete_from_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.take_the_card_menu(cx) else {
            return;
        };
        self.ask_to_delete(menu.id, menu.back, window, cx);
    }

    /// The trash of an automation's page: the question.
    pub(crate) fn ask_to_delete_the_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|open| open.id.clone()) else {
            return;
        };
        let back = window.focused(cx);
        self.ask_to_delete(id, back, window, cx);
    }

    fn ask_to_delete(
        &mut self,
        id: String,
        back: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !is_the_persons_own(&id) {
            return;
        }
        let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
        window.focus(&cancel, cx);
        self.deleting = Some(Deleting {
            id,
            focus,
            cancel,
            back,
        });
        cx.notify();
    }

    /// The answer was no.
    pub(crate) fn keep_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(deleting) = self.deleting.take() {
            self.give_focus_back(deleting.back, window, cx);
            cx.notify();
        }
    }

    /// The answer was yes: the automation, its history, its library and
    /// its webhooks' secrets go, and its page with them.
    pub(crate) fn delete_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(deleting) = self.deleting.take() else {
            return;
        };
        act!(cx, self.backend(), AppAction::AutomationDelete);
        if self
            .open
            .as_ref()
            .is_some_and(|open| open.id == deleting.id)
        {
            self.open = None;
        }
        self.cards_drawn.borrow_mut().remove(&deleting.id);
        self.shell()
            .update(cx, |shell, cx| {
                shell.order_automation(Order::Forget(deleting.id), cx);
                window.focus(&shell.title, cx);
            })
            .ok();
        cx.notify();
    }

    /// Closes what is open over the list or the page, the innermost
    /// first. Whether something was.
    pub(crate) fn dismiss_what_is_asked(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.renaming.is_some() {
            self.keep_the_name(window, cx);
        } else if self.deleting.is_some() {
            self.keep_the_automation(window, cx);
        } else {
            return self.close_the_card_menu(window, cx);
        }
        true
    }
}

impl Shell {
    /// Whether the automations section has a menu, a question or a dialog
    /// open over it.
    pub(crate) fn automations_ask(&self, cx: &gpui_kit::App) -> bool {
        self.automations
            .as_ref()
            .is_some_and(|page| page.read(cx).is_asking())
    }

    /// Closes what is open over the automations' list or page. Whether
    /// something was.
    pub(crate) fn dismiss_what_automations_ask(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.automations.clone() else {
            return false;
        };
        page.update(cx, |page, cx| page.dismiss_what_is_asked(window, cx))
    }
}
