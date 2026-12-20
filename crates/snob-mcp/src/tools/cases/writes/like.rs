use serde_json::{Map, Value};
use snob_core::doc::writes::LikeVerb;
use snob_engine::actions::writes::like::reel_code;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::case;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, no_more};

pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::writes::Liked>).needing_a_person();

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

fn planned(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
    verb: LikeVerb,
) -> Result<Found, Unplannable> {
    if !offer.writes.likes {
        return Err(Unplannable::NoSuchTool(name.into()));
    }
    no_more(args, &["reel"])?;
    let reel = match args.get("reel") {
        None | Some(Value::Null) => Err("\"reel\" is required".to_string()),
        Some(Value::String(given)) => reel_code(given),
        Some(_) => Err("\"reel\" is not a reel's link nor its code".to_string()),
    }?;
    Ok(case::new::<api::writes::Like>(
        api::writes::like::Request { verb, reel },
        Shape::Whole,
    ))
}
