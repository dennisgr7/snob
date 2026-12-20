use std::time::Duration;

use snob_core::EpochMs;
use snob_core::clock::now_ms;
use snob_core::telemetry::{Event, Front, OfferAfter, OfferAnswer};

use crate::store::paths::AppPaths;
use crate::store::telemetry::{Meta, Telemetry};

pub const SUGGEST_EVERY: Duration = Duration::from_secs(24 * 3600);

pub fn pending(paths: &AppPaths) -> Option<OfferAfter> {
    let store = Telemetry::open_existing(paths).ok().flatten()?;
    let token = store.token(Meta::Offer).ok().flatten()?;
    OfferAfter::parse(&token)
}

pub fn due(paths: &AppPaths, front: Front) -> Option<OfferAfter> {
    let store = Telemetry::open_existing(paths).ok().flatten()?;
    let after = OfferAfter::parse(&store.token(Meta::Offer).ok().flatten()?)?;
    match store.moment(Meta::OfferShown(front)) {
        Ok(None) => Some(after),
        _ => None,
    }
}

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

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn seed_for_test(paths: &AppPaths, after: OfferAfter) -> anyhow::Result<()> {
    if let Some(store) = Telemetry::open(paths)? {
        raise(&store, after, now_ms());
    }
    Ok(())
}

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
                super::flush(super::FINISH_WAIT);
            }
            suggested
        }
    }
}

pub fn changes() -> tokio::sync::watch::Receiver<u64> {
    super::offers()
}
