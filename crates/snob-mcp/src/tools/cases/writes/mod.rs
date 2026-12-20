pub mod follow;
pub mod like;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    follow::parse(name, args, offer).or_else(|| like::parse(name, args, offer))
}
