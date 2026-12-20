use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, no_more, offset};

pub const LISTED: Listed = Listed::NOTHING;

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_snapshots").then(|| planned(args).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>) -> Result<Found, String> {
    no_more(args, &["account", "list", "offset"])?;
    let request = api::history::snapshots::Request {
        target: account(args, false)?,
        list: super::list(args)?,
    };
    Ok(case::new::<api::history::Snapshots>(
        request,
        Shape::Paged {
            rows: None,
            offset: offset(args)?,
            limit: None,
            brief: false,
        },
    ))
}
