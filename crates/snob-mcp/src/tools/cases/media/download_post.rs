use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, no_more};
use snob_engine::foundations::shortcode::Shortcode;

use crate::tools::content::MOST_ITEMS;

pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::saved::Saved>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    let directory = offer.downloads.filter(|_| name == "snob_post_download")?;
    Some(planned(args, directory).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>, directory: &str) -> Result<Found, String> {
    no_more(args, &["link", "items", "quality"])?;
    let refused = || "\"link\" is not a post's or a reel's link, nor the code in one".to_string();
    let link = match args.get("link") {
        None | Some(Value::Null) => return Err("\"link\" is required".into()),
        Some(Value::String(given)) => Shortcode::parse(given).map_err(|_| refused())?,
        Some(_) => return Err(refused()),
    };
    let request = api::media::download_post::Request {
        link: format!("https://www.instagram.com{}", link.page()),
        items: super::items(args, MOST_ITEMS)?,
        videos: super::videos(args)?,
        into: super::into(directory),
        bounds: super::bounds(),
        mode: snob_engine::actions::media::SaveMode::Directory,
    };
    Ok(case::pictured::<api::media::DownloadPost>(
        request,
        Shape::Whole,
        super::saved_photos,
    ))
}
