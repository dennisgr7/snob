//! The settings: a window over the screen shown, on the card every dialog
//! is laid on (`parts::dialog::Card`). **Two panes**: at the left the
//! search over the sections, the one shown marked as the rail marks a
//! place; at the right one section at a time, its title and under it small
//! groups, each a card of rows: what a row is, at most a line under it, and
//! one control at its right. Once scrolled, the section's title stays,
//! small and centered, over what scrolls. Where the window has no room for
//! both panes (`state::settings::two_panes`) the search and the sections,
//! as a row of drawings each named by its tip, are over the pane.
//!
//! **A search shows what it found in every section**, each under its name,
//! and the column lists those sections alone; pressing one shows it whole.
//!
//! **What is kept is measured from the files' sizes**, no database opened
//! (`snob_engine::storage::measure`). **Clearing removes the cache and
//! nothing else**, and asks nothing. **Deleting history asks first**, says
//! it cannot be undone, and never touches a session, a browser or what
//! paces an account (`snob_engine::storage::forget_history`).
//!
//! **The app asks GitHub for nothing**: the developer's picture is built in,
//! and the two marks hand an address to the person's browser.

use gpui_kit::base::{
    Align, Button, ElementExt as _, FocusTrapElement as _, ObservedElement, POPUP_PRIORITY,
    Placement, Positioner, Scrollbar, ScrollbarMode, TestSupportExt as _,
};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FocusHandle, FontWeight, MouseDownEvent, Pixels, Role,
    ScrollHandle, SharedString, Stateful, Toggled, Window, deferred, div, px, relative,
};
use snob_core::Pk;
use snob_engine::local::storage::Kind;

use super::home;
use crate::backend::Telemetry;
use crate::backend::{AccountStorage, ChatYes, McpChange, McpClient, McpSettings, Storage};
use crate::state::about::{self, Credit};
use crate::state::prefs::ThemeChoice;
use crate::state::settings::{self as listed, Group, Row, Section};
use crate::state::storage;
use crate::state::updates::{Press, Stand};
use crate::theme::tokens::{Scheme, frame, shape};
use crate::ui::assets;
use crate::ui::frame::clock;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::dialog::{Card, Dialog, paragraph};
use crate::ui::parts::{self, Kind as ButtonKind, icon};
use crate::ui::shell::{Done, KeyAsk, McpSaid, SettingsPage, Shell, TelemetrySaid};
use crate::ui::turns::{Shift, Thumb};
use snob_core::doc::mcp::{KeyHeld, Permission};
use snob_core::doc::telemetry::OffSource;
use snob_core::telemetry::Depth;

mod clients;
pub(crate) use clients::{allow_question, clients_said_words};

/// How tall the strip over the pane is, which holds the X and, once
/// scrolled, the section's title: the search beside it is centered on the
/// same line.
const STRIP: f32 = 52.0;

/// The same strip where the X is beside the search instead: the room for
/// it is left over the rows whether or not they are scrolled, so nothing
/// moves when the title comes into it.
const STRIP_STACKED: f32 = 36.0;

/// How far over the card's bottom corner the pane's scrollbar stops.
const BAR_SHORT: f32 = 8.0;

/// How far the pane is scrolled before its title shows in the strip: once
/// the title itself has gone under it.
const TITLE_GONE: f32 = 30.0;

/// Whether `scroll` is down past `gone`, within what it can scroll: a turn
/// of the wheel is added to the offset as it comes and taken back only when
/// the pane is laid out again, so a pane with all of it in sight would seem
/// scrolled until then.
fn past(scroll: &ScrollHandle, gone: Pixels) -> bool {
    (-scroll.offset().y).min(scroll.max_offset().y) > gone
}

/// The languages offered: the system's, then each the app speaks, named in
/// itself.
pub(crate) const LANGUAGES: [(Option<&str>, &str); 3] = [
    (None, "language-system"),
    (Some("en"), "language-en"),
    (Some("es"), "language-es"),
];

/// A theme's option: its id, and the message of its name.
fn theme_id(theme: ThemeChoice) -> &'static str {
    match theme {
        ThemeChoice::System => "theme-system",
        ThemeChoice::Light => "theme-light",
        ThemeChoice::Dark => "theme-dark",
    }
}

/// A kind of what is kept: its id, its name and what it is, as message ids.
fn kind_words(kind: Kind) -> (&'static str, &'static str) {
    match kind {
        Kind::Databases => ("storage-databases", "storage-databases-note"),
        Kind::Cache => ("storage-cache", "storage-cache-note"),
        Kind::BrowserProfiles => ("storage-browsers", "storage-browsers-note"),
        Kind::Jobs => ("storage-jobs", "storage-jobs-note"),
        Kind::Logs => ("storage-logs", "storage-logs-note"),
        Kind::Update => ("storage-update", "storage-update-note"),
        Kind::Scratch => ("storage-scratch", "storage-scratch-note"),
        Kind::Other => ("storage-other", "storage-other-note"),
        Kind::Telemetry => ("storage-telemetry", "storage-telemetry-note"),
        Kind::Automations => ("storage-automations", "storage-automations-note"),
    }
}

/// A section's heading.
fn heading(section: Section, look: &Look) -> String {
    match section {
        Section::App => look.tr("settings-app"),
        Section::Storage => look.tr("settings-storage"),
        Section::Mcp => look.tr("settings-mcp"),
        Section::Diagnostics => look.tr("settings-diagnostics"),
        Section::About => look.tr("settings-about"),
        Section::Thanks => look.tr("settings-thanks"),
    }
}

/// A section's drawing among the categories.
fn drawing(section: Section) -> &'static str {
    match section {
        Section::App => assets::SETTINGS,
        Section::Mcp => assets::AGENTS,
        Section::Diagnostics => assets::LIST,
        Section::Storage => assets::FOLDER,
        Section::About => assets::INFO,
        Section::Thanks => assets::HEART,
    }
}

/// A section's category, as its id.
fn category_id(section: Section) -> &'static str {
    match section {
        Section::App => "settings-category-app",
        Section::Storage => "settings-category-storage",
        Section::Mcp => "settings-category-mcp",
        Section::Diagnostics => "settings-category-diagnostics",
        Section::About => "settings-category-about",
        Section::Thanks => "settings-category-thanks",
    }
}

/// A section's heading, as its id.
fn heading_id(section: Section) -> &'static str {
    match section {
        Section::App => "settings-app",
        Section::Storage => "settings-storage",
        Section::Mcp => "settings-mcp",
        Section::Diagnostics => "settings-diagnostics",
        Section::About => "settings-about",
        Section::Thanks => "settings-thanks",
    }
}

/// A group's heading, as its id and its message: none where a row of the
/// group already says what the group is.
fn group_heading(group: Group) -> Option<&'static str> {
    match group {
        Group::Appearance => Some("settings-group-appearance"),
        Group::Background => Some("settings-group-background"),
        Group::Privacy => Some("settings-group-privacy"),
        Group::Updates => Some("settings-group-updates"),
        Group::Server
        | Group::Apps
        | Group::Limits
        | Group::Diagnostics
        | Group::Disk
        | Group::Kept
        | Group::Accounts
        | Group::Snob
        | Group::Developer
        | Group::Thanks
        | Group::Credits
        | Group::Whole => None,
    }
}

/// The categories: the sections `shown`, the one `marked` marked as the
/// rail marks its place, each showing its section when pressed. `named`, a
/// column of their names; else a row of their drawings, each named by its
/// tip.
fn categories(
    page: &Entity<SettingsPage>,
    shown: &[Section],
    marked: Option<Section>,
    named: bool,
    look: &Look,
) -> impl IntoElement {
    let palette = look.palette;
    let buttons = shown.iter().map(|section| {
        let section = *section;
        let here = marked == Some(section);
        let name = heading(section, look);
        let ink = color(if here {
            palette.text
        } else {
            palette.secondary
        });
        let page = page.clone();
        Button::new(category_id(section))
            .accessibility_label(name.clone())
            .aria_selected(here)
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .h(sp(32.))
            .rounded(px(shape::CONTROL_RADIUS))
            .map(|button| {
                if named {
                    button
                        .w_full()
                        .px(sp(10.))
                        .gap(sp(10.))
                        .justify_start()
                        .child(icon(drawing(section), 16.).text_color(ink))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(sp(13.5))
                                .text_color(ink)
                                .when(here, |name| name.font_weight(FontWeight::MEDIUM))
                                .child(name.clone()),
                        )
                } else {
                    button
                        .w(sp(40.))
                        .min_w(px(shape::MIN_TARGET))
                        .justify_center()
                        .tooltip(parts::tip(name.clone()))
                        .child(icon(drawing(section), 16.).text_color(ink))
                }
            })
            .map(|button| {
                if here {
                    let bar = div().absolute().bg(color(palette.accent));
                    button
                        .bg(parts::glass::wash(look))
                        .when(look.settings.more_contrast, |button| {
                            button.border_1().border_color(color(palette.line))
                        })
                        .child(if named {
                            bar.left_0()
                                .top(sp(8.))
                                .bottom(sp(8.))
                                .w(px(3.))
                                .rounded_r(px(2.))
                        } else {
                            bar.bottom_0()
                                .left(sp(10.))
                                .right(sp(10.))
                                .h(px(3.))
                                .rounded_t(px(2.))
                        })
                } else {
                    button.child(parts::glass::lively(look))
                }
            })
            .focus_visible(parts::focus_ring(&palette))
            .cursor_pointer()
            .on_click(move |_, window, cx| {
                page.update(cx, |page, cx| page.go_to_section(section, window, cx));
            })
    });
    div()
        .id("settings-categories")
        .test_support()
        .when(!shown.is_empty(), |column| {
            column
                .role(Role::Navigation)
                .aria_label(look.tr("settings-categories"))
        })
        .flex()
        .map(|column| {
            if named {
                column.flex_col().gap(sp(2.))
            } else {
                column.flex_row().flex_wrap().gap(sp(4.))
            }
        })
        .children(buttons)
}

/// `bytes` in words, in the language spoken.
fn sized(bytes: u64, look: &Look) -> String {
    storage::said(bytes, look.texts.language())
}

/// What is kept, said as a total.
fn total_words(storage: &Storage, look: &Look) -> String {
    let size = sized(storage::total(&storage.kinds), look);
    look.tr_with("settings-storage-total", &[("size", &size)])
}

/// The disk's bar, in words: its size and its three shares.
fn disk_words(storage: &Storage, look: &Look) -> String {
    let Some(disk) = storage.disk else {
        return look.tr("storage-disk-unknown");
    };
    let (others, snob, free) = storage::shares(disk, storage::total(&storage.kinds));
    look.tr_with(
        "storage-disk-said",
        &[
            ("size", &sized(disk.total, look)),
            ("others", &sized(others, look)),
            ("snob", &sized(snob, look)),
            ("free", &sized(free, look)),
        ],
    )
}

/// What clearing or deleting did, in words.
pub(crate) fn done_words(done: Done, look: &Look) -> String {
    match done {
        Done::Cleared(cleared) => {
            let id = if cleared.whole {
                "settings-cleared"
            } else {
                "settings-cleared-partly"
            };
            look.tr_with(id, &[("size", &sized(cleared.freed.bytes, look))])
        }
        Done::Forgot(forgot) => {
            let size = sized(forgot.freed.bytes, look);
            if forgot.failed > 0 {
                let count = forgot.failed.to_string();
                look.tr_with("forget-failed", &[("size", &size), ("count", &count)])
            } else if forgot.busy > 0 {
                let count = forgot.busy.to_string();
                look.tr_with("forget-busy", &[("size", &size), ("count", &count)])
            } else {
                look.tr_with("forget-done", &[("size", &size)])
            }
        }
    }
}

/// An account of what is kept, by its pk.
fn held(storage: Option<&Storage>, pk: Pk) -> Option<&AccountStorage> {
    storage?.accounts.iter().find(|held| held.pk == pk)
}

/// The name an account's line says.
fn account_name(storage: Option<&Storage>, pk: Pk) -> String {
    held(storage, pk)
        .and_then(|held| held.username.as_ref())
        .map_or_else(|| pk.to_string(), |name| format!("@{name}"))
}

/// What an account's line says under its name.
fn account_note(held: &AccountStorage, look: &Look) -> String {
    look.tr(if held.signed_in {
        "storage-account-note"
    } else {
        "storage-account-signed-out"
    })
}

/// What an account holds, in words.
fn account_sizes(held: &AccountStorage, look: &Look) -> String {
    look.tr_with(
        "storage-account-sizes",
        &[
            ("history", &sized(held.history.bytes, look)),
            ("cache", &sized(held.cache.bytes, look)),
        ],
    )
}

