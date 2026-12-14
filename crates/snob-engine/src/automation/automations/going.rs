//! What a run reads now, said while it goes: the list it walks and how far
//! it is, for a front that shows a run going (the desktop app's
//! notification of one).
//!
//! **Said by the run's own process, read by any other**: a run is `snob
//! watch once` started apart, so what it does reaches nobody but through
//! `shared.db`. Its walks' events are heard beside the front's own
//! ([`Live::through`]), kept here, and written down by the run's beat
//! (`run::Recorded`) at most every [`SAID_EVERY`]. Only a walk of a list
//! says how far it is; a run that reads no list says nothing.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use snob_core::model::ListKind;
use snob_ig::pager::Event;

use crate::foundations::host::{Front, Progress, Served, Wait};
use crate::platform::system::sync::lock;
use crate::store::db::shared::Shared;
use crate::store::paths::AppPaths;

pub use snob_core::doc::automations::Going;

/// How often what a run reads is written down at most: as often as a front
/// reads a run going (the app's `LIVE_READ_EVERY`), so each read finds news
/// and a walk's pages cost no write each.
pub const SAID_EVERY: Duration = Duration::from_secs(2);

/// What the run `run` last said it reads: none when it said nothing, or has
/// ended. Reads, never writes.
pub fn of(paths: &AppPaths, run: i64) -> anyhow::Result<Option<Going>> {
    let Some(shared) = Shared::read_existing(paths)? else {
        return Ok(None);
    };
    Ok(shared
        .automation_run_going(run)?
        .and_then(|said| serde_json::from_str(&said).ok()))
}

/// What a run reads now, as its walks tell it.
#[derive(Default)]
pub struct Live {
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    going: Option<Going>,
    /// Whether it changed since it was last taken.
    news: bool,
}

impl Live {
    /// `front` with its walks heard here too.
    pub fn through(self: &Arc<Self>, mut front: Front) -> Front {
        front.progress = Arc::new(Heard {
            inner: front.progress,
            live: Arc::clone(self),
        });
        front
    }

    /// What it reads now, as it is written down, when that changed since
    /// this was last asked.
    pub(super) fn news(&self) -> Option<String> {
        let mut now = lock(&self.now);
        if !std::mem::take(&mut now.news) {
            return None;
        }
        now.going
            .as_ref()
            .and_then(|going| serde_json::to_string(going).ok())
    }

    fn change(&self, change: impl FnOnce(&mut Going)) {
        let mut now = lock(&self.now);
        let going = now.going.get_or_insert(Going {
            subject: None,
            list: None,
            read: 0,
            of: None,
        });
        let before = going.clone();
        change(going);
        now.news |= *going != before;
    }
}

/// A front's progress, with a run's [`Live`] told the same.
struct Heard {
    inner: Arc<dyn Progress>,
    live: Arc<Live>,
}

impl Progress for Heard {
    fn event(&self, event: &Event) {
        match event {
            Event::Started { estimated, .. } => self.live.change(|going| going.of = *estimated),
            Event::Page { running_total, .. } => self
                .live
                .change(|going| going.read = u64::try_from(*running_total).unwrap_or(u64::MAX)),
            Event::Finished { users, .. } => self
                .live
                .change(|going| going.read = u64::try_from(*users).unwrap_or(u64::MAX)),
            Event::Waiting { .. }
            | Event::Retrying { .. }
            | Event::Warning(_)
            | Event::Resumed { .. } => {}
        }
        self.inner.event(event);
    }

    fn warn(&self, text: &str) {
        self.inner.warn(text);
    }

    fn waiting(&self, wait: Wait, duration: Duration) {
        self.inner.waiting(wait, duration);
    }

    fn begin(&self, subject: &str) {
        self.live.change(|going| {
            *going = Going {
                subject: Some(subject.to_string()),
                list: None,
                read: 0,
                of: None,
            };
        });
        self.inner.begin(subject);
    }

    fn walking(&self, list: ListKind) {
        self.live.change(|going| {
            going.list = Some(list.as_str().to_string());
            going.read = 0;
            going.of = None;
        });
        self.inner.walking(list);
    }

    fn served(&self, served: &Served<'_>) {
        self.inner.served(served);
    }

    fn finish(&self) {
        self.inner.finish();
    }

    fn paused(&self, f: &mut dyn FnMut()) {
        self.inner.paused(f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::model::StopReason;

    fn heard() -> (Arc<Live>, Front) {
        let live = Arc::new(Live::default());
        let front = live.through(Front::quiet());
        (live, front)
    }

    #[test]
    fn a_walk_says_whose_list_it_reads_and_how_far_it_is() {
        let (live, front) = heard();
        assert_eq!(live.news(), None, "nothing read, nothing said");

        front.progress.begin("@someone");
        front.progress.walking(ListKind::Followers);
        front.progress.event(&Event::Started {
            estimated: Some(5_400),
            resumed: false,
        });
        let said: Going = serde_json::from_str(&live.news().unwrap()).unwrap();
        assert_eq!(
            said,
            Going {
                subject: Some("@someone".into()),
                list: Some("followers".into()),
                read: 0,
                of: Some(5_400),
            }
        );
        assert_eq!(live.news(), None, "said once until it changes");

        front.progress.event(&Event::Finished {
            pages: 3,
            users: 5_398,
            reason: StopReason::Completed,
        });
        let said: Going = serde_json::from_str(&live.news().unwrap()).unwrap();
        assert_eq!((said.read, said.of), (5_398, Some(5_400)));

        // The next list starts from nothing.
        front.progress.walking(ListKind::Following);
        let said: Going = serde_json::from_str(&live.news().unwrap()).unwrap();
        assert_eq!(
            (said.list.as_deref(), said.read, said.of),
            (Some("following"), 0, None)
        );
    }
}
