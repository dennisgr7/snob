//! Unattended work: the monitor and canvas automations (`automations`). A walk that outlives its call is `crate::jobs`.

pub mod automations;
pub mod monitor;

pub use crate::store::db::shared::AutomationRun;
