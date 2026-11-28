//! The automations here, listed and started: the tools of this area that run as use cases.

pub mod list;
pub mod start;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    list::parse(name, args, offer).or_else(|| start::parse(name, args, offer))
}
