//! `snob_automations`: each automation, its schedules, problems and newest runs.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more};

/// It answers with the automations' document.
pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::automations::Automations>);

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_automations").then(|| planned(args))
}

/// **What a run kept names no media address**, and a problem may name the
/// webhook the person chose: only Meta's media hosts are left out, as from
/// every answer.
fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &[])?;
    Ok(
        case::keeping_addresses::<api::automations::AutomationsList>(
            api::automations::list::Request {},
            Shape::Whole,
        ),
    )
}
