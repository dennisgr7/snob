//! `snob_changes`: who came, went and was renamed between two captures of a
//! list, the use case `api::history::Changes`, each list of accounts cut to
//! what an answer holds.

use jiff::tz::AmbiguousOffset;
use serde_json::{Map, Value};
use snob_core::Epoch;
use snob_engine::actions::history::Pick;
use snob_engine::api;

use crate::answer::document::{Bound, Shape};
use crate::tools::cases::{Found, Listed};
use crate::tools::{Offer, Unplannable, account, case, count, echoed, no_more};

/// Its answer is the changes with each list of accounts cut short and
/// counted, not their whole document.
pub const LISTED: Listed = Listed::NOTHING;

/// The call as its use case, when it is this file's tool.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    (name == "snob_changes")
        .then(|| planned(args, snob_core::clock::now()).map_err(Unplannable::from))
}

fn planned(args: &Map<String, Value>, now: Epoch) -> Result<Found, String> {
    no_more(args, &["account", "list", "since", "from", "to"])?;
    let target = account(args, false)?;
    let list = super::list(args)?;
    let since = match args.get("since") {
        None | Some(Value::Null) => None,
        Some(Value::String(since)) => Some(since_when(since, now)?),
        Some(other) => {
            return Err(format!(
                "since {} is not a date or a duration",
                echoed(other)
            ));
        }
    };
    let capture = |key: &str| -> Result<Option<i64>, String> {
        count(args, key)?
            .map(|id| i64::try_from(id).map_err(|_| format!("{key} is too large")))
            .transpose()
    };
    let (from, to) = (capture("from")?, capture("to")?);
    if since.is_some() && (from.is_some() || to.is_some()) {
        return Err("since does not go with from or to".into());
    }
    let pick = match (from, to) {
        (Some(from), to) => Pick::Between { from, to },
        (None, Some(to)) => Pick::UpTo(to),
        (None, None) => since.map_or(Pick::Newest, Pick::Since),
    };
    Ok(case::new::<api::history::Changes>(
        api::history::changes::Request { target, list, pick },
        Shape::Bounded(Bound::Changes),
    ))
}

/// The moment `since` names, as the command line's `--since` reads it: a
/// day (`2026-11-01`), from its first instant here, or a length of time
/// back from `now` (`7d`, `12h`).
fn since_when(since: &str, now: Epoch) -> Result<Epoch, String> {
    let Ok(day) = jiff::civil::Date::strptime("%Y-%m-%d", since) else {
        let ago = snob_core::duration::parse(since).map_err(|_| {
            format!(
                "{} is neither a date (2026-11-01) nor a duration (7d, 12h)",
                echoed(since)
            )
        })?;
        return Ok(now - ago);
    };
    let midnight = day.to_datetime(jiff::civil::Time::midnight());
    let local = jiff::tz::TimeZone::system().to_ambiguous_timestamp(midnight);
    let first = match local.offset() {
        AmbiguousOffset::Gap { .. } => None,
        _ => local.earlier().ok(),
    };
    // A midnight the clocks jump over is UTC's.
    Ok(Epoch::new(first.map_or_else(
        || day.duration_since(jiff::civil::date(1970, 1, 1)).as_secs(),
        |instant| instant.as_second(),
    )))
}
