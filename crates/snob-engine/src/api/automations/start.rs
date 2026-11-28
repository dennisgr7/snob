//! `watch start`: a run of one automation, started now.

use crate::api::Entry;

pub struct AutomationStart;

pub(crate) fn entry() -> Option<Entry> {
    None
}
