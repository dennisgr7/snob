//! A reel the viewer made current: the one thing a page of the feed names as
//! shown, and a play report will be built from.
//!
//! **The type-level half of the guarantee is `snob-ig`'s**: a
//! `ServedReel` is minted only by the reader of a clips answer, so it names
//! an item a clips answer served. **This half is the engine's**: a
//! [`ShownReel`] has no public constructor and is made only by
//! `Feed::make_current`, when the viewer makes that reel current.

use snob_ig::model::clips::ServedReel;
use snob_ig::shortcode::MediaPk;

/// A reel made current in the viewer, by its token of having been served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownReel {
    served: ServedReel,
}

impl ShownReel {
    /// Called by `Feed::make_current` alone.
    pub(super) fn made_current(served: &ServedReel) -> Self {
        Self {
            served: served.clone(),
        }
    }

    pub fn pk(&self) -> MediaPk {
        self.served.pk()
    }

    /// The token a page's list of reels shown is built from.
    pub(super) fn served(&self) -> &ServedReel {
        &self.served
    }
}
