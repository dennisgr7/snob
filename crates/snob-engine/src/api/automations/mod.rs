//! The automations kept here: listed, edited, checked, a run started now or
//! the due ones, what each kept of its runs, and the monitor's status.

pub mod due;
pub mod edit;
pub mod inspect;
pub mod library;
pub mod list;
pub mod start;
pub mod watch_diff;
pub mod watch_status;

pub use due::AutomationsDue;
pub use edit::AutomationEdit;
pub use inspect::AutomationInspect;
pub use library::AutomationLibrary;
pub use list::AutomationsList;
pub use start::AutomationStart;
pub use watch_diff::WatchDiff;
pub use watch_status::WatchStatus;
