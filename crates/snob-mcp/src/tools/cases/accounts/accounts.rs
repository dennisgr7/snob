use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more};

pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::accounts::Accounts>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_accounts").then(|| planned(name, args, offer))
}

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
