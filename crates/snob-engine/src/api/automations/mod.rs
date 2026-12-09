//! The automations kept here: listed, a run started now, and what each kept
//! of its runs.

pub mod due;
pub mod edit;
pub mod inspect;
pub mod library;
pub mod list;
pub mod start;

pub use due::AutomationsDue;
pub use edit::AutomationEdit;
pub use inspect::AutomationInspect;
pub use library::AutomationLibrary;
pub use list::AutomationsList;
pub use start::AutomationStart;
