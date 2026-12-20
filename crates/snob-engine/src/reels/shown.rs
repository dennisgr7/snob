use snob_ig::model::clips::ServedReel;
use snob_ig::shortcode::MediaPk;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownReel {
    served: ServedReel,
}

impl ShownReel {
    pub(super) fn made_current(served: &ServedReel) -> Self {
        Self {
            served: served.clone(),
        }
    }

    pub fn pk(&self) -> MediaPk {
        self.served.pk()
    }

    pub(super) fn served(&self) -> &ServedReel {
        &self.served
    }
}
