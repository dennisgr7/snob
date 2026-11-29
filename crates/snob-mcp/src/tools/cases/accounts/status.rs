//! `snob_status`: what snob knows of the account, from files, sending nothing.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more};

/// It answers with the status document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::status::Status>);

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_status").then(|| planned(args))
}

/// **Every section, and the updater's state**, as `snob status --json`
/// says them when no section is named. Its addresses are kept but Meta's
/// media hosts (`keeping_addresses`): the updater's state names how to
/// update by hand, which may be a link the release is at.
fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &[])?;
    Ok(case::keeping_addresses::<api::accounts::Status>(
        api::accounts::status::Request::default(),
        Shape::Whole,
    ))
}
