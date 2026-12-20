use serde_json::{Map, Value};
use snob_engine::api;

use super::Mode;
use crate::answer::document::{Bound, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, no_more};

pub const LISTED: Listed = Listed::NOTHING;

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
