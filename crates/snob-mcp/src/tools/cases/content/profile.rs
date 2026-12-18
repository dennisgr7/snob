//! `snob_profile`: an account as its page shows it, the use case
//! `api::content::Profile` as the command line reads it, its stories
//! included; of the accounts the viewer follows that follow it, the count and
//! the names its page shows, never their list walked. **No media
//! address reaches the agent**: the document's every address off
//! instagram.com but the account's own link is null (`case::new`).

use serde_json::{Map, Value};
use snob_engine::actions::profile::MutualPolicy;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::case;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, no_more};

/// It answers with the profile document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::profile::Profile>);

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
            mutual: MutualPolicy::Defer,
            stories: true,
            known: None,
        },
        Shape::Whole,
    ))
}
