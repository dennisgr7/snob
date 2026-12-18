//! `snob_accounts`: the accounts signed in here.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more};

/// It answers with the accounts document.
pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::accounts::Accounts>);

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_accounts").then(|| planned(name, args, offer))
}

/// Offered with `--any-account`, or when two or more accounts are exposed: **not listed is not there**.
fn planned(name: &str, args: &Map<String, Value>, offer: Offer<'_>) -> Result<Found, Unplannable> {
    if !(offer.accounts || offer.naming) {
        return Err(Unplannable::NoSuchTool(name.into()));
    }
    no_more(args, &[])?;
    Ok(case::new::<api::accounts::Accounts>(
        api::accounts::accounts::Request::default(),
        Shape::Whole,
    ))
}
