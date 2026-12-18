//! Which pictures drawn from files stay decoded: those of the screen shown
//! and of the one before it, and no other. A picture decoded is many times
//! its file in memory and as much again on the graphics card (a post's small
//! picture of 1080 by 1350 is 5.8 MB in each), and GPUI keeps every one it
//! decoded for as long as the app runs: three profiles looked at took the
//! app from 345 MB to 1.55 GB, and the card from 160 MB to 915 MB
//! (2026-12-18). **The file stays in the account's cache**, so a screen come
//! back to draws its pictures from there, and nothing is asked of Instagram
//! for it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long after a screen is shown the pictures of the screens before the
/// last are let go of: past the frames in which the one entered draws what
/// it shows, so one come back to keeps what it draws again.
pub const LET_GO_AFTER: Duration = Duration::from_secs(1);

/// Each picture drawn from a file, by the last screen it was drawn on:
/// screens are counted as they are shown, a screen come back to as a new one.
#[derive(Debug, Default)]
pub struct Drawn {
    screen: u64,
    last: HashMap<PathBuf, u64>,
}

impl Drawn {
    /// `path` is drawn on the screen shown.
    pub fn saw(&mut self, path: &Path) {
        match self.last.get_mut(path) {
            Some(last) => *last = self.screen,
            None => {
                self.last.insert(path.to_path_buf(), self.screen);
            }
        }
    }

    /// Another screen is shown.
    pub fn turn(&mut self) {
        self.screen += 1;
    }

    /// The pictures drawn on neither the screen shown nor the one before it,
    /// which are let go of and no longer counted.
    pub fn gone(&mut self) -> Vec<PathBuf> {
        let before = self.screen.saturating_sub(1);
        let mut gone = Vec::new();
        self.last.retain(|path, last| {
            let kept = *last >= before;
            if !kept {
                gone.push(path.clone());
            }
            kept
        });
        gone
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_screen_shown_and_the_one_before_keep_their_pictures() {
        let (home, first, second) = (Path::new("home"), Path::new("first"), Path::new("second"));
        let mut drawn = Drawn::default();
        drawn.saw(home);
        drawn.turn();
        drawn.saw(first);
        assert!(
            drawn.gone().is_empty(),
            "the screen just left keeps its own"
        );
        drawn.turn();
        drawn.saw(second);
        assert_eq!(drawn.gone(), [home.to_path_buf()]);
        // Back on the first profile, which draws its pictures again.
        drawn.turn();
        drawn.saw(first);
        assert!(drawn.gone().is_empty(), "the second was the screen before");
        drawn.turn();
        assert_eq!(drawn.gone(), [second.to_path_buf()]);
        drawn.turn();
        assert_eq!(drawn.gone(), [first.to_path_buf()]);
    }

    #[test]
    fn a_screen_come_back_to_keeps_only_what_it_draws_again() {
        let (shown, below) = (Path::new("shown"), Path::new("below"));
        let mut drawn = Drawn::default();
        drawn.saw(shown);
        drawn.saw(below);
        drawn.turn();
        drawn.turn();
        // Back before anything was let go of: only what shows is drawn.
        drawn.turn();
        drawn.saw(shown);
        assert_eq!(drawn.gone(), [below.to_path_buf()]);
    }
}
