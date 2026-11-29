//! What the program running the engine hands it: who is told how a walk goes,
//! who is asked before somebody else's lists are read, and where a notice
//! goes. The command line hands its bars, its prompt and standard error; an
//! app hands its own views.

use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use snob_core::Epoch;
use snob_core::model::{ListKind, StopReason};
use snob_ig::pace::CancelToken;
use snob_ig::pager::{Event, Limited};

/// What a wait the engine announces is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// The request budget is rationing.
    Budget,
    /// The link of a relayed login has not been opened yet.
    LinkToOpen,
    /// The person is logging in, in the browser.
    LogIn,
}

/// Where a list came from once the engine has answered for it, and how the
/// walk that made it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Served<'a> {
    pub list: ListKind,
    /// Its provenance, as `Provenance::as_str` spells it.
    pub from: &'a str,
    pub taken_at: Epoch,
    /// When the cooldown it was served in lifts.
    pub cooldown_until: Option<Epoch>,
    pub reason: StopReason,
    /// The follows and unfollows through snob applied to it.
    pub own_changes: usize,
    /// Instagram said it shows only part of the list.
    pub limited: Option<Limited>,
}

/// Told how the walks of a run go, as they go.
pub trait Progress: Send + Sync {
    /// A walk's event, as the pager reports it.
    fn event(&self, event: &Event);
    /// A warning for the person, said without disturbing what is drawn.
    fn warn(&self, text: &str);
    /// Nothing happens for `duration`, for `wait`.
    fn waiting(&self, wait: Wait, duration: Duration);
    /// The account whose lists the walks about to start read, as a person
    /// names it ("@someone").
    fn begin(&self, subject: &str);
    /// The list the walk about to start reads: a front that draws the walk
    /// names it here, of the account [`Progress::begin`] said.
    fn walking(&self, list: ListKind);
    /// Where a list came from once the engine has answered for it.
    fn served(&self, served: &Served<'_>);
    /// The run is done reading from Instagram.
    fn finish(&self);
    /// Runs `f` with nothing drawn over what it writes.
    fn paused(&self, f: &mut dyn FnMut());
}

impl dyn Progress + '_ {
    /// [`Progress::paused`], for a closure that returns something.
    pub fn while_paused<T>(&self, f: impl FnOnce() -> T) -> T {
        let mut f = Some(f);
        let mut out = None;
        self.paused(&mut || {
            if let Some(f) = f.take() {
                out = Some(f());
            }
        });
        match out {
            Some(out) => out,
            // A `paused` that never ran its closure: run it here.
            None => f.map(|f| f()).expect("the closure is run once"),
        }
    }
}

/// Asked before somebody else's lists are read.
pub trait Ask: Send + Sync {
    /// Whether somebody is there to answer a question.
    fn can_ask(&self) -> bool;
    /// A yes-or-no question whose answer, unless one is given, is no. It may
    /// block for as long as the person thinks.
    fn confirm(&self, question: &str) -> anyhow::Result<bool>;
}

/// What a run reports to and asks through, and what stops it.
#[derive(Clone)]
pub struct Front {
    pub progress: Arc<dyn Progress>,
    pub ask: Arc<dyn Ask>,
    /// Where notices for the person go during this run.
    pub notices: Arc<dyn Notices>,
    /// What stops this run and no other. `None` is a child of the engine's
    /// stop (the host's root, given to the engine's open), so stopping it
    /// leaves the root and the next run alive; or, under the Ctrl+C
    /// handler's root (the command line, one run a process), that root
    /// itself (`interrupt::run_stop_under`).
    pub cancel: Option<CancelToken>,
}

impl Front {
    /// Nothing drawn, notices on standard error, and nobody to ask.
    pub fn quiet() -> Self {
        Self {
            progress: Arc::new(Unwatched),
            ask: Arc::new(NobodyToAsk),
            notices: stderr_notices(),
            cancel: None,
        }
    }
}

/// A [`Progress`] nobody watches: warnings go out as notices ([`warn`]),
/// nothing else is said.
pub struct Unwatched;

