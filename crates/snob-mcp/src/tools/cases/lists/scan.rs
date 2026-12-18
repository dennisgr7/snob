//! `snob_scan`: both lists of an account read as one moment and crossed, the
//! use case `api::lists::Scan` as the command line reads it. **A scan that
//! may walk runs as a job**, the `scan` command in a process of its own; what
//! it needs before it starts, a yes for another account's lists or to read
//! past the day's accounts, is the use case's to say (`ahead`). With `mode:
//! "stored"` it is `api::lists::StoredScan`; with `dry_run`,
//! `api::lists::DryRun`.

use serde_json::{Map, Value};
use snob_engine::api;

use super::Mode;
use crate::answer::document::{Bound, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, no_more};

/// Its answer is the scan, the job that walks it or an estimate, as the
/// call asks: no one document.
pub const LISTED: Listed = Listed::NOTHING;

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_scan").then(|| planned(args).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>) -> Result<Found, String> {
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
    if common.dry_run {
        return Ok(super::dry_run::found(
            api::lists::dry_run::Walks::Scan,
            common.walk(target),
        ));
    }
    if common.mode == Mode::Stored {
        return Ok(super::stored_scan::found(target, common.filter));
    }

    let mut line = common.line("scan", target.as_deref());
    if let Some(pages) = common.max_pages {
        line.extend(["--max-pages".to_string(), pages.to_string()]);
    }
    if let Some((age, _)) = &common.max_age {
        line.push(format!("--max-age={age}"));
    }
    if common.same_day {
        line.push("--same-day".into());
    }
    let request = api::lists::scan::Request {
        walk: common.walk(target),
        filter: common.filter.clone(),
    };
    Ok(case::walked::<api::lists::Scan>(
        request,
        Shape::Bounded(Bound::Scan),
        line,
        common.wait,
    ))
}
