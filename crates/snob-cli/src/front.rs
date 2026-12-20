use std::sync::{Arc, OnceLock, PoisonError, RwLock};
use std::time::Duration;

use snob_core::model::ListKind;
use snob_engine::Engine;
use snob_engine::api::{By, Who};
use snob_engine::foundations::host::{self, Front, Wait};
use snob_engine::foundations::pager::Event;
use snob_engine::session::app::{OpenConfig, Viewer};

use crate::progress::Progress;

static OPEN_CONFIG: RwLock<Option<OpenConfig>> = RwLock::new(None);
static ACTING_AS: RwLock<Option<Viewer>> = RwLock::new(None);
static ENGINE: OnceLock<Engine> = OnceLock::new();
static CALLER: RwLock<Option<(Who, By)>> = RwLock::new(None);

pub fn set_engine(engine: Engine) {
    if ENGINE.set(engine).is_err() {
        tracing::debug!("an engine was already set for this run; the first one stays");
    }
}

pub fn engine() -> &'static Engine {
    ENGINE
        .get()
        .expect("the engine is opened before any command runs")
}

pub fn set_caller(who: Who, by: By) {
    *CALLER.write().unwrap_or_else(PoisonError::into_inner) = Some((who, by));
}

pub fn who() -> Who {
    CALLER
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map_or(Who::Active, |(who, _)| who.clone())
}

pub fn by() -> By {
    CALLER
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map_or(By::Person, |(_, by)| *by)
}

pub fn set_open_config(config: OpenConfig) {
    *OPEN_CONFIG.write().unwrap_or_else(PoisonError::into_inner) = Some(config);
}

pub fn open_config() -> OpenConfig {
    OPEN_CONFIG
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_default()
}

pub fn act_as(viewer: Viewer) {
    set_acting_as(Some(viewer));
}

pub fn set_acting_as(viewer: Option<Viewer>) {
    *ACTING_AS.write().unwrap_or_else(PoisonError::into_inner) = viewer;
}

pub fn acting_as() -> Option<Viewer> {
    ACTING_AS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

pub fn notices() -> Arc<dyn host::Notices> {
    Arc::new(Lines)
}

pub fn front(with_progress: bool) -> Front {
    let progress: Arc<dyn host::Progress> = Arc::new(Progress::new(with_progress));
    Front {
        ask: Arc::new(Terminal {
            progress: Arc::clone(&progress),
        }),
        progress,
        notices: notices(),
        cancel: None,
    }
}

pub fn install() {
    snob_engine::platform::system::interrupt::before_a_forced_exit(crate::ui::restore_terminal);
}

impl host::Progress for Progress {
    fn event(&self, event: &Event) {
        Progress::event(self, event);
    }
    fn warn(&self, text: &str) {
        Progress::warn(self, text);
    }
    fn waiting(&self, wait: Wait, duration: Duration) {
        let reason = match wait {
            Wait::Budget => "the request budget is rationing",
            Wait::LinkToOpen => "waiting for the link to be opened",
            Wait::LogIn => "waiting for you to log in",
        };
        Progress::waiting(self, reason, duration);
    }
    fn begin(&self, subject: &str) {
        Progress::about(self, subject);
    }
    fn walking(&self, list: ListKind) {
        Progress::walking(self, list);
    }
    fn served(&self, served: &host::Served<'_>) {
        Progress::served(self, served);
    }
    fn finish(&self) {
        Progress::finish(self);
    }
    fn paused(&self, f: &mut dyn FnMut()) {
        self.while_paused(f);
    }
}

struct Terminal {
    progress: Arc<dyn host::Progress>,
}

impl host::Ask for Terminal {
    fn can_ask(&self) -> bool {
        crate::ui::can_be_asked()
    }
    fn confirm(&self, question: &str) -> anyhow::Result<bool> {
        self.progress
            .while_paused(|| crate::ui::confirm(question, false))
    }
}

struct Lines;

impl host::Notices for Lines {
    fn info(&self, line: &str) {
        crate::ui::info(line);
    }
    fn warn(&self, line: &str) {
        crate::ui::warn(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_front_stores_config_and_viewer_without_touching_engine_globals() {
        let _front = front(false);
        set_open_config(OpenConfig {
            max_wait: Some(Duration::from_secs(45)),
            spend_alone: true,
        });
        assert_eq!(
            open_config(),
            OpenConfig {
                max_wait: Some(Duration::from_secs(45)),
                spend_alone: true,
            }
        );

        let viewer = Viewer {
            pk: snob_core::Pk::new(7),
            username: Some("alice".into()),
        };
        act_as(viewer.clone());
        assert_eq!(acting_as().as_ref().map(|v| v.pk), Some(viewer.pk));
        set_acting_as(None);
        assert!(acting_as().is_none());
        set_open_config(OpenConfig::default());
    }
}
