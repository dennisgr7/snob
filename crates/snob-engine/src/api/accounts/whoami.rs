//! `whoami`: whose session is stored here and whether Instagram still takes it.

use crate::api::Entry;

pub struct Whoami;

pub(crate) fn entry() -> Option<Entry> {
    None
}
