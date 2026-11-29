//! `snob_list` with `mode: "stored"`, and its pages past the first: a list
//! or a crossing as it is stored here, the use case `api::lists::StoredList`,
//! which sends nothing and asks nothing.

use serde_json::{Map, Value};
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable, case};

/// Reached through `snob_list` (`list.rs`), which reads the call.
pub fn parse(
    _name: &str,
    _args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    None
}

/// The stored list `ask` of `target`, or of the account the call acts as,
/// narrowed by `filter` and handed back a page at a time.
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
