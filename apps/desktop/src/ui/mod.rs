use gpui_kit::{App, KeyBinding, Menu, MenuItem, actions};

use look::Look;

pub mod arrive;
pub mod assets;
pub mod automations;
pub mod automations_editor;
pub mod automations_menu;
pub mod detached;
pub mod frame;
pub mod frames;
pub mod glow;
pub mod input;
pub mod keys;
pub mod lively;
pub mod look;
pub mod menu;
pub mod notices;
pub mod now;
pub mod offer;
pub mod overlays;
pub mod palette;
pub mod parts;
pub mod pictures;
pub mod rail;
pub mod screens;
pub mod scroll;
pub mod shell;
pub mod start_offer;
pub mod toast;
pub mod turns;
pub mod window;

actions!(
    snob,
    [
        Dismiss,
        OpenSettings,
        OpenPalette,
        PaletteUp,
        PaletteDown,
        MenuUp,
        MenuDown,
        SuggestUp,
        SuggestDown,
        GoBack,
        GoFirst,
        GoSecond,
        GoThird,
        GoFourth,
        CloseWindow,
        Quit
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Dismiss, Some("Snob")),
        KeyBinding::new(keys::SETTINGS.binding, OpenSettings, Some("Snob")),
        KeyBinding::new(keys::PALETTE.binding, OpenPalette, Some("Snob")),
        KeyBinding::new(keys::BACK.binding, GoBack, Some("Snob")),
        KeyBinding::new(keys::SECTIONS[0].binding, GoFirst, Some("Snob")),
        KeyBinding::new(keys::SECTIONS[1].binding, GoSecond, Some("Snob")),
        KeyBinding::new(keys::SECTIONS[2].binding, GoThird, Some("Snob")),
        KeyBinding::new(keys::SECTIONS[3].binding, GoFourth, Some("Snob")),
        KeyBinding::new("up", PaletteUp, Some("SnobPalette")),
        KeyBinding::new("down", PaletteDown, Some("SnobPalette")),
        KeyBinding::new("up", MenuUp, Some("SnobMenu")),
        KeyBinding::new("down", MenuDown, Some("SnobMenu")),
        KeyBinding::new("up", SuggestUp, Some("SnobSuggest")),
        KeyBinding::new("down", SuggestDown, Some("SnobSuggest")),
    ]);
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-w", CloseWindow, None),
            KeyBinding::new("cmd-q", Quit, None),
        ]);
    }
    cx.on_action(|_: &Quit, cx| cx.quit());
}

pub fn set_menus(look: &Look, cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    cx.set_menus([
        Menu::new(look.tr("window-title")).items([
            MenuItem::action(look.tr("menu-settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(look.tr("tray-quit"), Quit),
        ]),
        Menu::new(look.tr("menu-window"))
            .items([MenuItem::action(look.tr("menu-close-window"), CloseWindow)]),
    ]);
}
