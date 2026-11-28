//! `account use`: the account the next commands act as.

use crate::api::Entry;

pub struct UseAccount;

pub(crate) fn entry() -> Option<Entry> {
    None
}
