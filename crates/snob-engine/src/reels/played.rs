use snob_ig::error::IgError;
use snob_ig::graphql::Report;
use snob_ig::web::{PlayId, PlayStart};

use super::shown::ShownReel;
use crate::session::app::Acting;

#[derive(Debug)]
pub struct PlayStarted {
    reel: ShownReel,
    start: PlayStart,
    play: PlayId,
    from: String,
}

impl PlayStarted {
    pub(super) fn new(reel: &ShownReel, start: PlayStart, from: String) -> Option<Self> {
        let mut bytes = [0; 8];
        if let Err(error) = crate::platform::system::random::fill_random(&mut bytes) {
            tracing::warn!(%error, "no id for a play start: its report is not sent");
            return None;
        }
        Some(Self {
            reel: reel.clone(),
            start,
            play: PlayId::of(bytes),
            from,
        })
    }

    pub fn reel(&self) -> &ShownReel {
        &self.reel
    }

    pub fn start(&self) -> PlayStart {
        self.start
    }

    pub fn from(&self) -> &str {
        &self.from
    }

    pub async fn send(self, app: &Acting) -> Result<(), IgError> {
        played(app, self).await
    }
}

pub async fn played(app: &Acting, play: PlayStarted) -> Result<(), IgError> {
    app.client()
        .report(
            Report::Play,
            play.reel.served(),
            play.start,
            play.play,
            &play.from,
        )
        .await
}
