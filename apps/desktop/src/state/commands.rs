use snob_core::Pk;

use super::flow::{Place, Screen};
use super::settings::fold;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    SignInBrowser,
    SignInPaste,
    Go(Place),
    Settings,
    AddAccount,
    SwitchTo(Pk),
    SignOut,
    OpenLogs,
    CopyReport,
    Profile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    SignIn,
    GoTo,
    Account,
    Diagnostics,
}

impl Command {
    pub fn group(self) -> Group {
        match self {
            Command::SignInBrowser | Command::SignInPaste => Group::SignIn,
            Command::Go(_) | Command::Settings => Group::GoTo,
            Command::AddAccount | Command::SwitchTo(_) | Command::Profile | Command::SignOut => {
                Group::Account
            }
            Command::OpenLogs | Command::CopyReport => Group::Diagnostics,
        }
    }
}

pub fn offered(screen: &Screen, others: &[Pk], sections: &[Place]) -> Vec<Command> {
    if matches!(screen, Screen::Start { .. }) {
        let mut commands = vec![
            Command::SignInBrowser,
            Command::SignInPaste,
            Command::Settings,
        ];
        commands.extend(others.iter().copied().map(Command::SwitchTo));
        commands.extend([Command::OpenLogs, Command::CopyReport]);
        return commands;
    }
    if matches!(screen, Screen::Failed { .. }) {
        return vec![Command::Settings, Command::OpenLogs, Command::CopyReport];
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
    commands.push(Command::Settings);
    commands.push(Command::AddAccount);
    commands.extend(others.iter().copied().map(Command::SwitchTo));
    commands.extend([
        Command::Profile,
        Command::SignOut,
        Command::OpenLogs,
        Command::CopyReport,
    ]);
    commands
}

pub fn matches(label: &str, typed: &str) -> bool {
    let label = label.to_lowercase();
    typed
        .split_whitespace()
        .all(|word| label.contains(&word.to_lowercase()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    Prefix,
    WordStart,
    Inside,
    Scattered,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Fit {
    by_note: bool,
    worst: Option<Reach>,
    sum: u16,
    gaps: u16,
}

impl Fit {
    pub fn worst(self) -> Option<Reach> {
        self.worst
    }

    pub fn by_note(self) -> bool {
        self.by_note
    }
}

fn word_starts(text: &[char]) -> Vec<bool> {
    text.iter()
        .enumerate()
        .map(|(at, c)| c.is_alphanumeric() && (at == 0 || !text[at - 1].is_alphanumeric()))
        .collect()
}

fn holds_at(text: &[char], at: usize, word: &[char]) -> bool {
    text.get(at..at + word.len()) == Some(word)
}

fn reach(text: &[char], starts: &[bool], word: &[char], scattered: bool) -> Option<(Reach, u16)> {
    if holds_at(text, 0, word) {
        return Some((Reach::Prefix, 0));
    }
    let places = 0..text.len();
    if places
        .clone()
        .any(|at| starts[at] && holds_at(text, at, word))
    {
        return Some((Reach::WordStart, 0));
    }
    if !scattered {
        return None;
    }
    if places.clone().any(|at| holds_at(text, at, word)) {
        return Some((Reach::Inside, 0));
    }
    if word.len() < 2 {
        return None;
    }
    places
        .filter(|&at| starts[at] && text[at] == word[0])
        .filter_map(|at| {
            let mut end = at;
            for letter in &word[1..] {
                end += 1 + text[end + 1..].iter().position(|c| c == letter)?;
            }
            Some(end - at + 1 - word.len())
        })
        .min()
        .map(|gaps| (Reach::Scattered, u16::try_from(gaps).unwrap_or(u16::MAX)))
}

fn answers(text: &str, typed: &[Vec<char>], loose: bool) -> Option<Fit> {
    let text: Vec<char> = fold(text).chars().collect();
    let starts = word_starts(&text);
    let mut fit = Fit::default();
    for word in typed {
        let (found, gaps) = reach(&text, &starts, word, loose)?;
        fit.worst = fit.worst.max(Some(found));
        fit.sum = fit.sum.saturating_add(found as u16);
        fit.gaps = fit.gaps.saturating_add(gaps);
    }
    Some(fit)
}

pub fn fit(name: &str, note: &str, typed: &str) -> Option<Fit> {
    let typed: Vec<Vec<char>> = fold(typed)
        .split_whitespace()
        .map(|word| word.chars().collect())
        .collect();
    answers(name, &typed, true).or_else(|| {
        answers(note, &typed, false).map(|fit| Fit {
            by_note: true,
            ..fit
        })
    })
}

pub fn rank<T>(listed: Vec<T>, typed: &str, texts: impl Fn(&T) -> (&str, &str)) -> Vec<T> {
    let mut found: Vec<(Fit, T)> = listed
        .into_iter()
        .filter_map(|item| {
            let (name, note) = texts(&item);
            fit(name, note, typed).map(|fit| (fit, item))
        })
        .collect();
    found.sort_by_key(|(fit, _)| *fit);
    found.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
            [
                Command::SignInBrowser,
                Command::SignInPaste,
                Command::Settings,
                Command::SwitchTo(other),
                Command::OpenLogs,
                Command::CopyReport,
            ]
        );
        assert_eq!(
            offered(&Screen::Home, &[other], SHIPPED),
            [
                Command::Go(Place::Reels),
                Command::Go(Place::Automations),
                Command::Settings,
                Command::AddAccount,
                Command::SwitchTo(other),
                Command::Profile,
                Command::SignOut,
                Command::OpenLogs,
                Command::CopyReport,
            ]
        );
        assert_eq!(
            offered(&Screen::Reels, &[], SHIPPED)[..3],
            [
                Command::Go(Place::Home),
                Command::Go(Place::Automations),
                Command::Settings
            ]
        );
        for on_the_way in [Screen::Splash, Screen::Browser, Screen::Paste] {
            assert!(offered(&on_the_way, &[other], &Place::ALL).is_empty());
        }
    }

    #[test]
    fn search_is_offered_only_among_the_sections_offered() {
        for screen in [Screen::Home, Screen::Reels, Screen::Automations] {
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

    fn reached(name: &str, typed: &str) -> Option<Reach> {
        fit(name, "", typed).and_then(Fit::worst)
    }

    fn ranked<'a>(names: &[&'a str], typed: &str) -> Vec<&'a str> {
        rank(names.to_vec(), typed, |name| (name, ""))
    }

    #[test]
    fn a_prefix_beats_a_word_start_beats_inside_beats_scattered() {
        assert_eq!(reached("Reels", "re"), Some(Reach::Prefix));
        assert_eq!(
            reached("Copy the diagnostic report", "re"),
            Some(Reach::WordStart)
        );
        assert_eq!(reached("Your profile", "fil"), Some(Reach::Inside));
        assert_eq!(
            reached("Copy diagnostic report", "cdr"),
            Some(Reach::Scattered)
        );
        assert_eq!(
            ranked(
                &[
                    "Your profile",
                    "Copy the diagnostic report",
                    "Settings",
                    "Reels",
                    "Free"
                ],
                "re"
            ),
            ["Reels", "Copy the diagnostic report", "Free"]
        );
    }

    #[test]
    fn scattered_letters_start_on_a_word_and_need_two() {
        assert_eq!(
            reached("Copy diagnostic report", "cdr"),
            Some(Reach::Scattered)
        );
        assert_eq!(
            reached("Copy diagnostic report", "opy"),
            Some(Reach::Inside)
        );
        assert_eq!(reached("Copy diagnostic report", "xz"), None);
        assert_eq!(
            reached("Copy diagnostic report", "pdr"),
            None,
            "p starts no word"
        );
        assert_eq!(reached("Settings", "q"), None);
        assert_eq!(
            ranked(&["Add a long account", "Add account"], "aac"),
            ["Add account", "Add a long account"]
        );
    }

    #[test]
    fn every_word_typed_must_be_found_and_the_worst_ranks() {
        assert!(fit("Copy the diagnostic report", "", "rep cop").is_some());
        assert!(fit("Copy the diagnostic report", "", "copy logs").is_none());
        assert_eq!(
            ranked(&["Sign out of it", "Sign out"], "sign ou"),
            ["Sign out of it", "Sign out"],
            "the same reach keeps the order"
        );
        assert_eq!(
            ranked(
                &["Open the logs xfolder", "Open the logs folder"],
                "open fold"
            ),
            ["Open the logs folder", "Open the logs xfolder"]
        );
    }

    #[test]
    fn accents_and_case_are_folded() {
        assert!(fit("Cerrar sesión", "", "SESION").is_some()); // i18n-allow
        assert!(fit("Cerrar sesion", "", "sesión").is_some()); // i18n-allow
    }

    #[test]
    fn a_note_is_found_by_its_word_starts_and_after_every_name() {
        let listed = [
            ("Open the logs folder", "In the system's file manager"),
            ("Profile", "Your own page"),
            ("Filed away", ""),
        ];
        let by_name = rank(listed.to_vec(), "file", |(name, note)| (name, note));
        assert_eq!(
            by_name.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            ["Filed away", "Profile", "Open the logs folder"]
        );
        assert!(
            fit(
                "Open the logs folder",
                "In the system's file manager",
                "file"
            )
            .unwrap()
            .by_note()
        );
        assert!(
            fit("Profile", "Your own page", "wn").is_none(),
            "not inside a word"
        );
        assert!(
            fit("Profile", "Your own page", "ypg").is_none(),
            "nor scattered"
        );
    }

    #[test]
    fn ties_and_nothing_typed_keep_the_order_offered() {
        let names = ["Reels", "Automations", "Settings"];
        assert_eq!(ranked(&names, ""), names);
        assert_eq!(ranked(&names, "  "), names);
        assert_eq!(
            ranked(&["Sign out", "Settings"], "s"),
            ["Sign out", "Settings"]
        );
    }

    #[test]
    fn groups_are_listed_together_in_their_order() {
        let other = Pk::new(9001);
        for sections in [SHIPPED, &Place::ALL[..]] {
            for screen in [Screen::Home, Screen::Reels, Screen::Automations] {
                let groups: Vec<Group> = offered(&screen, &[other], sections)
                    .into_iter()
                    .map(Command::group)
                    .collect();
                assert!(groups.is_sorted(), "{screen:?}: {groups:?}");
            }
        }
        let start: Vec<Group> = offered(
            &Screen::Start {
                expired: None,
                back: false,
            },
            &[other],
            SHIPPED,
        )
        .into_iter()
        .map(Command::group)
        .collect();
        assert!(start.is_sorted(), "{start:?}");
        assert_eq!(
            start.first(),
            Some(&Group::SignIn),
            "signing in comes first"
        );
    }
}
