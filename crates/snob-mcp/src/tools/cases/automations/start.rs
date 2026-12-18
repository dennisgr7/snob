//! `snob_automation_run`: an automation's run started now, after a yes. **One
//! that cannot run is refused before the person is asked** (the use case's
//! `ahead`).

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, echoed, no_more};

/// It answers with the run started.
pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::automations::Started>);

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_automation_run").then(|| planned(args))
}

/// An id as the listing gives one: what the question may name.
fn is_automation_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["id"])?;
    let id = match args.get("id") {
        None | Some(Value::Null) => return Err("\"id\" is required".to_string().into()),
        Some(Value::String(id)) if is_automation_id(id) => id.clone(),
        Some(Value::String(_)) => {
            return Err("id is an automation's id, as snob_automations lists it"
                .to_string()
                .into());
        }
        Some(other) => {
            return Err(format!("id {} is not an automation's id", echoed(other)).into());
        }
    };
    Ok(
        case::keeping_addresses::<api::automations::AutomationStart>(
            api::automations::start::Request {
                id,
                // The server's settings are the engine's own (`Helper::globals`).
                flags: Vec::new(),
            },
            Shape::Whole,
        ),
    )
}
