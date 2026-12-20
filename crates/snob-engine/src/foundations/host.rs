use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use snob_core::Epoch;
use snob_core::model::{ListKind, StopReason};
use snob_ig::pace::CancelToken;
use snob_ig::pager::{Event, Limited};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Budget,
    LinkToOpen,
    LogIn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Served<'a> {
    pub list: ListKind,
    pub from: &'a str,
    pub taken_at: Epoch,
    pub cooldown_until: Option<Epoch>,
    pub reason: StopReason,
    pub own_changes: usize,
    pub limited: Option<Limited>,
}

pub trait Progress: Send + Sync {
    fn event(&self, event: &Event);
    fn warn(&self, text: &str);
    fn waiting(&self, wait: Wait, duration: Duration);
    fn begin(&self, subject: &str);
    fn walking(&self, list: ListKind);
    fn served(&self, served: &Served<'_>);
    fn finish(&self);
    fn paused(&self, f: &mut dyn FnMut());
}

impl dyn Progress + '_ {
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
            None => f.map(|f| f()).expect("the closure is run once"),
        }
    }
}

pub trait Ask: Send + Sync {
    fn can_ask(&self) -> bool;
    fn confirm(&self, question: &str) -> anyhow::Result<bool>;
}

#[derive(Clone)]
pub struct Front {
    pub progress: Arc<dyn Progress>,
    pub ask: Arc<dyn Ask>,
    pub notices: Arc<dyn Notices>,
    pub cancel: Option<CancelToken>,
}

impl Front {
    pub fn quiet() -> Self {
        Self {
            progress: Arc::new(Unwatched),
            ask: Arc::new(NobodyToAsk),
            notices: stderr_notices(),
            cancel: None,
        }
    }
}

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

pub struct NobodyToAsk;

impl Ask for NobodyToAsk {
    fn can_ask(&self) -> bool {
        false
    }
    fn confirm(&self, _: &str) -> anyhow::Result<bool> {
        Ok(false)
    }
}

pub trait Notices: Send + Sync {
    fn info(&self, line: &str);
    fn warn(&self, line: &str);
}

pub struct StderrNotices;

impl Notices for StderrNotices {
    fn info(&self, line: &str) {
        eprintln!("{line}");
    }

    fn warn(&self, line: &str) {
        eprintln!("warning: {line}");
    }
}

pub fn stderr_notices() -> Arc<dyn Notices> {
    Arc::new(StderrNotices)
}

tokio::task_local! {
    static TASK_NOTICES: Arc<dyn Notices>;
}

static FALLBACK_NOTICES: RwLock<Option<Arc<dyn Notices>>> = RwLock::new(None);

pub fn tell_notices_to(notices: Arc<dyn Notices>) {
    let mut guard = FALLBACK_NOTICES
        .write()
        .unwrap_or_else(PoisonError::into_inner);
    *guard = Some(notices);
}

pub async fn with_notices<F: std::future::Future>(
    notices: Arc<dyn Notices>,
    future: F,
) -> F::Output {
    TASK_NOTICES.scope(notices, future).await
}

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

pub fn info(line: &str) {
    current_notices().info(line);
}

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
