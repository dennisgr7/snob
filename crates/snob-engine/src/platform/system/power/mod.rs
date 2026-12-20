pub mod battery;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
pub mod qos;
#[cfg(windows)]
mod windows;

type Held = Box<dyn Send>;

type Take = fn(&'static str) -> Option<Held>;

pub struct KeepAwake {
    reason: &'static str,
    held: Option<Held>,
    take: Take,
    refused: bool,
}

impl KeepAwake {
    pub fn new(reason: &'static str, wanted: bool) -> Self {
        Self {
            reason,
            held: None,
            take: platform,
            refused: !wanted,
        }
    }

    pub fn hold(&mut self) {
        if self.held.is_some() || self.refused {
            return;
        }
        self.held = (self.take)(self.reason);
        self.refused = self.held.is_none();
    }

    pub fn let_go(&mut self) {
        self.held = None;
    }

    pub fn follow(&mut self, event: &snob_ig::pager::Event) {
        use snob_ig::pager::{Event, WaitKind};
        match event {
            Event::Waiting {
                kind: WaitKind::Day,
                ..
            } => self.let_go(),
            Event::Finished { .. } => self.let_go(),
            _ => self.hold(),
        }
    }
}

#[cfg(windows)]
fn platform(reason: &'static str) -> Option<Held> {
    windows::request(reason).map(|held| Box::new(held) as Held)
}

#[cfg(target_os = "macos")]
fn platform(reason: &'static str) -> Option<Held> {
    macos::request(reason).map(|held| Box::new(held) as Held)
}

#[cfg(target_os = "linux")]
fn platform(reason: &'static str) -> Option<Held> {
    linux::request(reason).map(|held| Box::new(held) as Held)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn platform(_: &'static str) -> Option<Held> {
    None
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use snob_core::model::StopReason;
    use snob_ig::pager::{Event, WaitKind};

    use super::*;

    struct Counted;

    static HELD: AtomicUsize = AtomicUsize::new(0);
    static ASKED: AtomicUsize = AtomicUsize::new(0);

    impl Drop for Counted {
        fn drop(&mut self) {
            HELD.fetch_sub(1, Ordering::SeqCst);
        }
    }

    fn counted(_: &'static str) -> Option<Held> {
        ASKED.fetch_add(1, Ordering::SeqCst);
        HELD.fetch_add(1, Ordering::SeqCst);
        Some(Box::new(Counted))
    }

    fn refusing(_: &'static str) -> Option<Held> {
        None
    }

    fn waiting(kind: WaitKind) -> Event {
        Event::Waiting {
            kind,
            duration: Duration::from_secs(60),
        }
    }

    #[test]
    fn a_walk_is_kept_awake_except_while_it_waits_for_the_day() {
        let mut awake = KeepAwake::new("a test", true);
        awake.take = counted;
        awake.follow(&Event::Started {
            estimated: None,
            resumed: false,
        });
        awake.follow(&waiting(WaitKind::Step));
        awake.follow(&waiting(WaitKind::Sitting));
        assert_eq!(HELD.load(Ordering::SeqCst), 1);
        assert_eq!(
            ASKED.load(Ordering::SeqCst),
            1,
            "asked once for the stretch"
        );

        awake.follow(&waiting(WaitKind::Day));
        assert_eq!(
            HELD.load(Ordering::SeqCst),
            0,
            "not held through the day's wait"
        );

        awake.follow(&waiting(WaitKind::Step));
        assert_eq!(HELD.load(Ordering::SeqCst), 1);
        assert_eq!(ASKED.load(Ordering::SeqCst), 2);

        awake.follow(&Event::Finished {
            pages: 3,
            users: 30,
            reason: StopReason::Completed,
        });
        assert_eq!(HELD.load(Ordering::SeqCst), 0);

        awake.hold();
        drop(awake);
        assert_eq!(HELD.load(Ordering::SeqCst), 0, "dropping lets go");
    }

    #[test]
    fn a_refusal_is_not_asked_again() {
        let mut awake = KeepAwake::new("a test", true);
        awake.take = refusing;
        awake.hold();
        assert!(awake.refused);
        awake.take = |_| panic!("asked again");
        awake.hold();

        let mut unwanted = KeepAwake::new("a test", false);
        unwanted.take = |_| panic!("a walk against a test server asks nothing");
        unwanted.hold();
    }
}
