//! `snob_list` and `snob_scan` with `dry_run`: what the walks would cost,
//! the use case `api::lists::DryRun`, which sends nothing. In a cooldown it
//! still answers, with `exit` beside the estimate saying a run now would be
//! refused.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable, case};

/// Reached through `snob_list` (`list.rs`) and `snob_scan` (`scan.rs`),
/// which read the call.
pub fn parse(
    _name: &str,
    _args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    None
}

/// The estimate of walking `walks` as `walk` says.
pub(super) fn found(walks: api::lists::dry_run::Walks, walk: api::lists::Walk) -> Found {
    case::new::<api::lists::DryRun>(api::lists::dry_run::Request { walks, walk }, Shape::Whole)
}
