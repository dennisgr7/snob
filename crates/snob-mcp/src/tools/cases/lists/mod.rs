//! Followers, following and their crossings, walked or stored: the tools of this area that run as use cases.

pub mod dry_run;
pub mod list;
pub mod scan;
pub mod stored_list;
pub mod stored_scan;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    list::parse(name, args, offer)
        .or_else(|| stored_list::parse(name, args, offer))
        .or_else(|| dry_run::parse(name, args, offer))
        .or_else(|| scan::parse(name, args, offer))
        .or_else(|| stored_scan::parse(name, args, offer))
}
