//! `snob_home_feed`: the first page of the person's home feed, the use case
//! `api::content::HomeFeed` as the command line reads it. Ads are left out;
//! no picture or video address reaches the agent (`case`).

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more};

/// It answers with the feed's document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::home::HomeFeed>);

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_home_feed").then(|| planned(args))
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &[])?;
    Ok(case::new::<api::content::HomeFeed>(
        api::content::home_feed::Request {},
        Shape::Whole,
    ))
}
