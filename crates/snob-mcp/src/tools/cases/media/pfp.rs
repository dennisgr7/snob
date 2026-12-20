use std::path::PathBuf;

use serde_json::{Map, Value};
use snob_engine::actions::media;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, flag, no_more};

pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::media::Picture>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_pfp").then(|| planned(args, offer.downloads).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>, directory: Option<&str>) -> Result<Found, String> {
    no_more(
        args,
        if directory.is_some() {
            &["account", "save"]
        } else {
            &["account"]
        },
    )?;
    let Some(target) = account(args, true)? else {
        return Err("\"account\" is required".into());
    };
    let into = match (flag(args, "save")?, directory) {
        (true, Some(directory)) => Some(PathBuf::from(directory)),
        _ => None,
    };
    Ok(case::pictured::<api::media::Pfp>(
        api::media::pfp::Request { target, into },
        Shape::Whole,
        |pictured| vec![media::picture_entry(1, &pictured.picture.bytes)],
    ))
}
