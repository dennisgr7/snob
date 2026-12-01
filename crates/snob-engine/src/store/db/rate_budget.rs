//! Rate control that persists across runs: the budget outlives the process,
//! so running a command twice does not spend twice unnoticed.
//!
//! GCRA, a token bucket kept as one integer: the theoretical instant from
//! which the next request is legitimate. The daily ceiling on accounts read
//! off lists is not a bucket but a log summed over the last day
//! (`account_reads`), since it promises at most so many in any 24 hours.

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

/// A storage failure said in the budget's terms: no `From` can be written
/// between two foreign types.
fn budget_err<E: std::fmt::Display>(e: E) -> RateBudgetError {
    RateBudgetError(e.to_string())
}

/// A day, the window the accounts ceiling is stated over.
const DAY_MS: i64 = 86_400_000;
/// The only value of `cooldowns.scope`. A cooldown covers the whole session.
const SESSION_SCOPE: &str = "session";

/// Sustained pace: one request every 3.83 seconds, a reference cadence and not
/// the one snob reads at. It is what InstagramUnfollowers averages per page:
/// 1,250 ms before a request, 1,150 ms after a page and 10,000 ms every
/// seventh page, 1250 + 1150 + 10000/7 = 3,829 ms.
///
/// The walker steps faster than this within a sitting and rests far longer
/// across one (`snob_ig::pace::Pace::default`); the tolerance below absorbs a
/// sitting, and a sitting's rest refills it. What the bucket bounds is the
/// combined rate of several processes sharing the budget. It is one decision
/// with `Pace::default`, checked together by
/// `a_sitting_at_two_seconds_a_step_fits_the_pace_bucket`.
///
/// Revisited 2026-10-01 for the `show_many` the app sends after each page: a
/// page is then two requests, and the bucket paces a sitting after about
/// fourteen pages instead of forty. Slower, the safe direction, so left as is.
pub const PACE_EMISSION_MS: i64 = 3_830;
/// Burst tolerance of the pace bucket: twenty emissions, which lets a sitting
/// at the walker's mean step through unpaced (about forty-two pages at two
/// seconds a step against the forty a sitting holds, twenty-eight at one).
pub const PACE_BURST_MS: i64 = PACE_EMISSION_MS * 20;

/// Daily ceiling of roughly two thousand requests.
pub const DAILY_EMISSION_MS: i64 = 43_200;
pub const DAILY_BURST_MS: i64 = 86_400_000;

/// Sustained pace of **writes**: one follow or unfollow every fifteen
/// minutes, paid on top of the pace and daily buckets every request pays.
/// **The bucket is the follow's and the unfollow's**: a reel's like is the
/// person's, pressed or typed, and pays none of the three (`snob_ig`'s
/// `Pacer::clear_for_the_person`).
///
/// Public field reports for 2026 put an established account at 100 to 150
/// follow actions a day and a new one at 10 to 30, and agree that **what a
/// service reacts to is the burst, not the daily total**. So this is a floor
/// under the gap between two writes; ninety-six a day is what falls out of
/// it. It also leaves room for the follows made in the app, which this
/// bucket cannot see.
const WRITE_EMISSION_MS: i64 = 900_000;

/// Burst tolerance of the write bucket: **three** writes back to back, then
/// the fifteen minutes apply. Two emissions, since a GCRA tolerance of *n*
/// intervals lets *n + 1* through. About as many decisions as a person makes
/// at a sitting.
const WRITE_BURST_MS: i64 = WRITE_EMISSION_MS * 2;

/// About the most writes the write bucket lets through in any 24 hours: the
/// burst of three, then one every [`WRITE_EMISSION_MS`] for the rest of the
/// day, 99. A cap on writes counted elsewhere (`mcp_acts`) past this would
/// promise nothing the bucket does not already stop.
pub const WRITES_IN_A_DAY: u32 = (DAY_MS / WRITE_EMISSION_MS) as u32 + 3;

/// One GCRA bucket: its name in `rate_budget.bucket`, what a request costs in
/// time, and how far ahead one may run.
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

