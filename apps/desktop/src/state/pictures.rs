use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const LET_GO_AFTER: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub struct Drawn {
    screen: u64,
    last: HashMap<PathBuf, u64>,
}

impl Drawn {
    pub fn saw(&mut self, path: &Path) {
        match self.last.get_mut(path) {
            Some(last) => *last = self.screen,
            None => {
                self.last.insert(path.to_path_buf(), self.screen);
            }
        }
    }

    pub fn turn(&mut self) {
        self.screen += 1;
    }

    pub fn shown(&self) -> Vec<PathBuf> {
        self.last
            .iter()
            .filter(|(_, last)| **last == self.screen)
            .map(|(path, _)| path.clone())
            .collect()
    }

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
        drawn.turn();
        drawn.saw(first);
        assert!(drawn.gone().is_empty(), "the second was the screen before");
        drawn.turn();
        assert_eq!(drawn.gone(), [second.to_path_buf()]);
        drawn.turn();
        assert_eq!(drawn.gone(), [first.to_path_buf()]);
    }

    #[test]
    fn the_pictures_shown_are_the_ones_this_screen_drew() {
        let (before, now) = (Path::new("before"), Path::new("now"));
        let mut drawn = Drawn::default();
        drawn.saw(before);
        drawn.turn();
        drawn.saw(now);
        assert_eq!(drawn.shown(), [now.to_path_buf()]);
    }

    #[test]
    fn a_screen_come_back_to_keeps_only_what_it_draws_again() {
        let (shown, below) = (Path::new("shown"), Path::new("below"));
        let mut drawn = Drawn::default();
        drawn.saw(shown);
        drawn.saw(below);
        drawn.turn();
        drawn.turn();
        drawn.turn();
        drawn.saw(shown);
        assert_eq!(drawn.gone(), [below.to_path_buf()]);
    }
}
