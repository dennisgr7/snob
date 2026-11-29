//! `snob_like` and `snob_unlike`: one reel liked or its like taken back, after a yes.

use serde_json::{Map, Value};
use snob_core::doc::writes::LikeVerb;
use snob_engine::actions::writes::like::reel_code;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::case;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, no_more};

/// It answers with the like document, and a person is asked every time.
pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::writes::Liked>).needing_a_person();

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    let verb = match name {
        "snob_like" => LikeVerb::Like,
        "snob_unlike" => LikeVerb::Unlike,
        _ => return None,
    };
    Some(planned(name, args, offer, verb))
}

/// Offered with the writes alone. **The reel is named by its code alone**:
/// a link with a share token, a reels-tab link and a bare code are one call,
/// and a post's link is refused before anything is read.
fn planned(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
    verb: LikeVerb,
) -> Result<Found, Unplannable> {
    if !offer.writes {
        return Err(Unplannable::NoSuchTool(name.into()));
    }
    no_more(args, &["reel"])?;
    let reel = match args.get("reel") {
        None | Some(Value::Null) => Err("\"reel\" is required".to_string()),
        Some(Value::String(given)) => reel_code(given),
        Some(_) => Err("\"reel\" is not a reel's link nor its code".to_string()),
    }?;
    Ok(case::new::<api::writes::Like>(
        api::writes::like::Request {
            verb,
            reel,
            writes_a_day: Some(offer.writes_a_day),
        },
        Shape::Whole,
    ))
}
