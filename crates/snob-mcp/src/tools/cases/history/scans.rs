//! `snob_scans`: every account whose lists are stored here, as a scan, a
//! page at a time, the use case `api::history::Scans`.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more, offset};

/// Its answer is a page of the scans, not their whole document.
pub const LISTED: Listed = Listed::NOTHING;

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_scans").then(|| planned(args).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>) -> Result<Found, String> {
    no_more(args, &["offset"])?;
    Ok(case::new::<api::history::Scans>(
        api::history::scans::Request::default(),
        Shape::Paged {
            rows: None,
            offset: offset(args)?,
            limit: None,
            brief: false,
        },
    ))
}
