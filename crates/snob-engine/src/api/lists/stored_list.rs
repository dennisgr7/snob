//! A list as it is stored, sending nothing.

use crate::api::Entry;

pub struct StoredList;

pub(crate) fn entry() -> Option<Entry> {
    None
}
