use crate::state::commands::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub binding: &'static str,
    pub caps: &'static [&'static str],
    pub aria: &'static str,
}

const MAC: bool = cfg!(target_os = "macos");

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

pub const UP_DOWN: &[&str] = &["\u{2191}", "\u{2193}"];
pub const ENTER: &[&str] = &["\u{21b5}"];
pub const ESCAPE: &[&str] = &["Esc"];

pub const ALL: [Keys; 3] = [SETTINGS, PALETTE, BACK];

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
