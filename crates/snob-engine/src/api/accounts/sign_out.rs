//! `logout`: an account signed out of this computer.

use crate::api::Entry;

pub struct SignOut;

pub(crate) fn entry() -> Option<Entry> {
    None
}
