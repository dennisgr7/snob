//! `status`: what is kept of an account and where it stands, sending nothing.

use crate::api::Entry;

pub struct Status;

pub(crate) fn entry() -> Option<Entry> {
    None
}
