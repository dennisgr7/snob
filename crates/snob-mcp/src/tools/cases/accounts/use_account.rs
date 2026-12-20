use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, acting_name, case, echoed, no_more};

pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::accounts::Used>);

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_account_use").then(|| planned(name, args, offer))
}

fn planned(name: &str, args: &Map<String, Value>, offer: Offer<'_>) -> Result<Found, Unplannable> {
    if !offer.accounts {
        return Err(Unplannable::NoSuchTool(name.into()));
    }
    no_more(args, &["account"])?;
    let target = match args.get("account") {
        None | Some(Value::Null) => return Err("\"account\" is required".to_string().into()),
        Some(Value::String(given)) => acting_name(given).ok_or_else(|| {
            "account is a username or a pk, as snob_accounts lists it".to_string()
        })?,
        Some(other) => {
            return Err(format!("account {} is not a username or a pk", echoed(other)).into());
        }
    };
    Ok(case::new::<api::accounts::UseAccount>(
        api::accounts::use_account::Request { target },
        Shape::Whole,
    ))
}
