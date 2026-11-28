//! `jobs cancel`: a job asked to stop.

use crate::api::Entry;

pub struct JobCancel;

pub(crate) fn entry() -> Option<Entry> {
    None
}
