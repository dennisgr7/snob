//! `snob_profile`: an account as its page shows it, the use case
//! `api::content::Profile` as the command line reads it, the accounts the
//! viewer follows that follow it and its stories included. **No media
//! address reaches the agent**: the document's every address off
//! instagram.com but the account's own link is null (`case::new`).

use serde_json::{Map, Value};
use snob_engine::actions::profile::MutualPolicy;
use snob_engine::api;

use crate::answer::document::Shape;
use crate::tools::case;
use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable, account, no_more};

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_profile").then(|| planned(args))
}

fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["account"])?;
    let target = account(args, false)?;
    Ok(case::new::<api::content::Profile>(
        api::content::profile::Request {
            target,
            mutual: MutualPolicy::WalkNow,
            stories: true,
            known: None,
        },
        Shape::Whole,
    ))
}
