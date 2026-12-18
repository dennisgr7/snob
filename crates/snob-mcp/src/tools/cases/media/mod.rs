//! Stories, highlights, pictures and files from the CDN: the tools of this area that run as use cases.

pub mod download_highlights;
pub mod download_post;
pub mod download_stories;
pub mod fetch;
pub mod highlights;
pub mod pfp;
pub mod stories;
pub mod stories_tray;

use std::path::PathBuf;

use serde_json::{Map, Value};
use snob_core::doc::saved::Saved;
use snob_engine::actions::media::{self, Bounds, Selection, VideosAsked};
use snob_engine::local::watch_config::VideoQuality;

use crate::tools::cases::Found;
use crate::tools::content::{SAVE_AT_MOST, SAVE_WITHIN};
use crate::tools::{Offer, Unplannable, echoed};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    stories::parse(name, args, offer)
        .or_else(|| stories_tray::parse(name, args, offer))
        .or_else(|| highlights::parse(name, args, offer))
        .or_else(|| pfp::parse(name, args, offer))
        .or_else(|| fetch::parse(name, args, offer))
        .or_else(|| download_post::parse(name, args, offer))
        .or_else(|| download_stories::parse(name, args, offer))
        .or_else(|| download_highlights::parse(name, args, offer))
}

/// The photos a download saved, handed to the agent as images beside the
/// answer (`actions::media::saved_pictures`).
fn saved_photos(saved: &Saved) -> Vec<Value> {
    media::saved_pictures(&saved.report)
}

/// Where a download goes: the directory the server was given, and no other.
fn into(directory: &str) -> PathBuf {
    PathBuf::from(directory)
}

/// What one download call is held to: a gigabyte, two minutes.
fn bounds() -> Bounds {
    Bounds {
        bytes: Some(SAVE_AT_MOST),
        within: Some(SAVE_WITHIN),
    }
}

/// `items`: the numbers a listing gave, at most `most`, each once; left out,
/// every one.
fn items(args: &Map<String, Value>, most: usize) -> Result<Selection, String> {
    match args.get("items") {
        None | Some(Value::Null) => Ok(Selection::All),
        Some(Value::Array(given)) if !given.is_empty() && given.len() <= most => {
            let mut numbers: Vec<usize> = Vec::with_capacity(given.len());
            for one in given {
                match one.as_u64() {
                    Some(n) if (1..=most as u64).contains(&n) => {
                        let number = n as usize;
                        if !numbers.contains(&number) {
                            numbers.push(number);
                        }
                    }
                    _ => {
                        return Err(format!(
                            "items {} is not an item's number, from 1 to {most}",
                            echoed(one)
                        ));
                    }
                }
            }
            Ok(Selection::These(numbers))
        }
        Some(_) => Err(format!(
            "items is a list of item numbers, from 1 to {most}; leave it out for every item"
        )),
    }
}

/// `quality`: compat unless best is asked, and never an ffmpeg of the
/// agent's naming.
fn videos(args: &Map<String, Value>) -> Result<VideosAsked, String> {
    let quality = match args.get("quality") {
        None | Some(Value::Null) => VideoQuality::Compat,
        Some(Value::String(quality)) if quality == "compat" => VideoQuality::Compat,
        Some(Value::String(quality)) if quality == "best" => VideoQuality::Best,
        Some(other) => return Err(format!("quality {} is not compat or best", echoed(other))),
    };
    Ok(VideosAsked {
        quality: Some(quality),
        ffmpeg: None,
    })
}
