//! The app with its window closed: what closing it does, and the timer
//! that runs the automations' schedules, which lives as long as the app
//! and not as long as a window.
//!
//! **Closing the window leaves the app running next to the clock** while
//! its icon is there to be found (`system::tray`) and the person did not
//! turn that off; otherwise closing is leaving, as before, but on macOS,
//! where an app stays in the Dock.

use std::time::{Duration, SystemTime};

/// How often what is due is run: as often as the system timers `snob watch
/// unit` writes ask.
pub const SCHEDULES_ASKED_EVERY: Duration = Duration::from_secs(15 * 60);

/// How often the clock is looked at. **A timer of 15 minutes is not
/// enough**: its clock stops while the computer sleeps, so a wake would
/// wait out what was left of it; the time of day does not stop, and a
/// minute's look at it notices a wake within a minute (Modern Standby on
/// Windows and App Nap on macOS hold the app's timers while asleep alike).
pub const LOOKED_EVERY: Duration = Duration::from_secs(60);

/// How long after the start the first ask waits: past the rush of a
/// sign-in, so a start with the system catches up on what came due while
/// the computer was off or asleep without slowing it.
pub const FIRST_ASK_AFTER: Duration = Duration::from_secs(60);

/// When what is due was last asked for, by the time of day.
#[derive(Debug, Default)]
pub struct Asks {
    last: Option<SystemTime>,
}

impl Asks {
    /// Whether to ask now: never yet, a quarter of an hour of the time of
    /// day gone by since (a sleep in between included, so a wake asks at
    /// once), or a clock set back. Several runs missed in a sleep are one
    /// ask: the run itself catches up each schedule once.
    pub fn due(&mut self, now: SystemTime) -> bool {
        let due = match self.last {
            None => true,
            Some(last) => match now.duration_since(last) {
                Ok(gone) => gone >= SCHEDULES_ASKED_EVERY,
                Err(_) => true,
            },
        };
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// What closing the last window does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// The app leaves.
    Quit,
    /// It stays, next to the clock.
    InTray,
    /// It stays in the Dock, as a macOS app does.
    InDock,
}

/// What closing the last window does, from whether the icon is up and seen
/// (`seen`), whether the person keeps the app running (`keeps`), and
/// whether this is macOS.
pub fn when_closed(seen: bool, keeps: bool, macos: bool) -> Closed {
    match (seen && keeps, macos) {
        (true, _) => Closed::InTray,
        (false, true) => Closed::InDock,
        (false, false) => Closed::Quit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_stays_next_to_the_clock_only_where_it_can_be_found_again() {
        assert_eq!(when_closed(true, true, false), Closed::InTray);
        assert_eq!(when_closed(true, true, true), Closed::InTray);
        assert_eq!(
            when_closed(false, true, false),
            Closed::Quit,
            "no icon seen"
        );
        assert_eq!(when_closed(true, false, false), Closed::Quit, "turned off");
        assert_eq!(when_closed(false, false, true), Closed::InDock);
    }

    #[test]
    fn the_schedules_are_asked_every_quarter_of_an_hour_and_at_once_after_a_sleep() {
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_790_000_000);
        let at = |secs: u64| start + Duration::from_secs(secs);
        let mut asks = Asks::default();
        assert!(asks.due(start), "the first look asks");
        assert!(!asks.due(at(60)));
        assert!(!asks.due(at(14 * 60)));
        assert!(asks.due(at(15 * 60)));
        // Asleep for two hours between two looks: one ask on waking.
        assert!(asks.due(at(15 * 60 + 2 * 60 * 60)));
        assert!(!asks.due(at(16 * 60 + 2 * 60 * 60)));
        // A clock set back asks again rather than wait for it.
        assert!(asks.due(at(60)));
        assert!(LOOKED_EVERY < SCHEDULES_ASKED_EVERY);
    }
}