/// Slack before deciding the system clock has gone backwards.
pub(crate) const CLOCK_SKEW_TOLERANCE_MS: i64 = 5_000;

const MAX_COOLDOWN_MS: i64 = 24 * 3600 * 1000;

/// The escape hatch, absent from the help: it exists so that a bug of ours
/// cannot lock anyone out.
const IGNORE_COOLDOWN_ENV: &str = "SNOB_IGNORE_COOLDOWN";

pub(crate) fn ignoring_cooldowns() -> bool {
    std::env::var(IGNORE_COOLDOWN_ENV).is_ok_and(|value| is_affirmative(&value))
}

/// Whether a variable's value means yes: `SNOB_IGNORE_COOLDOWN=0` must not
/// turn the protection off.
fn is_affirmative(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// The core of the algorithm. `emission` is what a request costs in time and
/// `burst` how far ahead one may run; returns the new theoretical instant and
/// the wait.
fn decide(tat: EpochMs, now: EpochMs, emission: i64, burst: i64) -> (EpochMs, i64) {
    let tat = tat.max(now);
    let wait = ((tat - Duration::from_millis(burst as u64)) - now).max(0);
    (tat + Duration::from_millis(emission as u64), wait)
}

pub struct SqliteRateBudget {
    /// Behind a `Mutex` because the trait exposes `&self` and a transaction
    /// needs `&mut Connection`; there is never real contention.
    conn: std::sync::Mutex<Connection>,
    /// `shared.db` and the account this budget is, so that push-backs reach
    /// the other accounts and theirs reach it. `None` in tests, and when
    /// `shared.db` cannot be opened: the account's own cooldown still works.
    shared: Option<(Pk, std::sync::Mutex<Shared>)>,
}

impl SqliteRateBudget {
    /// Opens its **own** connection to the account's file, so that two
    /// processes and two connections are the same case, with the store's
    /// settings: `trusted_schema`, the defensive flag, `secure_delete` and
    /// the log's bound are about the file, and one undefended connection
    /// would cancel them. The store must have been opened first: it is what
    /// makes the schema.
    pub fn open(paths: &AccountPaths) -> Result<Self, StoreError> {
        let conn = Connection::open(paths.db_file())?;
        super::configure(&conn)?;

        // `NORMAL` under WAL skips the fsync at commit, and a power cut could
        // lose a cooldown write, bringing the account out of a block early.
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

    /// A budget over one connection and no other account's push-backs.
    #[cfg(test)]
    fn over(conn: Connection) -> Self {
        Self {
            conn: std::sync::Mutex::new(conn),
            shared: None,
        }
    }

    /// The brake at `now`, from every account's push-backs.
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

    /// Tolerates poisoning: if a thread panicked holding the lock, the worst
    /// case here is a half-done reservation the transaction already rolled back.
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

    /// The body of both reservations. Every one charges the pace and daily
    /// buckets, a write the write bucket as well, **all of them whichever
    /// wait wins**, in one `IMMEDIATE` transaction so that two processes
    /// cannot interleave between the charges.
    ///
    /// **A reservation is not given back**, even when the process waiting out
    /// its turn is killed before it sends: that errs on the slow side by one
    /// request, and a release would have to be written by a process that may
    /// never get to write it.
    fn reserve_buckets(&self, write: bool) -> Result<Duration, RateBudgetError> {
        let now = now_ms();

        // `IMMEDIATE`: with a deferred transaction two processes read, both
        // try to write, and the second gets `SQLITE_BUSY` on the upgrade,
        // where `busy_timeout` no longer helps.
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

    /// The longest wait any of `buckets` would hand back now, charged
    /// nothing: what [`Self::reserve_bucket`] decides, without writing it.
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

    /// The theoretical instant `bucket` holds at `now`, and whether it was
    /// reset: `now` for a bucket never charged, and for one written by a
    /// clock that has since gone backwards, whose stored instant would make
    /// the wait hours. No free pass: it grants no burst beyond the tolerance.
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

    /// What `bucket` would let through at `now` without a wait, and when the
    /// next one goes without one. Charges nothing.
    fn bucket_state(
        conn: &Connection,
        bucket: Bucket,
        now: EpochMs,
    ) -> Result<BucketState, RateBudgetError> {
        let Bucket {
            emission, burst, ..
        } = bucket;
        let tat = Self::stored_tat(conn, bucket, now)?.0.max(now);
        // Request `k` from here waits nothing while `tat + k * emission` is
        // no further ahead of `now` than the tolerance: `decide`, unrolled.
        let room = now.get() + burst - tat.get();
        let left = if room < 0 { 0 } else { room / emission + 1 };
        let wait = decide(tat, now, emission, burst).1;
        Ok(BucketState {
            left: u32::try_from(left).unwrap_or(u32::MAX),
            most: u32::try_from(burst / emission + 1).unwrap_or(u32::MAX),
            free_at: now + Duration::from_millis(wait.max(0) as u64),
        })
    }

    /// The daily ceiling on accounts in force now, from when the last
    /// push-back was. See [`snob_core::budget::accounts_per_day`].
    fn accounts_ceiling(conn: &Connection, now: EpochMs) -> Result<u64, RateBudgetError> {
        let last_push_back = Self::last_cooldown(conn)?.map(|c| c.set_at);
        Ok(u64::from(snob_core::budget::accounts_per_day(
            last_push_back,
            now,
        )))
    }

    /// The account's last cooldown as it was written down, ended or not.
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

    /// What was read in the last day, oldest first, as `(at_ms, accounts)`.
    ///
    /// A row stamped in the future is a clock that went backwards; it is not
    /// counted, and [`RateBudget::spend_accounts`] removes it, as the request
    /// buckets reset on the same event.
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

/// A cooldown as the table holds it: the last one written, whether or not it
/// has ended. It is never deleted, because when it was set decides the day's
/// ceiling for a week and whether the next push-back escalates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CooldownRecord {
    pub until: EpochMs,
    pub set_at: EpochMs,
    /// What Instagram said, as `start_cooldown` was told it.
    pub reason: String,
    /// How many push-backs in a row, each within a day of the last.
    pub strikes: u32,
}

impl CooldownRecord {
    /// When it ends, if it still stands at `now`. Checked against `set_at`
    /// too: if the clock went backwards the cooldown still stands even though
    /// `until` looks past.
    pub fn standing_at(&self, now: EpochMs) -> Option<EpochMs> {
        (now < self.until || now < self.set_at).then_some(self.until)
    }

    /// Until when a push-back would escalate this one instead of starting
    /// over.
    pub fn escalates_until(&self) -> EpochMs {
        self.set_at + Duration::from_millis(MAX_COOLDOWN_MS as u64)
    }
}

/// One bucket, read and not charged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BucketState {
    /// How many requests it lets through from now without a wait.
    pub left: u32,
    /// How many it lets through from rest.
    pub most: u32,
    /// When the next one goes without a wait: now, while `left` is not zero.
    pub free_at: EpochMs,
}

/// The whole budget of one account at one moment, read and not charged:
/// what `snob status` reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BudgetState {
    /// The pace bucket, which every request pays.
    pub pace: BucketState,
    /// The daily bucket, which every request pays.
    pub daily: BucketState,
    /// The write bucket, which a follow or an unfollow pays on top, and a
    /// reel's like does not.
    pub writes: BucketState,
    /// When a write would go without a wait: the latest of the three buckets
    /// it pays.
    pub next_write_at: EpochMs,
    /// Accounts read off lists in the last 24 hours.
    pub accounts_read: u64,
    /// The ceiling on them in force now.
    pub accounts_ceiling: u64,
    /// The last cooldown written down, ended or not.
    pub last_cooldown: Option<CooldownRecord>,
    /// The brake on every account, if one stands.
    pub brake: Option<Brake>,
    /// The sitting of list pages the account is in, and the rest it owes,
    /// as the next page would find it (`sitting`); `None` before any page.
    pub sitting: Option<Sitting>,
}

impl BudgetState {
    /// When this account may send again, if it may not now: its own cooldown
    /// or the brake, whichever ends later, as [`RateBudget::cooldown`] says.
    pub fn held_until(&self, now: EpochMs) -> Option<EpochMs> {
        let own = self.last_cooldown.as_ref().and_then(|c| c.standing_at(now));
        own.max(self.brake.as_ref().map(|b| b.until))
    }

    /// How many more accounts the day holds.
    pub fn accounts_left(&self) -> u64 {
        self.accounts_ceiling.saturating_sub(self.accounts_read)
    }

    /// How many requests go out from now without a wait: every one pays both
    /// the pace and the day, so the smaller of the two.
    pub fn requests_now(&self) -> u32 {
        self.pace.left.min(self.daily.left)
    }

    /// When the next request goes without a wait: the later of the two
    /// buckets it pays, each of which says now while it has one left.
    pub fn next_request_at(&self) -> EpochMs {
        self.pace.free_at.max(self.daily.free_at)
    }
}

/// The budget of the account whose database `conn` is, at `now`, with the
/// brake read from `shared` when there is one. **Charges nothing and writes
/// nothing**: every value is what the next charge would read.
///
/// The escape hatch is not consulted: this reports what is written down,
/// and a cooldown being ignored does not make it any less there.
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

/// The sitting the account is in, as the last page left it: the one row of
/// `sitting`, or `None` before any page was walked here. Reads only.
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

    /// The longest of the three waits a write would be handed now: the
    /// buckets `reserve_buckets` charges for one, read and not charged.
    fn write_wait(&self) -> Result<Duration, RateBudgetError> {
        self.longest_wait(&[PACE, DAILY, WRITES])
    }

    /// The same for a read, which pays the first two.
    fn read_wait(&self) -> Result<Duration, RateBudgetError> {
        self.longest_wait(&[PACE, DAILY])
    }

    /// How long until the last day holds room for `accounts` more: the moment
    /// enough of what was read falls out of the window. Asks without spending.
    ///
    /// Asking for more than a whole day holds is asking for an empty day,
    /// which does come; the ceiling is never waited on past that.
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

    /// Charged after the page arrived, for what it actually carried — asking
    /// for twelve and being served eight is eight accounts.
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
        // Whichever ends later: the account's own, or the brake on all of them.
        let brake = self.brake_at(now)?.map(|brake| brake.until);
        Ok(own.max(brake))
    }

    fn brake(&self) -> Result<Option<Brake>, RateBudgetError> {
        if ignoring_cooldowns() {
            return Ok(None);
        }
        self.brake_at(now_ms())
    }

    /// The sitting is the account's, kept in its database, so that every
    /// process walking it counts one sitting and pays one rest.
    fn keeps_sitting(&self) -> bool {
        true
    }

    /// Reads the sitting and writes the next one in one `IMMEDIATE`
    /// transaction: two processes walking one account would otherwise both
    /// read page thirty-nine and both write forty.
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

    /// One statement, so it needs no transaction: only the rest that was
    /// paid is cleared, never one another process drew since.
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

    /// The answers are the account's, kept in its database, so that every
    /// process walking it is slowed by what the others were answered.
    fn keeps_answers(&self) -> bool {
        true
    }

    fn answer_timed(&self, answer: &AnswerTime) -> Result<(), RateBudgetError> {
        super::answers::record(&mut self.conn(), answer, now_ms()).map_err(budget_err)
    }

    fn recent_waits(&self, since: EpochMs, n: usize) -> Result<Vec<Duration>, RateBudgetError> {
        super::answers::recent_waits(&self.conn(), since, n).map_err(budget_err)
    }

    /// Reads the previous cooldown and writes the next in **one** transaction
    /// (two processes reading `strikes = 1` would both write 2), and never
    /// lets the result end sooner than what was already there: a two-hour
    /// throttle must not replace a twelve-hour action block.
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

        // Reoffending within the next day doubles the penalty. `strikes` comes
        // from disk, so it is held to a shift that cannot overflow.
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

        // Best effort: the account's own cooldown is recorded above, and a
        // failure here costs the others their brake, not this one its pause.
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
