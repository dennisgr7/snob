//! `snob_jobs`: the account's jobs.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, flag, no_more};

/// It answers with the jobs' document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::jobs::Jobs>);

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_jobs").then(|| planned(args))
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["all"])?;
    let all = flag(args, "all")?;
    Ok(case::new::<api::jobs::JobList>(
        api::jobs::list::Request { all },
        Shape::Whole,
    ))
}
