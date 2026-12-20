use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use snob_core::EpochMs;
use snob_core::Pk;
use snob_core::budget::{
    AnswerTime, Brake, RateBudget, RateBudgetError, Sitting, SittingRule, common_brake,
};
use snob_core::clock::now_ms;

use super::StoreError;
use super::shared::Shared;
use crate::store::paths::AccountPaths;

fn budget_err<E: std::fmt::Display>(e: E) -> RateBudgetError {
    RateBudgetError(e.to_string())
}

const DAY_MS: i64 = 86_400_000;
const SESSION_SCOPE: &str = "session";

pub const PACE_EMISSION_MS: i64 = 3_830;
pub const PACE_BURST_MS: i64 = PACE_EMISSION_MS * 20;

pub const DAILY_EMISSION_MS: i64 = 43_200;
pub const DAILY_BURST_MS: i64 = 86_400_000;

const WRITE_EMISSION_MS: i64 = 900_000;

const WRITE_BURST_MS: i64 = WRITE_EMISSION_MS * 2;

pub const WRITES_IN_A_DAY: u32 = (DAY_MS / WRITE_EMISSION_MS) as u32 + 3;

#[derive(Clone, Copy)]
struct Bucket {
    name: &'static str,
    emission: i64,
    burst: i64,
}

const PACE: Bucket = Bucket {
    name: "pace",
    emission: PACE_EMISSION_MS,
    burst: PACE_BURST_MS,
};
const DAILY: Bucket = Bucket {
    name: "daily",
    emission: DAILY_EMISSION_MS,
    burst: DAILY_BURST_MS,
};
const WRITES: Bucket = Bucket {
    name: "writes",
    emission: WRITE_EMISSION_MS,
    burst: WRITE_BURST_MS,
};

pub(crate) const CLOCK_SKEW_TOLERANCE_MS: i64 = 5_000;

const MAX_COOLDOWN_MS: i64 = 24 * 3600 * 1000;

const IGNORE_COOLDOWN_ENV: &str = "SNOB_IGNORE_COOLDOWN";

pub(crate) fn ignoring_cooldowns() -> bool {
    std::env::var(IGNORE_COOLDOWN_ENV).is_ok_and(|value| is_affirmative(&value))
}

