//! `snob_stories`: the stories an account has up, the use case
//! `api::media::Stories` as the command line reads it. **No media address
//! reaches the agent** (`case`), and the small pictures asked for are the
//! answer's images.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, flag, no_more};

/// It answers with the stories' document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::media::Stories>);

/// The call as its use case, when it is this file's tool.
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
