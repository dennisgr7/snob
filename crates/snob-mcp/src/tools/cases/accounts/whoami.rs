//! `snob_whoami`: whose session is stored here and whether Instagram still takes it.

use serde_json::{Map, Value};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Spends, Unplannable, case, flag, no_more};

/// It answers with the whoami document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::whoami::Whoami>);

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_whoami").then(|| planned(args))
}

/// **Offline it reaches nothing**, so it takes no permit of a call that
/// reaches Instagram.
fn planned(args: &Map<String, Value>) -> Result<Found, Unplannable> {
    no_more(args, &["offline"])?;
    let offline = flag(args, "offline")?;
    let (action, mut plan) = case::new::<api::accounts::Whoami>(
        api::accounts::whoami::Request { offline },
        Shape::Whole,
    );
    if offline {
        plan.spends = Spends::Nothing;
    }
    Ok((action, plan))
}
