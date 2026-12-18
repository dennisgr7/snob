//! `snob_purge`: everything snob keeps on this computer, or one account's,
//! removed after a yes (`api::accounts::Purge`). **An agent is handed no
//! path**: what goes is listed to the person alone.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, acting_name, case, echoed, no_more};

/// It answers with the purge document, and a person is asked every time.
pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::purge::Purged>).needing_a_person();

/// The call as its use case, when it is this file's tool: offered with
/// `--any-account` alone, **not listed is not there**. With an account,
/// the call acts as it.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_purge").then(|| planned(name, args, offer))
}

fn planned(name: &str, args: &Map<String, Value>, offer: Offer<'_>) -> Result<Found, Unplannable> {
    if !offer.accounts {
        return Err(Unplannable::NoSuchTool(name.into()));
    }
    no_more(args, &["account"])?;
    let only = match args.get("account") {
        None | Some(Value::Null) => None,
        Some(Value::String(given)) => Some(acting_name(given).ok_or_else(|| {
            "account is a username or a pk, as snob_accounts lists it".to_string()
        })?),
        Some(other) => {
            return Err(Unplannable::Invalid(format!(
                "account {} is not a username or a pk",
                echoed(other)
            )));
        }
    };
    let (action, mut plan) = case::new::<api::accounts::Purge>(
        api::accounts::purge::Request {
            only: only.clone(),
            dry_run: false,
        },
        Shape::Whole,
    );
    plan.acting_as = only;
    Ok((action, plan))
}
