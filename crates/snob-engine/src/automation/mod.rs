//! Unattended work: the monitor and canvas automations (`automations`). A walk that outlives its call is `crate::jobs`.

pub mod automations;
pub mod monitor;

#[deprecated(note = "renamed `monitor`, kept for one release")]
pub mod watch {
    #[cfg(any(test, feature = "fixtures"))]
    pub use super::monitor::record_from_store;
    #[allow(deprecated)]
    pub use super::monitor::wire;
    pub use super::monitor::{
        Consent, LATE_AFTER, ListReport, PostsWatch, RunTiming, Skipped, TickList, TickPosts,
        TickReport, WatchReport, Watched, check, commit, delivery, from_store, group_by_viewer,
        payload, posts, preflight, run, schedule, scheduled, status, tick, watched, webhook,
    };
}

pub use crate::store::db::shared::AutomationRun;