/// Everything a row is called, for the search: what it says and what it
/// may be looked for by.
fn words(row: Row, storage: Option<&Storage>, look: &Look) -> String {
    let all = |ids: &[&str]| {
        ids.iter()
            .map(|id| look.tr(id))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match row {
        Row::Theme => all(&[
            "settings-theme",
            "theme-system",
            "theme-light",
            "theme-dark",
            "settings-theme-keywords",
        ]),
        Row::Language => all(&[
            "settings-language",
            "language-system",
            "language-en",
            "language-es",
            "settings-language-keywords",
        ]),
        Row::StartWithSystem => all(&[
            "settings-start-with-system",
            "settings-start-with-system-keywords",
        ]),
        Row::KeepInTray => all(&["settings-keep-in-tray", "settings-keep-in-tray-keywords"]),
        Row::Incognito => all(&[
            "settings-incognito",
            "settings-incognito-on",
            "settings-incognito-off",
            "settings-incognito-keywords",
        ]),
        Row::StorageDisk => {
            let said = storage.map(|storage| {
                format!(
                    "{} {}",
                    total_words(storage, look),
                    disk_words(storage, look)
                )
            });
            format!(
                "{} {}",
                said.unwrap_or_default(),
                all(&[
                    "settings-storage-note",
                    "settings-storage-keywords",
                    "storage-disk-others",
                    "storage-disk-free",
                ])
            )
        }
        Row::StorageKind(Kind::Telemetry) => {
            let (name, note) = kind_words(Kind::Telemetry);
            all(&[
                name,
                note,
                "diagnostics-forget",
                "settings-diagnostics-keywords",
            ])
        }
        Row::StorageKind(kind) => {
            let (name, note) = kind_words(kind);
            all(&[name, note])
        }
        Row::Accounts => all(&[
            "settings-accounts",
            "settings-accounts-note",
            "settings-clear-cache",
            "settings-forget-all",
            "storage-account-keywords",
        ]),
        Row::Account(pk) => {
            let note = held(storage, pk).map(|held| account_note(held, look));
            format!(
                "{} {} {}",
                account_name(storage, pk),
                note.unwrap_or_default(),
                all(&[
                    "storage-account-clear",
                    "storage-account-forget",
                    "storage-cache",
                    "storage-account-keywords",
                ])
            )
        }
        Row::McpServer => all(&[
            "settings-mcp-server",
            "settings-mcp-stdio",
            "settings-mcp-http",
            "settings-mcp-copy-address",
            "settings-mcp-keywords",
        ]),
        Row::McpGrants => all(&clients::WORDS),
        Row::McpPermissions => all(&[
            "settings-mcp-permissions",
            "settings-mcp-permissions-note",
            "settings-mcp-follows",
            "settings-mcp-likes",
            "settings-mcp-writes-a-day",
            "settings-mcp-chat",
            "settings-mcp-accounts",
            "settings-mcp-card",
            "settings-mcp-keywords",
        ]),
        Row::McpAdvanced => all(&[
            "settings-mcp-advanced",
            "settings-mcp-advanced-note",
            "settings-mcp-downloads-label",
            "settings-mcp-downloads-choose",
            "settings-mcp-listen-label",
            "settings-mcp-public-label",
            "settings-mcp-key",
            "settings-mcp-copy-key",
            "settings-mcp-new-key",
            "settings-mcp-revoke-key",
            "settings-mcp-keywords",
        ]),
        Row::DiagnosticsLevel => all(&[
            "diagnostics-level",
            "diagnostics-level-stats",
            "diagnostics-level-failures",
            "diagnostics-level-full",
            "diagnostics-private",
            "settings-diagnostics-keywords",
        ]),
        Row::DiagnosticsFiles => all(&[
            "diagnostics-files",
            "diagnostics-open-folder",
            "diagnostics-see",
            "settings-detailed",
            "settings-detailed-note",
            "settings-diagnostics-keywords",
        ]),
        Row::DiagnosticsExport => all(&[
            "diagnostics-export",
            "diagnostics-export-note",
            "settings-copy-report",
            "settings-diagnostics-keywords",
        ]),
        Row::Update => all(&[
            "settings-group-updates",
            "settings-update-check",
            "settings-update-fetch",
            "settings-update-restart",
            "about-version",
            "settings-update-keywords",
        ]),
        Row::About => format!(
            "snob {} {}",
            about::LICENSE,
            all(&[
                "about-description",
                "about-version",
                "about-license",
                "about-repo",
                "about-keywords",
            ])
        ),
        Row::Developer => format!(
            "{} {}",
            look.tr_with("about-developed-by", &[("name", about::DEVELOPER)]),
            all(&["about-keywords"])
        ),
        Row::Credit(credit) => format!(
            "{} {} {} {}",
            credit.name(),
            credit.by(),
            credit_license(credit, look),
            all(&["thanks-keywords"])
        ),
        Row::Thanks => all(&["settings-thanks", "thanks-keywords"]),
        Row::Credits => all(&["credits-all", "credits-all-note", "thanks-keywords"]),
        Row::McpClients => {
            let names: Vec<&str> = TILES.iter().map(|tile| tile.id).collect();
            format!(
                "{} {}",
                all(&[
                    "settings-mcp-clients",
                    "settings-mcp-clients-note",
                    "mcp-tile-claude-desktop",
                    "mcp-tile-claude-code",
                    "settings-mcp-keywords",
                ]),
                all(&names)
            )
        }
    }
}

/// What a client's tile does when pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Connect {
    /// Shows how to add snob to this client, and what, to copy.
    Config(McpClient),
    /// Claude: its desktop app or Claude Code, as chosen in what is shown.
    Claude,
    /// A client that reaches only a public https address, as a connector:
    /// shows the address to add, or how to serve one.
    Remote,
    /// Any other client: the configuration most of them take, Claude
    /// Desktop's `mcpServers`.
    Other,
}

/// A client's tile: its id, which is also its name's message, its logo,
/// and what a press does.
pub(crate) struct Tile {
    pub id: &'static str,
    logo: &'static str,
    pub connect: Connect,
}

/// The clients, as tiles, in the order they are shown, any other last.
/// **ChatGPT is Codex's configuration**, which its desktop app reads; Grok
/// Bot and Muse take a public address alone.
pub(crate) const TILES: [Tile; 7] = [
    Tile {
        id: "mcp-tile-claude",
        logo: assets::CLIENT_CLAUDE,
        connect: Connect::Claude,
    },
    Tile {
        id: "mcp-tile-chatgpt",
        logo: assets::CLIENT_OPENAI,
        connect: Connect::Config(McpClient::Codex),
    },
    Tile {
        id: "mcp-tile-antigravity",
        logo: assets::CLIENT_ANTIGRAVITY,
        connect: Connect::Config(McpClient::Agy),
    },
    Tile {
        id: "mcp-tile-cursor",
        logo: assets::CLIENT_CURSOR,
        connect: Connect::Config(McpClient::Cursor),
    },
    Tile {
        id: "mcp-tile-grok-bot",
        logo: assets::CLIENT_GROK_BOT,
        connect: Connect::Remote,
    },
    Tile {
        id: "mcp-tile-muse",
        logo: assets::CLIENT_META,
        connect: Connect::Remote,
    },
    Tile {
        id: "mcp-tile-other",
        logo: assets::MORE,
        connect: Connect::Other,
    },
];

/// The steps of adding snob to `client`, by their message.
fn steps(client: McpClient, tile: &str) -> &'static str {
    match (client, tile) {
        (_, "mcp-tile-other") => "settings-mcp-steps-other",
        (McpClient::ClaudeCode, _) => "settings-mcp-steps-claude-code",
        (McpClient::Codex, _) => "settings-mcp-steps-codex",
        (McpClient::Agy, _) => "settings-mcp-steps-agy",
        (McpClient::Cursor, _) => "settings-mcp-steps-cursor",
        (McpClient::ClaudeDesktop | McpClient::Vscode, _) => "settings-mcp-steps-claude-desktop",
    }
}

/// A client's tile: its logo over its name, a press doing what
/// [`Tile::connect`] says.
fn tile(tile: &Tile, page: Entity<SettingsPage>, look: &Look) -> Button {
    let palette = look.palette;
    let name = look.tr(tile.id);
    let (id, connect) = (tile.id, tile.connect);
    let mark = div()
        .size(sp(40.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .bg(color(palette.frame))
        .child(icon(tile.logo, 22.).text_color(color(palette.text)));
    parts::plain_button(
        SharedString::from(format!("settings-{id}")),
        name.clone(),
        ButtonKind::Secondary,
        true,
        look,
    )
    .flex_col()
    .justify_center()
    .items_center()
    .w(sp(118.))
    .h(sp(96.))
    .px(sp(8.))
    .gap(sp(8.))
    .text_size(sp(13.))
    .child(mark)
    .child(name)
    .on_click(move |_, window, cx| {
        page.update(cx, |page, cx| page.connect(id, connect, window, cx));
    })
}

/// The header of a part folded until opened: what it is, what it holds,
/// and a chevron; pressed, it opens or closes.
fn fold(
    id: &'static str,
    label: String,
    note: String,
    open: bool,
    first: bool,
    look: &Look,
) -> Button {
    let palette = look.palette;
    Button::new(id)
        .accessibility_label(label.clone())
        .aria_expanded(open)
        .w_full()
        .flex()
        .items_center()
        .gap(sp(14.))
        .px(sp(18.))
        .py(sp(12.))
        .cursor_pointer()
        .focus_visible(parts::focus_ring(&palette))
        .when(!first, |line| {
            line.border_t_1().border_color(color(palette.line))
        })
        .child(words_of(&format!("{id}-label"), label, Some(note), look))
        .child(
            icon(assets::CHEVRON, 14.)
                .text_color(color(palette.secondary))
                .when(open, |chevron| {
                    chevron.with_transformation(gpui_kit::Transformation::rotate(
                        gpui_kit::radians(std::f32::consts::PI),
                    ))
                }),
        )
}

/// Where the key is, said without the key.
fn key_words(mcp: &McpSettings, look: &Look) -> String {
    match (mcp.key.held, &mcp.key.fingerprint) {
        (KeyHeld::Keyring, Some(print)) => {
            look.tr_with("settings-mcp-key-keyring", &[("fingerprint", print)])
        }
        (KeyHeld::Environment, Some(print)) => {
            look.tr_with("settings-mcp-key-environment", &[("fingerprint", print)])
        }
        (KeyHeld::Unreadable, _) => look.tr("settings-mcp-key-unreadable"),
        _ => look.tr("settings-mcp-key-none"),
    }
}

/// What the agents' section says of what was done there.
pub(crate) fn mcp_said_words(said: &McpSaid, look: &Look) -> String {
    match said {
        McpSaid::Copied(tile) => look.tr_with("settings-mcp-copied", &[("client", &look.tr(tile))]),
        McpSaid::AddressCopied => look.tr("settings-mcp-address-copied"),
        McpSaid::KeyCopied => look.tr("settings-mcp-key-copied"),
        McpSaid::KeyMade => look.tr("settings-mcp-key-made"),
        McpSaid::KeyRevoked => look.tr("settings-mcp-key-revoked"),
        McpSaid::KeyNotChanged => look.tr("settings-mcp-key-not-changed"),
        McpSaid::Refused => look.tr("settings-mcp-refused"),
        McpSaid::NotKept(why) => look.tr(why),
    }
}

/// How the server is reached over HTTP, in words: where it is served, and
/// whether something answers there now.
fn http_words(mcp: &McpSettings, look: &Look) -> String {
    match (mcp.listen.as_deref(), mcp.listening) {
        (None, _) => look.tr("settings-mcp-http-none"),
        (Some("socket"), _) => look.tr("settings-mcp-http-socket"),
        (Some(address), Some(true)) => {
            look.tr_with("settings-mcp-http-answering", &[("address", address)])
        }
        (Some(address), _) => look.tr_with("settings-mcp-http-silent", &[("address", address)]),
    }
}

/// Which yes typed in the chat is taken: each option's id, its message,
/// and the setting it keeps.
const CHAT_YES: [(&str, Option<ChatYes>); 4] = [
    ("settings-mcp-chat-default", None),
    ("settings-mcp-chat-none", Some(ChatYes::None)),
    ("settings-mcp-chat-lists", Some(ChatYes::Lists)),
    ("settings-mcp-chat-all", Some(ChatYes::All)),
];

/// The id of a state's segment in [`what_agents_may_do`], which is also its
/// message's.
fn permission_id(state: Permission) -> &'static str {
    match state {
        Permission::Ask => "settings-mcp-may-ask",
        Permission::Allow => "settings-mcp-may-allow",
        Permission::Block => "settings-mcp-may-block",
    }
}

/// What agents may do, one action a line: ask first, always allow or block.
/// It governs agents alone; this app and the command line never ask it.
fn what_agents_may_do(mcp: &McpSettings, page: Entity<SettingsPage>, look: &Look) -> Div {
    div()
        .flex()
        .flex_col()
        .child(sub_line(
            "settings-mcp-may-do",
            look.tr("settings-mcp-may-do"),
            Some(look.tr("settings-mcp-may-do-note")),
            look,
        ))
        .children(mcp.permissions.iter().map(|each| {
            let action = each.action;
            let id = format!("settings-mcp-may-{}", action.as_str());
            let label = look.tr(&format!("settings-mcp-action-{}", action.as_str()));
            let note = (!each.offered).then(|| look.tr("settings-mcp-may-not-offered"));
            sub_line(&id, label.clone(), note, look).child(
                parts::segmented(format!("{id}-states"), label.clone(), look).children(
                    each.states.iter().map(|&state| {
                        let page = page.clone();
                        let said = look.tr(permission_id(state));
                        // Each state is named with its action: every line
                        // offers the same three words.
                        let named = look.tr_with(
                            "settings-mcp-may-named",
                            &[("action", &label), ("state", &said)],
                        );
                        parts::segment(
                            SharedString::from(format!("{id}-{}", state.as_str())),
                            said,
                            each.state == state,
                            look,
                        )
                        .accessibility_label(named)
                        .on_click(move |_, _, cx| {
                            page.update(cx, |page, cx| {
                                page.change_mcp(
                                    McpChange {
                                        permissions: vec![(action, state)],
                                        ..McpChange::default()
                                    },
                                    cx,
                                );
                            });
                        })
                    }),
                ),
            )
        }))
}

/// A line of the advanced part with a field: what is kept, what to type,
/// and buttons to keep it or remove what is.
fn address_field(
    id: &'static str,
    note: String,
    input: &Entity<gpui_kit::component::input::InputState>,
    kept: bool,
    public: bool,
    page: &Entity<SettingsPage>,
    look: &Look,
) -> Div {
    let (save, remove) = (page.clone(), page.clone());
    let field = look.tr(&format!("{id}-label"));
    sub_line(
        &format!("{id}-label"),
        look.tr(&format!("{id}-label")),
        Some(note),
        look,
    )
    .child(
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(sp(8.))
            .child(
                div().flex_1().min_w(sp(200.)).child(
                    Input::new(input)
                        .id(SharedString::from(format!("{id}-input")))
                        .aria_label(look.tr(&format!("{id}-label"))),
                ),
            )
            .child(
                parts::small_button(
                    SharedString::from(format!("{id}-save")),
                    look.tr("settings-mcp-save"),
                    true,
                    look,
                )
                .accessibility_label(look.tr_with("settings-mcp-save-named", &[("field", &field)]))
                .on_click(move |_, window, cx| {
                    save.update(cx, |page, cx| page.keep_address(public, window, cx));
                }),
            )
            .child(
                parts::small_button(
                    SharedString::from(format!("{id}-remove")),
                    look.tr("settings-mcp-remove"),
                    kept,
                    look,
                )
                .accessibility_label(
                    look.tr_with("settings-mcp-remove-named", &[("field", &field)]),
                )
                .on_click(move |_, _, cx| {
                    remove.update(cx, |page, cx| page.remove_address(public, cx));
                }),
            ),
    )
}

/// The agents' section while its settings are read, or once they could
/// not be.
fn mcp_unread(reading: bool, first: bool, look: &Look) -> AnyElement {
    line(
        "settings-mcp-unread",
        look.tr(if reading {
            "settings-mcp-reading"
        } else {
            "settings-mcp-unread"
        }),
        None,
        first,
        look,
    )
    .into_any_element()
}

/// What the diagnostic data's section did, in words.
pub(crate) fn telemetry_said_words(said: &TelemetrySaid, look: &Look) -> String {
    match said {
        TelemetrySaid::Exported(file) => look.tr_with("telemetry-exported", &[("file", file)]),
        TelemetrySaid::NotExported => look.tr("telemetry-not-exported"),
        TelemetrySaid::Forgotten => look.tr("diagnostics-forgotten"),
        TelemetrySaid::NotChanged => look.tr("telemetry-not-changed"),
    }
}

/// A level's option: its id, which is also its message's.
fn depth_id(depth: Depth) -> &'static str {
    match depth {
        Depth::Stats => "diagnostics-level-stats",
        Depth::Failures => "diagnostics-level-failures",
        Depth::Full => "diagnostics-level-full",
    }
}

