//! `snob_highlights`: an account's tray of highlights, or what one of them
//! holds, the use case `api::media::Highlights` as the command line reads
//! it. **No media address reaches the agent** (`case`), and the small
//! pictures asked for are the answer's images. **A highlight's number never
//! stands where an account's name would**: it needs the account beside it.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, count, flag, no_more};

/// Its answer is one of two documents, the tray or a highlight's items,
/// and a tool declares one shape.
pub const LISTED: Listed = Listed::NOTHING;

/// The call as its use case, when it is this file's tool.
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
