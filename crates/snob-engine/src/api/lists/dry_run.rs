//! `--dry-run`: what a walk would cost, sending nothing.

use crate::api::Entry;

pub struct DryRun;

pub(crate) fn entry() -> Option<Entry> {
    None
}