/// What a level holds, in words.
fn depth_note_id(depth: Depth) -> &'static str {
    match depth {
        Depth::Stats => "diagnostics-level-stats-note",
        Depth::Failures => "diagnostics-level-failures-note",
        Depth::Full => "diagnostics-level-full-note",
    }
}

/// That none of it leaves this computer: a lock, and the sentence.
fn on_device(look: &Look) -> Div {
    let palette = look.palette;
    div()
        .flex()
        .items_center()
        .gap(sp(8.))
        .px(sp(18.))
        .py(sp(10.))
        .border_t_1()
        .border_color(color(palette.line))
        .child(icon(assets::ON_DEVICE, 14.).text_color(color(palette.secondary)))
        .child(
            said(
                "settings-diagnostics-private".into(),
                look.tr("diagnostics-private"),
            )
            .text_size(sp(13.))
            .text_color(color(palette.secondary)),
        )
}

/// How much is recorded, in words: how many events, the oldest when, what
/// the file weighs, and what is kept at most.
fn kept_words(told: &Telemetry, look: &Look, cx: &App) -> String {
    let days = told.keeps.days.to_string();
    let most = sized(told.keeps.bytes, look);
    match told.kept.oldest {
        Some(oldest) if told.kept.events > 0 => {
            let when = crate::ui::screens::words::when_words(
                oldest.to_epoch(),
                crate::ui::now::of(cx),
                look,
            );
            look.tr_count(
                "diagnostics-kept-note",
                told.kept.events,
                &[
                    ("when", &when),
                    ("size", &sized(told.kept.bytes, look)),
                    ("days", &days),
                    ("most", &most),
                ],
            )
        }
        _ => look.tr_with("diagnostics-kept-none", &[("days", &days), ("most", &most)]),
    }
}

/// One event recorded, as a line: its time, its kind and what it holds, as
/// recorded. Tokens and numbers alone: nothing in it names anybody.
fn recorded_line(record: &snob_core::telemetry::Record) -> String {
    let time = crate::ui::now::on_the_clock(record.at.to_epoch()).strftime("%Y-%m-%d %H:%M:%S");
    let mut held = serde_json::to_value(&record.event).unwrap_or_default();
    if let Some(fields) = held.as_object_mut() {
        fields.remove("kind");
    }
    let held = match &held {
        serde_json::Value::Object(fields) if fields.is_empty() => String::new(),
        held => held.to_string(),
    };
    format!(
        "{time}  #{}  {}  {held}",
        record.run,
        record.event.kind().as_str()
    )
    .trim_end()
    .to_string()
}

/// Words of a line, as a screen reader and a test find them.
fn said(id: SharedString, text: String) -> ObservedElement<Stateful<Div>> {
    div()
        .id(id)
        .test_support()
        .role(Role::Label)
        .aria_label(text.clone())
        .child(text)
}

/// What a line is and what it says under it.
fn words_of(id: &str, label: String, note: Option<String>, look: &Look) -> Div {
    let palette = look.palette;
    div()
        .flex_1()
        .min_w(sp(200.))
        .flex()
        .flex_col()
        .gap(sp(2.))
        .child(
            said(SharedString::from(id.to_string()), label)
                .text_size(sp(14.5))
                .text_color(color(palette.text)),
        )
        .children(note.map(|note| {
            said(SharedString::from(format!("{id}-note")), note)
                .text_size(sp(13.))
                .line_height(sp(19.))
                .text_color(color(palette.secondary))
        }))
}

/// A line of a section: what it is, what it says under it, and its control.
fn line(id: &str, label: String, note: Option<String>, first: bool, look: &Look) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(14.))
        .px(sp(18.))
        .py(sp(12.))
        .when(!first, |line| {
            line.border_t_1().border_color(color(look.palette.line))
        })
        .child(words_of(id, label, note, look))
}

/// A line that belongs to the one above it: inside the same group, under a
/// separator that does not reach the card's edges.
fn sub_line(id: &str, label: String, note: Option<String>, look: &Look) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(14.))
        .mx(sp(18.))
        .py(sp(12.))
        .border_t_1()
        .border_color(color(look.palette.line))
        .child(words_of(id, label, note, look))
}

/// A line inside a group that opens and closes, with a chevron: what it is,
/// what it holds said under it.
fn sub_fold(id: &'static str, label: String, note: String, open: bool, look: &Look) -> Button {
    let palette = look.palette;
    Button::new(id)
        .accessibility_label(label.clone())
        .aria_expanded(open)
        .flex()
        .items_center()
        .gap(sp(14.))
        .mx(sp(18.))
        .py(sp(12.))
        .border_t_1()
        .border_color(color(palette.line))
        .cursor_pointer()
        .focus_visible(parts::focus_ring(&palette))
        .child(words_of(&format!("{id}-label"), label, Some(note), look))
        .child(
            icon(assets::CHEVRON, 14.)
                .text_color(color(palette.secondary))
                .when(open, |chevron| {
                    chevron.with_transformation(gpui_kit::Transformation::rotate(
                        gpui_kit::radians(std::f32::consts::PI),
                    ))
                }),
        )
}

/// The accounts agents can reach, folded until opened: each account signed
/// in here with a box that is ticked while agents can reach it. **Every one
/// is ticked until the person unticks it**, one signed in later too.
fn exposed_accounts(
    mcp: &McpSettings,
    shell: &Shell,
    page_entity: Entity<SettingsPage>,
    look: &Look,
    cx: &App,
) -> Div {
    let palette = look.palette;
    let accounts = shell.accounts();
    let open = page_entity.read(cx).mcp_accounts_open;
    let reachable = accounts
        .iter()
        .filter(|account| !mcp.hidden_accounts.contains(&account.named.pk))
        .count();
    let note = if accounts.is_empty() {
        look.tr("settings-mcp-expose-no-accounts")
    } else if reachable == 0 {
        look.tr("settings-mcp-expose-none")
    } else {
        look.tr_with(
            "settings-mcp-expose-note",
            &[
                ("exposed", &reachable.to_string()),
                ("count", &accounts.len().to_string()),
            ],
        )
    };
    let page_fold = page_entity.clone();
    div()
        .flex()
        .flex_col()
        .child(
            sub_fold(
                "settings-mcp-expose",
                look.tr("settings-mcp-expose"),
                note,
                open,
                look,
            )
            .on_click(move |_, _, cx| {
                page_fold.update(cx, |page, cx| {
                    page.mcp_accounts_open = !page.mcp_accounts_open;
                    cx.notify();
                });
            }),
        )
        .when(open, |group| {
            group.children(accounts.iter().enumerate().map(|(at, account)| {
                let pk = account.named.pk;
                let on = !mcp.hidden_accounts.contains(&pk);
                let page = page_entity.clone();
                let shown = parts::shown_of(shell.pictures_shown(), account);
                let name = super::handle(&account.named);
                div()
                    .flex()
                    .items_center()
                    .gap(sp(12.))
                    .mx(sp(18.))
                    .py(sp(8.))
                    .border_t_1()
                    .border_color(color(palette.line))
                    .child(parts::avatar(account, 28., look, shown).flex_none())
                    .child(
                        parts::checkbox(format!("settings-mcp-account-{at}"), name, on, look)
                            .items_center()
                            .on_click(move |_, _, cx| {
                                let who = vec![pk.to_string()];
                                let change = if on {
                                    McpChange {
                                        hide: who,
                                        ..McpChange::default()
                                    }
                                } else {
                                    McpChange {
                                        expose: who,
                                        ..McpChange::default()
                                    }
                                };
                                page.update(cx, |page, cx| page.change_mcp(change, cx));
                            }),
                    )
            }))
        })
}

/// One kind of write an agent may ask for, `id` its switch and the name of
/// its words, pressed to make `change`.
fn write_switch(
    id: &'static str,
    on: bool,
    change: McpChange,
    page: Entity<SettingsPage>,
    look: &Look,
) -> Div {
    sub_line(
        &format!("{id}-label"),
        look.tr(id),
        Some(look.tr(&format!("{id}-note"))),
        look,
    )
    .child(toggle(id, look.tr(id), on, look).on_click(move |_, _, cx| {
        let change = change.clone();
        page.update(cx, |page, cx| page.change_mcp(change, cx));
    }))
}

/// The switch of the detailed log: its track and thumb, its state said.
fn switch(detailed: bool, page: Entity<SettingsPage>, look: &Look) -> Button {
    toggle(
        "settings-detailed",
        look.tr("settings-detailed"),
        detailed,
        look,
    )
    .on_click(move |_, _, cx| page.update(cx, |page, cx| page.set_detailed(!detailed, cx)))
}

/// A switch named `label`, its state said; its press is the caller's.
fn toggle(id: &'static str, label: String, on: bool, look: &Look) -> Button {
    let palette = look.palette;
    Button::new(id)
        .role(Role::Switch)
        .accessibility_label(label)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex_none()
        .w(px(46.))
        .h(px(26.))
        .p(px(2.))
        .rounded_full()
        .border_1()
        .border_color(color(palette.control_line))
        .bg(color(if on { palette.accent } else { palette.panel }))
        .cursor_pointer()
        .focus_visible(parts::focus_ring(&palette))
        .justify_start()
        .child(Shift::new(on, color(palette.panel), color(palette.accent)))
        .child(Thumb::new(on, &palette))
}

