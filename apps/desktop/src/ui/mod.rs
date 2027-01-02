use gpui_kit::component::input as typed;
use gpui_kit::{App, KeyBinding, Menu, MenuItem, OsAction, Window, actions};

use crate::system::tray::Words;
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
        GoForward,
        Find,
        Reload,
        GoFirst,
        GoSecond,
        GoThird,
        GoFourth,
        CloseWindow,
        Minimize,
        Zoom,
        Hide,
        HideOthers,
        ShowAll,
        Quit
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Dismiss, Some("Snob")),
        KeyBinding::new(keys::SETTINGS.binding, OpenSettings, Some("Snob")),
        KeyBinding::new(keys::PALETTE.binding, OpenPalette, Some("Snob")),
        KeyBinding::new(keys::BACK.binding, GoBack, Some("Snob")),
        KeyBinding::new(keys::FORWARD.binding, GoForward, Some("Snob")),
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
            KeyBinding::new("cmd-m", Minimize, None),
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("alt-cmd-h", HideOthers, None),
            KeyBinding::new(keys::SETTINGS.binding, OpenSettings, None),
            KeyBinding::new("cmd-f", Find, Some("Snob")),
            KeyBinding::new("cmd-r", Reload, Some("Snob")),
        ]);
        cx.on_action(|_: &Minimize, cx| {
            in_the_active_window(cx, |window| window.minimize_window())
        });
        cx.on_action(|_: &Zoom, cx| in_the_active_window(cx, |window| window.zoom_window()));
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    }
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &CloseWindow, cx| in_the_active_window(cx, |window| window.remove_window()));
    cx.on_action(|_: &OpenSettings, cx| cx.defer(window::open_settings));
}

fn in_the_active_window(cx: &mut App, act: impl FnOnce(&mut Window) + 'static) {
    cx.defer(|cx| {
        if let Some(active) = cx.active_window() {
            active.update(cx, |_, window, _| act(window)).ok();
        }
    });
}

pub fn set_menus(look: &Look, cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    cx.set_menus(menus(look));
    #[cfg(target_os = "macos")]
    crate::system::name_the_window_menu(&look.tr("menu-window"));
}

pub fn tray_words(look: &Look) -> Words {
    Words {
        tooltip: look.tr("tray-tooltip"),
        open: look.tr("tray-open"),
        quit: look.tr("tray-quit"),
    }
}

pub fn follow_the_tray_words(say: impl Fn(&Words) + 'static, cx: &mut App) {
    let mut said = tray_words(Look::now(cx));
    cx.observe_global::<Look>(move |cx| {
        let words = tray_words(Look::now(cx));
        if words != said {
            say(&words);
            said = words;
        }
    })
    .detach();
}

pub fn menus(look: &Look) -> [Menu; 4] {
    [
        Menu::new(look.tr("window-title")).items([
            MenuItem::action(look.tr("menu-settings"), OpenSettings),
            MenuItem::separator(),
            MenuItem::action(look.tr("menu-hide"), Hide),
            MenuItem::action(look.tr("menu-hide-others"), HideOthers),
            MenuItem::action(look.tr("menu-show-all"), ShowAll),
            MenuItem::separator(),
            MenuItem::action(look.tr("tray-quit"), Quit),
        ]),
        Menu::new(look.tr("menu-edit")).items([
            MenuItem::os_action(look.tr("menu-undo"), typed::Undo, OsAction::Undo),
            MenuItem::os_action(look.tr("menu-redo"), typed::Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(look.tr("menu-cut"), typed::Cut, OsAction::Cut),
            MenuItem::os_action(look.tr("menu-copy"), typed::Copy, OsAction::Copy),
            MenuItem::os_action(look.tr("menu-paste"), typed::Paste, OsAction::Paste),
            MenuItem::os_action(
                look.tr("menu-select-all"),
                typed::SelectAll,
                OsAction::SelectAll,
            ),
            MenuItem::separator(),
            MenuItem::action(look.tr("menu-find"), Find),
        ]),
        Menu::new(look.tr("menu-view")).items([
            MenuItem::action(look.tr("menu-reload"), Reload),
            MenuItem::separator(),
            MenuItem::action(look.tr("back"), GoBack),
            MenuItem::action(look.tr("menu-forward"), GoForward),
        ]),
        Menu::new(look.tr("menu-window")).items([
            MenuItem::action(look.tr("menu-minimize"), Minimize),
            MenuItem::action(look.tr("menu-zoom"), Zoom),
            MenuItem::separator(),
            MenuItem::action(look.tr("menu-close-window"), CloseWindow),
        ]),
    ]
}
