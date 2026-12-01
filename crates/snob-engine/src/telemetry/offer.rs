//! The export offered to the person after a failure or a crash: raised by
//! the writer when it writes one worth it (or a panic's record left by a
//! process that did not live to), kept in the telemetry file so whichever
//! front starts next can make it, and cleared once the person answers.

use snob_core::telemetry::{Event, OfferAfter, OfferAnswer};

use crate::store::paths::AppPaths;
use crate::store::telemetry::{Meta, Telemetry};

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

/// A new value each time this process raises an offer: what a front with a
/// screen watches to make it at once.
pub fn changes() -> tokio::sync::watch::Receiver<u64> {
    super::offers()
}
