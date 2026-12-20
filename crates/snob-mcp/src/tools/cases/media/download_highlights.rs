use serde_json::{Map, Value};
use snob_core::doc::saved::SavedHighlight;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, count, no_more};

use crate::tools::content::MOST_TRAY_ITEMS;

pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::saved::SavedHighlight>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    let directory = offer
        .downloads
        .filter(|_| name == "snob_highlights_download")?;
    Some(planned(args, directory).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>, directory: &str) -> Result<Found, String> {
    no_more(args, &["account", "highlight", "items"])?;
    let target = account(args, true)?.ok_or("\"account\" is required")?;
    let highlight = count(args, "highlight")?.ok_or("\"highlight\" is required")?;
    let request = api::media::download_highlights::Request {
        target: Some(target),
        highlight: usize::try_from(highlight).unwrap_or(usize::MAX),
        items: super::items(args, MOST_TRAY_ITEMS)?,
        into: super::into(directory),
        bounds: super::bounds(),
        mode: snob_engine::actions::media::SaveMode::Directory,
    };
    Ok(case::pictured::<api::media::DownloadHighlights>(
        request,
        Shape::Whole,
        |told| match told {
            SavedHighlight::Saved(saved) => super::saved_photos(saved),
            SavedHighlight::NotShown(_) => Vec::new(),
        },
    ))
}
