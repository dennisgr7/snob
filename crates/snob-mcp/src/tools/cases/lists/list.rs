//! `snob_list`: a list or a crossing, the use case `api::lists::List` as
//! the command line reads it. **A walk runs as a job**, the command of the
//! same list in a process of its own, which the call waits for a while and
//! then names; what the walk needs before it starts, a yes for another
//! account's list or to read past the day's accounts, is the use case's to
//! say (`ahead`). With `mode: "stored"`, and for a page past the first, it
//! is `api::lists::StoredList`; with `dry_run`, `api::lists::DryRun`.

use serde_json::{Map, Value};
use snob_core::doc::lists::ListAsk;
use snob_engine::api;

use super::Mode;
use crate::answer::document::Shape;
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, count, echoed, no_more, offset};

/// Its answer is a page of accounts, the job that walks them or an
/// estimate, as the call asks: no one document.
pub const LISTED: Listed = Listed::NOTHING;

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_list").then(|| planned(args).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>) -> Result<Found, String> {
    no_more(
        args,
        &[
            "list",
            "account",
            "mode",
            "max_age",
            "same_day",
            "hide",
            "only",
            "limit",
            "max_pages",
            "dry_run",
            "offset",
            "wait_seconds",
        ],
    )?;
    let not_a_list = |given: &dyn std::fmt::Display| {
        format!(
            "list {} is not followers, following, unfollowers, fans or friends",
            echoed(given)
        )
    };
    let ask = match args.get("list") {
        None | Some(Value::Null) => return Err("\"list\" is required".into()),
        Some(Value::String(given)) => ListAsk::ALL
            .into_iter()
            .find(|ask| ask.as_str() == given)
            .ok_or_else(|| not_a_list(given))?,
        Some(other) => return Err(not_a_list(other)),
    };
    let common = super::common(args)?;
    let target = account(args, false)?;
    let offset = offset(args)?;
    let limit = count(args, "limit")?
        .map(|n| usize::try_from(n).map_err(|_| "limit is too large".to_string()))
        .transpose()?;
    if common.dry_run {
        if offset > 0 {
            return Err("offset does not go with dry_run".into());
        }
        if limit.is_some() {
            return Err("dry_run estimates a walk; it takes no limit".into());
        }
        return Ok(super::dry_run::found(
            api::lists::dry_run::Walks::List(ask),
            common.walk(target),
        ));
    }

    let shape = Shape::Paged {
        rows: None,
        offset,
        limit,
        brief: false,
    };
    // A page past the first walks nothing, whatever the mode: it is handed
    // back from what the call for the first page read, or else from what
    // is stored; a walk given `max_pages` may have stopped short, which is
    // not stored as a whole list, so its pages are only ever the held ones.
    if offset > 0 {
        let mut first = args.clone();
        first.remove("offset");
        let (action, mut plan) = case::held_as(
            super::stored_list::found(ask, target, common.filter, shape),
            planned(&first)?,
        );
        if let Some(page) = &mut plan.page {
            page.held_only = common.max_pages.is_some();
        }
        return Ok((action, plan));
    }
    if common.mode == Mode::Stored {
        return Ok(super::stored_list::found(ask, target, common.filter, shape));
    }

    let mut line = common.line(ask.as_str(), target.as_deref());
    if let Some((age, _)) = &common.max_age {
        line.push(format!("--max-age={age}"));
    }
    if common.same_day {
        line.push("--same-day".into());
    }
    if let Some(pages) = common.max_pages {
        line.extend(["--max-pages".to_string(), pages.to_string()]);
    }
    let request = api::lists::list::Request {
        ask,
        walk: common.walk(target),
        filter: common.filter.clone(),
        is: None,
    };
    let walked = case::walked::<api::lists::List>(request, shape, line, common.wait);
    // A refresh is held where its later pages look: where the same walk
    // without it is.
    if common.mode == Mode::Refresh {
        let mut auto = args.clone();
        auto.remove("mode");
        return Ok(case::held_as(walked, planned(&auto)?));
    }
    Ok(walked)
}