impl Progress for Unwatched {
    fn event(&self, _: &Event) {}
    fn warn(&self, text: &str) {
        warn(text);
    }
    fn waiting(&self, _: Wait, _: Duration) {}
    fn begin(&self, _: &str) {}
    fn walking(&self, _: ListKind) {}
    fn served(&self, _: &Served<'_>) {}
    fn finish(&self) {}
    fn paused(&self, f: &mut dyn FnMut()) {
        f();
    }
}

/// An [`Ask`] with nobody there.
pub struct NobodyToAsk;

impl Ask for NobodyToAsk {
    fn can_ask(&self) -> bool {
        false
    }
    fn confirm(&self, _: &str) -> anyhow::Result<bool> {
        Ok(false)
    }
}

/// Where the engine's notices go: lines for the person, outside a walk.
pub trait Notices: Send + Sync {
    fn info(&self, line: &str);
    fn warn(&self, line: &str);
}

/// Notices written to standard error, the default when no sink is supplied.
pub struct StderrNotices;

impl Notices for StderrNotices {
    fn info(&self, line: &str) {
        eprintln!("{line}");
    }

    fn warn(&self, line: &str) {
        eprintln!("warning: {line}");
    }
}

/// A [`Notices`] sink writing to standard error.
pub fn stderr_notices() -> Arc<dyn Notices> {
    Arc::new(StderrNotices)
}

tokio::task_local! {
    static TASK_NOTICES: Arc<dyn Notices>;
}

/// Process-wide fallback sink for OS and detached paths (`system::exe`,
/// `browser::owner`) and synchronous CLI startup outside an async task scope.
static FALLBACK_NOTICES: RwLock<Option<Arc<dyn Notices>>> = RwLock::new(None);

/// Sets the fallback notice sink used when no task-local scope is active.
pub fn tell_notices_to(notices: Arc<dyn Notices>) {
    let mut guard = FALLBACK_NOTICES
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    *guard = Some(notices);
}

/// Runs `future` with `notices` scoped as the active sink for this task.
pub async fn with_notices<F: std::future::Future>(
    notices: Arc<dyn Notices>,
    future: F,
) -> F::Output {
    TASK_NOTICES.scope(notices, future).await
}

/// Runs `f` synchronously with `notices` scoped as the active sink.
pub fn with_notices_sync<R>(notices: Arc<dyn Notices>, f: impl FnOnce() -> R) -> R {
    TASK_NOTICES.sync_scope(notices, f)
}

/// The active [`Notices`] sink: the task-local scope if one is active, else the
/// fallback sink installed by [`tell_notices_to`], else [`stderr_notices`].
pub fn current_notices() -> Arc<dyn Notices> {
    if let Ok(scoped) = TASK_NOTICES.try_with(Arc::clone) {
        return scoped;
    }
    FALLBACK_NOTICES
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_else(stderr_notices)
}

/// A line for the person; routed to the active [`Notices`] sink, or standard
/// error until [`tell_notices_to`] or [`with_notices`] says otherwise.
pub fn info(line: &str) {
    current_notices().info(line);
}

/// A warning for the person; routed to the active [`Notices`] sink, or standard
/// error after `warning:` until [`tell_notices_to`] or [`with_notices`] says
/// otherwise.
pub fn warn(line: &str) {
    current_notices().warn(line);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct RecordingNotices(Mutex<Vec<String>>);

    impl Notices for RecordingNotices {
        fn info(&self, line: &str) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(format!("info:{line}"));
        }

        fn warn(&self, line: &str) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(format!("warn:{line}"));
        }
    }

    #[tokio::test]
    async fn concurrent_tasks_keep_their_own_notice_sinks_without_colliding() {
        let first = Arc::new(RecordingNotices::default());
        let second = Arc::new(RecordingNotices::default());

        let (a, b) = (Arc::clone(&first), Arc::clone(&second));
        let task_a = tokio::spawn(with_notices(a, async {
            info("from-a");
            tokio::task::yield_now().await;
            warn("warn-a");
        }));
        let task_b = tokio::spawn(with_notices(b, async {
            info("from-b");
            tokio::task::yield_now().await;
            warn("warn-b");
        }));

        task_a.await.unwrap();
        task_b.await.unwrap();

        assert_eq!(
            *first.0.lock().unwrap_or_else(PoisonError::into_inner),
            ["info:from-a", "warn:warn-a"]
        );
        assert_eq!(
            *second.0.lock().unwrap_or_else(PoisonError::into_inner),
            ["info:from-b", "warn:warn-b"]
        );
    }
}
