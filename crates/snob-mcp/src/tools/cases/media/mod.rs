//! Stories, highlights, pictures and files from the CDN: the tools of this area that run as use cases.

pub mod download_highlights;
pub mod download_post;
pub mod download_stories;
pub mod fetch;
pub mod highlights;
pub mod pfp;
pub mod stories;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    stories::parse(name, args, offer)
        .or_else(|| highlights::parse(name, args, offer))
        .or_else(|| pfp::parse(name, args, offer))
        .or_else(|| fetch::parse(name, args, offer))
        .or_else(|| download_post::parse(name, args, offer))
        .or_else(|| download_stories::parse(name, args, offer))
        .or_else(|| download_highlights::parse(name, args, offer))
}
