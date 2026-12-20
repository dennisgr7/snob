use std::future::Future;

use tokio::sync::{oneshot, watch};

pub struct Runtime {
    runtime: tokio::runtime::Runtime,
}

impl Runtime {
    pub fn start() -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("snob-engine")
            .enable_all()
            .build()?;
        Ok(Self { runtime })
    }

    pub fn run<T, Fut>(&self, work: impl FnOnce() -> Fut + Send + 'static) -> oneshot::Receiver<T>
    where
        T: Send + 'static,
        Fut: Future<Output = T>,
    {
        let (answer, answered) = oneshot::channel();
        let handle = self.runtime.handle().clone();
        self.runtime.spawn_blocking(move || {
            let _ = answer.send(handle.block_on(work()));
        });
        answered
    }

    pub fn block_on<T>(&self, work: impl Future<Output = T>) -> T {
        self.runtime.block_on(work)
    }

    pub fn handle(&self) -> &tokio::runtime::Handle {
        self.runtime.handle()
    }
}

pub struct Latest<T>(watch::Sender<T>);

impl<T> Latest<T> {
    pub fn new(first: T) -> (Self, watch::Receiver<T>) {
        let (said, heard) = watch::channel(first);
        (Self(said), heard)
    }

    pub fn say(&self, value: T) {
        let _ = self.0.send(value);
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    #[test]
    fn work_runs_off_the_calling_thread_and_its_answer_comes_back() {
        let runtime = Runtime::start().unwrap();
        let here = std::thread::current().id();
        let answered = runtime.run(move || async move {
            let local = Rc::new(41);
            tokio::task::yield_now().await;
            (*local + 1, std::thread::current().id() != here)
        });
        assert_eq!(answered.blocking_recv().unwrap(), (42, true));
    }

    #[test]
    fn a_reader_that_falls_behind_sees_only_the_latest() {
        let (progress, mut watched) = Latest::new(0u8);
        for percent in 1..=100 {
            progress.say(percent);
        }
        assert!(watched.has_changed().unwrap());
        assert_eq!(*watched.borrow_and_update(), 100);
        assert!(!watched.has_changed().unwrap());
    }
}
