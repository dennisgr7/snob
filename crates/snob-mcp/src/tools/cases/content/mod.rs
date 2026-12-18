//! An account's page, its posts and their likers, and the home feed: the tools of this area that run as use cases.

pub mod home_feed;
pub mod likers;
pub mod post;
pub mod posts;
pub mod profile;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    profile::parse(name, args, offer)
        .or_else(|| posts::parse(name, args, offer))
        .or_else(|| post::parse(name, args, offer))
        .or_else(|| likers::parse(name, args, offer))
        .or_else(|| home_feed::parse(name, args, offer))
}