fn is_affirmative(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn decide(tat: EpochMs, now: EpochMs, emission: i64, burst: i64) -> (EpochMs, i64) {
    let tat = tat.max(now);
    let wait = ((tat - Duration::from_millis(burst as u64)) - now).max(0);
    (tat + Duration::from_millis(emission as u64), wait)
}

pub struct SqliteRateBudget {
    conn: std::sync::Mutex<Connection>,
    shared: Option<(Pk, std::sync::Mutex<Shared>)>,
}

impl SqliteRateBudget {
    pub fn open(paths: &AccountPaths) -> Result<Self, StoreError> {
        let conn = Connection::open(paths.db_file())?;
        super::configure(&conn)?;

        conn.pragma_update(None, "synchronous", "FULL")?;
        let shared = match Shared::open(paths) {
            Ok(shared) => Some((paths.pk(), std::sync::Mutex::new(shared))),
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "shared.db could not be opened; this account's push-backs will not brake the others"
                );
                None
            }
        };
        Ok(Self {
            conn: std::sync::Mutex::new(conn),
            shared,
        })
    }

    #[cfg(test)]
    fn over(conn: Connection) -> Self {
        Self {
            conn: std::sync::Mutex::new(conn),
            shared: None,
        }
    }

    fn brake_at(&self, now: EpochMs) -> Result<Option<Brake>, RateBudgetError> {
        let Some((_, shared)) = &self.shared else {
            return Ok(None);
        };
        let pushbacks = shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pushbacks(now)
            .map_err(budget_err)?;
        Ok(common_brake(&pushbacks, now))
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn reserve_bucket(
        tx: &rusqlite::Transaction<'_>,
        bucket: Bucket,
        now: EpochMs,
    ) -> Result<i64, RateBudgetError> {
        let (stored, reset) = Self::stored_tat(tx, bucket, now)?;
        if reset {
            tracing::warn!(
                bucket = bucket.name,
                "the system clock went backwards; budget reset"
            );
        }
        let (new_tat, wait) = decide(stored, now, bucket.emission, bucket.burst);

        tx.execute(
            "INSERT INTO rate_budget (bucket, tat_ms, emission_ms, burst_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(bucket) DO UPDATE SET
                 tat_ms = excluded.tat_ms,
                 emission_ms = excluded.emission_ms,
                 burst_ms = excluded.burst_ms,
                 updated_at_ms = excluded.updated_at_ms",
            params![
                bucket.name,
                new_tat.get(),
                bucket.emission,
                bucket.burst,
                now.get()
            ],
        )
        .map_err(budget_err)?;

        Ok(wait)
    }

    fn reserve_buckets(&self, write: bool) -> Result<Duration, RateBudgetError> {
        let now = now_ms();

        let mut conn = self.conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(budget_err)?;

        let mut wait =
            Self::reserve_bucket(&tx, PACE, now)?.max(Self::reserve_bucket(&tx, DAILY, now)?);
        if write {
            wait = wait.max(Self::reserve_bucket(&tx, WRITES, now)?);
        }

        tx.commit().map_err(budget_err)?;

        Ok(Duration::from_millis(wait.max(0) as u64))
    }

    fn longest_wait(&self, buckets: &[Bucket]) -> Result<Duration, RateBudgetError> {
        let now = now_ms();
        let conn = self.conn();
        let mut wait = 0;
        for &bucket in buckets {
            let (tat, _) = Self::stored_tat(&conn, bucket, now)?;
            wait = wait.max(decide(tat, now, bucket.emission, bucket.burst).1);
        }
        Ok(Duration::from_millis(wait.max(0) as u64))
    }

    fn stored_tat(
        conn: &Connection,
        bucket: Bucket,
        now: EpochMs,
    ) -> Result<(EpochMs, bool), RateBudgetError> {
        let row: Option<(EpochMs, EpochMs)> = conn
            .query_row(
                "SELECT tat_ms, updated_at_ms FROM rate_budget WHERE bucket = ?1",
                params![bucket.name],
                |row| Ok((EpochMs::new(row.get(0)?), EpochMs::new(row.get(1)?))),
            )
            .optional()
            .map_err(budget_err)?;
        Ok(match row {
            Some((_, updated))
                if now + Duration::from_millis(CLOCK_SKEW_TOLERANCE_MS as u64) < updated =>
            {
                (now, true)
            }
            Some((tat, _)) => (tat, false),
            None => (now, false),
        })
    }

    fn bucket_state(
        conn: &Connection,
        bucket: Bucket,
        now: EpochMs,
    ) -> Result<BucketState, RateBudgetError> {
        let Bucket {
            emission, burst, ..
        } = bucket;
        let tat = Self::stored_tat(conn, bucket, now)?.0.max(now);
        let room = now.get() + burst - tat.get();
        let left = if room < 0 { 0 } else { room / emission + 1 };
        let wait = decide(tat, now, emission, burst).1;
        Ok(BucketState {
            left: u32::try_from(left).unwrap_or(u32::MAX),
            most: u32::try_from(burst / emission + 1).unwrap_or(u32::MAX),
            free_at: now + Duration::from_millis(wait.max(0) as u64),
        })
    }

    fn accounts_ceiling(conn: &Connection, now: EpochMs) -> Result<u64, RateBudgetError> {
        let last_push_back = Self::last_cooldown(conn)?.map(|c| c.set_at);
        Ok(u64::from(snob_core::budget::accounts_per_day(
            last_push_back,
            now,
        )))
    }

    fn last_cooldown(conn: &Connection) -> Result<Option<CooldownRecord>, RateBudgetError> {
        conn.query_row(
            "SELECT until_ms, set_at_ms, reason, strikes FROM cooldowns WHERE scope = ?1",
            params![SESSION_SCOPE],
            |row| {
                Ok(CooldownRecord {
                    until: EpochMs::new(row.get(0)?),
                    set_at: EpochMs::new(row.get(1)?),
                    reason: row.get(2)?,
                    strikes: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(budget_err)
    }

    fn accounts_read_today(
        conn: &Connection,
        now: EpochMs,
    ) -> Result<Vec<(i64, u64)>, RateBudgetError> {
        let mut statement = conn
            .prepare_cached(
                "SELECT at_ms, accounts FROM account_reads
                 WHERE at_ms > ?1 AND at_ms <= ?2 ORDER BY at_ms",
            )
            .map_err(budget_err)?;
        statement
            .query_map(
                params![now.get() - DAY_MS, now.get() + CLOCK_SKEW_TOLERANCE_MS],
                |row| Ok((row.get(0)?, u64::from(row.get::<_, u32>(1)?))),
            )
            .map_err(budget_err)?
            .collect::<Result<_, _>>()
            .map_err(budget_err)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CooldownRecord {
    pub until: EpochMs,
    pub set_at: EpochMs,
    pub reason: String,
    pub strikes: u32,
}

impl CooldownRecord {
    pub fn standing_at(&self, now: EpochMs) -> Option<EpochMs> {
        (now < self.until || now < self.set_at).then_some(self.until)
    }

    pub fn escalates_until(&self) -> EpochMs {
        self.set_at + Duration::from_millis(MAX_COOLDOWN_MS as u64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BucketState {
    pub left: u32,
    pub most: u32,
    pub free_at: EpochMs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetState {
    pub pace: BucketState,
    pub daily: BucketState,
    pub writes: BucketState,
    pub next_write_at: EpochMs,
    pub accounts_read: u64,
    pub accounts_ceiling: u64,
    pub last_cooldown: Option<CooldownRecord>,
    pub brake: Option<Brake>,
    pub sitting: Option<Sitting>,
}

impl BudgetState {
    pub fn held_until(&self, now: EpochMs) -> Option<EpochMs> {
        let own = self.last_cooldown.as_ref().and_then(|c| c.standing_at(now));
        own.max(self.brake.as_ref().map(|b| b.until))
    }

    pub fn accounts_left(&self) -> u64 {
        self.accounts_ceiling.saturating_sub(self.accounts_read)
    }

    pub fn requests_now(&self) -> u32 {
        self.pace.left.min(self.daily.left)
    }

    pub fn next_request_at(&self) -> EpochMs {
        self.pace.free_at.max(self.daily.free_at)
    }
}

pub fn state(
    conn: &Connection,
    shared: Option<&Shared>,
    now: EpochMs,
) -> Result<BudgetState, RateBudgetError> {
    let bucket = |bucket| SqliteRateBudget::bucket_state(conn, bucket, now);
    let pace = bucket(PACE)?;
    let daily = bucket(DAILY)?;
    let writes = bucket(WRITES)?;
    let brake = match shared {
        Some(shared) => common_brake(&shared.pushbacks(now).map_err(budget_err)?, now),
        None => None,
    };
    Ok(BudgetState {
        pace,
        daily,
        writes,
        next_write_at: pace.free_at.max(daily.free_at).max(writes.free_at),
        accounts_read: SqliteRateBudget::accounts_read_today(conn, now)?
            .iter()
            .map(|(_, n)| n)
            .sum(),
        accounts_ceiling: SqliteRateBudget::accounts_ceiling(conn, now)?,
        last_cooldown: SqliteRateBudget::last_cooldown(conn)?,
        brake,
        sitting: sitting(conn)?,
    })
}

pub fn sitting(conn: &Connection) -> Result<Option<Sitting>, RateBudgetError> {
    conn.query_row(
        "SELECT pages, last_page_at, rest_until FROM sitting WHERE id = 1",
        [],
        |row| {
            Ok(Sitting {
                pages: row.get(0)?,
                last_page_at: EpochMs::new(row.get(1)?),
                rest_until: row.get::<_, Option<i64>>(2)?.map(EpochMs::new),
            })
        },
    )
    .optional()
    .map_err(budget_err)
}

impl RateBudget for SqliteRateBudget {
    fn reserve(&self) -> Result<Duration, RateBudgetError> {
        self.reserve_buckets(false)
    }

    fn reserve_write(&self) -> Result<Duration, RateBudgetError> {
        self.reserve_buckets(true)
    }

    fn write_wait(&self) -> Result<Duration, RateBudgetError> {
        self.longest_wait(&[PACE, DAILY, WRITES])
    }

    fn read_wait(&self) -> Result<Duration, RateBudgetError> {
        self.longest_wait(&[PACE, DAILY])
    }

    fn accounts_wait(&self, accounts: u32) -> Result<Duration, RateBudgetError> {
        let now = now_ms();
        let conn = self.conn();
        let ceiling = Self::accounts_ceiling(&conn, now)?;
        let wanted = u64::from(accounts).min(ceiling);
        let read = Self::accounts_read_today(&conn, now)?;
        let mut used: u64 = read.iter().map(|(_, n)| n).sum();
        for (at, n) in &read {
            if used + wanted <= ceiling {
                break;
            }
            used -= n;
            if used + wanted <= ceiling {
                return Ok(Duration::from_millis(
                    (at + DAY_MS - now.get()).max(0) as u64
                ));
            }
        }
        Ok(Duration::ZERO)
    }

    fn spend_accounts(&self, accounts: u32) -> Result<(), RateBudgetError> {
        if accounts == 0 {
            return Ok(());
        }
        let now = now_ms();
        let mut conn = self.conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(budget_err)?;
        tx.execute(
            "DELETE FROM account_reads WHERE at_ms <= ?1",
            params![now.get() - DAY_MS],
        )
        .map_err(budget_err)?;
        let ahead = tx
            .execute(
                "DELETE FROM account_reads WHERE at_ms > ?1",
                params![now.get() + CLOCK_SKEW_TOLERANCE_MS],
            )
            .map_err(budget_err)?;
        if ahead > 0 {
            tracing::warn!("the system clock went backwards; accounts budget reset");
        }
        tx.execute(
            "INSERT INTO account_reads (at_ms, accounts) VALUES (?1, ?2)",
            params![now.get(), accounts],
        )
        .map_err(budget_err)?;
        tx.commit().map_err(budget_err)
    }

    fn accounts_left(&self) -> Result<u32, RateBudgetError> {
        let now = now_ms();
        let conn = self.conn();
        let ceiling = Self::accounts_ceiling(&conn, now)?;
        let used: u64 = Self::accounts_read_today(&conn, now)?
            .iter()
            .map(|(_, n)| n)
            .sum();
        Ok(ceiling.saturating_sub(used) as u32)
    }

    fn cooldown(&self) -> Result<Option<EpochMs>, RateBudgetError> {
        if ignoring_cooldowns() {
            tracing::warn!("{IGNORE_COOLDOWN_ENV} is set: the cooldown is being ignored");
            return Ok(None);
        }

        let now = now_ms();
        let own = Self::last_cooldown(&self.conn())?.and_then(|c| c.standing_at(now));
        let brake = self.brake_at(now)?.map(|brake| brake.until);
        Ok(own.max(brake))
    }

    fn brake(&self) -> Result<Option<Brake>, RateBudgetError> {
        if ignoring_cooldowns() {
            return Ok(None);
        }
        self.brake_at(now_ms())
    }

    fn keeps_sitting(&self) -> bool {
        true
    }

    fn sitting_page(&self, at: EpochMs, rule: SittingRule) -> Result<Sitting, RateBudgetError> {
        let mut conn = self.conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(budget_err)?;
        let after = Sitting::after_page(sitting(&tx)?, at, rule);
        tx.execute(
            "INSERT INTO sitting (id, pages, last_page_at, rest_until)
             VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
                 pages = excluded.pages,
                 last_page_at = excluded.last_page_at,
                 rest_until = excluded.rest_until",
            params![
                after.pages,
                after.last_page_at.get(),
                after.rest_until.map(EpochMs::get)
            ],
        )
        .map_err(budget_err)?;
        tx.commit().map_err(budget_err)?;
        Ok(after)
    }

    fn rest_owed(&self, now: EpochMs) -> Result<Option<EpochMs>, RateBudgetError> {
        Ok(sitting(&self.conn())?.and_then(|s| s.rest_owed(now)))
    }

    fn rest_paid(&self, until: EpochMs) -> Result<(), RateBudgetError> {
        self.conn()
            .execute(
                "UPDATE sitting SET pages = 0, rest_until = NULL
                 WHERE id = 1 AND rest_until = ?1",
                params![until.get()],
            )
            .map_err(budget_err)?;
        Ok(())
    }

    fn keeps_answers(&self) -> bool {
        true
    }

    fn answer_timed(&self, answer: &AnswerTime) -> Result<(), RateBudgetError> {
        super::answers::record(&mut self.conn(), answer, now_ms()).map_err(budget_err)
    }

    fn recent_waits(&self, since: EpochMs, n: usize) -> Result<Vec<Duration>, RateBudgetError> {
        super::answers::recent_waits(&self.conn(), since, n).map_err(budget_err)
    }

    fn start_cooldown(&self, reason: &str, minimum: Duration) -> Result<EpochMs, RateBudgetError> {
        let now = now_ms();
        let base = i64::try_from(minimum.as_millis()).unwrap_or(i64::MAX);

        let mut conn = self.conn();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(budget_err)?;

        let previous: Option<(EpochMs, i64, EpochMs)> = tx
            .query_row(
                "SELECT set_at_ms, strikes, until_ms FROM cooldowns WHERE scope = ?1",
                params![SESSION_SCOPE],
                |row| {
                    Ok((
                        EpochMs::new(row.get(0)?),
                        row.get(1)?,
                        EpochMs::new(row.get(2)?),
                    ))
                },
            )
            .optional()
            .map_err(budget_err)?;

        let (length, strikes) = match previous {
            Some((set_at, strikes, _)) if now - set_at < MAX_COOLDOWN_MS => {
                let next = strikes.max(0).saturating_add(1);
                let escalated = base.saturating_mul(1 << (next - 1).min(5));
                (escalated.min(MAX_COOLDOWN_MS), next)
            }
            _ => (base.min(MAX_COOLDOWN_MS), 1),
        };

        let standing = previous.map_or(EpochMs::new(0), |(_, _, until)| until);
        let until = (now + Duration::from_millis(length as u64)).max(standing);

        tx.execute(
            "INSERT INTO cooldowns (scope, until_ms, set_at_ms, reason, strikes)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(scope) DO UPDATE SET
                 until_ms = excluded.until_ms,
                 set_at_ms = excluded.set_at_ms,
                 reason = excluded.reason,
                 strikes = excluded.strikes",
            params![SESSION_SCOPE, until.get(), now.get(), reason, strikes],
        )
        .map_err(budget_err)?;
        tx.commit().map_err(budget_err)?;

        if let Some((pk, shared)) = &self.shared
            && let Err(e) = shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record(*pk, now, until, reason)
        {
            tracing::warn!(error = %e, "the push-back could not be shared with the other accounts");
        }

        tracing::warn!(reason, minutes = length / 60_000, "account in cooldown");
        Ok(until)
    }
}

#[cfg(test)]
mod tests;
