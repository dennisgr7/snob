//! `snob_stories_tray`: the accounts the person follows that have stories
//! up, the use case `api::media::StoriesTray` as the command line reads it.
//! **Reading the tray marks no story as seen**, and no picture's address
//! reaches the agent (`case`).

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, count, echoed, no_more};
use snob_core::doc::home::SeenState;

/// It answers with the tray's document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::home::StoriesTray>);

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_stories_tray").then(|| planned(args))
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["state", "name", "limit"])?;
    let state = match args.get("state") {
        None | Some(Value::Null) => None,
        Some(Value::String(word)) => Some(SeenState::named(word).ok_or_else(|| not_a_state(word))?),
        Some(other) => return Err(not_a_state(other).into()),
    };
    let name = match args.get("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(name)) => Some(name.clone()),
        Some(other) => return Err(format!("name {} is not text", echoed(other)).into()),
    };
    let limit = count(args, "limit")?
        .map(|n| usize::try_from(n).map_err(|_| "limit is too large".to_string()))
        .transpose()?;
    Ok(case::new::<api::media::StoriesTray>(
        api::media::stories_tray::Request { state, name, limit },
        Shape::Whole,
    ))
}

fn not_a_state(given: &dyn std::fmt::Display) -> String {
    format!("state {} is not unseen or seen", echoed(given))
}
