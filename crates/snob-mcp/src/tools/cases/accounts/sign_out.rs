//! `snob_logout` and `snob_logout_all`: an account signed out of snob.

use serde_json::{Map, Value};

use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable};

/// A person is asked every time; its answer's shape comes with its use case.
pub const LISTED: Listed = Listed::NOTHING.needing_a_person();

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    _name: &str,
    _args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    None
}
