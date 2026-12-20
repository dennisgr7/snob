use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more};

pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::automations::Automations>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_automations").then(|| planned(args))
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &[])?;
    Ok(
        case::keeping_addresses::<api::automations::AutomationsList>(
            api::automations::list::Request {},
            Shape::Whole,
        ),
    )
}
