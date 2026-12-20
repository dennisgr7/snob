use snob_engine::platform::system::sync;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::tools::Spends;

const CALLS: usize = 4;

const SPENDING: usize = 1;

const WRITES: usize = 1;

const RATE: u32 = 60;

const WINDOW: Duration = Duration::from_secs(60);

pub struct Limits {
    calls: Arc<Semaphore>,
    spending: Arc<Semaphore>,
    writes: Arc<Semaphore>,
    rate: Mutex<Window>,
}

pub struct Permits {
    _call: OwnedSemaphorePermit,
    _spending: Option<OwnedSemaphorePermit>,
    _write: Option<OwnedSemaphorePermit>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Calls,
    Spending,
    Writes,
    Rate,
}

impl Busy {
    pub fn why(self) -> String {
        match self {
            Self::Calls => format!(
                "{CALLS} calls are already running, so nothing was run; wait for one to \
                 finish, then call again"
            ),
            Self::Spending => "another call that may reach Instagram is running, and only one \
                               runs at a time, so nothing was run; wait for it to finish, then \
                               call again"
                .to_string(),
            Self::Writes => "another write (a follow, an unfollow or a like) is running, so \
                             nothing was run; wait for it to finish, then call again"
                .to_string(),
            Self::Rate => format!(
                "more than {RATE} calls in a minute, so nothing was run; wait a minute, then \
                 call again"
            ),
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            calls: Arc::new(Semaphore::new(CALLS)),
            spending: Arc::new(Semaphore::new(SPENDING)),
            writes: Arc::new(Semaphore::new(WRITES)),
            rate: Mutex::new(Window::default()),
        }
    }
}

impl Limits {
    pub fn take(&self, spends: Spends) -> Result<Permits, Busy> {
        let taken = self.take_at(spends, Instant::now());
        if let Err(busy) = taken {
            crate::telemetry::limited(crate::telemetry::limit(busy));
        }
        taken
    }

    fn take_at(&self, spends: Spends, now: Instant) -> Result<Permits, Busy> {
        let call = Arc::clone(&self.calls)
            .try_acquire_owned()
            .map_err(|_| Busy::Calls)?;
        let spending = match spends {
            Spends::Nothing => None,
            Spends::Reads | Spends::Writes => Some(
                Arc::clone(&self.spending)
                    .try_acquire_owned()
                    .map_err(|_| Busy::Spending)?,
            ),
        };
        let write = match spends {
            Spends::Writes => Some(
                Arc::clone(&self.writes)
                    .try_acquire_owned()
                    .map_err(|_| Busy::Writes)?,
            ),
            Spends::Nothing | Spends::Reads => None,
        };
        let admitted = sync::lock(&self.rate).admit(now);
        if !admitted {
            return Err(Busy::Rate);
        }
        Ok(Permits {
            _call: call,
            _spending: spending,
            _write: write,
        })
    }
}

#[derive(Default)]
struct Window {
    started: Option<Instant>,
    taken: u32,
}

impl Window {
    fn admit(&mut self, now: Instant) -> bool {
        let current = self
            .started
            .is_some_and(|started| now.saturating_duration_since(started) < WINDOW);
        if !current {
            self.started = Some(now);
            self.taken = 0;
        }
        if self.taken >= RATE {
            return false;
        }
        self.taken += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_refuse_past_their_count_and_free_on_drop() {
        let limits = Limits::default();
        let now = Instant::now();

        let walk = limits.take_at(Spends::Reads, now).unwrap();
        assert_eq!(
            limits.take_at(Spends::Reads, now).err(),
            Some(Busy::Spending)
        );
        assert_eq!(
            limits.take_at(Spends::Writes, now).err(),
            Some(Busy::Spending)
        );
        let stored = limits.take_at(Spends::Nothing, now).unwrap();
        drop(walk);

        let write = limits.take_at(Spends::Writes, now).unwrap();
        assert_eq!(
            limits.take_at(Spends::Writes, now).err(),
            Some(Busy::Spending)
        );
        assert_eq!(
            limits.take_at(Spends::Reads, now).err(),
            Some(Busy::Spending)
        );

        let more: Vec<Permits> = (0..CALLS - 2)
            .map(|_| limits.take_at(Spends::Nothing, now).unwrap())
            .collect();
        assert_eq!(
            limits.take_at(Spends::Nothing, now).err(),
            Some(Busy::Calls)
        );
        drop(more);
        drop(stored);
        drop(write);

        let all: Vec<Permits> = (0..CALLS)
            .map(|i| {
                let spends = if i == 0 {
                    Spends::Writes
                } else {
                    Spends::Nothing
                };
                limits.take_at(spends, now).unwrap()
            })
            .collect();
        assert_eq!(all.len(), CALLS);
    }

    #[test]
    fn the_rate_counts_calls_a_minute_at_a_time_and_not_the_busy_ones() {
        let limits = Limits::default();
        let start = Instant::now();
        let walk = limits.take_at(Spends::Reads, start).unwrap();
        for _ in 0..RATE * 2 {
            assert_eq!(
                limits.take_at(Spends::Reads, start).err(),
                Some(Busy::Spending)
            );
        }
        drop(walk);

        for _ in 1..RATE {
            assert!(limits.take_at(Spends::Nothing, start).is_ok());
        }
        assert_eq!(
            limits.take_at(Spends::Nothing, start).err(),
            Some(Busy::Rate)
        );
        assert_eq!(
            limits
                .take_at(Spends::Nothing, start + WINDOW - Duration::from_millis(1))
                .err(),
            Some(Busy::Rate)
        );
        assert!(limits.take_at(Spends::Nothing, start + WINDOW).is_ok());
    }

    #[test]
    fn every_refusal_says_nothing_was_run_and_to_call_again() {
        for busy in [Busy::Calls, Busy::Spending, Busy::Writes, Busy::Rate] {
            let why = busy.why();
            assert!(why.contains("nothing was run"), "{why}");
            assert!(why.contains("call again"), "{why}");
        }
    }
}