/// The language field, and while it is open the languages, drawn over
/// everything under it and put beneath the field where it was last drawn.
/// A press outside them closes them; a choice or Escape too, focus back on
/// the field.
fn languages(
    page_entity: &Entity<SettingsPage>,
    chosen: Option<&str>,
    look: &Look,
    cx: &App,
) -> Div {
    let palette = look.palette;
    let (open, bounds, options, language_field) = {
        let page = page_entity.read(cx);
        (
            page.choosing_language,
            page.language_bounds.clone(),
            page.language_options.clone(),
            page.language_field.clone(),
        )
    };
    let at = LANGUAGES
        .iter()
        .position(|(tag, _)| *tag == chosen)
        .unwrap_or(0);
    let name = look.tr(LANGUAGES[at].1);
    let field = look.tr("settings-language");
    let option = |id: gpui_kit::ElementId, on: bool| {
        Button::new(id)
            .w_full()
            .h(sp(32.))
            .px(sp(10.))
            .gap(sp(8.))
            .justify_start()
            .rounded(px(shape::CONTROL_RADIUS))
            .text_size(sp(13.5))
            .text_color(color(palette.text))
            .when(!on, |row| {
                row.hover(move |style| style.bg(color_at(palette.text, 0.08)))
            })
            .focus_visible(parts::focus_ring(&palette))
            .cursor_pointer()
    };
    let under = bounds.get();
    let list = open.then(|| {
        let outside = {
            let bounds = bounds.clone();
            let page = page_entity.clone();
            move |event: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                // A press on the field toggles it by itself.
                if !bounds.get().contains(&event.position) {
                    page.update(cx, |page, cx| page.close_the_languages(cx));
                }
            }
        };
        deferred(
            Positioner::side(under)
                .placement(Placement::Bottom)
                .align(Align::Start)
                .offset(px(6.))
                .margin(px(8.))
                .occlude()
                .child(
                    // It hangs from a field, not a card: a field's corners.
                    parts::glass::surface(
                        div()
                            .id("settings-languages")
                            .test_support()
                            .role(Role::ListBox)
                            .aria_label(field.clone())
                            .occlude()
                            .w(under.size.width)
                            .p(sp(4.))
                            .flex()
                            .flex_col()
                            .gap(px(2.)),
                        look,
                    )
                    .rounded(px(shape::CONTROL_RADIUS + 2.))
                    .on_mouse_down_out(outside)
                    .children(LANGUAGES.iter().enumerate().map(|(at_, (tag, id))| {
                        let on = at_ == at;
                        let tag = tag.map(str::to_string);
                        let name = look.tr(id);
                        let page = page_entity.clone();
                        option(("settings-language-option", at_).into(), on)
                            .track_focus(&options[at_])
                            .role(Role::ListBoxOption)
                            .accessibility_label(name.clone())
                            .aria_selected(on)
                            // The one chosen stands out by itself: a
                            // wash, a bar and a heavier name.
                            .when(on, |row| {
                                row.relative()
                                    .bg(color_at(palette.text, 0.06))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .top(sp(8.))
                                            .bottom(sp(8.))
                                            .w(px(3.))
                                            .rounded_r(px(2.))
                                            .bg(color(palette.text)),
                                    )
                            })
                            .child(name)
                            .on_click(move |_, window, cx| {
                                page.update(cx, |page, cx| {
                                    page.choose_language(tag.clone(), window, cx);
                                });
                            })
                    })),
                ),
        )
        .with_priority(POPUP_PRIORITY)
    });
    let page = page_entity.clone();
    div()
        .flex_none()
        .w(sp(210.))
        .on_prepaint(move |drawn, window, _| {
            if bounds.replace(drawn) != drawn && open {
                // The list follows the field on the next frame.
                crate::ui::frames::ask(window);
            }
        })
        .child(
            option("settings-language".into(), false)
                .track_focus(&language_field)
                .role(Role::ComboBox)
                .accessibility_label(format!("{field}: {name}"))
                .aria_expanded(open)
                .border_1()
                .border_color(color(palette.control_line))
                .bg(color(palette.panel))
                .child(name)
                .child(div().flex_1())
                .child(icon(assets::CHEVRON, 14.).text_color(color(palette.secondary)))
                .on_click(move |_, window, cx| {
                    page.update(cx, |page, cx| {
                        page.toggle_the_languages(window, cx);
                    });
                }),
        )
        .children(list)
}

/// A size, said at the end of a line.
fn size(bytes: u64, look: &Look) -> Div {
    div()
        .flex_none()
        .text_size(sp(13.5))
        .text_color(color(look.palette.secondary))
        .child(sized(bytes, look))
}

/// A square of the legend: filled with `fill`, or with none an empty one.
fn swatch(fill: Option<gpui_kit::Hsla>, look: &Look) -> Div {
    let square = div().flex_none().size(sp(10.)).rounded(px(2.));
    match fill {
        Some(fill) => square.bg(fill),
        None => square
            .border_1()
            .border_color(color(look.palette.control_line)),
    }
}

/// The disk snob's data is on, as one bar: what everything else takes, in
/// a neutral gray; what snob takes, in the accent, never too thin to see;
/// and what is free, the empty track. A legend with the three sizes under
/// it.
fn disk(storage: &Storage, look: &Look) -> Option<Div> {
    let palette = look.palette;
    let disk = storage.disk.filter(|disk| disk.total > 0)?;
    let (others, snob, free) = storage::shares(disk, storage::total(&storage.kinds));
    let share = |bytes: u64| bytes as f32 / disk.total as f32;
    let neutral = color(palette.control_line);
    let accent = color(palette.accent);
    let bar = div()
        .id("storage-disk")
        .test_support()
        .role(Role::Meter)
        .aria_label(disk_words(storage, look))
        .w_full()
        .h(sp(12.))
        .flex()
        .rounded_full()
        .overflow_hidden()
        .border_1()
        .border_color(color(palette.control_line))
        // Each share rounded where it ends the bar: hiding the overflow
        // clips to a rectangle, not to the bar's rounded ends.
        .child(
            div()
                .h_full()
                .w(relative(share(others)))
                .rounded_l_full()
                .when(snob == 0 && free == 0, |share| share.rounded_r_full())
                .bg(neutral),
        )
        .when(snob > 0, |bar| {
            bar.child(
                div()
                    .h_full()
                    .w(relative(share(snob)))
                    .min_w(px(4.))
                    .when(others == 0, |share| share.rounded_l_full())
                    .when(free == 0, |share| share.rounded_r_full())
                    .bg(accent),
            )
        });
    let key = |id: &str, fill, name: String, bytes: u64| {
        div()
            .id(SharedString::from(id.to_string()))
            .test_support()
            .role(Role::Label)
            .aria_label(format!("{name} {}", sized(bytes, look)))
            .flex()
            .items_center()
            .gap(sp(6.))
            .child(swatch(fill, look))
            .child(div().text_color(color(palette.secondary)).child(name))
            .child(
                div()
                    .text_color(color(palette.text))
                    .font_weight(FontWeight::MEDIUM)
                    .child(sized(bytes, look)),
            )
    };
    let legend = div()
        .flex()
        .flex_wrap()
        .gap_x(sp(18.))
        .gap_y(sp(4.))
        .text_size(sp(13.))
        .child(key(
            "storage-disk-others",
            Some(neutral),
            look.tr("storage-disk-others"),
            others,
        ))
        .child(key(
            "storage-disk-snob",
            Some(accent),
            look.tr("storage-disk-snob"),
            snob,
        ))
        .child(key(
            "storage-disk-free",
            None,
            look.tr("storage-disk-free"),
            free,
        ));
    Some(
        div()
            .flex()
            .flex_col()
            .gap(sp(10.))
            .child(bar)
            .child(legend),
    )
}

/// The buttons of a line, and a ring while what they do runs.
fn actions(id: &str, working: bool, look: &Look, window: &mut Window, cx: &App) -> Div {
    div()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(8.))
        .when(working, |it| {
            it.child(
                div()
                    .id(SharedString::from(format!("{id}-working")))
                    .test_support()
                    .role(Role::ProgressIndicator)
                    .aria_label(look.tr("storage-working"))
                    .child(parts::ring(16., look, window, cx)),
            )
        })
}

/// An account no longer signed in: its initial on a quiet circle, since no
/// picture of it is kept.
fn left_behind(name: &str, look: &Look) -> Div {
    let palette = look.palette;
    let letter = name
        .trim_start_matches('@')
        .chars()
        .next()
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    div()
        .size(px(28.))
        .flex_none()
        .rounded_full()
        .border_1()
        .border_color(color(palette.control_line))
        .flex()
        .items_center()
        .justify_center()
        .font_weight(FontWeight::BOLD)
        .text_size(px(12.5))
        .text_color(color(palette.secondary))
        .child(letter)
}

/// Draws in a stack frame of its own. **A debug build keeps every local of
/// a function on the stack at once**, the arms of a `match` it does not
/// take included: the rows drawn in one function took over half of the
/// megabyte a Windows main thread has (535 KB, measured 2026-12-14), under
/// which the app's test build died of the settings. Apart, a row takes its
/// own arm's.
#[inline(never)]
fn apart<R>(draw: impl FnOnce() -> R) -> R {
    draw()
}

