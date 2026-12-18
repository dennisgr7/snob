//! What a window taken away leaves of what played: a video that played when
//! its window was minimized, or closed with the app beside the clock, plays
//! again from where it stopped when the window is back, and one the person
//! had paused stays paused.
//!
//! **Only a window that was hidden brings its video back.** One that merely
//! lost the keys pauses and stays paused, as before: the person is looking at
//! it when they come back to it, and a video starting under their eyes is not
//! what they left.

/// What the window's going away did to what played.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Away {
    /// The window going away is what paused it.
    left_playing: bool,
    /// The window was hidden since.
    hidden: bool,
}

impl Away {
    /// The window lost the keys or was hidden, and that paused what played.
    pub fn paused_it(&mut self) {
        self.left_playing = true;
    }

    /// The window was hidden.
    pub fn hidden(&mut self) {
        self.hidden = true;
    }

    /// The window is shown and looked at again: whether what it paused
    /// plays again. Asked once a return.
    pub fn back(&mut self) -> bool {
        let again = self.left_playing && self.hidden;
        *self = Self::default();
        again
    }

    /// The person paused or played it themselves, or something else is
    /// shown: nothing is owed to what the window did.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_a_hidden_window_paused_plays_again() {
        let mut away = Away::default();
        away.paused_it();
        assert!(!away.back(), "it only lost the keys");

        away.paused_it();
        away.hidden();
        assert!(away.back());
        assert!(!away.back(), "once a return");

        away.hidden();
        assert!(!away.back(), "it was paused before the window went");

        away.paused_it();
        away.hidden();
        away.forget();
        assert!(!away.back(), "the person took it over");
    }
}
