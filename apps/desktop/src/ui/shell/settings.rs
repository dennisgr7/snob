//! Settings screen state and actions on [`SettingsPage`]: search,
//! language picker, section outline, theme and language selection, the
//! agents' section, the diagnostic data's (its level, its folder, the log's
//! detailed switch, the export and the report, through the engine's
//! `api::telemetry`, and forgetting it, from the storage's line of it), and
//! cache/history storage actions.
//!
//! Clearing cache or deleting history runs on in the engine even if the
//! person leaves [`Screen::Settings`](crate::state::flow::Screen::Settings)
//! before it finishes (`Shell::storage_work` and `Shell::storage_done`), so
//! reopening Settings shows it running or done.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, Context, Entity, FocusHandle, Pixels, Subscription, WeakEntity, Window, point, px,
};
use snob_core::Pk;
use snob_engine::local::storage::Kind;

use snob_core::telemetry::Depth;

use super::Shell;
use crate::backend::{Backend, Cleared, Forgotten, McpChange, McpClient, McpSettings, Storage};
use crate::state::prefs::{Appearance, ThemeChoice};
use crate::ui::input::act;
use crate::ui::look::Look;
use crate::ui::screens;
use crate::ui::screens::settings::Connect;
use crate::ui::scroll::OutlinedScroll;
use snob_core::telemetry::AppAction;

/// What clearing or deleting what is kept did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Done {
    Cleared(Cleared),
    Forgot(Forgotten),
}

/// What the agents' section last said of what was done there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum McpSaid {
    /// A client's configuration was copied, by its tile, with where it goes.
    Copied(&'static str, String),
    /// A client that takes a public address alone, by its tile: the address
    /// was copied, or there is none to copy yet.
    Remote { tile: &'static str, copied: bool },
    /// It could not be made: no `snob` beside the app.
    NotMade,
    /// The address was copied.
    AddressCopied,
    /// The key was copied.
    KeyCopied,
    /// A change was refused or not kept: why is in the log.
    Refused,
}

/// What the diagnostic data's section last said of what was done there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TelemetrySaid {
    /// An export was written, to this file.
    Exported(String),
    /// An export was not: why is in the log.
    NotExported,
    /// Everything recorded was removed.
    Forgotten,
    /// A change was not made: why is in the log.
    NotChanged,
}

/// The newest events recorded, shown over the settings while open.
pub(crate) struct RecordedView {
    /// What was read; `None` while it is, `Some(None)` when it could not be.
    pub recorded: Option<Option<crate::backend::Recorded>>,
    pub focus: FocusHandle,
    /// Its one answer, where focus starts.
    pub close: FocusHandle,
    /// What had focus when it opened, where focus goes back.
    pub from: Option<FocusHandle>,
}

/// How many of the newest events the view shows.
pub(crate) const RECORDED_SHOWN: u32 = 200;

/// The question deleting history asks first.
pub(crate) struct Forgetting {
    /// Whose: one account, or with `None` every one here.
    pub only: Option<Pk>,
    /// The account's name as the settings say it.
    pub name: String,
    pub focus: FocusHandle,
    /// The answer focus starts on: the one that changes nothing.
    pub cancel: FocusHandle,
    /// What had focus when it was asked, where it goes back.
    pub from: Option<FocusHandle>,
}

