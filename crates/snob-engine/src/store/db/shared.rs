use std::sync::LazyLock;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use rusqlite_migration::{M, Migrations};

use snob_core::budget::PushBack;
use snob_core::{Epoch, EpochMs, Pk};

use super::{StoreError, pk_from_sql, pk_to_sql};
use crate::store::paths::AppPaths;

const CHAIN: [&str; 5] = [
    include_str!("sql/shared/001_pushbacks.sql"),
    include_str!("sql/shared/002_automation_runs.sql"),
    include_str!("sql/shared/003_automation_found.sql"),
    include_str!("sql/shared/004_automation_library.sql"),
    include_str!("sql/shared/005_automation_offline.sql"),
];

static MIGRATIONS: LazyLock<Migrations<'static>> =
    LazyLock::new(|| Migrations::new(CHAIN.iter().map(|sql| M::up(sql)).collect()));

const KEPT: Duration = Duration::from_secs(2 * 24 * 3600);

const INTERVAL_SEED: &str = "interval_seeded_at";

const ASKED_SINCE: &str = "monitor_asked_since";

const SCHEDULER_ASKED: &str = "scheduler_asked_at";

const STARTED_AT: &str = "monitor_started_at";

const APP_TELLS: &str = "app_tells_of_runs_at";
const APP_SAW: &str = "app_saw_runs_until";

const RUN_GOING: &str = "automation_run_going:";

const WAITING_FOR_POWER: &str = "monitor_waiting_for_power_since";

const WAITING_FOR_POWER_SEEN: &str = "monitor_waiting_for_power_seen";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerWait {
    pub since: Epoch,
    pub seen: Epoch,
}

pub struct Shared {
    conn: Connection,
}

const RUNS_KEPT: i64 = 100;

pub const RUN_BEAT: Duration = Duration::from_secs(20);

const RUN_QUIET_AFTER: i64 = 75;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationRun {
    pub id: i64,
    pub automation: String,
    pub started_at: Epoch,
    pub ended_at: Option<Epoch>,
    pub outcome: Option<String>,
    pub requests: u32,
    pub summary: String,
    pub running: bool,
    pub found: Option<String>,
}

impl Shared {
    pub fn open(paths: &AppPaths) -> Result<Self, StoreError> {
        paths.ensure_dirs()?;
        let path = paths.shared_db_file();
        let mut conn = Connection::open(&path)?;
        super::configure(&conn)?;
        super::reject_newer_schema(&conn, &path, CHAIN.len())?;
        super::migrate(&mut conn, &MIGRATIONS)?;
        conn.pragma_update(None, "synchronous", "FULL")?;
        Ok(Self { conn })
    }

