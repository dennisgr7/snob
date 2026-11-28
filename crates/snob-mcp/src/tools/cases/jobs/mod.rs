//! The background walks of an account: the tools of this area that run as use cases.

pub mod cancel;
pub mod list;
pub mod show;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    show::parse(name, args, offer)
        .or_else(|| list::parse(name, args, offer))
        .or_else(|| cancel::parse(name, args, offer))
}
