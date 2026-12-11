//! The app's own settings, read and changed through the engine
//! (`api::app::Settings`), their one owner: the command line and an agent
//! change the same ones, and the app reads them again each time it needs
//! one, so it follows what was changed elsewhere.

use snob_core::doc::app::{AppSettings, Theme};
use snob_engine::api::app::settings::{Change, Request};
use snob_engine::api::{self, Call, Who};
use snob_engine::platform::log;

use super::EngineBackend;
use crate::backend::Answer;
use crate::runtime::Runtime;
use crate::state::prefs::{Appearance, ThemeChoice};

/// The settings as they stand, or nothing when they cannot be read.
async fn settings(
    engine: &snob_engine::Engine,
    request: Request,
    failed: &'static str,
) -> Option<AppSettings> {
    engine
        .run::<api::app::Settings>(Call::quiet(Who::Nobody), request)
        .await
        .map_err(|failure| log::failed(&failure.into_error().context(failed)))
        .ok()
}

impl EngineBackend {
    /// One of the settings, read through the engine: `otherwise` when they
    /// cannot be read.
    pub(super) fn app_setting<T: Send + 'static>(
        &self,
        pick: impl FnOnce(&AppSettings) -> T + Send + 'static,
        otherwise: T,
    ) -> Answer<T> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            settings(
                &engine,
                Request::Show,
                "the app's settings could not be read",
            )
            .await
            .map_or(otherwise, |told| pick(&told))
        })
    }

    /// Changes the settings `change` names: whether it was changed.
    pub(super) fn change_app(&self, change: Change) -> Answer<bool> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            settings(
                &engine,
                Request::Change(change),
                "the app's settings were not changed",
            )
            .await
            .is_some()
        })
    }
}

/// The theme and language chosen, read before the window opens so it is
/// drawn in them from its first frame.
pub fn chosen_at_start(runtime: &Runtime, engine: &snob_engine::Engine) -> Appearance {
    runtime
        .block_on(settings(
            engine,
            Request::Show,
            "the app's settings could not be read",
        ))
        .map(|told| appearance(&told))
        .unwrap_or_default()
}

/// The theme and language of `told`, as the window is drawn in them.
pub fn appearance(told: &AppSettings) -> Appearance {
    Appearance {
        theme: match told.theme {
            Theme::System => ThemeChoice::System,
            Theme::Light => ThemeChoice::Light,
            Theme::Dark => ThemeChoice::Dark,
        },
        language: told.language.clone(),
    }
}

/// `appearance` as a change of the settings.
pub fn change_of(appearance: Appearance) -> Change {
    Change {
        theme: Some(match appearance.theme {
            ThemeChoice::System => Theme::System,
            ThemeChoice::Light => Theme::Light,
            ThemeChoice::Dark => Theme::Dark,
        }),
        language: Some(appearance.language),
        ..Change::default()
    }
}
