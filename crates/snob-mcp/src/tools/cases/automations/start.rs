use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, echoed, no_more};

pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::automations::Started>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_automation_run").then(|| planned(args))
}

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
                flags: Vec::new(),
            },
            Shape::Whole,
        ),
    )
}
