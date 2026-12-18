//! What the command line hands the engine (`host`): its bars, its prompt on
//! the terminal, its notices on standard error, and its terminal put back
//! before a forced exit; and the engine this run opened, with who its calls
//! are made as and by.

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

/// Keeps the engine this run opened: one command a process, so the first one
/// set stays.
pub fn set_engine(engine: Engine) {
    if ENGINE.set(engine).is_err() {
        tracing::debug!("an engine was already set for this run; the first one stays");
    }
}

/// The engine this run opened.
///
/// # Panics
///
/// When none was opened: `snob` with no command and the hidden workers (the
/// owner, the updater, `snob mcp`) open none, and call no use case.
pub fn engine() -> &'static Engine {
    ENGINE
        .get()
        .expect("the engine is opened before any command runs")
}

/// Records who this run's calls act as (`--account`, else `SNOB_ACCOUNT`,
/// else the active account) and who is on the other side: an agent for a
/// command run on a yes given through `snob mcp` (`--confirmed-via`).
pub fn set_caller(who: Who, by: By) {
    *CALLER.write().unwrap_or_else(PoisonError::into_inner) = Some((who, by));
}

/// The account this run's calls act as: the active one until told.
pub fn who() -> Who {
    CALLER
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map_or(Who::Active, |(who, _)| who.clone())
}

/// Who is on the other side of this run: a person until told.
pub fn by() -> By {
    CALLER
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map_or(By::Person, |(_, by)| *by)
}

/// Records the `--max-wait` and `--spend-alone` flags for this CLI process.
pub fn set_open_config(config: OpenConfig) {
    *OPEN_CONFIG.write().unwrap_or_else(PoisonError::into_inner) = Some(config);
}

/// The `--max-wait` and `--spend-alone` flags recorded for this CLI process.
pub fn open_config() -> OpenConfig {
    OPEN_CONFIG
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_default()
}

/// Records the account this CLI run acts as.
pub fn act_as(viewer: Viewer) {
    set_acting_as(Some(viewer));
}

/// Records the account this CLI run acts as, or that it acts as none.
pub fn set_acting_as(viewer: Option<Viewer>) {
    *ACTING_AS.write().unwrap_or_else(PoisonError::into_inner) = viewer;
}

/// The account this CLI run acts as, once one has been resolved.
pub fn acting_as() -> Option<Viewer> {
    ACTING_AS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// The CLI's notice sink, writing to standard error.
pub fn notices() -> Arc<dyn host::Notices> {
    Arc::new(Lines)
}

/// A run's front: the bars (`with_progress` says whether they draw), and a
/// question on the terminal with the bars out of its way.
pub fn front(with_progress: bool) -> Front {
    let progress: Arc<dyn host::Progress> = Arc::new(Progress::new(with_progress));
    Front {
        ask: Arc::new(Terminal {
            progress: Arc::clone(&progress),
        }),
        progress,
        notices: notices(),
        // One run a process: Ctrl+C stops it.
        cancel: None,
    }
}

/// Hands the engine this process's terminal's restoring. Its notices reach
/// the engine as it opens (`EngineConfig::notices`); until then the engine
/// says them as these do, on standard error.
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

/// The question on the terminal, read from standard input.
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

/// Notices on standard error.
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
