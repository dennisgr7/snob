use serde_json::{Map, Value};
use snob_core::doc::writes::FollowVerb;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::case;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, no_more};

pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::writes::Followed>).needing_a_person();

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    let verb = match name {
        "snob_follow" => FollowVerb::Follow,
        "snob_unfollow" => FollowVerb::Unfollow,
        _ => return None,
    };
    Some(planned(name, args, offer, verb))
}

fn planned(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
    verb: FollowVerb,
) -> Result<Found, Unplannable> {
    if !offer.writes.follows {
        return Err(Unplannable::NoSuchTool(name.into()));
    }
    no_more(args, &["account"])?;
    let Some(target) = account(args, true)? else {
        return Err(Unplannable::Invalid("\"account\" is required".into()));
    };
    Ok(case::new::<api::writes::Follow>(
        api::writes::follow::Request {
            verb,
            target,
            pressed: false,
        },
        Shape::Whole,
    ))
}
