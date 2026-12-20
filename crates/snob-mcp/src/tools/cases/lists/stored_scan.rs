use serde_json::{Map, Value};
use snob_core::filters::Filter;
use snob_engine::actions::lists::DEFAULT_MAX_AGE;
use snob_engine::api;

use crate::answer::document::{Bound, Shape};
use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable, case};

pub fn parse(
    _name: &str,
    _args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    None
}

pub(super) fn found(target: Option<String>, filter: Filter) -> Found {
    case::new::<api::lists::StoredScan>(
        api::lists::stored_scan::Request {
            target,
            filter,
            max_age: DEFAULT_MAX_AGE,
            is: None,
        },
        Shape::Bounded(Bound::Scan),
    )
}
