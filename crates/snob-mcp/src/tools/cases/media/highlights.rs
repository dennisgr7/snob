use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, count, flag, no_more};

pub const LISTED: Listed = Listed::NOTHING;

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_highlights").then(|| planned(args).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>) -> Result<Found, String> {
    no_more(args, &["account", "highlight", "pictures"])?;
    let target = account(args, false)?;
    let highlight = count(args, "highlight")?.map(|n| usize::try_from(n).unwrap_or(usize::MAX));
    if highlight.is_some() && target.is_none() {
        return Err(
            "highlight needs account beside it: give your own username to open one of your own"
                .to_string(),
        );
    }
    let request = api::media::highlights::Request {
        target,
        highlight,
        pictures: flag(args, "pictures")?,
    };
    Ok(case::pictured::<api::media::Highlights>(
        request,
        Shape::Whole,
        |listed| listed.pictures().to_vec(),
    ))
}