    pub fn read_existing(paths: &AppPaths) -> Result<Option<Self>, StoreError> {
        match super::read_only(&paths.shared_db_file(), &MIGRATIONS, CHAIN.len()) {
            Ok(conn) => Ok(conn.map(|conn| Self { conn })),
            Err(StoreError::SchemaFromNewerSnob { .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub(crate) fn library(&self) -> &Connection {
        &self.conn
    }

    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn record(
        &self,
        pk: Pk,
        at: EpochMs,
        until: EpochMs,
        reason: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO pushbacks (pk, at_ms, until_ms, reason) VALUES (?1, ?2, ?3, ?4)",
            params![pk_to_sql(pk), at.get(), until.get(), reason],
        )?;
        self.conn.execute(
            "DELETE FROM pushbacks WHERE at_ms < ?1",
            params![(at - KEPT).get()],
        )?;
        Ok(())
    }

    pub fn pushbacks(&self, now: EpochMs) -> Result<Vec<PushBack>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT pk, at_ms, until_ms FROM pushbacks WHERE at_ms >= ?1")?;
        let rows = statement.query_map(params![(now - KEPT).get()], |row| {
            Ok(PushBack {
                pk: pk_from_sql(row.get(0)?),
                at: EpochMs::new(row.get(1)?),
                until: EpochMs::new(row.get(2)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    fn moment(&self, key: &str) -> Result<Option<Epoch>, StoreError> {
        let at = super::meta_get(&self.conn, key)?;
        Ok(at.and_then(|at| at.parse().ok()).map(Epoch::new))
    }

    fn keep_first(&self, key: &str, at: Epoch) -> Result<Epoch, StoreError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
            params![key, at.get().to_string()],
        )?;
        Ok(self.moment(key)?.unwrap_or(at))
    }

    pub fn interval_seeded_at(&self) -> Result<Option<Epoch>, StoreError> {
        self.moment(INTERVAL_SEED)
    }

    pub fn seed_interval(&self, at: Epoch) -> Result<Epoch, StoreError> {
        self.keep_first(INTERVAL_SEED, at)
    }

    pub fn asked_since(&self) -> Result<Option<Epoch>, StoreError> {
        self.moment(ASKED_SINCE)
    }

    pub fn ask_since(&self, at: Epoch) -> Result<Epoch, StoreError> {
        self.keep_first(ASKED_SINCE, at)
    }

    pub fn scheduler_last_asked(&self) -> Result<Option<Epoch>, StoreError> {
        self.moment(SCHEDULER_ASKED)
    }

    pub fn scheduler_asked(&self, at: Epoch) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value
             WHERE CAST(meta.value AS INTEGER) < CAST(excluded.value AS INTEGER)",
            params![SCHEDULER_ASKED, at.get().to_string()],
        )?;
        Ok(())
    }

    pub fn record_automation_run(&self, automation: &str, at: Epoch) -> Result<i64, StoreError> {
        self.conn.execute(
            "INSERT INTO automation_runs (automation, started_at, alive_at) VALUES (?1, ?2, ?2)",
            params![automation, at.get()],
        )?;
        let id = self.conn.last_insert_rowid();
        self.conn.execute(
            "DELETE FROM meta WHERE key LIKE ?1 || '%' AND CAST(substr(key, ?2) AS INTEGER) NOT IN
               (SELECT id FROM automation_runs WHERE ended_at IS NULL)",
            params![
                RUN_GOING,
                i64::try_from(RUN_GOING.len() + 1).unwrap_or(i64::MAX)
            ],
        )?;
        self.conn.execute(
            "DELETE FROM automation_runs WHERE automation = ?1 AND id NOT IN
               (SELECT id FROM automation_runs WHERE automation = ?1
                ORDER BY started_at DESC, id DESC LIMIT ?2)",
            params![automation, RUNS_KEPT],
        )?;
        Ok(id)
    }

    pub fn beat_automation_run(&self, id: i64, at: Epoch) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE automation_runs SET alive_at = ?2 WHERE id = ?1 AND ended_at IS NULL",
            params![id, at.get()],
        )?;
        Ok(())
    }

    pub fn finish_automation_run(
        &self,
        id: i64,
        at: Epoch,
        outcome: &str,
        requests: u32,
        summary: &str,
        found: Option<&str>,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE automation_runs
             SET ended_at = ?2, outcome = ?3, requests = ?4, summary = ?5, found = ?6
             WHERE id = ?1",
            params![id, at.get(), outcome, i64::from(requests), summary, found],
        )?;
        self.conn.execute(
            "DELETE FROM meta WHERE key = ?1",
            params![format!("{RUN_GOING}{id}")],
        )?;
        Ok(())
    }

    pub fn automation_run_goes(&self, id: i64, going: &str, at: Epoch) -> Result<(), StoreError> {
        let still = self.conn.execute(
            "UPDATE automation_runs SET alive_at = ?2 WHERE id = ?1 AND ended_at IS NULL",
            params![id, at.get()],
        )?;
        if still > 0 {
            super::meta_set(&self.conn, &format!("{RUN_GOING}{id}"), going)?;
        }
        Ok(())
    }

    pub fn automation_run_going(&self, id: i64) -> Result<Option<String>, StoreError> {
        super::meta_get(&self.conn, &format!("{RUN_GOING}{id}"))
    }

    pub fn app_tells_of_runs(&self, at: Epoch, open: bool) -> Result<Option<Epoch>, StoreError> {
        let before = self.moment(APP_SAW)?;
        if open {
            super::meta_set(&self.conn, APP_TELLS, &at.get().to_string())?;
        } else {
            self.conn
                .execute("DELETE FROM meta WHERE key = ?1", params![APP_TELLS])?;
        }
        super::meta_set(&self.conn, APP_SAW, &at.get().to_string())?;
        Ok(before)
    }

    pub fn app_told_of_runs_at(&self) -> Result<Option<Epoch>, StoreError> {
        self.moment(APP_TELLS)
    }

    pub fn automation_runs(
        &self,
        automation: &str,
        limit: usize,
        now: Epoch,
    ) -> Result<Vec<AutomationRun>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, automation, started_at, ended_at, outcome, requests, summary,
                    ended_at IS NULL AND alive_at IS NOT NULL AND alive_at >= ?3 - ?4,
                    found
             FROM automation_runs WHERE automation = ?1
             ORDER BY started_at DESC, id DESC LIMIT ?2",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = statement.query_map(
            params![automation, limit, now.get(), RUN_QUIET_AFTER],
            |row| {
                Ok(AutomationRun {
                    id: row.get(0)?,
                    automation: row.get(1)?,
                    started_at: Epoch::new(row.get(2)?),
                    ended_at: row.get::<_, Option<i64>>(3)?.map(Epoch::new),
                    outcome: row.get(4)?,
                    requests: u32::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
                    summary: row.get(6)?,
                    running: row.get(7)?,
                    found: row.get(8)?,
                })
            },
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn automation_run_offline(&self, id: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE automation_runs SET offline = 1 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    pub fn newest_run_offline(&self, automation: &str) -> Result<Option<Epoch>, StoreError> {
        let newest = self
            .conn
            .query_row(
                "SELECT started_at, offline FROM automation_runs WHERE automation = ?1
                 ORDER BY started_at DESC, id DESC LIMIT 1",
                params![automation],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        Ok(newest
            .filter(|(_, offline)| *offline != 0)
            .map(|(started, _)| Epoch::new(started)))
    }

    pub fn automation_last_started(&self, automation: &str) -> Result<Option<Epoch>, StoreError> {
        let started = self
            .conn
            .query_row(
                "SELECT started_at FROM automation_runs WHERE automation = ?1
                 ORDER BY started_at DESC, id DESC LIMIT 1",
                params![automation],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        Ok(started.map(Epoch::new))
    }

    pub fn forget_automation_runs(&self, automation: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM automation_runs WHERE automation = ?1",
            params![automation],
        )?;
        Ok(())
    }

    pub fn monitor_last_started(&self) -> Result<Option<Epoch>, StoreError> {
        self.moment(STARTED_AT)
    }

    pub fn monitor_started(&self, at: Epoch) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value
             WHERE CAST(meta.value AS INTEGER) < CAST(excluded.value AS INTEGER)",
            params![STARTED_AT, at.get().to_string()],
        )?;
        Ok(())
    }

    pub fn waiting_for_power(&self) -> Result<Option<PowerWait>, StoreError> {
        let Some(since) = self.moment(WAITING_FOR_POWER)? else {
            return Ok(None);
        };
        let seen = self.moment(WAITING_FOR_POWER_SEEN)?.unwrap_or(since);
        Ok(Some(PowerWait { since, seen }))
    }

    pub fn wait_for_power(&self, now: Epoch) -> Result<(), StoreError> {
        self.keep_first(WAITING_FOR_POWER, now)?;
        super::meta_set(&self.conn, WAITING_FOR_POWER_SEEN, &now.get().to_string())
    }

    pub fn power_is_back(&self) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM meta WHERE key IN (?1, ?2)",
            params![WAITING_FOR_POWER, WAITING_FOR_POWER_SEEN],
        )?;
        Ok(())
    }

    pub fn forget(&self, pk: Pk) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM pushbacks WHERE pk = ?1",
            params![pk_to_sql(pk)],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::clock::now_ms;

    #[test]
    fn waiting_for_power_keeps_when_it_started() {
        let (_tmp, shared) = shared();
        assert_eq!(shared.waiting_for_power().unwrap(), None);

        shared.wait_for_power(Epoch::new(100)).unwrap();
        shared.wait_for_power(Epoch::new(200)).unwrap();
        assert_eq!(
            shared.waiting_for_power().unwrap(),
            Some(PowerWait {
                since: Epoch::new(100),
                seen: Epoch::new(200),
            })
        );

        shared.power_is_back().unwrap();
        assert_eq!(shared.waiting_for_power().unwrap(), None);
        shared.wait_for_power(Epoch::new(300)).unwrap();
        assert_eq!(
            shared.waiting_for_power().unwrap(),
            Some(PowerWait {
                since: Epoch::new(300),
                seen: Epoch::new(300),
            }),
            "a new wait starts from its own first look"
        );
    }

    #[test]
    fn the_migration_chain_is_valid() {
        MIGRATIONS.validate().unwrap();
    }

    fn shared() -> (tempfile::TempDir, Shared) {
        let tmp = tempfile::tempdir().unwrap();
        let shared = Shared::open(&AppPaths::rooted_at(tmp.path())).unwrap();
        (tmp, shared)
    }

    #[test]
    fn a_push_back_is_read_back() {
        let (_tmp, shared) = shared();
        let now = now_ms();
        let until = now + Duration::from_secs(3600);
        shared.record(Pk::new(1), now, until, "429").unwrap();
        assert_eq!(
            shared.pushbacks(now).unwrap(),
            vec![PushBack {
                pk: Pk::new(1),
                at: now,
                until
            }]
        );
    }

    #[test]
    fn old_push_backs_are_pruned_as_new_ones_arrive() {
        let (_tmp, shared) = shared();
        let now = now_ms();
        let old = now - KEPT - Duration::from_secs(1);
        shared.record(Pk::new(1), old, old, "429").unwrap();
        shared.record(Pk::new(2), now, now, "429").unwrap();
        let left: i64 = shared
            .conn
            .query_row("SELECT count(*) FROM pushbacks", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 1);
    }

    #[test]
    fn forgetting_an_account_leaves_the_others() {
        let (_tmp, shared) = shared();
        let now = now_ms();
        shared.record(Pk::new(1), now, now, "429").unwrap();
        shared.record(Pk::new(2), now, now, "429").unwrap();
        shared.forget(Pk::new(1)).unwrap();
        let left: Vec<Pk> = shared
            .pushbacks(now)
            .unwrap()
            .into_iter()
            .map(|p| p.pk)
            .collect();
        assert_eq!(left, vec![Pk::new(2)]);
    }

    #[test]
    fn the_interval_seed_is_written_once() {
        let (_tmp, shared) = shared();
        assert_eq!(shared.interval_seeded_at().unwrap(), None);
        assert_eq!(
            shared.seed_interval(Epoch::new(1_000)).unwrap(),
            Epoch::new(1_000)
        );
        assert_eq!(
            shared.seed_interval(Epoch::new(2_000)).unwrap(),
            Epoch::new(1_000),
            "a later start keeps the first seed"
        );
        assert_eq!(
            shared.interval_seeded_at().unwrap(),
            Some(Epoch::new(1_000))
        );
    }

    #[test]
    fn the_first_ask_of_a_timer_is_the_one_kept() {
        let (_tmp, shared) = shared();
        assert_eq!(shared.asked_since().unwrap(), None);
        assert_eq!(
            shared.ask_since(Epoch::new(1_000)).unwrap(),
            Epoch::new(1_000)
        );
        assert_eq!(
            shared.ask_since(Epoch::new(2_000)).unwrap(),
            Epoch::new(1_000),
            "a later look keeps the first"
        );
        assert_eq!(shared.asked_since().unwrap(), Some(Epoch::new(1_000)));
    }

    #[test]
    fn the_latest_start_of_the_monitor_is_the_one_kept() {
        let (_tmp, shared) = shared();
        assert_eq!(shared.monitor_last_started().unwrap(), None);
        shared.monitor_started(Epoch::new(2_000)).unwrap();
        shared.monitor_started(Epoch::new(1_000)).unwrap();
        assert_eq!(
            shared.monitor_last_started().unwrap(),
            Some(Epoch::new(2_000)),
            "a start never moves back"
        );
        shared.monitor_started(Epoch::new(3_000)).unwrap();
        assert_eq!(
            shared.monitor_last_started().unwrap(),
            Some(Epoch::new(3_000))
        );
    }

    #[test]
    fn what_a_run_reads_is_kept_while_it_goes_and_gone_once_it_ends() {
        let (_tmp, shared) = shared();
        let killed = shared
            .record_automation_run("abcd1234", Epoch::new(1_000))
            .unwrap();
        shared
            .automation_run_goes(killed, "{\"read\":1}", Epoch::new(1_010))
            .unwrap();
        assert_eq!(
            shared.automation_run_going(killed).unwrap().as_deref(),
            Some("{\"read\":1}")
        );

        let id = shared
            .record_automation_run("ef567890", Epoch::new(2_000))
            .unwrap();
        shared
            .automation_run_goes(id, "{\"read\":2}", Epoch::new(2_010))
            .unwrap();
        shared
            .finish_automation_run(id, Epoch::new(2_020), "ok", 1, "", None)
            .unwrap();
        assert_eq!(shared.automation_run_going(id).unwrap(), None);
        shared
            .automation_run_goes(id, "{\"read\":3}", Epoch::new(2_030))
            .unwrap();
        assert_eq!(
            shared.automation_run_going(id).unwrap(),
            None,
            "a run ended says nothing more"
        );

        assert!(shared.automation_run_going(killed).unwrap().is_some());
        shared
            .conn
            .execute(
                "UPDATE automation_runs SET ended_at = 1 WHERE id = ?1",
                params![killed],
            )
            .unwrap();
        shared
            .record_automation_run("ef567890", Epoch::new(3_000))
            .unwrap();
        assert_eq!(shared.automation_run_going(killed).unwrap(), None);
    }

    #[test]
    fn a_run_is_running_while_it_beats_and_not_once_it_goes_quiet() {
        let (_tmp, shared) = shared();
        let id = shared
            .record_automation_run("abcd1234", Epoch::new(1_000))
            .unwrap();
        let running_at = |now: i64| {
            shared
                .automation_runs("abcd1234", 1, Epoch::new(now))
                .unwrap()[0]
                .running
        };
        assert!(running_at(1_000), "a run is going from its start");
        assert!(running_at(1_000 + RUN_QUIET_AFTER));
        assert!(
            !running_at(1_001 + RUN_QUIET_AFTER),
            "no sign of life for longer than that is a run killed"
        );
        shared.beat_automation_run(id, Epoch::new(1_060)).unwrap();
        assert!(running_at(1_060 + RUN_QUIET_AFTER), "a beat keeps it going");
        assert_eq!(
            shared.automation_last_started("abcd1234").unwrap(),
            Some(Epoch::new(1_000))
        );
    }

    #[test]
    fn a_finished_run_keeps_what_it_found_beside_its_sentences() {
        let (_tmp, shared) = shared();
        let id = shared
            .record_automation_run("abcd1234", Epoch::new(1_000))
            .unwrap();
        let found = r#"[{"kind":"cannot_run"}]"#;
        shared
            .finish_automation_run(
                id,
                Epoch::new(1_010),
                "error",
                3,
                "It cannot run.",
                Some(found),
            )
            .unwrap();
        let run = &shared
            .automation_runs("abcd1234", 1, Epoch::new(1_010))
            .unwrap()[0];
        assert_eq!(run.summary, "It cannot run.");
        assert_eq!(run.found.as_deref(), Some(found));
        assert_eq!(run.outcome.as_deref(), Some("error"));
        assert!(!run.running, "a run that ended is not going");
    }

    #[test]
    fn a_beat_after_the_end_changes_nothing() {
        let (_tmp, shared) = shared();
        let id = shared
            .record_automation_run("abcd1234", Epoch::new(1_000))
            .unwrap();
        shared
            .finish_automation_run(id, Epoch::new(1_010), "ok", 0, "", None)
            .unwrap();
        shared.beat_automation_run(id, Epoch::new(1_020)).unwrap();
        let alive_at: i64 = shared
            .conn
            .query_row(
                "SELECT alive_at FROM automation_runs WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(alive_at, 1_000);
        let run = &shared
            .automation_runs("abcd1234", 1, Epoch::new(1_020))
            .unwrap()[0];
        assert!(!run.running && run.found.is_none());
    }

    #[test]
    fn the_table_rejects_the_wrong_types() {
        let (_tmp, shared) = shared();
        let result = shared.conn.execute(
            "INSERT INTO pushbacks (pk, at_ms, until_ms, reason) VALUES ('x', 1, 1, '429')",
            [],
        );
        assert!(result.is_err());
    }
}
