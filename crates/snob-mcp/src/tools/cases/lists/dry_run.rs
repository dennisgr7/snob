use serde_json::{Map, Value};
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

pub(super) fn found(walks: api::lists::dry_run::Walks, walk: api::lists::Walk) -> Found {
    case::new::<api::lists::DryRun>(api::lists::dry_run::Request { walks, walk }, Shape::Whole)
}
