//! A reel's play report: what the desktop app's Reels viewer tells
//! Instagram when it starts playing a reel, as instagram.com's player does
//! (`POST snob_ig::web::UNIFIED_CVC`, one per play start).
//!
//! **A play start is the feed's to say** (`Feed::presented`): the first frame
//! a reel shows once it was made current, by entering it or by returning to
//! it. A loop, a resume after a pause, a restart after the player let go or
//! the column changed, and a mute or an unmute send nothing (B.2.1 and B.2.2
//! of the reels spec, still to record: the defaults until then). A reel
//! moved past before its first frame is named by the next page and reported
//! by nothing.
//!
//! **Made only from a reel the viewer made current**: a [`PlayStarted`] has
//! no public constructor and holds a [`ShownReel`], which only
//! `Feed::make_current` makes, from a reel a clips answer served. Each gets
//! an id of its own from the system's random source. Sent at once, paid as
//! the person's pace (`IgClient::report`): a cooldown or a cancel stops it,
//! a push-back stops the feed.

use snob_ig::client::IgClient;
use snob_ig::error::IgError;
use snob_ig::graphql::Report;
use snob_ig::web::{PlayId, PlayStart};

use super::shown::ShownReel;

/// A play start of a reel the viewer made current, owed its report.
/// Neither `Clone` nor built outside the feed: sending takes it, so a play
/// start is reported once.
#[derive(Debug)]
pub struct PlayStarted {
    reel: ShownReel,
    start: PlayStart,
    play: PlayId,
    from: String,
}

impl PlayStarted {
    /// Made by `Feed::presented` alone. `None` when the system gives no
    /// random bytes for its id: nothing is sent rather than an id made up.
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

    /// The reel whose play started.
    pub fn reel(&self) -> &ShownReel {
        &self.reel
    }

    /// How it started.
    pub fn start(&self) -> PlayStart {
        self.start
    }

    /// The address it is reported from: the reel's own, `/reels/<code>/`.
    pub fn from(&self) -> &str {
        &self.from
    }

    /// Sends its report from the reels tab of `client`'s browser.
    pub async fn send(self, client: &IgClient) -> Result<(), IgError> {
        played(client, self).await
    }
}

/// Reports `play` from the reels tab of `client`'s browser: the one way a
/// report leaves the engine.
pub async fn played(client: &IgClient, play: PlayStarted) -> Result<(), IgError> {
    client
        .report(
            Report::Play,
            play.reel.served(),
            play.start,
            play.play,
            &play.from,
        )
        .await
}
