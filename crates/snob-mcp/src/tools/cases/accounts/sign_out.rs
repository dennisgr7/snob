//! `snob_logout` and `snob_logout_all`: an account, or every one, signed
//! out of snob on this computer, after a yes. **Which account a server may
//! sign out is the account it acts as** (`api::accounts::SignOut`): the one
//! it was started for, the one a call names with `--any-account`, else the
//! active one.

use serde_json::{Map, Value};
use snob_engine::accounts::logout::Leaving;
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, acting_name, case, echoed, no_more};

/// It answers with the sign-out document, and a person is asked every time.
pub const LISTED: Listed =
    Listed::answering(document::schema::<snob_core::doc::sign_out::SignedOut>).needing_a_person();

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    match name {
        "snob_logout" => Some(one(args, offer)),
        "snob_logout_all" => Some(every(name, args, offer)),
        _ => None,
    }
}

/// One account, named: **a server started for one account names no other**,
/// and one started for any acts as the one named.
fn one(args: &Map<String, Value>, offer: Offer<'_>) -> Result<Found, Unplannable> {
    no_more(args, &["account"])?;
    let account = match args.get("account") {
        None | Some(Value::Null) => {
            return Err(Unplannable::Invalid("\"account\" is required".into()));
        }
        Some(Value::String(given)) => acting_name(given).ok_or_else(|| {
            "account is the username or the pk of the account to sign out".to_string()
        })?,
        Some(other) => {
            return Err(Unplannable::Invalid(format!(
                "account {} is not a username or a pk",
                echoed(other)
            )));
        }
    };
    let acting_as = match offer.pinned {
        Some(pinned) if pinned == account => None,
        Some(pinned) => {
            return Err(Unplannable::Invalid(format!(
                "this server was started for the account {pinned} and signs out no other"
            )));
        }
        None if offer.accounts => Some(account.clone()),
        None => None,
    };
    let (action, mut plan) = case::new::<api::accounts::SignOut>(
        api::accounts::sign_out::Request {
            leaving: Leaving::One(Some(account)),
        },
        Shape::Whole,
    );
    plan.acting_as = acting_as;
    Ok((action, plan))
}

/// Every account: offered with `--any-account` alone, **not listed is not
/// there**.
fn every(name: &str, args: &Map<String, Value>, offer: Offer<'_>) -> Result<Found, Unplannable> {
    if !offer.accounts {
        return Err(Unplannable::NoSuchTool(name.into()));
    }
    no_more(args, &[])?;
    Ok(case::new::<api::accounts::SignOut>(
        api::accounts::sign_out::Request {
            leaving: Leaving::All,
        },
        Shape::Whole,
    ))
}
