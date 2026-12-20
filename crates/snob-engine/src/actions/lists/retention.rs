use crate::store::db::{Store, watch as store};
use crate::store::paths::AccountPaths;
use snob_core::Epoch;

pub(crate) fn settle(db: &Store, at: Epoch) -> usize {
    match store::prune(db.conn(), at) {
        Ok(swept) => {
            if swept.captures > 0 {
                tracing::debug!(
                    removed = swept.captures,
                    "expired what nothing needs any more"
                );
            }
            swept.given_up
        }
        Err(e) => {
            tracing::warn!(error = %e, "old captures could not be expired");
            0
        }
    }
}

pub(crate) fn settle_daily(db: &Store) {
    const KEY: &str = "settled_at";
    const A_DAY: i64 = 24 * 3_600;

    let now = snob_core::clock::now();
    let last = db
        .remembered(KEY)
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .map_or(Epoch::default(), Epoch::new);
    if now - last < A_DAY {
        return;
    }

    let _ = settle(db, now);
    if let Err(e) = db.remember(KEY, &now.to_string()) {
        tracing::debug!(error = %e, "when retention last ran could not be recorded");
    }
}

pub fn settle_account(paths: &AccountPaths, at: Epoch) -> usize {
    match Store::open_existing(paths) {
        Ok(Some(db)) => settle(&db, at),
        Ok(None) => 0,
        Err(e) => {
            tracing::warn!(error = %e, "the database could not be opened to settle it");
            0
        }
    }
}
