#[cfg(any(test, feature = "fixtures"))]
use std::sync::Arc;
#[cfg(any(test, feature = "fixtures"))]
use std::time::Duration;

use anyhow::Result;
#[cfg(any(test, feature = "fixtures"))]
use snob_core::budget::RateBudget;
use snob_core::{Epoch, EpochMs, Pk};

use super::app::{Held, held_in, standing};
use crate::store::paths::{AccountPaths, AppPaths};

pub use crate::store::db::answers::AnswersDay;
pub use crate::store::db::rate_budget::{
    BucketState, BudgetState, CooldownRecord, DAILY_EMISSION_MS,
};

pub fn state_of(paths: &AccountPaths, now: EpochMs) -> Result<BudgetState> {
    let (_, budget) = standing(paths, now)?;
    Ok(budget)
}

pub fn held_until(paths: &AccountPaths, now: EpochMs) -> Result<Option<Held>> {
    let (_, budget) = standing(paths, now)?;
    Ok(held_in(&budget, paths, now))
}

pub fn paused_until(paths: &AppPaths, pk: Pk) -> Option<Epoch> {
    let account = paths.account(pk);
    let now = snob_core::clock::now_ms();
    let (_, budget) = standing(&account, now).ok()?;
    held_in(&budget, &account, now).map(|held| held.until_ms.to_epoch())
}

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn rate_budget_for_test(account: &AccountPaths) -> Result<Arc<dyn RateBudget>> {
    let _schema = crate::store::db::Store::open(account)?;
    Ok(Arc::new(
        crate::store::db::rate_budget::SqliteRateBudget::open(account)?,
    ))
}

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn start_cooldown_for_test(
    account: &AccountPaths,
    reason: &str,
    length: Duration,
) -> Result<()> {
    let _schema = crate::store::db::Store::open(account)?;
    crate::store::db::rate_budget::SqliteRateBudget::open(account)?
        .start_cooldown(reason, length)?;
    Ok(())
}

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn cooldown_for_test(account: &AccountPaths) -> Result<Option<EpochMs>> {
    let Some(_) = crate::store::db::Store::read_existing(account)? else {
        return Ok(None);
    };
    let budget = crate::store::db::rate_budget::SqliteRateBudget::open(account)?;
    Ok(budget.cooldown()?)
}

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn seed_session_cooldown_for_test(
    account: &AccountPaths,
    until_ms: EpochMs,
    set_at_ms: EpochMs,
    reason: &str,
    strikes: i64,
) -> Result<()> {
    let store = crate::store::db::Store::open(account)?;
    store.conn().execute(
        "INSERT OR REPLACE INTO cooldowns (scope, until_ms, set_at_ms, reason, strikes)
         VALUES ('session', ?1, ?2, ?3, ?4)",
        (until_ms.get(), set_at_ms.get(), reason, strikes),
    )?;
    Ok(())
}

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn clear_session_cooldown_for_test(account: &AccountPaths) -> Result<()> {
    let store = crate::store::db::Store::open(account)?;
    store
        .conn()
        .execute("DELETE FROM cooldowns WHERE scope = 'session'", [])?;
    Ok(())
}

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn sitting_for_test(account: &AccountPaths) -> Result<Option<snob_core::budget::Sitting>> {
    let store = crate::store::db::Store::open(account)?;
    Ok(crate::store::db::rate_budget::sitting(store.conn())?)
}
