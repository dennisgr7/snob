use gpui_kit::{App, KeyBinding, actions};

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
        GoBack
    ]
);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", Dismiss, Some("Snob")),
        KeyBinding::new(keys::SETTINGS.binding, OpenSettings, Some("Snob")),
        KeyBinding::new(keys::PALETTE.binding, OpenPalette, Some("Snob")),
        KeyBinding::new(keys::BACK.binding, GoBack, Some("Snob")),
        KeyBinding::new("up", PaletteUp, Some("SnobPalette")),
        KeyBinding::new("down", PaletteDown, Some("SnobPalette")),
        KeyBinding::new("up", MenuUp, Some("SnobMenu")),
        KeyBinding::new("down", MenuDown, Some("SnobMenu")),
        KeyBinding::new("up", SuggestUp, Some("SnobSuggest")),
        KeyBinding::new("down", SuggestDown, Some("SnobSuggest")),
    ]);
}
