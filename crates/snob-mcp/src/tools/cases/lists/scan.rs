//! `snob_scan`: both lists read once and crossed, as a job. Its dry run is
//! the use case `api::lists::DryRun`; the scan itself is still its tool's
//! legacy arm (`tools/lists.rs`).

use serde_json::{Map, Value};
use snob_engine::api;

use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable, account, flag, no_more};

/// The call as its use case, when it is this file's tool and has moved onto
/// one; `None` leaves it to the tool's legacy arm.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_scan" && flag(args, "dry_run") == Ok(true))
        .then(|| priced(args).map_err(Unplannable::from))
}

fn priced(args: &Map<String, Value>) -> Result<Found, String> {
    no_more(
        args,
        &[
            "account",
            "mode",
            "max_pages",
            "max_age",
            "same_day",
            "hide",
            "only",
            "dry_run",
            "wait_seconds",
        ],
    )?;
    let common = super::common(args)?;
    let target = account(args, false)?;
    Ok(super::dry_run::found(
        api::lists::dry_run::Walks::Scan,
        common.walk(target),
    ))
}
