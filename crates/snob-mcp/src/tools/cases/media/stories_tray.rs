//! `snob_stories_tray`: the accounts the person follows that have stories
//! up, the use case `api::media::StoriesTray` as the command line reads it.
//! **Reading the tray marks no story as seen**, and no picture's address
//! reaches the agent (`case`).

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more};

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
    no_more(args, &[])?;
    Ok(case::new::<api::media::StoriesTray>(
        api::media::stories_tray::Request {},
        Shape::Whole,
    ))
}
