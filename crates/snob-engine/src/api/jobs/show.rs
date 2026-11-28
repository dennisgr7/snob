//! `jobs show`: one job, and its result once it has one.

use crate::api::Entry;

pub struct JobShow;

pub(crate) fn entry() -> Option<Entry> {
    None
}
