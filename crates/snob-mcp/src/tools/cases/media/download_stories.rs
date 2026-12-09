//! `snob_stories_download`: the stories an account has up saved into the
//! directory the server was given and no other, the use case
//! `api::media::DownloadStories` as `stories -d --json` runs it, held to a
//! gigabyte and two minutes a call. **The answer names each file, never
//! where it is on this computer.**

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, no_more};

use crate::tools::content::MOST_TRAY_ITEMS;

/// It answers with what became of each file.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::saved::Saved>);

/// The call as its use case, when it is this file's tool and the server
/// was given a directory.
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
