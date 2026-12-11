//! The accounts here and their sessions: the tools of this area that run as use cases.

// Named for its use case, `api::accounts::Accounts`, as every file here is.
#[allow(clippy::module_inception)]
pub mod accounts;
pub mod purge;
pub mod sign_in;
pub mod sign_out;
pub mod status;
pub mod use_account;
pub mod whoami;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    whoami::parse(name, args, offer)
        .or_else(|| status::parse(name, args, offer))
        .or_else(|| accounts::parse(name, args, offer))
        .or_else(|| use_account::parse(name, args, offer))
        .or_else(|| sign_out::parse(name, args, offer))
        .or_else(|| sign_in::parse(name, args, offer))
        .or_else(|| purge::parse(name, args, offer))
}
