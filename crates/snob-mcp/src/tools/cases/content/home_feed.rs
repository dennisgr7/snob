//! `snob_home_feed`: the person's home feed, its first page or the one after
//! a cursor and those after it, the use case `api::content::HomeFeed` as the
//! command line reads it. Ads are left out; no picture or video address
//! reaches the agent (`case`).

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::content::MOST_FEED_PAGES;
use crate::tools::{Offer, Unplannable, case, count, echoed, no_more};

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
    no_more(args, &["after", "pages"])?;
    let after = match args.get("after") {
        None | Some(Value::Null) => None,
        Some(Value::String(after)) => Some(after.clone()),
        Some(other) => return Err(format!("after {} is not a cursor", echoed(other)).into()),
    };
    let pages = match count(args, "pages")? {
        None => None,
        Some(pages) if pages <= MOST_FEED_PAGES => Some(pages as u32),
        Some(pages) => {
            return Err(
                format!("pages {pages} is more than the {MOST_FEED_PAGES} one call reads").into(),
            );
        }
    };
    Ok(case::new::<api::content::HomeFeed>(
        api::content::home_feed::Request { after, pages },
        Shape::Whole,
    ))
}
