use snob_ig::error::IgError;
use snob_ig::web::{PlayId, PlayStart, ServedStory};

use crate::engine::{Engine, HostKind, WhenHeld, Who};
use crate::foundations::exit::Failure;
use crate::foundations::host::Front;
use crate::local::app_settings;
use crate::session::app::Acting;

const TEST_BUILD: bool = cfg!(any(test, feature = "testing"));

pub struct Pass {
    engine: Engine,
}

impl Pass {
    pub fn of(engine: &Engine) -> Option<Self> {
        let app = engine.host() == HostKind::DesktopApp
            && (TEST_BUILD || app_settings::this_app().is_some());
        app.then(|| Self {
            engine: engine.clone(),
        })
    }

    pub fn story_shown(&self, story: &ServedStory) -> Option<StoryShown> {
        self.off().then(|| StoryShown {
            story: story.clone(),
            engine: self.engine.clone(),
        })
    }

    pub fn story_played(&self, story: &ServedStory, muted: bool) -> Option<StoryPlayed> {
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
            start: PlayStart {
                muted,
                start_ms: 0,
                played_ms: 0,
            },
            play: PlayId::of(bytes),
            engine: self.engine.clone(),
        })
    }

    fn off(&self) -> bool {
        !incognito(&self.engine)
    }
}

fn incognito(engine: &Engine) -> bool {
    app_settings::read(engine.paths()).incognito()
}

fn opened(engine: &Engine, who: &Who) -> Result<Acting, Failure> {
    engine.account(who)?.begin(Front::quiet(), WhenHeld::Refuse)
}

fn sent(result: Result<(), IgError>) -> Result<bool, Failure> {
    result
        .map(|()| true)
        .map_err(|e| Failure::from(anyhow::Error::from(e)))
}

pub struct StoryShown {
    story: ServedStory,
    engine: Engine,
}

impl StoryShown {
    pub fn story(&self) -> &ServedStory {
        &self.story
    }

    pub async fn send(self, who: &Who) -> Result<bool, Failure> {
        if incognito(&self.engine) {
            return Ok(false);
        }
        let app = opened(&self.engine, who)?;
        self.send_from(&app).await
    }

    pub(crate) async fn send_from(self, app: &Acting) -> Result<bool, Failure> {
        if incognito(&self.engine) {
            return Ok(false);
        }
        sent(app.client().story_seen(&self.story).await)
    }
}

pub struct StoryPlayed {
    story: ServedStory,
    start: PlayStart,
    play: PlayId,
    engine: Engine,
}

impl StoryPlayed {
    pub async fn send(self, who: &Who) -> Result<bool, Failure> {
        if incognito(&self.engine) {
            return Ok(false);
        }
        let app = opened(&self.engine, who)?;
        self.send_from(&app).await
    }

    pub(crate) async fn send_from(self, app: &Acting) -> Result<bool, Failure> {
        if incognito(&self.engine) {
            return Ok(false);
        }
        sent(
            app.client()
                .story_report(&self.story, self.start, self.play)
                .await,
        )
    }
}

#[cfg(test)]
mod tests;
