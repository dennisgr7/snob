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

pub(crate) struct CardMenu {
    pub id: String,
    pub at: Point<Pixels>,
    pub focus: FocusHandle,
    pub first: FocusHandle,
    pub back: Option<FocusHandle>,
    pub since: std::time::Instant,
}

pub(crate) struct Deleting {
    pub id: String,
    pub focus: FocusHandle,
    pub cancel: FocusHandle,
    pub back: Option<FocusHandle>,
}

pub(crate) struct Renaming {
    pub id: String,
    pub input: Entity<InputState>,
    pub focus: FocusHandle,
    pub scroll: ScrollHandle,
    pub back: Option<FocusHandle>,
    _typing: Subscription,
}

pub(crate) const MENU_WIDTH: f32 = 240.0;

pub(crate) fn is_the_persons_own(id: &str) -> bool {
    id != WATCH_TOML
}

impl AutomationsPage {
    pub(crate) fn is_asking(&self) -> bool {
        self.card_menu.is_some() || self.deleting.is_some() || self.renaming.is_some()
    }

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
        cx.defer_in(window, move |_, window, cx| window.focus(&inside, cx));
        self.card_menu = Some(CardMenu {
            id,
            at,
            focus,
            first,
            back,
            since: std::time::Instant::now(),
        });
        cx.notify();
    }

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

    fn take_the_card_menu(&mut self, cx: &mut Context<Self>) -> Option<CardMenu> {
        let menu = self.card_menu.take();
        cx.notify();
        menu
    }

    pub(crate) fn run_from_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.take_the_card_menu(cx) else {
            return;
        };
        self.show_the_automation(menu.id, window, cx);
        self.run_the_automation(window, cx);
    }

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

    pub(crate) fn pause_or_resume_from_the_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.take_the_card_menu(cx) else {
            return;
        };
        let copy = self
            .automations
            .iter()
            .find(|one| one.id == menu.id && is_the_persons_own(&one.id))
            .cloned();
        if let Some(mut copy) = copy {
            copy.paused = !copy.paused;
            act!(
                cx,
                self.backend(),
                if copy.paused {
                    AppAction::AutomationPause
                } else {
                    AppAction::AutomationResume
                }
            );
            if let Some(kept) = self.automations.iter_mut().find(|one| one.id == copy.id) {
                kept.paused = copy.paused;
            }
            self.shell()
                .update(cx, |shell, cx| shell.keep_automation(copy, cx))
                .ok();
        }
        self.give_focus_back(menu.back, window, cx);
        cx.notify();
    }

    pub(crate) fn open_the_page_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|open| open.id.clone()) else {
            return;
        };
        let drawn = self.page_menu_drawn.get();
        let at = point(drawn.right() - px(MENU_WIDTH), drawn.bottom() + px(4.));
        self.open_the_card_menu(id, Some(at), window, cx);
    }

    pub(crate) fn edit_from_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.take_the_card_menu(cx) else {
            return;
        };
        self.show_the_automation(menu.id, window, cx);
        self.edit_the_automation(window, cx);
    }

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

    pub(crate) fn keep_the_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(renaming) = self.renaming.take() {
            self.give_focus_back(renaming.back, window, cx);
            cx.notify();
        }
    }

    pub(crate) fn delete_from_the_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.take_the_card_menu(cx) else {
            return;
        };
        self.ask_to_delete(menu.id, menu.back, window, cx);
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

    pub(crate) fn keep_the_automation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(deleting) = self.deleting.take() {
            self.give_focus_back(deleting.back, window, cx);
            cx.notify();
        }
    }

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
    pub(crate) fn automations_ask(&self, cx: &gpui_kit::App) -> bool {
        self.automations
            .as_ref()
            .is_some_and(|page| page.read(cx).is_asking())
    }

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