/// One line of a section. Each arm is drawn [`apart`].
fn row(
    shell: &Shell,
    page_entity: &Entity<SettingsPage>,
    row: Row,
    first: bool,
    look: &Look,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let palette = look.palette;
    let (storage, report_copied, mcp_read, mcp_said) = {
        let page = page_entity.read(cx);
        (
            page.storage.clone(),
            page.report_copied,
            page.mcp.clone(),
            page.mcp_said.clone(),
        )
    };
    let (telemetry_read, depth, telemetry_said) = {
        let page = page_entity.read(cx);
        (
            page.telemetry.clone(),
            page.depth,
            page.telemetry_said.clone(),
        )
    };
    let telemetry_reading = telemetry_read.is_none();
    let telemetry = telemetry_read.flatten();
    let mcp_reading = mcp_read.is_none();
    let mcp = mcp_read.flatten();
    let mcp = mcp.as_ref();
    let storage = storage.as_ref();
    let busy = shell.storage_work.is_some();
    match row {
        Row::Theme => apart(|| {
            let chosen = look.chosen.theme;
            let label = look.tr("settings-theme");
            line("settings-theme-label", label.clone(), None, first, look)
                .child(parts::segmented("settings-theme", label, look).children(
                    ThemeChoice::ALL.map(|theme| {
                        let id = theme_id(theme);
                        let page = page_entity.clone();
                        parts::segment(id, look.tr(id), theme == chosen, look).on_click(
                            move |_, _, cx| {
                                page.update(cx, |page, cx| page.choose_theme(theme, cx));
                            },
                        )
                    }),
                ))
                .into_any_element()
        }),
        Row::StartWithSystem => apart(|| {
            let (on, said) = {
                let page = page_entity.read(cx);
                (page.starts_with_system, page.start_said)
            };
            // Words only when the system kept snob from starting with it.
            let note = if said == Some(false) {
                Some(look.tr("settings-start-with-system-refused"))
            } else if said == Some(true) && on == Some(false) {
                Some(look.tr("settings-start-with-system-blocked"))
            } else {
                None
            };
            let page = page_entity.clone();
            let on = on.unwrap_or(false);
            line(
                "settings-start-with-system-label",
                look.tr("settings-start-with-system"),
                note,
                first,
                look,
            )
            .child(
                toggle(
                    "settings-start-with-system",
                    look.tr("settings-start-with-system"),
                    on,
                    look,
                )
                .on_click(move |_, window, cx| {
                    page.update(cx, |page, cx| page.start_with_system(!on, window, cx));
                }),
            )
            .into_any_element()
        }),
        Row::KeepInTray => apart(|| {
            let on = page_entity.read(cx).keeps_in_tray.unwrap_or(true);
            let page = page_entity.clone();
            line(
                "settings-keep-in-tray-label",
                look.tr("settings-keep-in-tray"),
                None,
                first,
                look,
            )
            .child(
                toggle(
                    "settings-keep-in-tray",
                    look.tr("settings-keep-in-tray"),
                    on,
                    look,
                )
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.keep_in_tray(!on, cx));
                }),
            )
            .into_any_element()
        }),
        Row::Incognito => apart(|| {
            let on = page_entity.read(cx).incognito.unwrap_or(true);
            let page = page_entity.clone();
            let said = look.tr(if on {
                "settings-incognito-on"
            } else {
                "settings-incognito-off"
            });
            let note = format!("{said} {}", look.tr("settings-incognito-reels"));
            line(
                "settings-incognito-label",
                look.tr("settings-incognito"),
                Some(note),
                first,
                look,
            )
            .child(
                toggle(
                    "settings-incognito",
                    look.tr("settings-incognito"),
                    on,
                    look,
                )
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.set_incognito(!on, cx));
                }),
            )
            .into_any_element()
        }),
        Row::Language => apart(|| {
            line(
                "settings-language-label",
                look.tr("settings-language"),
                None,
                first,
                look,
            )
            .child(languages(
                page_entity,
                look.chosen.language.as_deref(),
                look,
                cx,
            ))
            .into_any_element()
        }),
        Row::StorageDisk => apart(|| {
            let Some(storage) = storage else {
                return line(
                    "settings-storage-total",
                    look.tr("settings-storage-measuring"),
                    Some(look.tr("settings-storage-note")),
                    first,
                    look,
                )
                .child(div().flex_none().child(parts::ring(18., look, window, cx)))
                .into_any_element();
            };
            let note = match storage.disk {
                Some(disk) => {
                    look.tr_with("storage-disk-of", &[("size", &sized(disk.total, look))])
                }
                None => look.tr("storage-disk-unknown"),
            };
            div()
                .flex()
                .flex_col()
                .gap(sp(12.))
                .px(sp(18.))
                .py(sp(14.))
                .when(!first, |group| {
                    group.border_t_1().border_color(color(palette.line))
                })
                .child(div().flex().flex_wrap().items_center().child(words_of(
                    "settings-storage-total",
                    total_words(storage, look),
                    Some(note),
                    look,
                )))
                .children(disk(storage, look))
                .child(
                    said(
                        "settings-storage-note".into(),
                        look.tr("settings-storage-note"),
                    )
                    .text_size(sp(12.5))
                    .text_color(color(palette.secondary)),
                )
                .into_any_element()
        }),
        Row::StorageKind(kind) => apart(|| {
            let (name, note) = kind_words(kind);
            let bytes = storage
                .and_then(|storage| storage.kinds.iter().find(|(k, _)| *k == kind))
                .map_or(0, |(_, size)| size.bytes);
            if kind != Kind::Telemetry {
                return line(name, look.tr(name), Some(look.tr(note)), first, look)
                    .child(size(bytes, look))
                    .into_any_element();
            }
            // Forgetting the diagnostic data is here, beside what it weighs.
            let note = match &telemetry_said {
                Some(said @ (TelemetrySaid::Forgotten | TelemetrySaid::NotChanged)) => {
                    telemetry_said_words(said, look)
                }
                _ => look.tr(note),
            };
            let anything = telemetry.as_ref().is_some_and(|told| told.kept.events > 0);
            let page = page_entity.clone();
            line(name, look.tr(name), Some(note), first, look)
                .child(size(bytes, look))
                .child(
                    parts::small_danger_button(
                        "storage-telemetry-forget",
                        look.tr("diagnostics-forget"),
                        anything,
                        look,
                    )
                    .accessibility_label(look.tr("diagnostics-forget-named"))
                    .on_click(move |_, window, cx| {
                        page.update(cx, |page, cx| page.forget_recorded(window, cx));
                    }),
                )
                .into_any_element()
        }),
        Row::Accounts => apart(|| {
            let note = match shell.storage_done {
                Some((None, done)) => done_words(done, look),
                _ => look.tr("settings-accounts-note"),
            };
            let cache = storage.map_or(0, |storage| {
                storage
                    .kinds
                    .iter()
                    .filter(|(kind, _)| kind.clearable())
                    .map(|(_, size)| size.bytes)
                    .sum()
            });
            let history = storage
                .is_some_and(|storage| storage.accounts.iter().any(|held| held.history.bytes > 0));
            let everyone = look.tr("settings-forget-all");
            let page_clear = page_entity.clone();
            let page_forget = page_entity.clone();
            line(
                "settings-accounts",
                look.tr("settings-accounts"),
                Some(note),
                first,
                look,
            )
            .child(
                actions(
                    "settings-accounts",
                    shell.storage_work == Some(None),
                    look,
                    window,
                    cx,
                )
                .child(
                    parts::small_danger_button(
                        "settings-clear-cache",
                        look.tr("settings-clear-cache"),
                        cache > 0 && !busy,
                        look,
                    )
                    .on_click(move |_, window, cx| {
                        page_clear.update(cx, |page, cx| page.clear_the_cache(None, window, cx));
                    }),
                )
                .child(
                    parts::small_danger_button(
                        "settings-forget-all",
                        everyone.clone(),
                        history && !busy,
                        look,
                    )
                    .on_click(move |_, window, cx| {
                        page_forget.update(cx, |page, cx| {
                            page.ask_to_forget(None, everyone.clone(), window, cx);
                        });
                    }),
                ),
            )
            .into_any_element()
        }),
        Row::McpServer => apart(|| {
            let Some(mcp) = mcp else {
                return mcp_unread(mcp_reading, first, look);
            };
            let page_address = page_entity.clone();
            let http = if mcp_said == Some(McpSaid::AddressCopied) {
                look.tr("settings-mcp-address-copied")
            } else {
                http_words(mcp, look)
            };
            div()
                .flex()
                .flex_col()
                .child(line(
                    "settings-mcp-server-label",
                    look.tr("settings-mcp-server"),
                    None,
                    first,
                    look,
                ))
                .child(sub_line(
                    "settings-mcp-stdio-label",
                    look.tr("settings-mcp-stdio"),
                    Some(look.tr("settings-mcp-stdio-note")),
                    look,
                ))
                .child(
                    sub_line(
                        "settings-mcp-http-label",
                        look.tr("settings-mcp-http"),
                        Some(http),
                        look,
                    )
                    .child(
                        parts::small_button(
                            "settings-mcp-copy-address",
                            look.tr("settings-mcp-copy-address"),
                            mcp.address.is_some(),
                            look,
                        )
                        .on_click(move |_, _, cx| {
                            page_address.update(cx, |page, cx| page.copy_the_address(cx));
                        }),
                    ),
                )
                .into_any_element()
        }),
        Row::McpClients => apart(|| {
            let note = match &mcp_said {
                Some(said @ (McpSaid::Copied(..) | McpSaid::Refused)) => mcp_said_words(said, look),
                _ => look.tr("settings-mcp-clients-note"),
            };
            div()
                .flex()
                .flex_col()
                .when(!first, |group| {
                    group.border_t_1().border_color(color(palette.line))
                })
                .child(line(
                    "settings-mcp-clients-label",
                    look.tr("settings-mcp-clients"),
                    Some(note),
                    true,
                    look,
                ))
                .child(
                    div()
                        .px(sp(18.))
                        .pb(sp(14.))
                        .flex()
                        .flex_wrap()
                        .gap(sp(10.))
                        .children(
                            TILES
                                .iter()
                                .map(|each| tile(each, page_entity.clone(), look)),
                        ),
                )
                .into_any_element()
        }),
        Row::McpGrants => clients::row(page_entity, first, look, cx),
        Row::McpPermissions => {
            apart(|| {
                let Some(mcp) = mcp else {
                    return mcp_unread(mcp_reading, first, look);
                };
                let open = page_entity.read(cx).mcp_permissions_open;
                let page_fold = page_entity.clone();
                let (fewer, more) = (page_entity.clone(), page_entity.clone());
                let writes = mcp.writes_a_day;
                let most = mcp.writes_a_day_most;
                let (follows, likes) = (mcp.allow_follows, mcp.allow_likes);
                let allowed = follows || likes;
                let note = look.tr(match (follows, likes) {
                    (true, true) => "settings-mcp-permissions-writes",
                    (true, false) => "settings-mcp-permissions-follows",
                    (false, true) => "settings-mcp-permissions-likes",
                    (false, false) => "settings-mcp-permissions-note",
                });
                div()
                    .flex()
                    .flex_col()
                    .child(
                        fold(
                            "settings-mcp-permissions",
                            look.tr("settings-mcp-permissions"),
                            note,
                            open,
                            first,
                            look,
                        )
                        .on_click(move |_, _, cx| {
                            page_fold.update(cx, |page, cx| {
                                page.mcp_permissions_open = !page.mcp_permissions_open;
                                cx.notify();
                            });
                        }),
                    )
                    .when(open, |group| {
                        group
                            .child(write_switch(
                                "settings-mcp-follows",
                                follows,
                                McpChange {
                                    allow_follows: Some(!follows),
                                    ..McpChange::default()
                                },
                                page_entity.clone(),
                                look,
                            ))
                            .child(write_switch(
                                "settings-mcp-likes",
                                likes,
                                McpChange {
                                    allow_likes: Some(!likes),
                                    ..McpChange::default()
                                },
                                page_entity.clone(),
                                look,
                            ))
                            // How many a day matters only while there are any.
                            .when(allowed, |group| {
                                group.child(
                                    sub_line(
                                        "settings-mcp-writes-a-day-label",
                                        look.tr("settings-mcp-writes-a-day"),
                                        Some(look.tr_with(
                                            "settings-mcp-writes-a-day-note",
                                            &[
                                                ("count", &writes.to_string()),
                                                ("most", &most.to_string()),
                                            ],
                                        )),
                                        look,
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(sp(8.))
                                            .child(
                                                parts::small_button(
                                                    "settings-mcp-fewer",
                                                    look.tr("settings-mcp-fewer"),
                                                    writes > 1,
                                                    look,
                                                )
                                                .on_click(move |_, _, cx| {
                                                    fewer.update(cx, |page, cx| {
                                                        page.change_mcp(
                                                            McpChange {
                                                                max_writes_per_day: Some(Some(
                                                                    writes - 1,
                                                                )),
                                                                ..McpChange::default()
                                                            },
                                                            cx,
                                                        );
                                                    });
                                                }),
                                            )
                                            .child(
                                                parts::small_button(
                                                    "settings-mcp-more",
                                                    look.tr("settings-mcp-more"),
                                                    writes < most,
                                                    look,
                                                )
                                                .on_click(move |_, _, cx| {
                                                    more.update(cx, |page, cx| {
                                                        page.change_mcp(
                                                            McpChange {
                                                                max_writes_per_day: Some(Some(
                                                                    writes + 1,
                                                                )),
                                                                ..McpChange::default()
                                                            },
                                                            cx,
                                                        );
                                                    });
                                                }),
                                            ),
                                    ),
                                )
                            })
                            .child(
                                sub_line(
                                    "settings-mcp-chat-label",
                                    look.tr("settings-mcp-chat"),
                                    Some(look.tr("settings-mcp-chat-note")),
                                    look,
                                )
                                .child(
                                    parts::segmented(
                                        "settings-mcp-chat",
                                        look.tr("settings-mcp-chat"),
                                        look,
                                    )
                                    .children(
                                        CHAT_YES.iter().map(|(id, yes)| {
                                            let (id, yes) = (*id, *yes);
                                            let page = page_entity.clone();
                                            parts::segment(
                                                id,
                                                look.tr(id),
                                                mcp.confirm_in_chat == yes,
                                                look,
                                            )
                                            .on_click(
                                                move |_, _, cx| {
                                                    page.update(cx, |page, cx| {
                                                        page.change_mcp(
                                                            McpChange {
                                                                confirm_in_chat: Some(yes),
                                                                ..McpChange::default()
                                                            },
                                                            cx,
                                                        );
                                                    });
                                                },
                                            )
                                        }),
                                    ),
                                ),
                            )
                            .child(what_agents_may_do(mcp, page_entity.clone(), look))
                            .child(exposed_accounts(mcp, shell, page_entity.clone(), look, cx))
                    })
                    .into_any_element()
            })
        }
        Row::McpAdvanced => apart(|| {
            let Some(mcp) = mcp else {
                return mcp_unread(mcp_reading, first, look);
            };
            let (open, listen_input, public_input) = {
                let page = page_entity.read(cx);
                (
                    page.mcp_advanced_open,
                    page.listen_input.clone(),
                    page.public_input.clone(),
                )
            };
            let page_fold = page_entity.clone();
            let (page_choose, page_default) = (page_entity.clone(), page_entity.clone());
            let (page_copy, page_new, page_revoke) = (
                page_entity.clone(),
                page_entity.clone(),
                page_entity.clone(),
            );
            let refused = |id: &str| match &mcp_said {
                Some(McpSaid::NotKept(why)) if *why == id => Some(look.tr(why)),
                _ => None,
            };
            let downloads = refused("settings-mcp-downloads-refused").unwrap_or_else(|| match &mcp
                .downloads_dir
            {
                Some(dir) => look.tr_with("settings-mcp-downloads", &[("dir", dir)]),
                None => look.tr("settings-mcp-no-downloads"),
            });
            let listen =
                refused("settings-mcp-listen-refused").unwrap_or_else(|| match &mcp.listen {
                    Some(address) => look.tr_with("settings-mcp-listen", &[("address", address)]),
                    None => look.tr("settings-mcp-listen-none"),
                });
            let public =
                refused("settings-mcp-public-refused").unwrap_or_else(|| match &mcp.public_url {
                    Some(address) => look.tr_with("settings-mcp-public", &[("address", address)]),
                    None => look.tr("settings-mcp-public-none"),
                });
            let key = match &mcp_said {
                Some(
                    said @ (McpSaid::KeyCopied
                    | McpSaid::KeyMade
                    | McpSaid::KeyRevoked
                    | McpSaid::KeyNotChanged),
                ) => mcp_said_words(said, look),
                _ => key_words(mcp, look),
            };
            // A key set where snob starts is the environment's: copied
            // here, never changed.
            let in_keyring = mcp.key.held == KeyHeld::Keyring;
            let kept = mcp.key.fingerprint.is_some();
            let changeable = !matches!(mcp.key.held, KeyHeld::Environment | KeyHeld::Unreadable);
            div()
                .flex()
                .flex_col()
                .child(
                    fold(
                        "settings-mcp-advanced",
                        look.tr("settings-mcp-advanced"),
                        look.tr("settings-mcp-advanced-note"),
                        open,
                        first,
                        look,
                    )
                    .on_click(move |_, _, cx| {
                        page_fold.update(cx, |page, cx| {
                            page.mcp_advanced_open = !page.mcp_advanced_open;
                            cx.notify();
                        });
                    }),
                )
                .when(open, |group| {
                    group
                        .child(
                            sub_line(
                                "settings-mcp-downloads-label",
                                look.tr("settings-mcp-downloads-label"),
                                Some(downloads),
                                look,
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(sp(8.))
                                    .child(
                                        parts::small_button(
                                            "settings-mcp-downloads-choose",
                                            look.tr("settings-mcp-downloads-choose"),
                                            true,
                                            look,
                                        )
                                        .on_click(
                                            move |_, window, cx| {
                                                page_choose.update(cx, |page, cx| {
                                                    page.choose_downloads(window, cx);
                                                });
                                            },
                                        ),
                                    )
                                    .child(
                                        parts::small_button(
                                            "settings-mcp-downloads-default",
                                            look.tr("settings-mcp-downloads-default"),
                                            true,
                                            look,
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                page_default.update(cx, |page, cx| {
                                                    page.change_mcp(
                                                        McpChange {
                                                            downloads_dir: Some(None),
                                                            ..McpChange::default()
                                                        },
                                                        cx,
                                                    );
                                                });
                                            },
                                        ),
                                    ),
                            ),
                        )
                        .child(address_field(
                            "settings-mcp-listen",
                            listen,
                            &listen_input,
                            mcp.listen.is_some(),
                            false,
                            page_entity,
                            look,
                        ))
                        .child(address_field(
                            "settings-mcp-public",
                            public,
                            &public_input,
                            mcp.public_url.is_some(),
                            true,
                            page_entity,
                            look,
                        ))
                        .child(
                            sub_line(
                                "settings-mcp-key-label",
                                look.tr("settings-mcp-key"),
                                Some(key),
                                look,
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(sp(8.))
                                    .child(
                                        parts::small_button(
                                            "settings-mcp-copy-key",
                                            look.tr("settings-mcp-copy-key"),
                                            kept,
                                            look,
                                        )
                                        .on_click(
                                            move |_, _, cx| {
                                                page_copy
                                                    .update(cx, |page, cx| page.copy_the_key(cx));
                                            },
                                        ),
                                    )
                                    .when(changeable, |buttons| {
                                        let (id, label) = if kept {
                                            ("settings-mcp-change-key", "settings-mcp-change-key")
                                        } else {
                                            ("settings-mcp-new-key", "settings-mcp-new-key")
                                        };
                                        buttons.child(
                                            parts::small_button(id, look.tr(label), true, look)
                                                .on_click(move |_, window, cx| {
                                                    page_new.update(cx, |page, cx| {
                                                        if kept {
                                                            page.ask_about_the_key(
                                                                KeyAsk::Change,
                                                                window,
                                                                cx,
                                                            );
                                                        } else {
                                                            page.new_key(cx);
                                                        }
                                                    });
                                                }),
                                        )
                                    })
                                    .when(in_keyring, |buttons| {
                                        buttons.child(
                                            parts::small_button(
                                                "settings-mcp-revoke-key",
                                                look.tr("settings-mcp-revoke-key"),
                                                true,
                                                look,
                                            )
                                            .on_click(
                                                move |_, window, cx| {
                                                    page_revoke.update(cx, |page, cx| {
                                                        page.ask_about_the_key(
                                                            KeyAsk::Revoke,
                                                            window,
                                                            cx,
                                                        );
                                                    });
                                                },
                                            ),
                                        )
                                    }),
                            ),
                        )
                })
                .into_any_element()
        }),
        Row::DiagnosticsLevel => apart(|| {
            let label = look.tr("diagnostics-level");
            let off_source = telemetry.as_ref().and_then(|told| told.off_source);
            let note = match (&telemetry_said, off_source) {
                (Some(said @ TelemetrySaid::NotChanged), _) => telemetry_said_words(said, look),
                (_, Some(OffSource::DoNotTrack)) => look.tr("telemetry-off-do-not-track"),
                (_, Some(OffSource::SnobTelemetry)) => look.tr("telemetry-off-snob-telemetry"),
                (_, Some(OffSource::Ci)) => look.tr("telemetry-off-ci"),
                (_, Some(OffSource::Setting)) => look.tr("diagnostics-off-setting"),
                (_, None) => look.tr(depth_note_id(depth)),
            };
            let levels = parts::segmented("settings-diagnostics-level", label.clone(), look)
                .children(Depth::ALL.iter().map(|each| {
                    let (each, id) = (*each, depth_id(*each));
                    let page = page_entity.clone();
                    parts::segment(id, look.tr(id), each == depth, look).on_click(
                        move |_, _, cx| {
                            page.update(cx, |page, cx| page.choose_depth(each, cx));
                        },
                    )
                }));
            // The app has no switch to turn recording off: the counts are
            // the least it keeps. Left off from the command line, it is
            // turned on again here.
            let page_on = page_entity.clone();
            let turn_on = (off_source == Some(OffSource::Setting)).then(|| {
                parts::small_button(
                    "settings-diagnostics-turn-on",
                    look.tr("diagnostics-turn-on"),
                    true,
                    look,
                )
                .on_click(move |_, _, cx| {
                    page_on.update(cx, |page, cx| page.turn_telemetry(true, cx));
                })
            });
            div()
                .flex()
                .flex_col()
                .when(!first, |group| {
                    group.border_t_1().border_color(color(palette.line))
                })
                .child(
                    line(
                        "settings-diagnostics-level-label",
                        label,
                        Some(note),
                        true,
                        look,
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(sp(8.))
                            .children(turn_on)
                            .child(levels),
                    ),
                )
                .child(on_device(look))
                .into_any_element()
        }),
        Row::DiagnosticsFiles => apart(|| {
            let note = match &telemetry {
                Some(told) => kept_words(told, look, cx),
                None => look.tr(if telemetry_reading {
                    "telemetry-reading"
                } else {
                    "telemetry-unread"
                }),
            };
            let until = shell.backend().detailed_until();
            let detailed = match until {
                Some(until) => look.tr_with("settings-detailed-until", &[("time", &clock(until))]),
                None => look.tr("settings-detailed-note"),
            };
            let page_folder = page_entity.clone();
            let page_see = page_entity.clone();
            div()
                .flex()
                .flex_col()
                .when(!first, |group| {
                    group.border_t_1().border_color(color(palette.line))
                })
                .child(
                    line(
                        "settings-diagnostics-files-label",
                        look.tr("diagnostics-files"),
                        Some(note),
                        true,
                        look,
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(sp(8.))
                            .child(
                                parts::small_button(
                                    "settings-diagnostics-folder",
                                    look.tr("diagnostics-open-folder"),
                                    true,
                                    look,
                                )
                                .on_click(move |_, _, cx| {
                                    page_folder.update(cx, |page, cx| page.open_the_logs(cx));
                                }),
                            )
                            .child(
                                parts::small_button(
                                    "settings-diagnostics-see",
                                    look.tr("diagnostics-see"),
                                    true,
                                    look,
                                )
                                .on_click(move |_, window, cx| {
                                    page_see.update(cx, |page, cx| page.see_recorded(window, cx));
                                }),
                            ),
                    ),
                )
                .child(
                    sub_line(
                        "settings-detailed-label",
                        look.tr("settings-detailed"),
                        Some(detailed),
                        look,
                    )
                    .child(switch(until.is_some(), page_entity.clone(), look)),
                )
                .into_any_element()
        }),
        Row::DiagnosticsExport => apart(|| {
            // Said for as long as the screen is shown, not for two seconds.
            let note = match (&telemetry_said, report_copied) {
                (Some(said @ (TelemetrySaid::Exported(_) | TelemetrySaid::NotExported)), _) => {
                    telemetry_said_words(said, look)
                }
                (_, true) => look.tr("settings-report-copied"),
                _ => look.tr("diagnostics-export-note"),
            };
            let page_export = page_entity.clone();
            let page_report = page_entity.clone();
            line(
                "settings-diagnostics-export-label",
                look.tr("diagnostics-export"),
                Some(note),
                first,
                look,
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(sp(8.))
                    .child(
                        parts::small_button(
                            "settings-diagnostics-export",
                            look.tr("diagnostics-export-button"),
                            true,
                            look,
                        )
                        .on_click(move |_, window, cx| {
                            page_export.update(cx, |page, cx| page.export_recorded(window, cx));
                        }),
                    )
                    .child(
                        parts::small_button(
                            "settings-copy-report",
                            look.tr("diagnostics-copy-report"),
                            true,
                            look,
                        )
                        .accessibility_label(look.tr("settings-copy-report"))
                        .on_click(move |_, window, cx| {
                            page_report.update(cx, |page, cx| page.copy_the_report(window, cx));
                        }),
                    ),
            )
            .into_any_element()
        }),
        Row::Account(pk) => apart(|| {
            let Some(held) = held(storage, pk) else {
                return div().into_any_element();
            };
            let name = account_name(storage, pk);
            let at = storage
                .and_then(|storage| storage.accounts.iter().position(|held| held.pk == pk))
                .unwrap_or_default();
            let id = format!("storage-account-{at}");
            let note = match shell.storage_done {
                Some((Some(done_for), done)) if done_for == pk => done_words(done, look),
                _ => account_note(held, look),
            };
            let picture = shell
                .accounts()
                .iter()
                .find(|account| account.named.pk == pk)
                .map_or_else(
                    || left_behind(&name, look),
                    |account| {
                        let shown = parts::shown_of(shell.pictures_shown(), account);
                        parts::avatar(account, 28., look, shown).flex_none()
                    },
                );
            let page_clear = page_entity.clone();
            let clear = parts::small_danger_button(
                format!("{id}-clear"),
                look.tr("storage-account-clear"),
                held.cache.bytes > 0 && !busy,
                look,
            )
            .accessibility_label(look.tr_with("storage-account-clear-named", &[("account", &name)]))
            .on_click(move |_, window, cx| {
                page_clear.update(cx, |page, cx| {
                    page.clear_the_cache(Some(pk), window, cx);
                });
            });
            let asked = name.clone();
            let page_forget = page_entity.clone();
            let forget = parts::small_danger_button(
                format!("{id}-forget"),
                look.tr("storage-account-forget"),
                held.history.bytes > 0 && !busy,
                look,
            )
            .accessibility_label(
                look.tr_with("storage-account-forget-named", &[("account", &name)]),
            )
            .on_click(move |_, window, cx| {
                page_forget.update(cx, |page, cx| {
                    page.ask_to_forget(Some(pk), asked.clone(), window, cx);
                });
            });
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(sp(14.))
                .px(sp(18.))
                .py(sp(12.))
                .when(!first, |line| {
                    line.border_t_1().border_color(color(palette.line))
                })
                .child(picture)
                .child(words_of(&id, name, Some(note), look).min_w(sp(160.)))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .items_end()
                        .gap(sp(6.))
                        .child(
                            said(format!("{id}-sizes").into(), account_sizes(held, look))
                                .text_size(sp(13.))
                                .text_color(color(palette.secondary)),
                        )
                        .child(
                            actions(&id, shell.storage_work == Some(Some(pk)), look, window, cx)
                                .child(clear)
                                .child(forget),
                        ),
                )
                .into_any_element()
        }),
        Row::Update => apart(|| {
            let stand = shell.update_stand();
            let version = shell.backend().version();
            let label = look.tr_with("settings-update-version", &[("version", &version)]);
            let offers = look.tr(match stand.offers() {
                Press::Check => "settings-update-check",
                Press::Fetch => "settings-update-fetch",
                Press::Restart => "settings-update-restart",
            });
            let kind = match stand.offers() {
                Press::Check => ButtonKind::Secondary,
                Press::Fetch | Press::Restart => ButtonKind::Primary,
            };
            let working = matches!(stand, Stand::Asking | Stand::Fetching(_));
            let page = page_entity.clone();
            line(
                "settings-update-label",
                label,
                update_note(stand, look),
                first,
                look,
            )
            .child(
                actions("settings-update", working, look, window, cx).child(
                    parts::small_button_of(
                        "settings-update",
                        offers,
                        kind,
                        stand.press().is_some(),
                        look,
                    )
                    .on_click(move |_, window, cx| {
                        page.update(cx, |page, cx| page.press_the_update(window, cx));
                    }),
                ),
            )
            .into_any_element()
        }),
        Row::About => apart(|| {
            let page = page_entity.clone();
            div()
                .flex()
                .flex_col()
                .child(
                    line(
                        "settings-about-name",
                        "snob".to_string(),
                        Some(look.tr("about-description")),
                        first,
                        look,
                    )
                    .child(
                        github("settings-about-repo", look.tr("about-repo"), look).on_click(
                            move |_, _, cx| {
                                page.update(cx, |page, cx| page.open_about(about::REPO, cx));
                            },
                        ),
                    ),
                )
                .child(
                    sub_line(
                        "settings-about-version",
                        look.tr("about-version"),
                        None,
                        look,
                    )
                    .child(value(
                        "settings-about-version-value",
                        shell.backend().version(),
                        look,
                    )),
                )
                .child(
                    sub_line(
                        "settings-about-license",
                        look.tr("about-license"),
                        None,
                        look,
                    )
                    .child(value(
                        "settings-about-license-value",
                        about::LICENSE.to_string(),
                        look,
                    )),
                )
                .into_any_element()
        }),
        Row::Developer => apart(|| {
            let page = page_entity.clone();
            let name = [("name", about::DEVELOPER)];
            div()
                .flex()
                .items_center()
                .gap(sp(14.))
                .px(sp(18.))
                .py(sp(12.))
                .when(!first, |line| {
                    line.border_t_1().border_color(color(palette.line))
                })
                .child(
                    div()
                        .id("settings-developer-picture")
                        .test_support()
                        .role(Role::Image)
                        .aria_label(look.tr_with("about-picture", &name))
                        .flex_none()
                        .child(
                            gpui_kit::img(assets::DEVELOPER)
                                .size(sp(48.))
                                .rounded_full(),
                        ),
                )
                .child(words_of(
                    "settings-developer",
                    look.tr_with("about-developed-by", &name),
                    None,
                    look,
                ))
                .child(
                    github(
                        "settings-developer-profile",
                        look.tr_with("about-profile", &name),
                        look,
                    )
                    .on_click(move |_, _, cx| {
                        page.update(cx, |page, cx| page.open_about(about::PROFILE, cx));
                    }),
                )
                .into_any_element()
        }),
        Row::Credit(credit) => apart(|| {
            let id = format!("settings-credit-{}", credit.word());
            let note = credit.by().to_string();
            let open = look.tr_with("credit-open", &[("name", credit.name())]);
            let page = page_entity.clone();
            line(&id, credit.name().to_string(), Some(note), first, look)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(sp(8.))
                        .child(value(
                            &format!("{id}-license"),
                            credit_license(credit, look),
                            look,
                        ))
                        .child(
                            Button::new(SharedString::from(format!("{id}-open")))
                                .accessibility_label(open.clone())
                                .tooltip(parts::tip(open))
                                .flex_none()
                                .size(sp(28.))
                                .min_w(px(shape::MIN_TARGET))
                                .min_h(px(shape::MIN_TARGET))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(shape::CONTROL_RADIUS))
                                .focus_visible(parts::focus_ring(&palette))
                                .cursor_pointer()
                                .child(parts::glass::lively(look))
                                .child(
                                    icon(assets::NEW_WINDOW, 14.)
                                        .text_color(color(palette.secondary)),
                                )
                                .on_click(move |_, _, cx| {
                                    page.update(cx, |page, cx| {
                                        page.open_about(credit.address(), cx);
                                    });
                                }),
                        ),
                )
                .into_any_element()
        }),
        Row::Thanks => apart(|| {
            let page = page_entity.clone();
            let label = look.tr("settings-thanks");
            Button::new("settings-thanks-open")
                .track_focus(&page_entity.read(cx).thanks)
                .accessibility_label(label.clone())
                .w_full()
                .flex()
                .items_center()
                .gap(sp(14.))
                .px(sp(18.))
                .py(sp(12.))
                .cursor_pointer()
                .focus_visible(parts::focus_ring(&palette))
                .when(!first, |line| {
                    line.border_t_1().border_color(color(palette.line))
                })
                .child(parts::glass::lively(look))
                .child(words_of("settings-thanks-label", label, None, look))
                .child(
                    icon(assets::CHEVRON, 14.)
                        .text_color(color(palette.secondary))
                        .with_transformation(gpui_kit::Transformation::rotate(gpui_kit::radians(
                            -std::f32::consts::FRAC_PI_2,
                        ))),
                )
                .on_click(move |_, window, cx| {
                    page.update(cx, |page, cx| {
                        page.go_to_section(Section::Thanks, window, cx);
                    });
                })
                .into_any_element()
        }),
        Row::Credits => apart(|| {
            let page = page_entity.clone();
            line(
                "settings-credits",
                look.tr("credits-all"),
                Some(look.tr("credits-all-note")),
                first,
                look,
            )
            .child(
                parts::small_icon_button(
                    "settings-credits-open",
                    look.tr("credits-open"),
                    assets::NEW_WINDOW,
                    look,
                )
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.open_about(about::CREDITS, cx));
                }),
            )
            .into_any_element()
        }),
    }
}

