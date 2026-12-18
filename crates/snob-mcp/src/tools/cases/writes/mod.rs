//! The writes: a follow, an unfollow, a reel's like and its undo: the tools of this area that run as use cases.

pub mod follow;
pub mod like;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    follow::parse(name, args, offer).or_else(|| like::parse(name, args, offer))
}
