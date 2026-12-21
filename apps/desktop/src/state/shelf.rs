use snob_core::automation::{Automation, Stage};

use super::commands::matches;
use super::settings::fold;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shelf {
    held: bool,
}

pub fn has_a_trigger(automation: &Automation) -> bool {
    automation
        .nodes
        .iter()
        .any(|node| node.step.stage() == Stage::Trigger)
}

impl Shelf {
    pub fn new(has_a_trigger: bool) -> Self {
        Self {
            held: !has_a_trigger,
        }
    }

    pub fn held(&self) -> bool {
        self.held
    }

    pub fn follow(&mut self, has_a_trigger: bool) -> bool {
        let held = !has_a_trigger;
        let moved = held != self.held;
        self.held = held;
        moved
    }
}

pub fn found(name: &str, note: &str, typed: &str) -> bool {
    matches(&fold(&format!("{name} {note}")), &fold(typed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::automation::Step;

    #[test]
    fn an_automation_with_no_trigger_offers_only_the_triggers_until_one_comes() {
        let mut shelf = Shelf::new(false);
        assert!(shelf.held());
        assert!(!shelf.follow(false), "nothing came");
        assert!(shelf.follow(true), "a trigger came");
        assert!(!shelf.held());
        assert!(!shelf.follow(true), "nothing more to do");
        assert!(shelf.follow(false), "the last trigger went");
        assert!(shelf.held());
    }

    #[test]
    fn a_disabled_trigger_is_still_a_trigger() {
        let mut automation = Automation::new("a1", "One");
        assert!(!has_a_trigger(&automation));
        let manual = automation.insert(Step::Manual {}, (0, 0));
        automation.set_enabled(manual, false);
        assert!(has_a_trigger(&automation));
    }

    #[test]
    fn a_search_finds_a_step_by_its_name_or_its_note_without_accents() {
        let (name, note) = ("Manual", "Only when you run it, from the r\u{e9}sum\u{e9}");
        assert!(found(name, note, ""));
        assert!(found(name, note, "manual"));
        assert!(found(name, note, "RUN resume"));
        assert!(found(name, note, "resume manual"));
        assert!(!found(name, note, "webhook"));
    }
}