/// The settings while they are shown: what is typed in their search, where
/// their list is scrolled, and whether the languages are listed. Goes with
/// the screen.
pub(crate) struct SettingsPage {
    backend: Arc<dyn Backend>,
    system: Rc<dyn crate::system::System>,
    shell: WeakEntity<Shell>,
    pub search: Entity<InputState>,
    pub scroll: OutlinedScroll,
    pub choosing_language: bool,
    /// The language field, where focus goes back when its list closes, and
    /// where it was last drawn, which the list is put under.
    pub language_field: FocusHandle,
    pub language_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Each language listed, the one chosen focused when the list opens.
    pub language_options: Vec<FocusHandle>,
    /// Whether the outline of the sections is coming or going, and since
    /// when, by the executor's clock: none before the thumb was first held.
    pub outline: Option<(bool, Instant)>,
    /// What is kept, once measured.
    pub storage: Option<Storage>,
    /// The question deleting history asks first, while it is asked.
    pub forgetting: Option<Forgetting>,
    /// Whether the diagnostic report was copied on this visit to the
    /// settings: said until the screen is left.
    pub report_copied: bool,
    /// The MCP server's settings, once read; `Some(None)` when they could
    /// not be.
    pub mcp: Option<Option<McpSettings>>,
    /// What the agents' section last said, until the screen is left.
    pub mcp_said: Option<McpSaid>,
    /// Whether the agents' permissions are unfolded.
    pub mcp_permissions_open: bool,
    /// Whether the agents' advanced part is unfolded.
    pub mcp_advanced_open: bool,
    /// The one section a search last narrowed the page to: recorded as the
    /// screen gone to when it changes.
    pub searched: Option<crate::state::settings::Section>,
    /// Whether snob records and how much it keeps, once read; `Some(None)`
    /// when it could not be.
    pub telemetry: Option<Option<crate::backend::Telemetry>>,
    /// How much an export holds: the counts at least, as the person last
    /// chose.
    pub depth: Depth,
    /// What the diagnostic data's section last said, until the screen is left.
    pub telemetry_said: Option<TelemetrySaid>,
    /// The newest events, while they are shown.
    pub recorded: Option<RecordedView>,
    /// The section to bring into sight at the next frame.
    pub bring: Option<crate::state::settings::Section>,
    /// Whether the app starts with the system, once read.
    pub starts_with_system: Option<bool>,
    /// Whether the system took the last change of it: `Some(false)` says
    /// it refused, until the screen is left.
    pub start_said: Option<bool>,
    /// Whether closing the window leaves the app in the notification area,
    /// once read.
    pub keeps_in_tray: Option<bool>,
    _watching: Subscription,
}

