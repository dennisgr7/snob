//! What the desktop app tells Instagram its person looked at, and nothing
//! else does (docs/instagram.md, "Hard lines"): with Incognito off, a story
//! of Home's tray seen, and its video's play report.
//!
//! **Four locks**, each enough on its own:
//!
//! 1. **Who opened the engine** ([`HostKind`]): only the app writes
//!    [`HostKind::DesktopApp`]. The command line, the MCP server, the
//!    automations and the monitor open it as [`HostKind::Other`].
//! 2. **A pass** ([`Pass::of`]): none unless the app opened the engine and,
//!    outside a test build, this process is the app. Neither `Clone` nor
//!    made anywhere else.
//! 3. **What was shown** ([`StoryShown`], [`StoryPlayed`]): made by a pass
//!    alone, of a story the home tray's gallery served
//!    (`snob_ig::web::ServedStory`), and only while Incognito is off as it
//!    is shown. **Sending reads the setting again** (`app.json`): turned on
//!    in between, nothing goes.
//! 4. **The home tab** (`browser::headless`): sends a seen or a report of a
//!    story it served alone, from the story's own address, rebuilt whole
//!    from what it served and stamped as it goes.
//!
//! **What this does not do**: the browsers' owner is shared by the fronts
//! and cannot tell who speaks its socket, so another program run by the
//! same person could ask it. The rule is about snob's own code, held by the
//! guards (`crates/snob-core/tests/{layers,no_seen,fronts}.rs`).

use snob_ig::error::IgError;
use snob_ig::web::{PlayId, PlayStart, ServedStory};

use crate::engine::{Engine, HostKind};
use crate::local::app_settings;
use crate::session::app::Acting;
use crate::store::paths::AppPaths;

/// Whether this is a test build, where the app's harness and tests run
/// under another program's name.
const TEST_BUILD: bool = cfg!(any(test, feature = "testing"));

/// The desktop app's leave to say what its person looked at. Made only by
/// [`Pass::of`]; neither `Clone` nor serialized.
#[derive(Debug)]
pub struct Pass {
    paths: AppPaths,
}

impl Pass {
    /// A pass for `engine`: none unless the desktop app opened it and,
    /// outside a test build, this process is the app.
    pub fn of(engine: &Engine) -> Option<Self> {
        let app = engine.host() == HostKind::DesktopApp
            && (TEST_BUILD || app_settings::this_app().is_some());
        app.then(|| Self {
            paths: engine.paths().clone(),
        })
    }

    /// `story` shown on screen now: none while Incognito is on, so turning
    /// it off never reaches a story shown before.
    pub fn story_shown(&self, story: &ServedStory) -> Option<StoryShown> {
        self.off().then(|| StoryShown {
            story: story.clone(),
            paths: self.paths.clone(),
        })
    }

    /// `story`, a video, started playing as `start` says: none while
    /// Incognito is on, or when the system gives no random bytes for its
    /// play's id.
    pub fn story_played(&self, story: &ServedStory, start: PlayStart) -> Option<StoryPlayed> {
        if !self.off() {
            return None;
        }
        let mut bytes = [0; 8];
        if let Err(error) = crate::platform::system::random::fill_random(&mut bytes) {
            tracing::warn!(%error, "no id for a story's play start: its report is not sent");
            return None;
        }
        Some(StoryPlayed {
            story: story.clone(),
            start,
            play: PlayId::of(bytes),
            paths: self.paths.clone(),
        })
    }

    fn off(&self) -> bool {
        !app_settings::read(&self.paths).incognito()
    }
}

/// A story the app showed with Incognito off, owed its seen. Sending takes
/// it: a showing is said once.
#[derive(Debug)]
pub struct StoryShown {
    story: ServedStory,
    paths: AppPaths,
}

impl StoryShown {
    pub fn story(&self) -> &ServedStory {
        &self.story
    }

    /// Says it was seen, from the home tab of `app`'s browser, unless
    /// Incognito was turned on since: whether anything was sent. Paid as
    /// the person's pace; a failed one is not kept to send later.
    pub async fn send(self, app: &Acting) -> Result<bool, IgError> {
        if app_settings::read(&self.paths).incognito() {
            return Ok(false);
        }
        app.client().story_seen(&self.story).await.map(|()| true)
    }
}

/// A story video the app started playing with Incognito off, owed its
/// report. Sending takes it.
#[derive(Debug)]
pub struct StoryPlayed {
    story: ServedStory,
    start: PlayStart,
    play: PlayId,
    paths: AppPaths,
}

impl StoryPlayed {
    /// Reports it, as [`StoryShown::send`] says it was seen.
    pub async fn send(self, app: &Acting) -> Result<bool, IgError> {
        if app_settings::read(&self.paths).incognito() {
            return Ok(false);
        }
        app.client()
            .story_report(&self.story, self.start, self.play)
            .await
            .map(|()| true)
    }
}

#[cfg(test)]
mod tests;