/// The way back from a page to the section `from` it is of, at the left
/// of the strip over the pane, where it stays however far the page is
/// scrolled.
fn back_to(from: Section, page: &Entity<SettingsPage>, look: &Look, cx: &App) -> Button {
    let back = page.read(cx).back.clone();
    let page = page.clone();
    let named = heading(from, look);
    let label = look.tr_with("settings-back", &[("section", named.as_str())]);
    Button::new("settings-back")
        .track_focus(&back)
        .accessibility_label(label.clone())
        .tooltip(parts::tip(label))
        .flex_none()
        .size(sp(28.))
        .min_w(px(shape::MIN_TARGET))
        .min_h(px(shape::MIN_TARGET))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&look.palette))
        .cursor_pointer()
        .child(parts::glass::lively(look))
        .child(icon(assets::BACK, 16.).text_color(color(look.palette.text)))
        .on_click(move |_, window, cx| {
            page.update(cx, |page, cx| page.go_to_section(from, window, cx));
        })
}

/// What a row says at its end in place of a control: a version, a license.
fn value(id: &str, text: String, look: &Look) -> ObservedElement<Stateful<Div>> {
    said(SharedString::from(id.to_string()), text)
        .flex_none()
        .text_size(sp(13.5))
        .text_color(color(look.palette.secondary))
}

