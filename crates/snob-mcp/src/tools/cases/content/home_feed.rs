//! `snob_home_feed`: the person's home feed, its first page or the one after
//! a cursor and those after it, the use case `api::content::HomeFeed` as the
//! command line reads it, a page of its posts at a time as `snob_posts`
//! hands a grid's. Ads are left out; no picture or video address reaches
//! the agent (`case`).

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::cases::{Found, Listed};
use crate::tools::content::MOST_FEED_PAGES;
use crate::tools::{Offer, Unplannable, case, count, echoed, flag, no_more, offset};

/// Its answer is a page of the feed's posts, not the feed's whole
/// document, as `snob_posts`'s is of a grid.
pub const LISTED: Listed = Listed::NOTHING;

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_home_feed").then(|| planned(args))
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["after", "pages", "suggested", "brief", "offset"])?;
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
    let no_suggested = match args.get("suggested") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(kept)) => !kept,
        Some(other) => {
            return Err(format!("suggested {} is not true or false", echoed(other)).into());
        }
    };
    Ok(case::new::<api::content::HomeFeed>(
        api::content::home_feed::Request {
            after,
            pages,
            no_suggested,
        },
        Shape::Paged {
            rows: Some("posts"),
            offset: offset(args)?,
            limit: None,
            brief: flag(args, "brief")?,
        },
    ))
}
