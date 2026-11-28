//! `scan --offline`: the newest stored scan, sending nothing.

use crate::api::Entry;

pub struct StoredScan;

pub(crate) fn entry() -> Option<Entry> {
    None
}
