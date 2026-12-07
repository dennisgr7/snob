//! What the command palette offers on each screen, and which of it is what
//! somebody typed. **Nothing here is done only from the palette**: every
//! command is something a button on a screen or in the account's menu does.

use snob_core::Pk;

use super::flow::{Place, Screen};

/// Something the palette does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    SignInBrowser,
    SignInPaste,
    /// To a section: what its button on the rail does.
    Go(Place),
    Settings,
    AddAccount,
    SwitchTo(Pk),
    SignOut,
    OpenLogs,
    CopyReport,
    /// The profile of the account in use: what its row in the account's
    /// menu does.
    Profile,
}

/// What can be done from `screen`, in the order it is listed; `others` are
/// the accounts signed in beside the one in use, and `sections` the sections
/// offered (`Flow::offered`). Nothing on the way to signing in: those
/// screens have one thing to do, and a way back.
pub fn offered(screen: &Screen, others: &[Pk], sections: &[Place]) -> Vec<Command> {
    if matches!(screen, Screen::Start { .. }) {
        return vec![Command::SignInBrowser, Command::SignInPaste];
    }
    if !screen.signed_in() {
        return Vec::new();
    }
    let mut commands: Vec<Command> = sections
        .iter()
        .copied()
        .filter(|place| place.screen() != *screen)
        .map(Command::Go)
        .collect();
    if *screen != Screen::Settings {
        commands.push(Command::Settings);
    }
    commands.push(Command::AddAccount);
    commands.extend(others.iter().copied().map(Command::SwitchTo));
    commands.extend([Command::SignOut, Command::OpenLogs, Command::CopyReport]);
    commands.push(Command::Profile);
    commands
}

/// Whether `label` is what `typed` asks for: every word typed is somewhere
/// in it, whatever the case. Nothing typed asks for everything.
pub fn matches(label: &str, typed: &str) -> bool {
    let label = label.to_lowercase();
    typed
        .split_whitespace()
        .all(|word| label.contains(&word.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sections offered while Search is off, as it ships.
    const SHIPPED: &[Place] = &[Place::Home, Place::Reels, Place::Automations];

    #[test]
    fn every_word_typed_is_looked_for_whatever_its_case_and_order() {
        assert!(matches("Copy diagnostic report", ""));
        assert!(matches("Copy diagnostic report", "  "));
        assert!(matches("Copy diagnostic report", "REPORT"));
        assert!(matches("Copy diagnostic report", "rep cop"));
        assert!(matches("Cerrar sesión", "SESIÓN")); // i18n-allow
        assert!(!matches("Copy diagnostic report", "copy logs"));
    }

    #[test]
    fn a_screen_offers_what_can_be_done_from_it_and_nothing_on_the_way_in() {
        let other = Pk::new(9001);
        assert_eq!(
            offered(
                &Screen::Start {
                    expired: None,
                    back: false
                },
                &[other],
                SHIPPED
            ),
            [Command::SignInBrowser, Command::SignInPaste]
        );
        assert_eq!(
            offered(&Screen::Home, &[other], SHIPPED),
            [
                Command::Go(Place::Reels),
                Command::Go(Place::Automations),
                Command::Settings,
                Command::AddAccount,
                Command::SwitchTo(other),
                Command::SignOut,
                Command::OpenLogs,
                Command::CopyReport,
                Command::Profile,
            ]
        );
        assert_eq!(
            offered(&Screen::Settings, &[], SHIPPED)[..3],
            [
                Command::Go(Place::Home),
                Command::Go(Place::Reels),
                Command::Go(Place::Automations)
            ]
        );
        assert!(!offered(&Screen::Settings, &[], SHIPPED).contains(&Command::Settings));
        for on_the_way in [Screen::Splash, Screen::Browser, Screen::Paste] {
            assert!(offered(&on_the_way, &[other], &Place::ALL).is_empty());
        }
    }

    #[test]
    fn search_is_offered_only_among_the_sections_offered() {
        for screen in [Screen::Home, Screen::Reels, Screen::Settings] {
            let go = Command::Go(Place::Search);
            assert!(!offered(&screen, &[], SHIPPED).contains(&go), "{screen:?}");
            assert!(
                offered(&screen, &[], &Place::ALL).contains(&go),
                "{screen:?}"
            );
        }
        assert_eq!(
            offered(&Screen::Home, &[], &Place::ALL)[..3],
            [
                Command::Go(Place::Search),
                Command::Go(Place::Reels),
                Command::Go(Place::Automations)
            ]
        );
        assert_eq!(
            offered(&Screen::Search, &[], &Place::ALL)[0],
            Command::Go(Place::Home)
        );
    }
}
