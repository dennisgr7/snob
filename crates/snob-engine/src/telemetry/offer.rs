//! The export offered to the person after a failure or a crash: raised by
//! the writer when it writes one worth it (or a panic's record left by a
//! process that did not live to), kept in the telemetry file so whichever
//! front starts next can make it, and cleared once the person answers.
//! A front that can only say it ([`made`]) clears it as it does, and one
//! that suggests an export after a failure it saw does so at most once a
//! day ([`suggest_after`]).

use std::time::Duration;

use snob_core::clock::now_ms;
use snob_core::telemetry::{Event, OfferAfter, OfferAnswer};

use crate::store::paths::AppPaths;
use crate::store::telemetry::{Meta, Telemetry};

/// How often a front suggests an export after a failure, at most: a person
/// who failed twice in an hour has heard it.
pub const SUGGEST_EVERY: Duration = Duration::from_secs(24 * 3600);

/// The export waiting to be offered, if any.
pub fn pending(paths: &AppPaths) -> Option<OfferAfter> {
    let store = Telemetry::open_existing(paths).ok().flatten()?;
    let token = store.token(Meta::Offer).ok().flatten()?;
    OfferAfter::parse(&token)
}

/// Records the person's `answer` to the export offered, and clears the
/// offer unless it was only shown.
pub fn answered(paths: &AppPaths, answer: OfferAnswer) {
    let Some(after) = pending(paths) else {
        return;
    };
    super::record(Event::Offer { after, answer });
    if answer == OfferAnswer::Shown {
        return;
    }
    if let Ok(Some(store)) = Telemetry::open_existing(paths)
        && let Err(e) = store.set_token(Meta::Offer, None)
    {
        tracing::debug!(error = %e, "the offer was not cleared");
    }
}

/// Records that the offer waiting was made where it cannot be answered (a
/// line on a terminal), and clears it: it is not made again.
pub fn made(paths: &AppPaths) {
    let Some(after) = pending(paths) else {
        return;
    };
    super::record(Event::Offer {
        after,
        answer: OfferAnswer::Shown,
    });
    if let Ok(Some(store)) = Telemetry::open_existing(paths)
        && let Err(e) = store.set_token(Meta::Offer, None)
    {
        tracing::debug!(error = %e, "the offer was not cleared");
    }
}

/// Whether to suggest an export after `error` ended what a person watched:
/// this process records, what it recorded is in the file, `error` is worth
/// it (`super::worth_offering`), and none was suggested in the last
/// [`SUGGEST_EVERY`]. Keeps that one is.
pub fn suggest_after(error: &anyhow::Error) -> bool {
    if !super::enabled() || !super::worth_offering(error) {
        return false;
    }
    let Some(paths) = super::recording_into() else {
        return false;
    };
    let Ok(Some(store)) = Telemetry::open_existing(&paths) else {
        return false;
    };
    let now = now_ms();
    let every = i64::try_from(SUGGEST_EVERY.as_millis()).unwrap_or(i64::MAX);
    match store.moment(Meta::SuggestedMs) {
        Ok(Some(at)) if at <= now && now - at < every => false,
        Err(_) => false,
        _ => store.set_moment(Meta::SuggestedMs, now).is_ok(),
    }
}

/// A new value each time this process raises an offer: what a front with a
/// screen watches to make it at once.
pub fn changes() -> tokio::sync::watch::Receiver<u64> {
    super::offers()
}
