//! `snob_highlights_download`: what one highlight holds saved into the
//! directory the server was given and no other, the use case
//! `api::media::DownloadHighlights` as `highlights <name> <number> -d
//! --json` runs it, held to a gigabyte and two minutes a call. **The answer
//! names each file, never where it is on this computer**; an account that
//! keeps its tray from the viewer answers `highlights: null`.

use serde_json::{Map, Value};
use snob_core::doc::saved::SavedHighlight;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, count, no_more};

use crate::tools::content::MOST_TRAY_ITEMS;

/// It answers with what became of each file, or with the tray not shown.
pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::saved::SavedHighlight>);

/// The call as its use case, when it is this file's tool and the server
/// was given a directory.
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
