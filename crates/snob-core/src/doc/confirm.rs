//! What is stored here about the account a yes would act on, read before
//! the yes: **stored facts alone**, nothing sent to learn them. A write's
//! question says them in snob's words.

use serde::Serialize;

use crate::{Epoch, Pk};

/// An account as stored here. **`name` is another person's words.**
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CardAccount {
    /// `null` when nothing stored here names the account yet.
    pub pk: Option<Pk>,
    pub username: String,
    pub name: Option<String>,
    pub is_verified: Option<bool>,
    pub is_private: Option<bool>,
    /// Whether the viewer follows it, as stored; `null` when nothing says.
    pub you_follow: Option<Stored>,
    /// Whether it follows the viewer, as stored; `null` when nothing says.
    pub follows_you: Option<Stored>,
}

/// A fact as stored, with when what stored it was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Stored {
    pub holds: bool,
    pub as_of: Epoch,
}
