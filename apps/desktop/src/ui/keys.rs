//! The keys that do something anywhere in the window, each as GPUI binds
//! it, as its caps are drawn (`parts::kbd`) and as a screen reader is told
//! it: **one table, so a shortcut shown is always the one bound**. The caps
//! are written here, not read from the keymap, so a picture of them is the
//! same on every machine.

use crate::state::commands::Command;

/// A shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    /// As GPUI binds it: "ctrl-,".
    pub binding: &'static str,
    /// Each cap, in order: "Ctrl", ",".
    pub caps: &'static [&'static str],
    /// As `aria-keyshortcuts` says it, in the names of `KeyboardEvent.key`.
    pub aria: &'static str,
}

const MAC: bool = cfg!(target_os = "macos");

/// The settings: the system's own keys for them.
pub const SETTINGS: Keys = if MAC {
    Keys {
        binding: "cmd-,",
        caps: &["\u{2318}", ","],
        aria: "Meta+,",
    }
} else {
    Keys {
        binding: "ctrl-,",
        caps: &["Ctrl", ","],
        aria: "Control+,",
    }
};

/// The command palette.
pub const PALETTE: Keys = if MAC {
    Keys {
        binding: "cmd-k",
        caps: &["\u{2318}", "K"],
        aria: "Meta+K",
    }
} else {
    Keys {
        binding: "ctrl-k",
        caps: &["Ctrl", "K"],
        aria: "Control+K",
    }
};

/// One step back: the system's own keys for it.
pub const BACK: Keys = if MAC {
    Keys {
        binding: "cmd-[",
        caps: &["\u{2318}", "["],
        aria: "Meta+[",
    }
} else {
    Keys {
        binding: "alt-left",
        caps: &["Alt", "\u{2190}"],
        aria: "Alt+ArrowLeft",
    }
};

/// Keys a legend shows and nothing binds for the whole window: those of a
/// list, the same on every system.
pub const UP_DOWN: &[&str] = &["\u{2191}", "\u{2193}"];
pub const ENTER: &[&str] = &["\u{21b5}"];
pub const ESCAPE: &[&str] = &["Esc"];

/// Every shortcut bound for the whole window.
pub const ALL: [Keys; 3] = [SETTINGS, PALETTE, BACK];

/// The keys that do `command` without the palette, where there are some.
pub fn of(command: Command) -> Option<Keys> {
    match command {
        Command::Settings => Some(SETTINGS),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::flow::Place;

    #[test]
    fn every_shortcut_is_a_cap_and_a_name_for_each_key_it_binds() {
        for keys in ALL {
            let bound = keys.binding.split('-').count();
            assert_eq!(bound, keys.caps.len(), "{keys:?}");
            assert_eq!(keys.aria.split('+').count(), bound, "{keys:?}");
            for cap in keys.caps {
                assert!(
                    !cap.is_empty() && cap.chars().count() <= 5,
                    "{keys:?}: {cap}"
                );
            }
        }
    }

    #[test]
    fn only_the_settings_have_keys_of_their_own_in_the_palette() {
        assert_eq!(of(Command::Settings), Some(SETTINGS));
        for command in [
            Command::SignInBrowser,
            Command::SignInPaste,
            Command::Go(Place::Home),
            Command::AddAccount,
            Command::SwitchTo(42.into()),
            Command::SignOut,
            Command::OpenLogs,
            Command::CopyReport,
            Command::Profile,
        ] {
            assert_eq!(of(command), None, "{command:?}");
        }
    }
}
