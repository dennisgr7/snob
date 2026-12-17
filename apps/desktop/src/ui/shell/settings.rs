//! The settings' state and actions on [`SettingsPage`]: search, the
//! section chosen among the categories, language picker, theme and
//! language selection, the agents' section, the diagnostic data's (its
//! level, its folder, the log's detailed switch, the export and the report,
//! through the engine's `api::telemetry`, and forgetting it, from the
//! storage's line of it), and cache/history storage actions.
//!
//! **The settings are no screen**: they open over the one shown, which
//! stays as it was under them, and what plays there is paused
//! (`Shell::show_settings`). The page lives while they are open, and
//! closing them hands focus back to what had it.
//!
//! Clearing cache or deleting history runs on in the engine even if the
//! person closes the settings before it finishes (`Shell::storage_work` and
//! `Shell::storage_done`), so opening them again shows it running or done.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, Context, Entity, FocusHandle, Pixels, ScrollHandle, Subscription, WeakEntity, Window,
    point, px,
};
use snob_core::Pk;
use snob_engine::local::storage::Kind;

use snob_core::telemetry::Depth;

use super::Shell;
use crate::backend::{
    Backend, Cleared, Forgotten, McpChange, McpClient, McpClientConfig, McpSettings, Storage,
};
use crate::state::prefs::{Appearance, ThemeChoice};
use crate::state::settings::Section;
use crate::ui::input::act;
use crate::ui::look::Look;
use crate::ui::screens;
use crate::ui::screens::settings::Connect;
use snob_core::telemetry::AppAction;

mod clients;
pub(crate) use clients::{AllowQuestion, ClientsSaid};

/// What clearing or deleting what is kept did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Done {
    Cleared(Cleared),
    Forgot(Forgotten),
}

/// What the agents' section last said of what was done there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum McpSaid {
    /// A client's configuration was copied, by its tile.
    Copied(&'static str),
    /// The address was copied.
    AddressCopied,
    /// The key was copied.
    KeyCopied,
    /// A key was made, and copied: the only time it is handed over.
    KeyMade,
    /// The key was revoked.
    KeyRevoked,
    /// The key was not made or revoked: why is in the log.
    KeyNotChanged,
    /// A change was refused or not kept: why is in the log.
    Refused,
    /// A value given was not kept, by the message that says what it takes.
    NotKept(&'static str),
}

/// What a client's tile shows over the settings: how to add snob to it,
/// and what to add, to copy.
pub(crate) struct Connecting {
    pub tile: &'static str,
    /// The client whose configuration is shown: for Claude's tile, Claude
    /// Desktop or Claude Code, as chosen.
    pub client: McpClient,
    /// What it adds, once made; `Some(None)` when it could not be.
    pub config: Option<Option<McpClientConfig>>,
    /// A client that reaches only a public https address: no configuration
    /// is made for it, and what is copied is `address`.
    pub remote: bool,
    /// The public address kept when the dialog was opened, for a `remote` one.
    pub address: Option<String>,
    pub copied: bool,
    pub focus: FocusHandle,
    /// Where focus starts: the answer that copies nothing.
    pub close: FocusHandle,
    pub from: Option<FocusHandle>,
}

impl Connecting {
    /// What is copied: the public address for a `remote` client, else the
    /// one command a client has to add snob, else what goes in its
    /// configuration.
    pub(crate) fn text(&self) -> Option<&str> {
        if self.remote {
            return self.address.as_deref();
        }
        let config = self.config.as_ref()?.as_ref()?;
        Some(config.command.as_deref().unwrap_or(&config.snippet))
    }
}

/// What the question about the key asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAsk {
    /// A new key in place of the one kept.
    Change,
    Revoke,
}