impl SettingsPage {
    /// Creates the settings page state: nothing typed, at the top, and starts
    /// measuring what is kept on disk.
    pub(crate) fn new(
        backend: Arc<dyn Backend>,
        system: Rc<dyn crate::system::System>,
        shell: WeakEntity<Shell>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = Look::now(cx).tr("settings-search");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let scroll = OutlinedScroll::new();
        let watching = cx.subscribe_in(&search, window, |page, _, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                // What is found is read from the top.
                page.scroll.handle.set_offset(point(px(0.), px(0.)));
                cx.notify();
            }
        });
        let mut page = Self {
            backend,
            system,
            shell,
            search,
            scroll,
            choosing_language: false,
            language_field: cx.focus_handle(),
            language_bounds: Rc::default(),
            language_options: (0..screens::settings::LANGUAGES.len())
                .map(|_| cx.focus_handle())
                .collect(),
            outline: None,
            storage: None,
            forgetting: None,
            report_copied: false,
            mcp: None,
            mcp_said: None,
            mcp_permissions_open: false,
            mcp_advanced_open: false,
            searched: None,
            telemetry: None,
            depth: Depth::Stats,
            telemetry_said: None,
            recorded: None,
            bring: None,
            starts_with_system: None,
            start_said: None,
            keeps_in_tray: None,
            _watching: watching,
        };
        page.measure(window, cx);
        page.read_mcp(window, cx);
        page.read_telemetry(window, cx);
        page.read_background(window, cx);
        page.read_diagnostics_level(window, cx);
        page
    }

    /// Reads how much the diagnostic data written to a file holds.
    fn read_diagnostics_level(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.backend.diagnostics_level();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(depth) = reading.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.depth = depth;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Reads whether the app starts with the system and stays in the
    /// notification area.
    fn read_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = self.backend.starts_with_system();
        let keeps = self.backend.keeps_in_tray();
        cx.spawn_in(window, async move |this, cx| {
            let starts = starts.await.ok();
            let keeps = keeps.await.ok();
            this.update(cx, |this, cx| {
                this.starts_with_system = starts;
                this.keeps_in_tray = keeps;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Turns starting with the system on or off, and reads it back: the
    /// system may refuse, or keep it off.
    pub(crate) fn start_with_system(
        &mut self,
        on: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changing = self.backend.start_with_system(on);
        self.starts_with_system = Some(on);
        cx.notify();
        let backend = self.backend.clone();
        cx.spawn_in(window, async move |this, cx| {
            let took = changing.await.unwrap_or(false);
            let now = backend.starts_with_system().await.ok();
            this.update(cx, |this, cx| {
                this.start_said = Some(took);
                this.starts_with_system = now;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Turns staying in the notification area on or off.
    pub(crate) fn keep_in_tray(&mut self, on: bool, cx: &mut Context<Self>) {
        self.backend.remember_keeps_in_tray(on);
        self.keeps_in_tray = Some(on);
        cx.notify();
    }

    /// Reads whether snob records and how much it keeps.
    pub(crate) fn read_telemetry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.backend.telemetry();
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await.ok().flatten();
            this.update(cx, |this, cx| {
                this.telemetry = Some(read);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Takes what a change of the setting answered: the setting as kept
    /// after, or that it was not changed.
    fn told_telemetry(
        &mut self,
        told: Option<crate::backend::Telemetry>,
        said: Option<TelemetrySaid>,
        cx: &mut Context<Self>,
    ) {
        match told {
            Some(told) => {
                self.telemetry = Some(Some(told));
                self.telemetry_said = said;
            }
            None => self.telemetry_said = Some(TelemetrySaid::NotChanged),
        }
        self.say_telemetry(cx);
    }

    /// Turns recording on or off: on, from the app, which has no switch to
    /// turn it off, when the command line left it off.
    pub(crate) fn turn_telemetry(&mut self, on: bool, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::SetTelemetry, on);
        let turning = self.backend.turn_telemetry(on);
        cx.spawn(async move |this, cx| {
            let Ok(told) = turning.await else {
                return;
            };
            this.update(cx, |this, cx| this.told_telemetry(told, None, cx))
                .ok();
        })
        .detach();
    }

    /// Chooses how much an export holds, and remembers it.
    pub(crate) fn choose_depth(&mut self, depth: Depth, cx: &mut Context<Self>) {
        act!(
            cx,
            self.backend,
            AppAction::ChooseExportDepth,
            depth = depth.as_str()
        );
        self.depth = depth;
        self.backend.remember_diagnostics_level(depth);
        cx.notify();
    }

    /// Asks the person for a folder, and writes what was recorded there.
    pub(crate) fn export_recorded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(
            cx,
            self.backend,
            AppAction::ExportRecorded,
            depth = self.depth.as_str()
        );
        let folder = self.system.choose_folder(cx);
        let (backend, depth) = (Arc::clone(&self.backend), self.depth);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(folder)) = folder.await else {
                return;
            };
            let Ok(written) = backend.export_recorded(depth, folder).await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.telemetry_said = Some(match written {
                    Ok(exported) => TelemetrySaid::Exported(exported.file),
                    Err(_) => TelemetrySaid::NotExported,
                });
                this.say_telemetry(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Removes everything recorded; recording goes on while it is on. What
    /// is kept is measured again after.
    pub(crate) fn forget_recorded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::ForgetRecorded);
        let forgetting = self.backend.forget_recorded();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(told) = forgetting.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.told_telemetry(told, Some(TelemetrySaid::Forgotten), cx);
                this.measure(window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Shows the newest events recorded over the settings.
    pub(crate) fn see_recorded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::SeeRecorded);
        self.backend.record(snob_core::telemetry::Event::Screen {
            screen: snob_core::telemetry::Screen::RecordedView,
        });
        let from = window.focused(cx);
        self.choosing_language = false;
        let (focus, close) = (cx.focus_handle(), cx.focus_handle());
        window.focus(&close, cx);
        self.recorded = Some(RecordedView {
            recorded: None,
            focus,
            close,
            from,
        });
        let reading = self.backend.recorded(RECORDED_SHOWN);
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await.ok().flatten();
            this.update(cx, |this, cx| {
                if let Some(view) = &mut this.recorded {
                    view.recorded = Some(read);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Closes the view of what was recorded, focus back where it was.
    pub(crate) fn close_recorded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.recorded.take() else {
            return;
        };
        if let Some(from) = view.from {
            window.focus(&from, cx);
        }
        cx.notify();
    }

    /// Says what the usage record's section did, for a screen reader too.
    fn say_telemetry(&mut self, cx: &mut Context<Self>) {
        if let Some(said) = &self.telemetry_said {
            let look = Look::now(cx).clone();
            let said = screens::settings::telemetry_said_words(said, &look);
            self.shell
                .update(cx, |shell, cx| shell.announce(said, cx))
                .ok();
        }
        cx.notify();
    }

    /// Reads the MCP server's settings, for the agents' section.
    pub(crate) fn read_mcp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let reading = self.backend.mcp_settings();
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await.ok().flatten();
            this.update(cx, |this, cx| {
                this.mcp = Some(read);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Changes the MCP server's settings as `change` says, and shows them
    /// as kept after, or why not.
    pub(crate) fn change_mcp(&mut self, change: McpChange, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::ChangeMcpSettings);
        let changing = self.backend.change_mcp(change);
        cx.spawn(async move |this, cx| {
            let Ok(changed) = changing.await else {
                return;
            };
            this.update(cx, |this, cx| {
                match changed {
                    Ok(settings) => {
                        this.mcp = Some(Some(settings));
                        this.mcp_said = None;
                    }
                    Err(_) => this.mcp_said = Some(McpSaid::Refused),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Does what a client's tile says: copies its configuration, or for a
    /// client that takes a public address alone, the address.
    pub(crate) fn connect(&mut self, tile: &'static str, connect: Connect, cx: &mut Context<Self>) {
        match connect {
            Connect::Config(client) => self.copy_the_config(client, tile, cx),
            Connect::Other => self.copy_the_config(McpClient::ClaudeDesktop, tile, cx),
            Connect::Remote => self.copy_the_public_address(tile, cx),
        }
    }

    /// Copies what `client` adds to its configuration, and says where it
    /// goes, for the tile `tile`.
    fn copy_the_config(&mut self, client: McpClient, tile: &'static str, cx: &mut Context<Self>) {
        act!(
            cx,
            self.backend,
            AppAction::CopyMcpConfig,
            client = client.as_str()
        );
        let making = self.backend.mcp_client_config(client);
        cx.spawn(async move |this, cx| {
            let Ok(made) = making.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.mcp_said = Some(match made {
                    Some(config) => {
                        this.system.copy(&config.snippet, cx);
                        let look = Look::now(cx).clone();
                        let whereto = match tile {
                            "mcp-tile-other" => look.tr("settings-mcp-other-whereto"),
                            "mcp-tile-chatgpt" => format!(
                                "{} {}",
                                config.whereto,
                                look.tr("settings-mcp-chatgpt-whereto")
                            ),
                            _ => config.whereto,
                        };
                        McpSaid::Copied(tile, whereto)
                    }
                    None => McpSaid::NotMade,
                });
                this.say_mcp(cx);
            })
            .ok();
        })
        .detach();
    }

    /// For a client that reaches snob only at a public https address: copies
    /// it when a tunnel's is kept, and says how to serve one when not.
    fn copy_the_public_address(&mut self, tile: &'static str, cx: &mut Context<Self>) {
        let public = self
            .mcp
            .as_ref()
            .and_then(|mcp| mcp.as_ref())
            .and_then(|mcp| mcp.public_url.as_ref().and(mcp.address.clone()));
        if let Some(address) = &public {
            act!(cx, self.backend, AppAction::CopyMcpAddress);
            self.system.copy(address, cx);
        }
        self.mcp_said = Some(McpSaid::Remote {
            tile,
            copied: public.is_some(),
        });
        self.say_mcp(cx);
    }

    /// Copies the address clients reach `snob mcp --listen` at.
    pub(crate) fn copy_the_address(&mut self, cx: &mut Context<Self>) {
        let Some(Some(address)) = self
            .mcp
            .as_ref()
            .map(|mcp| mcp.as_ref().and_then(|mcp| mcp.address.clone()))
        else {
            return;
        };
        act!(cx, self.backend, AppAction::CopyMcpAddress);
        self.system.copy(&address, cx);
        self.mcp_said = Some(McpSaid::AddressCopied);
        self.say_mcp(cx);
    }

    /// Copies the key, which goes nowhere else: not to the log, the screen
    /// or a file.
    pub(crate) fn copy_the_key(&mut self, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::CopyMcpKey);
        let reading = self.backend.mcp_key();
        cx.spawn(async move |this, cx| {
            let Ok(Some(key)) = reading.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.system.copy(key.expose(), cx);
                drop(key);
                this.mcp_said = Some(McpSaid::KeyCopied);
                this.say_mcp(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Says what the agents' section did, for a screen reader too.
    fn say_mcp(&mut self, cx: &mut Context<Self>) {
        if let Some(said) = &self.mcp_said {
            let look = Look::now(cx).clone();
            let said = screens::settings::mcp_said_words(said, &look);
            self.shell
                .update(cx, |shell, cx| shell.announce(said, cx))
                .ok();
        }
        cx.notify();
    }

    /// Measures what is kept, for the settings shown.
    pub(crate) fn measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let measuring = self.backend.storage();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(storage) = measuring.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.storage = Some(storage);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Removes the cache of `only`, or of every account with `None`, says
    /// what that freed, and measures again. **Asks nothing**: what a view
    /// showed at once is fetched again.
    pub(crate) fn clear_the_cache(
        &mut self,
        only: Option<Pk>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.shell
            .update(cx, |shell, cx| shell.clear_the_cache(only, window, cx))
            .ok();
    }

    /// Asks before deleting the history of `only`, or of every account
    /// with `None`, named `name`.
    pub(crate) fn ask_to_forget(
        &mut self,
        only: Option<Pk>,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = window.focused(cx);
        if self
            .shell
            .read_with(cx, |shell, _| shell.storage_work.is_some())
            .unwrap_or(false)
        {
            return;
        }
        self.choosing_language = false;
        let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
        window.focus(&cancel, cx);
        self.forgetting = Some(Forgetting {
            only,
            name,
            focus,
            cancel,
            from,
        });
        cx.notify();
    }

    /// The answer was no: nothing is deleted.
    pub(crate) fn keep_the_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.forgetting.take() else {
            return;
        };
        if let Some(from) = asked.from {
            window.focus(&from, cx);
        }
        cx.notify();
    }

    /// The answer was yes: the history asked about is deleted, what that
    /// freed is said, and what is kept is measured again.
    pub(crate) fn forget_the_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.forgetting.take() else {
            return;
        };
        if let Some(from) = &asked.from {
            window.focus(from, cx);
        }
        let only = asked.only;
        self.shell
            .update(cx, |shell, cx| shell.start_forget_history(only, window, cx))
            .ok();
        cx.notify();
    }

    /// Updates displayed storage estimates right after cache clearing or
    /// history deletion finishes, and triggers a fresh measurement.
    pub(crate) fn after_working(
        &mut self,
        only: Option<Pk>,
        done: Option<Done>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(done), Some(storage)) = (done, &mut self.storage) {
            // Gone until measured again, so nothing is offered on what was
            // just removed.
            let forgot = matches!(done, Done::Forgot(_));
            for account in &mut storage.accounts {
                if only.is_none_or(|pk| pk == account.pk) {
                    account.cache = Default::default();
                    if forgot {
                        account.history = Default::default();
                    }
                }
            }
            if only.is_none() {
                for (kind, size) in &mut storage.kinds {
                    if *kind == Kind::Cache {
                        *size = Default::default();
                    }
                }
            }
        }
        self.measure(window, cx);
    }

    /// Draws the app in `theme` from now on, whatever the system says, or
    /// with [`ThemeChoice::System`] as the system says.
    pub(crate) fn choose_theme(&mut self, theme: ThemeChoice, cx: &mut Context<Self>) {
        let look = Look::now(cx).clone();
        if look.chosen.theme == theme {
            return;
        }
        act!(cx, self.backend, AppAction::ChooseTheme, ?theme);
        self.choose(
            Appearance {
                theme,
                ..look.chosen.clone()
            },
            &look,
            cx,
        );
    }

    /// Speaks `language` from now on, or with none the system's.
    pub(crate) fn choose_language(
        &mut self,
        language: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choosing_language = false;
        window.focus(&self.language_field, cx);
        let look = Look::now(cx).clone();
        if look.chosen.language == language {
            cx.notify();
            return;
        }
        act!(
            cx,
            self.backend,
            AppAction::ChooseLanguage,
            language = language.as_deref().unwrap_or("system")
        );
        self.choose(
            Appearance {
                language,
                ..look.chosen.clone()
            },
            &look,
            cx,
        );
        let now = Look::now(cx).clone();
        window.set_window_title(&now.tr("window-title"));
        let placeholder = now.tr("settings-search");
        self.search.update(cx, |search, cx| {
            search.set_placeholder(placeholder, window, cx);
        });
    }

    /// Wears `chosen` over what the system says, and remembers it.
    fn choose(&self, chosen: Appearance, look: &Look, cx: &mut Context<Self>) {
        self.backend.remember_appearance(chosen.clone());
        crate::ui::look::wear(
            Look::chosen(look.settings.clone(), chosen, look.testing),
            cx,
        );
        cx.notify();
    }

    /// Lists the languages under their field, the one chosen focused, or
    /// stops listing them, focus back on the field.
    pub(crate) fn toggle_the_languages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = Look::now(cx).chosen.language.clone();
        self.choosing_language = !self.choosing_language;
        if self.choosing_language {
            let at = screens::settings::LANGUAGES
                .iter()
                .position(|(tag, _)| *tag == chosen.as_deref())
                .unwrap_or(0);
            window.focus(&self.language_options[at], cx);
        } else {
            window.focus(&self.language_field, cx);
        }
        cx.notify();
    }

    /// The languages stop being listed, as a press outside them does: focus
    /// stays where the press put it.
    pub(crate) fn close_the_languages(&mut self, cx: &mut Context<Self>) {
        if self.choosing_language {
            self.choosing_language = false;
            cx.notify();
        }
    }

    /// Turns the log's detailed level on or off.
    pub(crate) fn set_detailed(&mut self, on: bool, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::SetDetailedLogging, on);
        self.backend.set_detailed(on);
        cx.notify();
    }

    /// Opens the logs folder in the system file manager.
    pub(crate) fn open_the_logs(&mut self, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::OpenLogsFolder);
        let folder = self.backend.logs_dir();
        self.system.open_folder(&folder, cx);
    }

    /// Copies the diagnostic report, and says so.
    pub(crate) fn copy_the_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| shell.copy_the_report(window, cx))
            .ok();
    }
}

impl Shell {
    /// Enters the Settings screen, creating a fresh [`SettingsPage`] entity.
    pub(super) fn enter_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = Arc::clone(&self.backend);
        let system = Rc::clone(&self.system);
        let shell = cx.entity().downgrade();
        let page = cx.new(|cx| SettingsPage::new(backend, system, shell, window, cx));
        if let Some(section) = self.bring_settings.take() {
            page.update(cx, |page, _| page.bring = Some(section));
            self.backend.record(snob_core::telemetry::Event::Screen {
                screen: crate::state::telemetry::section(section),
            });
        }
        self._settings_obs = Some(cx.observe(&page, |_, _, cx| cx.notify()));
        self.settings = Some(page);
    }

    /// Leaves the Settings screen, dropping its [`SettingsPage`] entity.
    pub(super) fn leave_settings(&mut self) {
        self.settings = None;
        self._settings_obs = None;
    }

    /// Removes the cache of `only`, or of every account with `None`, says
    /// what that freed, and measures again. **Asks nothing**: what a view
    /// showed at once is fetched again.
    pub(crate) fn clear_the_cache(
        &mut self,
        only: Option<Pk>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.storage_work.is_some() {
            return;
        }
        act!(
            cx,
            self.backend,
            AppAction::ClearCache,
            all = only.is_none()
        );
        self.storage_work = Some(only);
        self.storage_done = None;
        let clearing = self.backend.clear_cache(only);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let cleared = clearing.await.ok();
            this.update_in(cx, |this, window, cx| {
                this.after_working(only, cleared.map(Done::Cleared), window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Starts deleting history of `only`, or of every account with `None`.
    pub(crate) fn start_forget_history(
        &mut self,
        only: Option<Pk>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.storage_work.is_some() {
            return;
        }
        act!(
            cx,
            self.backend,
            AppAction::ForgetHistory,
            all = only.is_none()
        );
        self.storage_work = Some(only);
        self.storage_done = None;
        let forgetting = self.backend.forget_history(only);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let forgot = forgetting.await.ok();
            this.update_in(cx, |this, window, cx| {
                this.after_working(only, forgot.map(Done::Forgot), window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// What follows a clearing or a deletion, whatever screen is shown: the
    /// accounts read again, since their pictures were in the cache, and
    /// what it did said; what is kept measured again when the settings are
    /// shown.
    fn after_working(
        &mut self,
        only: Option<Pk>,
        done: Option<Done>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.look_again(window, cx);
        if let Some(done) = done {
            let look = Look::now(cx).clone();
            let said = screens::settings::done_words(done, &look);
            self.announce(said, cx);
        }
        self.storage_work = None;
        self.storage_done = done.map(|done| (only, done));
        cx.notify();
        let Some(page) = self.settings.clone() else {
            return;
        };
        page.update(cx, |page, cx| {
            page.after_working(only, done, window, cx);
        });
    }

    pub(crate) fn open_the_logs(&mut self, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::OpenLogsFolder);
        let folder = self.backend.logs_dir();
        self.system.open_folder(&folder, cx);
    }

    /// Copies the diagnostic report, and says so.
    pub(crate) fn copy_the_report(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::CopyDiagnosticReport);
        let writing = self.backend.diagnostic_report();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(report) = writing.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.system.copy(&report, cx);
                if let Some(page) = &this.settings {
                    page.update(cx, |page, cx| {
                        page.report_copied = true;
                        cx.notify();
                    });
                }
                let said = Look::now(cx).tr("settings-report-copied");
                this.announce(said, cx);
            })
            .ok();
        })
        .detach();
    }
}
