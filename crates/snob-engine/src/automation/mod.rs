//! Background and unattended work: the monitor (`watch`), canvas
//! automations (`automations`), and background list jobs (`jobs`).

pub mod automations;
pub mod jobs;
pub mod watch;

pub use crate::store::db::shared::AutomationRun;
