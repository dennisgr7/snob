//! What asks the end of a session to wait, counted, and the wait itself:
//! for the listeners that are told the session ends on a thread of the
//! system's and answer when they return (`windows.rs`, `linux.rs`).

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use snob_engine::platform::system::sync::lock;

/// How long the end of a session waits for what holds it: inside the five
/// seconds Windows waits for an answer and systemd-logind's default
/// `InhibitDelayMaxSec`.
pub(super) const PATIENCE: Duration = Duration::from_millis(4_500);

/// How long the end of a session waits for a hold to be taken at all: the
/// app takes it on the window's thread once it hears the end, which a frame
/// being drawn can keep busy for a few hundred milliseconds.
pub(super) const ACQUIRE_GRACE: Duration = Duration::from_millis(500);

/// How many things ask the end of the session to wait now.
#[derive(Default)]
pub(super) struct Holds {
    held: Mutex<usize>,
    released: Condvar,
}

impl Holds {
    pub(super) fn take(&self) {
        *lock(&self.held) += 1;
        self.released.notify_all();
    }

    pub(super) fn release(&self) {
        {
            let mut held = lock(&self.held);
            *held = held.saturating_sub(1);
        }
        self.released.notify_all();
    }

    #[cfg(any(windows, test))]
    pub(super) fn none(&self) -> bool {
        *lock(&self.held) == 0
    }

    /// Waits for a hold to be taken, `ACQUIRE_GRACE` at most, and then for
    /// every hold to be released, until `PATIENCE` from now.
    pub(super) fn wait(&self) {
        self.wait_within(ACQUIRE_GRACE, PATIENCE);
    }

    fn wait_within(&self, grace: Duration, patience: Duration) {
        let started = Instant::now();
        let held = lock(&self.held);
        let (held, _) = self
            .released
            .wait_timeout_while(held, grace, |held| *held == 0)
            .unwrap_or_else(PoisonError::into_inner);
        let left = patience.saturating_sub(started.elapsed());
        let _ = self
            .released
            .wait_timeout_while(held, left, |held| *held > 0);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_hold_taken_within_the_grace_is_waited_for_until_released() {
        let holds = Arc::new(Holds::default());
        let ending = {
            let holds = Arc::clone(&holds);
            std::thread::spawn(move || {
                let started = Instant::now();
                holds.wait_within(Duration::from_secs(2), Duration::from_secs(10));
                started.elapsed()
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        holds.take();
        std::thread::sleep(Duration::from_millis(150));
        assert!(!ending.is_finished(), "held while something is saved");
        holds.release();
        let waited = ending.join().unwrap();
        assert!(
            waited < Duration::from_secs(2),
            "only until released: {waited:?}"
        );
    }

    #[test]
    fn with_no_hold_taken_only_the_grace_is_waited() {
        let holds = Holds::default();
        let started = Instant::now();
        holds.wait_within(Duration::from_millis(50), Duration::from_secs(10));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(holds.none());
    }

    #[test]
    fn a_hold_never_released_is_waited_for_until_the_patience_runs_out() {
        let holds = Holds::default();
        holds.take();
        let started = Instant::now();
        holds.wait_within(Duration::from_millis(50), Duration::from_millis(200));
        let waited = started.elapsed();
        assert!(waited >= Duration::from_millis(200), "{waited:?}");
        assert!(waited < Duration::from_secs(5), "{waited:?}");
    }
}
