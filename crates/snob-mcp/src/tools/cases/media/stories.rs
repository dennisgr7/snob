use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, flag, no_more};

pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::media::Stories>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_stories").then(|| planned(args).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>) -> Result<Found, String> {
    no_more(args, &["account", "pictures"])?;
    let request = api::media::stories::Request {
        target: account(args, false)?,
        pictures: flag(args, "pictures")?,
    };
    Ok(case::pictured::<api::media::Stories>(
        request,
        Shape::Whole,
        |listed| listed.pictures.clone(),
    ))
}
