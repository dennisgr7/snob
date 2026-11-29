//! What was stored, read back with nothing sent: the tools of this area that run as use cases.

pub mod changes;
pub mod scans;
pub mod snapshots;

use serde_json::{Map, Value};
use snob_core::model::ListKind;

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable, echoed};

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

/// The one list a call asks about, `followers` or `following`; none is both.
fn list(args: &Map<String, Value>) -> Result<Option<ListKind>, String> {
    let not_a_list = |given: &dyn std::fmt::Display| {
        format!("list {} is not followers or following", echoed(given))
    };
    match args.get("list") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(list)) => match list.as_str() {
            "followers" => Ok(Some(ListKind::Followers)),
            "following" => Ok(Some(ListKind::Following)),
            _ => Err(not_a_list(list)),
        },
        Some(other) => Err(not_a_list(other)),
    }
}
