//! `snob_list` in mode `stored`: a list as it was last stored, sending nothing.

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    _name: &str,
    _args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    None
}