/// The question changing or revoking the key asks first.
pub(crate) struct KeyQuestion {
    pub ask: KeyAsk,
    pub focus: FocusHandle,
    /// The answer focus starts on: the one that changes nothing.
    pub cancel: FocusHandle,
    pub from: Option<FocusHandle>,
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

/// The settings while they are open: the section chosen, what is typed in
/// their search, where their pane is scrolled, and whether the languages
/// are listed.
pub(crate) struct SettingsPage {
    backend: Arc<dyn Backend>,
    system: Rc<dyn crate::system::System>,
    shell: WeakEntity<Shell>,
    /// The section shown while nothing is typed.
    pub section: Section,
    /// What keeps focus inside the settings, and the pane's title, where
    /// focus starts.
    pub focus: FocusHandle,
    pub title: FocusHandle,
    /// What had focus when they opened, where it goes back.
    pub from: Option<FocusHandle>,
    /// The way back from a page of a section's, where focus goes as the
    /// page opens: the row that opened it is drawn no more.
    pub back: FocusHandle,
    /// The row that opens the acknowledgments, where focus goes back.
    pub thanks: FocusHandle,
    pub search: Entity<InputState>,
    pub scroll: ScrollHandle,
    /// Whether the pane is scrolled past its title, which then shows over
    /// what scrolls.
    pub scrolled: bool,
    pub choosing_language: bool,
    /// The language field, where focus goes back when its list closes, and
    /// where it was last drawn, which the list is put under.
    pub language_field: FocusHandle,
    pub language_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Each language listed, the one chosen focused when the list opens.
    pub language_options: Vec<FocusHandle>,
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
    /// Whether the list of accounts agents can reach is unfolded.
    pub mcp_accounts_open: bool,
    /// Whether the agents' advanced part is unfolded.
    pub mcp_advanced_open: bool,
    /// A client's tile pressed: how to connect it, over the settings.
    pub connecting: Option<Connecting>,
    /// The question changing or revoking the key asks, while asked.
    pub key_question: Option<KeyQuestion>,
    /// The clients allowed over OAuth and those asking, once read;
    /// `Some(None)` when they could not be.
    pub grants: Option<Option<crate::backend::McpGrants>>,
    /// The code a client's page shows, asked for to allow it.
    pub allow_question: Option<AllowQuestion>,
    /// What the allowed clients' part last said, until the screen is left.
    pub clients_said: Option<ClientsSaid>,
    /// The address to serve at and the public one, as typed.
    pub listen_input: Entity<InputState>,
    pub public_input: Entity<InputState>,
    /// The one section a search last narrowed the page to: recorded as the
    /// screen gone to when it changes.
    pub searched: Option<Section>,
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
    /// Whether the app starts with the system, once read.
    pub starts_with_system: Option<bool>,
    /// Whether the system took the last change of it: `Some(false)` says
    /// it refused, until the screen is left.
    pub start_said: Option<bool>,
    /// Whether closing the window leaves the app in the notification area,
    /// once read.
    pub keeps_in_tray: Option<bool>,
    /// Whether Incognito is on, once read.
    pub incognito: Option<bool>,
    _watching: Subscription,
}

impl SettingsPage {
    /// Creates the settings page state: at `section`, nothing typed, at the
    /// top, and starts measuring what is kept on disk.
    pub(crate) fn new(
        backend: Arc<dyn Backend>,
        system: Rc<dyn crate::system::System>,
        shell: WeakEntity<Shell>,
        section: Section,
        from: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = Look::now(cx).tr("settings-search-placeholder");
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        let scroll = ScrollHandle::new();
        let listen_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("127.0.0.1:8750".to_string()));
        let public_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("https://snob.example.com/mcp".to_string())
        });
        let watching = cx.subscribe_in(&search, window, |page, _, event: &InputEvent, _, cx| {
            if let InputEvent::Change = event {
                // What is found is read from the top.
                page.scroll.set_offset(point(px(0.), px(0.)));
                page.scrolled = false;
                cx.notify();
            }
        });
        let mut page = Self {
            backend,
            system,
            shell,
            section,
            focus: cx.focus_handle(),
            title: cx.focus_handle(),
            from,
            back: cx.focus_handle(),
            thanks: cx.focus_handle(),
            search,
            scroll,
            scrolled: false,
            choosing_language: false,
            language_field: cx.focus_handle(),
            language_bounds: Rc::default(),
            language_options: (0..screens::settings::LANGUAGES.len())
                .map(|_| cx.focus_handle())
                .collect(),
            storage: None,
            forgetting: None,
            report_copied: false,
            mcp: None,
            mcp_said: None,
            mcp_permissions_open: false,
            mcp_accounts_open: false,
            mcp_advanced_open: false,
            connecting: None,
            key_question: None,
            grants: None,
            allow_question: None,
            clients_said: None,
            listen_input,
            public_input,
            searched: None,
            telemetry: None,
            depth: Depth::Stats,
            telemetry_said: None,
            recorded: None,
            starts_with_system: None,
            start_said: None,
            keeps_in_tray: None,
            incognito: None,
            _watching: watching,
        };
        page.measure(window, cx);
        page.read_mcp(window, cx);
        page.read_grants(cx);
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

    /// Reads whether the app starts with the system, stays in the
    /// notification area and is incognito.
    fn read_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = self.backend.starts_with_system();
        let keeps = self.backend.keeps_in_tray();
        let incognito = self.backend.incognito();
        cx.spawn_in(window, async move |this, cx| {
            let starts = starts.await.ok();
            let keeps = keeps.await.ok();
            let incognito = incognito.await.ok();
            this.update(cx, |this, cx| {
                this.starts_with_system = starts;
                this.keeps_in_tray = keeps;
                this.incognito = incognito;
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

    /// Turns Incognito on or off. Off reaches only the stories shown from
    /// now on.
    pub(crate) fn set_incognito(&mut self, on: bool, cx: &mut Context<Self>) {
        self.backend.remember_incognito(on);
        self.incognito = Some(on);
        self.shell
            .update(cx, |shell, cx| {
                if let Some(stories) = shell.stories.clone() {
                    stories.update(cx, |page, cx| page.incognito_changed(on, cx));
                }
            })
            .ok();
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
        self.change_mcp_saying(change, McpSaid::Refused, cx);
    }

    /// Changes the settings as `change` says, `refused` said when they are
    /// not kept.
    fn change_mcp_saying(&mut self, change: McpChange, refused: McpSaid, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::ChangeMcpSettings);
        let changing = self.backend.change_mcp(change);
        cx.spawn(async move |this, cx| {
            let Ok(changed) = changing.await else {
                return;
            };
            this.update(cx, |this, cx| match changed {
                Ok(settings) => {
                    this.mcp = Some(Some(settings));
                    this.mcp_said = None;
                    cx.notify();
                }
                Err(_) => {
                    this.mcp_said = Some(refused);
                    this.say_mcp(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks the person for the folder an agent's downloads go to, and keeps
    /// it.
    pub(crate) fn choose_downloads(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.system.choose_folder(cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Some(folder)) = folder.await else {
                return;
            };
            this.update(cx, |this, cx| {
                let refused = McpSaid::NotKept("settings-mcp-downloads-refused");
                match folder.to_str() {
                    Some(folder) => this.change_mcp_saying(
                        McpChange {
                            downloads_dir: Some(Some(folder.to_string())),
                            ..McpChange::default()
                        },
                        refused,
                        cx,
                    ),
                    None => {
                        this.mcp_said = Some(refused);
                        this.say_mcp(cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Keeps the address typed for `snob mcp --listen` to serve at, or the
    /// public one, as `public` says; nothing typed changes nothing.
    pub(crate) fn keep_address(
        &mut self,
        public: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = if public {
            self.public_input.clone()
        } else {
            self.listen_input.clone()
        };
        let typed = input.read(cx).value().trim().to_string();
        if typed.is_empty() {
            return;
        }
        let (change, refused) = if public {
            (
                McpChange {
                    public_url: Some(Some(typed)),
                    ..McpChange::default()
                },
                "settings-mcp-public-refused",
            )
        } else {
            (
                McpChange {
                    listen: Some(Some(typed)),
                    ..McpChange::default()
                },
                "settings-mcp-listen-refused",
            )
        };
        act!(cx, self.backend, AppAction::ChangeMcpSettings);
        let changing = self.backend.change_mcp(change);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(changed) = changing.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| match changed {
                Ok(settings) => {
                    this.mcp = Some(Some(settings));
                    this.mcp_said = None;
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    cx.notify();
                }
                Err(_) => {
                    this.mcp_said = Some(McpSaid::NotKept(refused));
                    this.say_mcp(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Forgets the address to serve at, or the public one.
    pub(crate) fn remove_address(&mut self, public: bool, cx: &mut Context<Self>) {
        let change = if public {
            McpChange {
                public_url: Some(None),
                ..McpChange::default()
            }
        } else {
            McpChange {
                listen: Some(None),
                ..McpChange::default()
            }
        };
        self.change_mcp(change, cx);
    }

    /// Does what a client's tile says: shows how to connect it.
    pub(crate) fn connect(
        &mut self,
        tile: &'static str,
        connect: Connect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remote = connect == Connect::Remote;
        let client = match connect {
            Connect::Config(client) => client,
            Connect::Claude | Connect::Other | Connect::Remote => McpClient::ClaudeDesktop,
        };
        let named = if remote { tile } else { client.as_str() };
        act!(cx, self.backend, AppAction::OpenMcpConnect, client = named);
        self.backend.record(snob_core::telemetry::Event::Screen {
            screen: snob_core::telemetry::Screen::McpConnect,
        });
        self.choosing_language = false;
        let from = window.focused(cx);
        let (focus, close) = (cx.focus_handle(), cx.focus_handle());
        window.focus(&close, cx);
        self.connecting = Some(Connecting {
            tile,
            client,
            config: None,
            remote,
            address: remote.then(|| self.public_address()).flatten(),
            copied: false,
            focus,
            close,
            from,
        });
        if remote {
            cx.notify();
        } else {
            self.make_the_config(cx);
        }
    }

    /// Shows `client`'s configuration in place of the one shown: Claude's
    /// tile shows Claude Desktop's or Claude Code's.
    pub(crate) fn connect_as(&mut self, client: McpClient, cx: &mut Context<Self>) {
        let Some(connecting) = &mut self.connecting else {
            return;
        };
        if connecting.client == client {
            return;
        }
        connecting.client = client;
        connecting.config = None;
        connecting.copied = false;
        self.make_the_config(cx);
    }

    /// Makes the configuration of the client shown.
    fn make_the_config(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.connecting.as_ref().map(|shown| shown.client) else {
            return;
        };
        let making = self.backend.mcp_client_config(client);
        cx.spawn(async move |this, cx| {
            let Ok(made) = making.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if let Some(shown) = &mut this.connecting
                    && shown.client == client
                {
                    shown.config = Some(made);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Copies what the client shown adds, the command, the configuration or
    /// the public address, and says so.
    pub(crate) fn copy_the_config(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = &mut self.connecting else {
            return;
        };
        let Some(text) = shown.text().map(str::to_string) else {
            return;
        };
        let (client, tile, remote) = (shown.client, shown.tile, shown.remote);
        shown.copied = true;
        if remote {
            act!(cx, self.backend, AppAction::CopyMcpAddress);
        } else {
            act!(
                cx,
                self.backend,
                AppAction::CopyMcpConfig,
                client = client.as_str()
            );
        }
        self.system.copy(&text, cx);
        self.mcp_said = Some(McpSaid::Copied(tile));
        self.say_mcp(cx);
    }

    /// Closes how to connect a client, focus back where it was.
    pub(crate) fn close_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.connecting.take() else {
            return;
        };
        if let Some(from) = shown.from {
            window.focus(&from, cx);
        }
        cx.notify();
    }

    /// Closes the dialog over the settings, as its answer that changes
    /// nothing does: whether one was open.
    pub(crate) fn dismiss_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.recorded.is_some() {
            self.close_recorded(window, cx);
        } else if self.forgetting.is_some() {
            self.keep_the_history(window, cx);
        } else if self.key_question.is_some() {
            self.keep_the_key(window, cx);
        } else if self.allow_question.is_some() {
            self.keep_asking(window, cx);
        } else if self.connecting.is_some() {
            self.close_connect(window, cx);
        } else {
            return false;
        }
        true
    }

    /// Makes a key when none is kept, and copies it: the one time it is
    /// handed over.
    pub(crate) fn new_key(&mut self, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::NewMcpKey, replace = false);
        self.make_key(false, cx);
    }

    fn make_key(&mut self, replace: bool, cx: &mut Context<Self>) {
        let making = self.backend.new_mcp_key(replace);
        cx.spawn(async move |this, cx| {
            let Ok(made) = making.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.mcp_said = Some(match made {
                    Ok(key) => {
                        this.system.copy(key.expose(), cx);
                        drop(key);
                        McpSaid::KeyMade
                    }
                    Err(_) => McpSaid::KeyNotChanged,
                });
                this.say_mcp(cx);
                this.read_mcp_again(cx);
            })
            .ok();
        })
        .detach();
    }

    /// Asks before changing or revoking the key.
    pub(crate) fn ask_about_the_key(
        &mut self,
        ask: KeyAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choosing_language = false;
        let from = window.focused(cx);
        let (focus, cancel) = (cx.focus_handle(), cx.focus_handle());
        window.focus(&cancel, cx);
        self.key_question = Some(KeyQuestion {
            ask,
            focus,
            cancel,
            from,
        });
        cx.notify();
    }

    /// The answer was no: the key stays as it is.
    pub(crate) fn keep_the_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.key_question.take() else {
            return;
        };
        if let Some(from) = asked.from {
            window.focus(&from, cx);
        }
        cx.notify();
    }

    /// The answer was yes: a new key in place of the one kept, copied, or
    /// none at all.
    pub(crate) fn change_the_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.key_question.take() else {
            return;
        };
        if let Some(from) = &asked.from {
            window.focus(from, cx);
        }
        match asked.ask {
            KeyAsk::Change => {
                act!(cx, self.backend, AppAction::NewMcpKey, replace = true);
                self.make_key(true, cx);
            }
            KeyAsk::Revoke => {
                act!(cx, self.backend, AppAction::RevokeMcpKey);
                let revoking = self.backend.revoke_mcp_key();
                cx.spawn(async move |this, cx| {
                    let Ok(revoked) = revoking.await else {
                        return;
                    };
                    this.update(cx, |this, cx| {
                        this.mcp_said = Some(match revoked {
                            Ok(()) => McpSaid::KeyRevoked,
                            Err(_) => McpSaid::KeyNotChanged,
                        });
                        this.say_mcp(cx);
                        this.read_mcp_again(cx);
                    })
                    .ok();
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// Reads the settings again, as after the key changed.
    fn read_mcp_again(&mut self, cx: &mut Context<Self>) {
        let reading = self.backend.mcp_settings();
        cx.spawn(async move |this, cx| {
            let Ok(Some(read)) = reading.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.mcp = Some(Some(read));
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The address a tunnel serves snob at, when one is kept.
    fn public_address(&self) -> Option<String> {
        let mcp = self.mcp.as_ref()?.as_ref()?;
        mcp.public_url.as_ref().and(mcp.address.clone())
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
        window.set_window_title(&Look::now(cx).tr("window-title"));
        self.say_the_search_again(window, cx);
    }

    /// The search's placeholder in the language the app speaks now: the
    /// field keeps the words it was made with.
    pub(crate) fn say_the_search_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = Look::now(cx).tr("settings-search-placeholder");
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

    /// A category pressed: its section shown, whole and from its top, in
    /// place of what a search found.
    pub(crate) fn go_to_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        act!(cx, self.backend, AppAction::GoToSettingsSection);
        self.show_section(section, window, cx);
    }

    /// Shows `section`, as its category pressed does. Into a page, focus
    /// goes to its way back, and out of it to the row that opened it: what
    /// had focus is drawn no more.
    pub(crate) fn show_section(
        &mut self,
        section: Section,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.backend.record(snob_core::telemetry::Event::Screen {
            screen: crate::state::telemetry::section(section),
        });
        if crate::state::settings::opened_from(section).is_some() {
            window.focus(&self.back, cx);
        } else if crate::state::settings::opened_from(self.section) == Some(section) {
            window.focus(&self.thanks, cx);
        }
        self.close_the_languages(cx);
        self.section = section;
        self.searched = None;
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.scrolled = false;
        cx.notify();
    }

    /// The button of the row of updates (`Shell::press_the_update`).
    pub(crate) fn press_the_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell
            .update(cx, |shell, cx| shell.press_the_update(window, cx))
            .ok();
    }

    /// Hands the person's browser `url`: snob's repository, its developer
    /// or a project it carries.
    pub(crate) fn open_about(&mut self, url: &str, cx: &mut Context<Self>) {
        act!(cx, self.backend, AppAction::OpenAboutLink);
        self.system.open_url(url, cx);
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
    /// Opens the settings over the screen shown, at `section` or at their
    /// first one; already open, shows `section`. **What plays under them
    /// is paused, and nothing plays again by itself**: the screen is not
    /// left, and is as it was when they close. Not over a question, and
    /// not over a screen on its way out, whose going drops them.
    pub(super) fn show_settings(
        &mut self,
        section: Option<Section>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(page) = self.settings.clone() {
            if let Some(section) = section {
                page.update(cx, |page, cx| page.show_section(section, window, cx));
            }
            return;
        }
        if self.signing_out.is_some()
            || self.leaving.is_some()
            || self.offer_is_asked(cx)
            || self.start_offer_is_asked(cx)
            || self.automations_ask(cx)
        {
            return;
        }
        self.close_the_palette(window, cx);
        // Opened from the account's menu, focus goes back to its button.
        let from = match self.menu.take() {
            Some(_) => Some(self.account_button.clone()),
            None => window.focused(cx),
        };
        self.pause_reels(crate::state::reels::PauseCause::Covered, cx);
        self.pause_stories(window, cx);
        self.pause_post(window, cx);
        tracing::info!("the settings opened");
        self.backend.record(snob_core::telemetry::Event::Flow {
            event: crate::state::telemetry::OPEN_SETTINGS,
        });
        self.backend.record(snob_core::telemetry::Event::Screen {
            screen: crate::state::telemetry::SETTINGS,
        });
        if let Some(section) = section {
            self.backend.record(snob_core::telemetry::Event::Screen {
                screen: crate::state::telemetry::section(section),
            });
        }
        let backend = Arc::clone(&self.backend);
        let system = Rc::clone(&self.system);
        let shell = cx.entity().downgrade();
        let at = section.unwrap_or(crate::state::settings::SECTIONS[0]);
        let page = cx.new(|cx| SettingsPage::new(backend, system, shell, at, from, window, cx));
        let title = page.read(cx).title.clone();
        window.focus(&title, cx);
        self._settings_obs = Some(cx.observe(&page, |_, _, cx| cx.notify()));
        self.settings = Some(page);
        cx.notify();
    }

    /// Closes the settings, focus back to what had it when they opened.
    pub(crate) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.settings.take() else {
            return;
        };
        self._settings_obs = None;
        act!(cx, self.backend, AppAction::CloseSettings);
        let from = page.read(cx).from.clone();
        window.focus(from.as_ref().unwrap_or(&self.title), cx);
        cx.notify();
    }

    /// Escape while the settings are open: their dialog first, then the
    /// languages listed, then the settings themselves. Whether they were.
    pub(super) fn dismiss_in_the_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.settings.clone() else {
            return false;
        };
        let inside = page.update(cx, |page, cx| {
            if page.dismiss_dialog(window, cx) {
                return true;
            }
            if page.choosing_language {
                page.toggle_the_languages(window, cx);
                return true;
            }
            // A page of a section's goes back to the section.
            if let Some(from) = crate::state::settings::opened_from(page.section) {
                page.show_section(from, window, cx);
                return true;
            }
            false
        });
        if !inside {
            self.close_settings(window, cx);
        }
        true
    }

    /// Drops the settings where the screen under them goes: the screen
    /// that comes in takes focus.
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