/// GitHub's mark as the button to a place on GitHub, named by where it
/// leads. **Drawn whole, in the clear space its file carries, black or
/// white and no other color** (`assets/icons/README.md`): what GitHub asks
/// of whoever shows it.
fn github(id: &'static str, name: String, look: &Look) -> Button {
    let ink = if look.scheme == Scheme::Dark {
        gpui_kit::white()
    } else {
        gpui_kit::black()
    };
    Button::new(id)
        .accessibility_label(name.clone())
        .tooltip(parts::tip(name))
        .flex_none()
        .size(sp(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&look.palette))
        .cursor_pointer()
        .child(parts::glass::lively(look))
        .child(icon(assets::GITHUB, 36.).text_color(ink))
}

/// The license a project is under, as it names itself, or that it is under
/// none, in the person's language.
fn credit_license(credit: Credit, look: &Look) -> String {
    if credit.in_the_public_domain() {
        look.tr("credit-public-domain")
    } else {
        credit.license().to_string()
    }
}

/// What the row of updates says under the version, where it has something
/// to say.
fn update_note(stand: Stand, look: &Look) -> Option<String> {
    Some(match stand {
        Stand::Unasked => return None,
        Stand::Asking => look.tr("settings-update-asking"),
        Stand::Current => look.tr("settings-update-current"),
        Stand::Unreached => look.tr("settings-update-unreached"),
        Stand::Off => look.tr("settings-update-off"),
        Stand::Out => look.tr("settings-update-out"),
        Stand::Fetching(None) => look.tr("settings-update-fetching"),
        Stand::Fetching(Some(percent)) => look.tr_with(
            "settings-update-fetching-percent",
            &[("percent", &percent.to_string())],
        ),
        Stand::Staged => look.tr("settings-update-staged"),
        Stand::NotFetched => look.tr("settings-update-not-fetched"),
        Stand::Elsewhere => look.tr("settings-update-elsewhere"),
    })
}

/// What the row of updates says now, for whoever does not see it change.
pub(crate) fn update_words(stand: Stand, look: &Look) -> String {
    update_note(stand, look).unwrap_or_default()
}

/// The question deleting history asks first, while it is asked: over the
/// window, focus kept inside it and starting on the answer that changes
/// nothing. That answer takes the accent, as the editor's leave dialog
/// does; deleting is the error color, so it is not an ordinary outline.
pub fn forget_question(
    shell: &Shell,
    look: &Look,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let page_entity = shell.settings.as_ref()?;
    let page = page_entity.read(cx);
    let asking = page.forgetting.as_ref()?;
    let (question, body) = match asking.only {
        Some(_) => (
            look.tr_with("forget-title", &[("account", &asking.name)]),
            look.tr("forget-body"),
        ),
        None => (look.tr("forget-title-all"), look.tr("forget-body-all")),
    };
    let (trap, cancel): (FocusHandle, FocusHandle) = (asking.focus.clone(), asking.cancel.clone());
    let page_cancel = page_entity.clone();
    let page_confirm = page_entity.clone();
    let page_close = page_entity.clone();
    let answers = [
        parts::button(
            "forget-cancel",
            look.tr("cancel"),
            ButtonKind::Primary,
            true,
            look,
        )
        .track_focus(&cancel)
        .on_click(move |_, window, cx| {
            page_cancel.update(cx, |page, cx| page.keep_the_history(window, cx));
        })
        .into_any_element(),
        parts::button(
            "forget-confirm",
            look.tr("forget-confirm"),
            ButtonKind::Danger,
            true,
            look,
        )
        .on_click(move |_, window, cx| {
            page_confirm.update(cx, |page, cx| page.forget_the_history(window, cx));
        })
        .into_any_element(),
    ];
    Some(
        Dialog::new("forget", question, &trap)
            .alert(body.clone())
            .drawing(assets::TRASH)
            .body([paragraph("forget-body", body, look).into_any_element()])
            .answers(answers)
            .close(None, move |_, window, cx| {
                page_close.update(cx, |page, cx| page.keep_the_history(window, cx));
            })
            .render(look, window),
    )
}

/// The view of what snob recorded, over the settings while it is open: the
/// newest events, a line each, as the file keeps them.
pub fn recorded_view(shell: &Shell, look: &Look, window: &Window, cx: &App) -> Option<AnyElement> {
    let palette = look.palette;
    let page_entity = shell.settings.as_ref()?;
    let view = page_entity.read(cx).recorded.as_ref()?;
    let title = look.tr("recorded-title");
    let (note, lines): (String, Vec<String>) = match &view.recorded {
        None => (look.tr("telemetry-reading"), Vec::new()),
        Some(None) => (look.tr("telemetry-unread"), Vec::new()),
        Some(Some(recorded)) if recorded.events.is_empty() => {
            (look.tr("recorded-none"), Vec::new())
        }
        Some(Some(recorded)) => (
            look.tr_count(
                "recorded-note",
                recorded.events.len() as u64,
                &[("count", &recorded.events.len().to_string())],
            ),
            recorded.events.iter().map(recorded_line).collect(),
        ),
    };
    let (trap, close): (FocusHandle, FocusHandle) = (view.focus.clone(), view.close.clone());
    let page_close = page_entity.clone();
    let lines = (!lines.is_empty()).then(|| {
        div()
            .id("recorded-lines")
            .test_support()
            .role(Role::List)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .font_family(crate::theme::fonts::MONO)
            .text_size(sp(12.))
            .line_height(sp(18.))
            .text_color(color(palette.text))
            .children(lines.into_iter().enumerate().map(|(at, line)| {
                div()
                    .id(("recorded-line", at))
                    .test_support()
                    .role(Role::ListItem)
                    .aria_label(line.clone())
                    .py(px(2.))
                    .child(line)
            }))
            .into_any_element()
    });
    // Its one answer is to close: its X, where focus starts.
    Some(
        Dialog::new("recorded", title, &trap)
            .described(note.clone())
            .drawing(assets::LIST)
            .width(720.)
            .max_height(0.85)
            .body(
                std::iter::once(paragraph("recorded-note", note, look).into_any_element())
                    .chain(lines),
            )
            .close(None, move |_, window, cx| {
                page_close.update(cx, |page, cx| page.close_recorded(window, cx));
            })
            .close_as("recorded-close", &close)
            .render(look, window),
    )
}

/// How to connect the client of a tile pressed, over the settings: for
/// Claude, which of its apps; the steps, in the app's language; what to
/// add, as it is copied; and a button that copies it.
pub fn connect_view(shell: &Shell, look: &Look, window: &Window, cx: &App) -> Option<AnyElement> {
    let palette = look.palette;
    let page_entity = shell.settings.as_ref()?;
    let shown = page_entity.read(cx).connecting.as_ref()?;
    let client_name = look.tr(match shown.client {
        McpClient::ClaudeCode => "mcp-tile-claude-code",
        McpClient::ClaudeDesktop if shown.tile == "mcp-tile-claude" => "mcp-tile-claude-desktop",
        _ => shown.tile,
    });
    let title = look.tr_with(
        "settings-mcp-connect-title",
        &[("client", &look.tr(shown.tile))],
    );
    let close_name = look.tr_with("settings-mcp-connect-close-name", &[("title", &title)]);
    // The mark of its tile, beside the title.
    let logo = TILES
        .iter()
        .find(|each| each.id == shown.tile)
        .map_or(assets::MORE, |each| each.logo);
    let no_command = shown.client == McpClient::ClaudeCode
        && matches!(&shown.config, Some(Some(config)) if config.command.is_none());
    let steps_said = if shown.remote {
        look.tr_with(
            if shown.address.is_some() {
                "settings-mcp-steps-remote"
            } else {
                "settings-mcp-steps-remote-needed"
            },
            &[("client", &look.tr(shown.tile))],
        )
    } else if no_command {
        look.tr("settings-mcp-steps-claude-code-file")
    } else {
        look.tr(steps(shown.client, shown.tile))
    };
    let text = shown.text().map(str::to_string);
    let note = match &shown.config {
        _ if shown.remote => steps_said,
        None => look.tr("settings-mcp-connect-reading"),
        Some(None) => look.tr("settings-mcp-not-made"),
        Some(Some(_)) => steps_said,
    };
    let (trap, close): (FocusHandle, FocusHandle) = (shown.focus.clone(), shown.close.clone());
    let copied = shown.copied;
    let (page_copy, page_close) = (page_entity.clone(), page_entity.clone());
    let which = (shown.tile == "mcp-tile-claude").then(|| {
        let label = look.tr("settings-mcp-connect-which");
        parts::segmented("settings-mcp-connect-which", label, look).children(
            [
                (McpClient::ClaudeDesktop, "mcp-tile-claude-desktop"),
                (McpClient::ClaudeCode, "mcp-tile-claude-code"),
            ]
            .map(|(client, id)| {
                let page = page_entity.clone();
                parts::segment(
                    SharedString::from(format!("settings-mcp-connect-{}", client.as_str())),
                    look.tr(id),
                    shown.client == client,
                    look,
                )
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.connect_as(client, cx));
                })
            }),
        )
    });
    let code = text.clone().map(|text| {
        div()
            .id("settings-mcp-connect-code")
            .test_support()
            .role(Role::Group)
            .aria_label(format!("{}: {text}", look.tr("settings-mcp-connect-code")))
            .w_full()
            .max_h(sp(240.))
            .overflow_y_scroll()
            .p(sp(12.))
            .rounded(px(shape::CONTROL_RADIUS))
            .border_1()
            .border_color(color(palette.line))
            .bg(color(palette.frame))
            .font_family(crate::theme::fonts::MONO)
            .text_size(sp(12.))
            .line_height(sp(18.))
            .text_color(color(palette.text))
            .child(text)
    });
    let steps = paragraph("settings-mcp-connect-steps", note.clone(), look).into_any_element();
    let copy = parts::button(
        "settings-mcp-connect-copy",
        look.tr(if copied {
            "settings-mcp-connect-copied"
        } else {
            "settings-mcp-connect-copy"
        }),
        ButtonKind::Primary,
        text.is_some(),
        look,
    )
    .on_click(move |_, _, cx| {
        page_copy.update(cx, |page, cx| page.copy_the_config(cx));
    })
    .into_any_element();
    // Its X is how it closes, named apart from the window's own Close.
    Some(
        Dialog::new("settings-mcp-connect", title, &trap)
            .described(format!("{client_name}. {note}"))
            .drawing(logo)
            .width(560.)
            .max_height(0.85)
            .body(
                which
                    .map(IntoElement::into_any_element)
                    .into_iter()
                    .chain([steps])
                    .chain(code.map(IntoElement::into_any_element)),
            )
            .answers([copy])
            .close(Some(close_name), move |_, window, cx| {
                page_close.update(cx, |page, cx| page.close_connect(window, cx));
            })
            .close_as("settings-mcp-connect-close", &close)
            .render(look, window),
    )
}

