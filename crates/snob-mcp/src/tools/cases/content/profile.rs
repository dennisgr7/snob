use serde_json::{Map, Value};
use snob_engine::actions::profile::MutualPolicy;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::case;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, no_more};

pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::profile::Profile>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_profile").then(|| planned(args))
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["account"])?;
    let target = account(args, false)?;
    Ok(case::new::<api::content::Profile>(
        api::content::profile::Request {
            target,
            mutual: MutualPolicy::Defer,
            stories: true,
            known: None,
        },
        Shape::Whole,
    ))
}
