use serde_json::{Map, Value};
use snob_engine::api;
use snob_engine::api::accounts::sign_in::{Place, Says};

use crate::answer::document::{self, Shape};
use crate::login::{DEFAULT_WAIT, MOST_WAIT};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Run, Unplannable, acting_name, case, echoed, no_more};

pub const LISTED: Listed = Listed::answering(output);

fn output() -> Value {
    let mut schema = document::schema::<snob_core::doc::accounts::SignedIn>();
    if let Some(Value::Array(shapes)) = schema.get_mut("anyOf") {
        shapes.push(crate::login::waiting_schema());
    }
    schema
}

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == crate::login::TOOL).then(|| planned(args, offer))
}

fn planned(args: &Map<String, Value>, offer: Offer<'_>) -> Result<Found, Unplannable> {
    no_more(args, &["account", "wait_seconds"])?;
    let named = match args.get("account") {
        None | Some(Value::Null) => None,
        Some(Value::String(given)) => Some(acting_name(given).ok_or_else(|| {
            "account is the username or the pk of an account signed in here, as snob_accounts \
             or snob_status says it"
                .to_string()
        })?),
        Some(other) => {
            return Err(format!("account {} is not a username or a pk", echoed(other)).into());
        }
    };
    let renewing = match (offer.pinned, named) {
        (Some(pinned), Some(named)) if named != pinned => {
            return Err(Unplannable::Invalid(format!(
                "this server was started for the account {pinned} and signs in as no other"
            )));
        }
        (Some(pinned), _) => Some(pinned.to_string()),
        (None, named) => named,
    };
    let wait = match args.get("wait_seconds") {
        None | Some(Value::Null) => DEFAULT_WAIT,
        Some(given) => given
            .as_u64()
            .filter(|seconds| *seconds <= MOST_WAIT)
            .ok_or_else(|| format!("wait_seconds is a whole number from 0 to {MOST_WAIT}"))?,
    };
    let (action, mut plan) = case::new::<api::accounts::SignIn>(
        api::accounts::sign_in::Request {
            renewing,
            place: Place::Window,
            browser: None,
            user_agent: None,
            says: Says::default(),
        },
        Shape::Whole,
    );
    plan.run = Run::SignIn { wait };
    Ok((action, plan))
}
