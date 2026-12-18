//! `snob_fetch`: one file from Instagram's CDN, the use case
//! `api::media::Fetch`, **offered only by a server given a directory and
//! saved into it and no other**. Any address that is no file on the CDN is
//! refused before anything is sent, and the answer names the file, never
//! where it is on this computer.

use std::path::PathBuf;

use serde_json::{Map, Value};
use snob_engine::actions::fetch::{self, To};
use snob_engine::api;

use crate::answer::document::{self, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, case, echoed, no_more};

/// It answers with the fetched file's document.
pub const LISTED: Listed = Listed::answering(document::schema::<snob_core::doc::media::Fetched>);

/// The call as its use case, when it is this file's tool and the server
/// offers it.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    let directory = offer.downloads.filter(|_| name == "snob_fetch")?;
    Some(planned(args, directory).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>, directory: &str) -> Result<Found, String> {
    no_more(args, &["address"])?;
    let address = match args.get("address") {
        Some(Value::String(address)) => address,
        Some(other) => return Err(format!("address {} is not a string", echoed(other))),
        None => return Err("address is required".into()),
    };
    let url = fetch::checked(address).map_err(|_| {
        format!(
            "address {} is not a file on Instagram's CDN",
            echoed(address)
        )
    })?;
    Ok(case::new::<api::media::Fetch>(
        api::media::fetch::Request {
            url: url.to_string(),
            to: To::Dir(PathBuf::from(directory)),
            user_agent: None,
        },
        Shape::Whole,
    ))
}