/// The question changing or revoking the key asks first: focus kept inside
/// it, starting on the answer that changes nothing.
pub fn key_question(shell: &Shell, look: &Look, window: &Window, cx: &App) -> Option<AnyElement> {
    let page_entity = shell.settings.as_ref()?;
    let asked = page_entity.read(cx).key_question.as_ref()?;
    let (title, body, confirm) = match asked.ask {
        KeyAsk::Change => (
            "mcp-key-change-title",
            "mcp-key-change-body",
            "mcp-key-change-confirm",
        ),
        KeyAsk::Revoke => (
            "mcp-key-revoke-title",
            "mcp-key-revoke-body",
            "mcp-key-revoke-confirm",
        ),
    };
    let (title, body) = (look.tr(title), look.tr(body));
    let (trap, cancel): (FocusHandle, FocusHandle) = (asked.focus.clone(), asked.cancel.clone());
    let (page_cancel, page_confirm) = (page_entity.clone(), page_entity.clone());
    let page_close = page_entity.clone();
    let answers = [
        parts::button(
            "mcp-key-cancel",
            look.tr("cancel"),
            ButtonKind::Secondary,
            true,
            look,
        )
        .track_focus(&cancel)
        .on_click(move |_, window, cx| {
            page_cancel.update(cx, |page, cx| page.keep_the_key(window, cx));
        })
        .into_any_element(),
        parts::button(
            "mcp-key-confirm",
            look.tr(confirm),
            ButtonKind::Primary,
            true,
            look,
        )
        .on_click(move |_, window, cx| {
            page_confirm.update(cx, |page, cx| page.change_the_key(window, cx));
        })
        .into_any_element(),
    ];
    Some(
        Dialog::new("mcp-key-question", title, &trap)
            .alert(body.clone())
            .drawing(match asked.ask {
                KeyAsk::Change => assets::EDIT,
                KeyAsk::Revoke => assets::TRASH,
            })
            .body([paragraph("mcp-key-question-body", body, look).into_any_element()])
            .answers(answers)
            .close(None, move |_, window, cx| {
                page_close.update(cx, |page, cx| page.keep_the_key(window, cx));
            })
            .render(look, window),
    )
}

/// A group of rows: a card, each row under a line from the one before.
fn card(
    shell: &Shell,
    page_entity: &Entity<SettingsPage>,
    rows: &[Row],
    look: &Look,
    window: &mut Window,
    cx: &App,
) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(shape::CARD_RADIUS))
        .border_1()
        .border_color(color(look.palette.line))
        .children(
            rows.iter()
                .enumerate()
                .map(|(at, each)| row(shell, page_entity, *each, at == 0, look, window, cx))
                .collect::<Vec<_>>(),
        )
}

/// `held` under a small heading called `name`.
fn headed(id: &'static str, name: String, held: Div, look: &Look) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(sp(8.))
        .child(
            div()
                .id(id)
                .test_support()
                .role(Role::Heading)
                .aria_level(3)
                .aria_label(name.clone())
                .px(sp(4.))
                .font_weight(FontWeight::MEDIUM)
                .text_size(sp(13.))
                .line_height(sp(19.))
                .text_color(color(look.palette.secondary))
                .child(name),
        )
        .child(held)
}

/// The settings, while they are open: over the window, focus kept inside
/// them and starting on the title of the section shown. The X, Escape and
/// a press outside them close them.
pub fn modal(
    shell: &mut Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let palette = look.palette;
    let page_entity = shell.settings.clone()?;
    let (search, scroll, storage, chosen, trap, title) = {
        let page = page_entity.read(cx);
        (
            page.search.clone(),
            page.scroll.clone(),
            page.storage.clone(),
            page.section,
            page.focus.clone(),
            page.title.clone(),
        )
    };
    let typed = search.read(cx).value().to_string();
    let searching = !typed.trim().is_empty();
    let kept = storage.as_ref().map_or_else(Vec::new, |storage| {
        storage::rows(&storage.kinds, storage.accounts.iter().map(|held| held.pk))
    });
    let shown = listed::shown(
        listed::every(kept),
        &typed,
        |row| words(row, storage.as_ref(), look),
        |section| heading(section, look),
    );
    // A search that leaves one section is going to it.
    let alone = match shown.as_slice() {
        [(section, _)] if searching => Some(*section),
        _ => None,
    };
    let backend = shell.backend().clone();
    page_entity.update(cx, |page, _| {
        if page.searched != alone {
            page.searched = alone;
            if let Some(section) = alone {
                backend.record(snob_core::telemetry::Event::Screen {
                    screen: crate::state::telemetry::section(section),
                });
            }
        }
    });

    let scale = look.settings.text_scale();
    let viewport = window.viewport_size();
    let (wide, tall) = listed::size(
        (f32::from(viewport.width), f32::from(viewport.height)),
        scale,
    );
    let room = (f32::from(viewport.width) - frame::SIDE * 4.).min(wide * scale);
    let two = listed::two_panes(room, scale);
    let at = listed::section_shown(&shown, chosen, searching);
    let named = match at {
        Some(section) => heading(section, look),
        None => look.tr("settings-results"),
    };

    // Each part is drawn apart: together their locals were 190 KB under the
    // rows, the deepest thing the app draws.
    let body: Vec<AnyElement> = apart(|| {
        let big = div()
            .id(at.map_or("settings-results", heading_id))
            .test_support()
            .role(Role::Heading)
            .aria_level(2)
            .aria_label(named.clone())
            .track_focus(&title)
            .px(sp(4.))
            .font_weight(FontWeight::BOLD)
            .text_size(sp(22.))
            .line_height(sp(32.))
            .text_color(color(palette.text))
            .child(named.clone());
        let mut body: Vec<AnyElement> = vec![big.into_any_element()];
        match at {
            Some(section) => {
                if section == Section::Diagnostics {
                    body.extend(home::crash(shell, look, cx).map(IntoElement::into_any_element));
                }
                let rows = shown
                    .iter()
                    .find(|(each, _)| *each == section)
                    .map(|(_, rows)| rows.as_slice())
                    .unwrap_or_default();
                for (group, rows) in listed::grouped(rows) {
                    let held = card(shell, &page_entity, &rows, look, window, cx);
                    body.push(
                        match group_heading(group) {
                            Some(name) => headed(name, look.tr(name), held, look),
                            None => held,
                        }
                        .into_any_element(),
                    );
                }
            }
            None => {
                for (section, rows) in &shown {
                    let held = card(shell, &page_entity, rows, look, window, cx);
                    body.push(
                        headed(heading_id(*section), heading(*section, look), held, look)
                            .into_any_element(),
                    );
                }
                if shown.is_empty() {
                    let said = look.tr_with("settings-none", &[("typed", typed.trim())]);
                    body.push(
                        div()
                            .id("settings-none")
                            .test_support()
                            .role(Role::Status)
                            .aria_label(said.clone())
                            .px(sp(4.))
                            .py(sp(12.))
                            .text_size(sp(14.))
                            .text_color(color(palette.secondary))
                            .child(said)
                            .into_any_element(),
                    );
                }
            }
        }
        body
    });

    let gone = sp(TITLE_GONE).to_pixels(window.rem_size());
    let scrolled = past(&scroll, gone);
    let strip_tall = if two { STRIP } else { STRIP_STACKED };
    // The bar measures what shows under the strip, as under a heading that
    // stays (`scroll::Stays::under`), and it is drawn that much shorter
    // again at its other end: counted too, or it would find more than its
    // own height in a list that fits and stay on with nothing hidden.
    let under_the_strip = crate::ui::scroll::Stays::fixed(
        sp(strip_tall).to_pixels(window.rem_size()) + px(BAR_SHORT),
    )
    .under(&scroll);
    let close = |cx: &mut Context<Shell>| {
        parts::close_button("settings-close", look.tr("settings-close"), look).on_click(
            cx.listener(|shell, _, window, cx| {
                shell.close_settings(window, cx);
            }),
        )
    };
    let strip = apart(|| {
        let glass = parts::glass::of(look);
        let from = at.and_then(listed::opened_from);
        (two || scrolled || from.is_some()).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(sp(strip_tall))
                .flex()
                .items_center()
                .gap(sp(8.))
                .px(sp(12.))
                .when(scrolled, |strip| {
                    // The glass again, not a veil: at `frame::VEIL` the rows
                    // read through it sharp, and at the glass's own alpha as
                    // a ghost, nothing dimming them under it. The strip is at
                    // the card's top, where its fill is the sheen.
                    strip
                        .block_mouse_except_scroll()
                        .bg(color(glass.sheen))
                        .border_b_1()
                        .border_color(parts::glass::edge(look))
                        .when(two, |strip| {
                            strip.rounded_tr(px(crate::theme::tokens::glass::RADIUS - 1.))
                        })
                        .children(crate::ui::glow::frost_again("settings", look))
                })
                // The way back from a page, or as wide as the X, so the title
                // between them is centered.
                .map(|strip| match from {
                    Some(from) => strip.child(back_to(from, &page_entity, look, cx)),
                    None => strip.when(two, |strip| strip.child(div().flex_none().w(sp(28.)))),
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_center()
                        .text_size(sp(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(palette.text))
                        .when(scrolled, |small| {
                            small.child(
                                div()
                                    .id("settings-title-small")
                                    .test_support()
                                    .child(named.clone()),
                            )
                        }),
                )
                .children(two.then(|| close(cx)))
                .when(!two && from.is_some(), |strip| {
                    strip.child(div().flex_none().w(sp(28.)))
                })
        })
    });
    let pane = apart(|| {
        let list = div()
            .id("settings-list")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            // The languages are put under their field where it was: a
            // scroll that moves it closes them.
            .on_scroll({
                let page = page_entity.clone();
                let scroll = scroll.clone();
                move |_, _, cx| {
                    page.update(cx, |page, cx| {
                        page.close_the_languages(cx);
                        let now = past(&scroll, gone);
                        if page.scrolled != now {
                            page.scrolled = now;
                            cx.notify();
                        }
                    });
                }
            })
            .flex()
            .flex_col()
            .gap(sp(20.))
            .px(sp(28.))
            .pt(sp(strip_tall))
            .pb(sp(28.))
            .children(body);
        let bar = div()
            .absolute()
            .top(sp(strip_tall))
            .bottom(px(BAR_SHORT))
            .left_0()
            .right(px(4.))
            .child(
                Scrollbar::vertical(&under_the_strip)
                    .id("settings-scrollbar")
                    // Shown while there is more than is in sight, never
                    // only while scrolled: what is out of sight is never
                    // cut off without a sign.
                    .mode(ScrollbarMode::Always)
                    .viewport_from_layout()
                    .styles(move |styles| {
                        styles
                            .thumb(move |thumb| thumb.bg(color(palette.control_line)))
                            .thumb_hover(move |thumb| thumb.bg(color(palette.secondary)))
                            .thumb_active(move |thumb| thumb.bg(color(palette.secondary)))
                    }),
            );
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .relative()
            .child(list)
            .child(bar)
            .children(strip)
    });

    let beside = apart(|| {
        let field = Input::new(&search)
            .id("settings-search")
            .aria_label(look.tr("settings-search"))
            .prefix(icon(assets::SEARCH, 15.).text_color(color(palette.secondary)));
        let listed_now = listed::categories(&shown);
        // The one section a search found is where it is going.
        let column = categories(
            &page_entity,
            &listed_now,
            at.or(alone).map(listed::category),
            two,
            look,
        );
        let edge = parts::glass::edge(look);
        if two {
            div()
                .id("settings-column")
                .flex_none()
                .w(sp(listed::COLUMN))
                .h_full()
                .flex()
                .flex_col()
                .gap(sp(10.))
                .p(sp(10.))
                .border_r_1()
                .border_color(edge)
                .child(field)
                .child(column)
        } else {
            div()
                .id("settings-column")
                .flex_none()
                .flex()
                .flex_col()
                .gap(sp(8.))
                .px(sp(12.))
                .pt(sp(10.))
                .pb(sp(8.))
                .border_b_1()
                .border_color(edge)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(sp(8.))
                        .child(div().flex_1().min_w_0().child(field))
                        .child(close(cx)),
                )
                .child(column)
        }
    });
    // The glass's outline is a pixel inside the card; the content keeps
    // clear of it.
    let content = apart(|| {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .p(px(1.))
            .flex()
            .map(|content| {
                if two {
                    content.flex_row()
                } else {
                    content.flex_col()
                }
            })
            .child(beside)
            .child(pane)
            .focus_trap("settings-trap", &trap)
    });
    let shell_entity = cx.entity().downgrade();
    Some(apart(|| {
        Card::new("settings", look.tr("settings-title"))
            .width(wide)
            .height(tall)
            .outside(move |_, window, cx| {
                shell_entity
                    .update(cx, |shell, cx| shell.close_settings(window, cx))
                    .ok();
            })
            .render(content, look, window)
    }))
}
