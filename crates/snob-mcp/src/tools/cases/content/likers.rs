//! `snob_post_likers`: who liked a post, after a yes, the use case
//! `api::content::Likers` as the command line reads it. **No media address
//! reaches the agent**: every liker's `pfp_url` is left out and every
//! address off instagram.com is null (`case::new`).

use serde_json::{Map, Value};
use snob_engine::api;
use snob_engine::foundations::shortcode::Shortcode;

use crate::answer::document::{self, Shape};
use crate::tools::case;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, no_more};

/// It answers with the likers document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::likers::Likers>);

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_post_likers").then(|| planned(args))
}

/// **The post is named by its code alone**, so a yes is bound to the post
/// however its link was spelled, and a link that names none is refused
/// without saying back what was given.
fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["link"])?;
    let refused = || "\"link\" is not a post's or a reel's link, nor the code in one".to_string();
    let link = match args.get("link") {
        None | Some(Value::Null) => Err("\"link\" is required".to_string()),
        Some(Value::String(given)) => Shortcode::parse(given).map_err(|_| refused()),
        Some(_) => Err(refused()),
    }?;
    Ok(case::new::<api::content::Likers>(
        api::content::likers::Request {
            link: link.code().to_string(),
        },
        Shape::Whole,
    ))
}
