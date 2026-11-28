//! What was stored, read back with nothing sent: the tools of this area that run as use cases.

pub mod changes;
pub mod scans;
pub mod snapshots;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    snapshots::parse(name, args, offer)
        .or_else(|| changes::parse(name, args, offer))
        .or_else(|| scans::parse(name, args, offer))
}
