//! Unattended work: the monitor (`watch`) and canvas automations
//! (`automations`). A walk that outlives its call is `crate::jobs`.

pub mod automations;
pub mod watch;

pub use crate::store::db::shared::AutomationRun;
