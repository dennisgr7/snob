use serde_json::{Map, Value};
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable, case};

pub fn parse(
    _name: &str,
    _args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    None
}

pub(super) fn found(ask: ListAsk, target: Option<String>, filter: Filter, shape: Shape) -> Found {
    case::new::<api::lists::StoredList>(
        api::lists::stored_list::Request {
            ask,
            target,
            filter,
            is: None,
        },
        shape,
    )
}
