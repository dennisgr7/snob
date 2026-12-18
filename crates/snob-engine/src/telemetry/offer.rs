//! The export offered to the person after a failure or a crash: raised by
//! the writer when it writes one worth it (or a panic's record left by a
//! process that did not live to), kept in the telemetry file so whichever
//! front starts next can make it.
//!
//! **Each front shows an offer once** ([`due`], [`shown`]): the terminal's
//! line is a mention, not an answer, and leaves it for the app. **It is
//! cleared** when the person exports from any front or says "Not now"
//! ([`answered`]), or once what raised it has left the file (the sweep,
//! `store::telemetry`). **A person who answered is not asked again for a
//! failure within [`SUGGEST_EVERY`]** ([`raise`]); a crash is always
//! offered. A front that suggests an export after a failure it saw does so
//! at most once a day ([`suggest_after`]).

use std::time::Duration;

use snob_core::EpochMs;
use snob_core::clock::now_ms;
use snob_core::telemetry::{Event, Front, OfferAfter, OfferAnswer};

use crate::store::paths::AppPaths;
use crate::store::telemetry::{Meta, Telemetry};

/// How often a front suggests an export after a failure, at most, and how
/// long after an answer a failure raises none: a person who failed twice in
/// an hour has heard it.
pub const SUGGEST_EVERY: Duration = Duration::from_secs(24 * 3600);

/// The export waiting to be offered, if any.
pub fn pending(paths: &AppPaths) -> Option<OfferAfter> {
    let store = Telemetry::open_existing(paths).ok().flatten()?;
    let token = store.token(Meta::Offer).ok().flatten()?;
    OfferAfter::parse(&token)
}

/// The export waiting that `front` has yet to show.
pub fn due(paths: &AppPaths, front: Front) -> Option<OfferAfter> {
    let store = Telemetry::open_existing(paths).ok().flatten()?;
    let after = OfferAfter::parse(&store.token(Meta::Offer).ok().flatten()?)?;
    match store.moment(Meta::OfferShown(front)) {
        Ok(None) => Some(after),
        _ => None,
    }
}

/// Records that `front` showed the export waiting, and keeps that it did:
/// it does not show it again. The offer stays for the other fronts.
pub fn shown(paths: &AppPaths, front: Front) {
    let Some(after) = due(paths, front) else {
        return;
    };
    super::record(Event::Offer {
        after,
        answer: OfferAnswer::Shown,
    });
    if let Ok(Some(store)) = Telemetry::open_existing(paths)
        && let Err(e) = store.set_moment(Meta::OfferShown(front), now_ms())
    {
        tracing::debug!(error = %e, "that the offer was shown was not kept");
    }
}

/// Records the person's `answer` to the export offered. An export or a
/// "Not now" clears it on every front; [`OfferAnswer::Shown`] is
/// [`shown`]'s, which knows the front.
pub fn answered(paths: &AppPaths, answer: OfferAnswer) {
    let Some(after) = pending(paths) else {
        return;
    };
    super::record(Event::Offer { after, answer });
    if answer == OfferAnswer::Shown {
        return;
    }
    if let Ok(Some(store)) = Telemetry::open_existing(paths) {
        if let Err(e) = store.set_moment(Meta::AnsweredMs, now_ms()) {
            tracing::debug!(error = %e, "that the offer was answered was not kept");
        }
        if let Err(e) = store.forget_the_offer() {
            tracing::debug!(error = %e, "the offer was not cleared");
        }
    }
}

/// Keeps `after`, raised by what was recorded `at`, as the export to offer.
/// A crash is never replaced by less. The same offer raised again is the
/// one already kept, now ending `at`: a front that showed it does not show
/// it again. Another one is new to every front. A failure recorded less
/// than [`SUGGEST_EVERY`] after the person answered an offer raises none
/// (a crash always does). Whether it was kept.
pub(super) fn raise(store: &Telemetry, after: OfferAfter, at: EpochMs) -> bool {
    if after != OfferAfter::Crash
        && let Ok(Some(answered)) = store.moment(Meta::AnsweredMs)
    {
        let every = i64::try_from(SUGGEST_EVERY.as_millis()).unwrap_or(i64::MAX);
        if at.get().saturating_sub(answered.get()) < every {
            return false;
        }
    }
    let kept = store
        .token(Meta::Offer)
        .ok()
        .flatten()
        .and_then(|token| OfferAfter::parse(&token));
    if kept == Some(OfferAfter::Crash) && after != OfferAfter::Crash {
        return false;
    }
    let kept_at = store.moment(Meta::OfferMs).ok().flatten();
    let kept = (|| {
        if kept != Some(after) {
            store.forget_the_offer()?;
            store.set_token(Meta::Offer, Some(after.as_str()))?;
        }
        store.set_moment(Meta::OfferMs, kept_at.map_or(at, |kept_at| kept_at.max(at)))
    })();
    if let Err(e) = &kept {
        tracing::debug!(error = %e, "the offer was not kept");
    }
    kept.is_ok()
}

/// Keeps `after` as the export to offer, as a failure worth one would:
/// for the pictures of the question that offers it.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn seed_for_test(paths: &AppPaths, after: OfferAfter) -> anyhow::Result<()> {
    if let Some(store) = Telemetry::open(paths)? {
        raise(&store, after, now_ms());
    }
    Ok(())
}

/// Whether `front` is to suggest an export after `error` ended what a
/// person watched: this process records, what it recorded is in the file,
/// `error` is worth it (`super::worth_offering`), and none was suggested in
/// the last [`SUGGEST_EVERY`]. Keeps that one is, and that `front` showed
/// the offer the error raised.
pub fn suggest_after(error: &anyhow::Error, front: Front) -> bool {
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
        _ => {
            let suggested = store.set_moment(Meta::SuggestedMs, now).is_ok();
            if suggested {
                shown(&paths, front);
                // The process is ending: its `finish` has written already.
                super::flush(super::FINISH_WAIT);
            }
            suggested
        }
    }
}

/// A new value each time this process raises an offer: what a front with a
/// screen watches to make it at once.
pub fn changes() -> tokio::sync::watch::Receiver<u64> {
    super::offers()
}
