#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Away {
    left_playing: bool,
    hidden: bool,
}

impl Away {
    pub fn paused_it(&mut self) {
        self.left_playing = true;
    }

    pub fn hidden(&mut self) {
        self.hidden = true;
    }

    pub fn back(&mut self) -> bool {
        let again = self.left_playing && self.hidden;
        *self = Self::default();
        again
    }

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
