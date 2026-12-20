use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, no_more};

use crate::tools::content::MOST_TRAY_ITEMS;

pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::saved::Saved>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    let directory = offer
        .downloads
        .filter(|_| name == "snob_stories_download")?;
    Some(planned(args, directory).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>, directory: &str) -> Result<Found, String> {
    no_more(args, &["account", "items", "quality"])?;
    let request = api::media::download_stories::Request {
        target: account(args, false)?,
        items: super::items(args, MOST_TRAY_ITEMS)?,
        videos: super::videos(args)?,
        into: super::into(directory),
        bounds: super::bounds(),
        mode: snob_engine::actions::media::SaveMode::Directory,
    };
    Ok(case::pictured::<api::media::DownloadStories>(
        request,
        Shape::Whole,
        super::saved_photos,
    ))
}
