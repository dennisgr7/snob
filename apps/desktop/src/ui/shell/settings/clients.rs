use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, FocusHandle, Window};
use snob_core::doc::mcp::{AgentKind, McpGrantAsked, McpGrants};
use snob_core::telemetry::AppAction;

use super::SettingsPage;
use crate::ui::input::act;
use crate::ui::look::Look;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ClientsSaid {
    Allowed(AgentKind),
    Denied,
    Revoked,
    NotChanged,
}

pub(crate) struct AllowQuestion {
    pub asked: McpGrantAsked,
    pub code: Entity<InputState>,
    pub wrong: bool,
    pub focus: FocusHandle,
    pub from: Option<FocusHandle>,
}

impl SettingsPage {
    pub(crate) fn read_grants(&mut self, cx: &mut Context<Self>) {
        let reading = self.backend.mcp_grants();
        cx.spawn(async move |this, cx| {
            let read = reading.await.ok().flatten();
            this.update(cx, |this, cx| {
                if read.is_some() || this.grants.is_none() {
                    this.grants = Some(read);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn grants_changed(&mut self, grants: McpGrants, cx: &mut Context<Self>) {
        if let Some(asked) = &self.allow_question
            && !grants.asking.iter().any(|each| each.id == asked.asked.id)
        {
            self.allow_question = None;
        }
        self.grants = Some(Some(grants));
        cx.notify();
    }

    pub(crate) fn ask_to_allow(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self
            .grants
            .as_ref()
            .and_then(Option::as_ref)
            .and_then(|grants| grants.asking.iter().find(|asked| asked.id == id))
            .cloned()
        else {
            return;
        };
        act!(
            cx,
            self.backend,
            AppAction::AskToAllowMcpClient,
            agent = asked.agent.as_str()
        );
        self.backend.record(snob_core::telemetry::Event::Screen {
            screen: snob_core::telemetry::Screen::McpAllow,
        });
        self.choosing_language = false;
        let from = window.focused(cx);
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("XXXX-XXXX".to_string()));
        let focus = cx.focus_handle();
        code.update(cx, |code, cx| code.focus(window, cx));
        self.allow_question = Some(AllowQuestion {
            asked,
            code,
            wrong: false,
            focus,
            from,
        });
        cx.notify();
    }

    pub(crate) fn keep_asking(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.allow_question.take() else {
            return;
        };
        if let Some(from) = asked.from {
            window.focus(&from, cx);
        }
        cx.notify();
    }

    pub(crate) fn allow_the_client(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = &self.allow_question else {
            return;
        };
        let code = asked.code.read(cx).value().to_string();
        if code.trim().is_empty() {
            return;
        }
        act!(
            cx,
            self.backend,
            AppAction::AllowMcpClient,
            agent = asked.asked.agent.as_str()
        );
        let allowing = self.backend.allow_mcp_client(asked.asked.id.clone(), code);
        let id = asked.asked.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(allowed) = allowing.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                match allowed {
                    Ok(allowed) => {
                        if let Some(asked) = this.allow_question.take()
                            && let Some(from) = asked.from
                        {
                            window.focus(&from, cx);
                        }
                        this.clients_said = Some(ClientsSaid::Allowed(allowed.agent));
                        this.say_clients(cx);
                        this.read_grants(cx);
                    }
                    Err(_) => {
                        if let Some(asked) = &mut this.allow_question
                            && asked.asked.id == id
                        {
                            asked.wrong = true;
                            asked.code.update(cx, |code, cx| code.focus(window, cx));
                            let look = Look::now(cx).clone();
                            let said = look.tr("mcp-allow-wrong");
                            this.shell
                                .update(cx, |shell, cx| shell.announce(said, cx))
                                .ok();
                        }
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn deny_client(&mut self, id: String, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::DenyMcpClient);
        let denying = self.backend.deny_mcp_client(id);
        self.answered(denying, ClientsSaid::Denied, cx);
    }

    pub(crate) fn revoke_grants(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        act!(
            cx,
            self.backend,
            if id.is_some() {
                AppAction::RevokeMcpGrant
            } else {
                AppAction::RevokeMcpGrants
            }
        );
        let revoking = self.backend.revoke_mcp_grants(id);
        self.answered(revoking, ClientsSaid::Revoked, cx);
    }

    fn answered(
        &mut self,
        answer: crate::backend::Answer<Result<(), crate::backend::NotKept>>,
        done: ClientsSaid,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let Ok(answered) = answer.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.clients_said = Some(match answered {
                    Ok(()) => done,
                    Err(_) => ClientsSaid::NotChanged,
                });
                this.say_clients(cx);
                this.read_grants(cx);
            })
            .ok();
        })
        .detach();
    }

    fn say_clients(&mut self, cx: &mut Context<Self>) {
        if let Some(said) = &self.clients_said {
            let look = Look::now(cx).clone();
            let said = crate::ui::screens::settings::clients_said_words(said, &look);
            self.shell
                .update(cx, |shell, cx| shell.announce(said, cx))
                .ok();
        }
        cx.notify();
    }
}

const SIGNED_IN_LOOKS: u32 = 120;
const SIGNED_IN_LOOKED_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

impl super::Shell {
    pub fn show_clients_asking(&mut self, window: &mut Window, cx: &mut Context<super::Shell>) {
        if !self.shown().signed_in() {
            cx.spawn_in(window, async move |this, cx| {
                for _ in 0..SIGNED_IN_LOOKS {
                    cx.background_executor().timer(SIGNED_IN_LOOKED_EVERY).await;
                    let shown = this
                        .update_in(cx, |this, window, cx| {
                            let signed_in = this.shown().signed_in();
                            if signed_in {
                                this.show_clients_asking(window, cx);
                            }
                            signed_in
                        })
                        .unwrap_or(true);
                    if shown {
                        return;
                    }
                }
            })
            .detach();
            return;
        }
        act!(cx, self.backend, AppAction::OpenClientAsking);
        if let Some(page) = &self.settings {
            page.update(cx, |page, cx| page.read_grants(cx));
        }
        self.show_settings(Some(crate::state::settings::Section::Mcp), window, cx);
    }

    pub fn grants_changed(&mut self, grants: McpGrants, cx: &mut Context<super::Shell>) {
        if let Some(page) = &self.settings {
            page.update(cx, |page, cx| page.grants_changed(grants, cx));
        }
    }

    pub fn shows_clients(&self) -> bool {
        self.settings.is_some()
    }
}
