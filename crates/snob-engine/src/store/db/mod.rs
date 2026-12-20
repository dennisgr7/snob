pub mod accounts;
pub mod answers;
pub mod automation_marks;
pub(crate) mod claim_owner;
pub mod deliveries;
pub mod forget;
pub mod mcp_acts;
mod migrations;
pub mod own_writes;
pub mod rate_budget;
pub mod shared;
pub mod snapshots;
pub mod users;
pub mod watch;
pub mod watch_posts;

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};
use rusqlite_migration::Migrations;
use thiserror::Error;

use crate::store::paths::{AccountPaths, PathError};
use snob_core::Pk;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("could not apply migrations: {0}")]
    Migration(#[from] rusqlite_migration::Error),
    #[error(transparent)]
    Paths(#[from] PathError),
    #[error(
        "the database at {path} was written by a newer version of snob: it is at schema \
         {found} and this build knows {known}.\nUpgrade snob, or point this one at a \
         different data directory."
    )]
    SchemaFromNewerSnob {
        path: String,
        found: i64,
        known: usize,
    },
    #[error("another process took over this walk")]
    ClaimTaken,
}

#[inline]
pub(crate) fn pk_to_sql(pk: Pk) -> i64 {
    pk.get() as i64
}

#[inline]
pub(crate) fn pk_from_sql(value: i64) -> Pk {
    Pk::new(value as u64)
}

#[inline]
pub(crate) fn count_to_sql(count: u64) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

#[inline]
pub(crate) fn count_from_sql(value: i64) -> Option<u64> {
    u64::try_from(value).ok()
}

#[inline]
pub(crate) fn standing_to_sql(
    you_follow: Option<bool>,
    you_requested: Option<bool>,
) -> Option<i64> {
    let (follows, requested) = (you_follow?, you_requested?);
    Some(i64::from(follows) | i64::from(requested) << 1)
}

#[inline]
pub(crate) fn standing_from_sql(value: Option<i64>) -> (Option<bool>, Option<bool>) {
    match value {
        Some(bits @ 0..=3) => (Some(bits & 1 != 0), Some(bits & 2 != 0)),
        _ => (None, None),
    }
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(paths: &AccountPaths) -> Result<Self, StoreError> {
        paths.ensure_dirs()?;
        Self::open_at(&paths.db_file())
    }

    pub fn open_existing(paths: &AccountPaths) -> Result<Option<Self>, StoreError> {
        let flags =
            rusqlite::OpenFlags::default().difference(rusqlite::OpenFlags::SQLITE_OPEN_CREATE);
        match Connection::open_with_flags(paths.db_file(), flags) {
            Ok(conn) => Self::opened(conn, &paths.db_file()).map(Some),
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::CannotOpen && !paths.db_file().exists() =>
            {
                Ok(None)
            }
            Err(e) => Err(e.into()),
        }
    }

    pub fn read_existing(paths: &AccountPaths) -> Result<Option<Self>, StoreError> {
        let conn = read_only(&paths.db_file(), &migrations::MIGRATIONS, migrations::COUNT)?;
        Ok(conn.map(|conn| Self { conn }))
    }

    pub fn open_at(path: &Path) -> Result<Self, StoreError> {
        Self::opened(Connection::open(path)?, path)
    }

    fn opened(mut conn: Connection, path: &Path) -> Result<Self, StoreError> {
        configure(&conn)?;
        reject_newer_schema(&conn, path, migrations::COUNT)?;
        migrate(&mut conn, &migrations::MIGRATIONS)?;
        Ok(Self { conn })
    }

    #[doc(hidden)]
    pub fn in_memory() -> Result<Self, StoreError> {
        Self::opened(Connection::open_in_memory()?, Path::new(":memory:"))
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn remembered(&self, key: &str) -> Result<Option<String>, StoreError> {
        meta_get(&self.conn, key)
    }

    pub fn remember(&self, key: &str, value: &str) -> Result<(), StoreError> {
        meta_set(&self.conn, key, value)
    }
}

pub(in crate::store) fn migrate(
    conn: &mut Connection,
    migrations: &Migrations<'_>,
) -> Result<(), StoreError> {
    let before = user_version(conn).unwrap_or(0);

    conn.pragma_update(None, "foreign_keys", "OFF")?;
    let outcome = migrations.to_latest(conn);
    conn.pragma_update(None, "foreign_keys", "ON")?;
    if let Err(e) = outcome {
        if migrations
            .pending_migrations(conn)
            .map_or(true, |pending| pending > 0)
        {
            return Err(e.into());
        }
        tracing::debug!(error = %e, "another process migrated the database first");
    }

    if user_version(conn).unwrap_or(0) > before
        && let Err(e) = conn.execute_batch("VACUUM")
    {
        tracing::debug!(error = %e, "the database could not be compacted after migrating");
    }

    Ok(())
}

pub(in crate::store) fn meta_get(
    conn: &Connection,
    key: &str,
) -> Result<Option<String>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?)
}

pub(in crate::store) fn meta_set(
    conn: &Connection,
    key: &str,
    value: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
pub(crate) fn plan(conn: &Connection, sql: &str) -> String {
    let mut statement = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .expect("the statement compiles");
    let unbound = vec![rusqlite::types::Null; statement.parameter_count()];
    statement
        .query_map(rusqlite::params_from_iter(unbound), |row| {
            row.get::<_, String>(3)
        })
        .expect("the plan is read")
        .collect::<Result<Vec<_>, _>>()
        .expect("every step is text")
        .join("\n")
}

pub(in crate::store) fn user_version(conn: &Connection) -> Result<i64, StoreError> {
    Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

const BUSY_WITHIN: Duration = Duration::from_millis(5_000);

fn use_wal(conn: &Connection) -> rusqlite::Result<()> {
    let since = Instant::now();
    loop {
        let mode = conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        });
        match mode {
            Err(e)
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                    && since.elapsed() < BUSY_WITHIN =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            other => return other.map(drop),
        }
    }
}

pub(in crate::store) fn configure(conn: &Connection) -> Result<(), StoreError> {
    conn.busy_timeout(BUSY_WITHIN)?;
    use_wal(conn)?;

    conn.pragma_update(None, "synchronous", "NORMAL")?;

    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.pragma_update(None, "cache_size", -8_000)?;

    conn.pragma_update(None, "secure_delete", "ON")?;

    conn.pragma_update(None, "journal_size_limit", 4 * 1024 * 1024)?;

    defend(conn)?;
    Ok(())
}

pub(crate) fn defend(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update(None, "trusted_schema", "OFF")?;
    conn.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    Ok(())
}

pub(crate) fn read_only(
    path: &Path,
    migrations: &Migrations<'_>,
    known: usize,
) -> Result<Option<Connection>, StoreError> {
    if !path.exists() {
        return Ok(None);
    }
    let flags = rusqlite::OpenFlags::default().difference(rusqlite::OpenFlags::SQLITE_OPEN_CREATE);
    let in_use = sidecar(path, "-wal").exists() || sidecar(path, "-shm").exists();
    let conn = match Connection::open_with_flags(path, flags) {
        Ok(conn) => conn,
        Err(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::CannotOpen && !path.exists() =>
        {
            return Ok(None);
        }
        Err(e) => return Err(e.into()),
    };
    conn.busy_timeout(Duration::from_millis(5_000))?;
    conn.set_db_config(
        rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE,
        in_use,
    )?;
    defend(&conn)?;
    conn.pragma_update(None, "query_only", "ON")?;
    reject_newer_schema(&conn, path, known)?;
    if usize::try_from(user_version(&conn)?).is_ok_and(|found| found == known) {
        return Ok(Some(conn));
    }

    let mut copy = Connection::open_in_memory()?;
    rusqlite::backup::Backup::new(&conn, &mut copy)?.run_to_completion(
        i32::MAX,
        Duration::from_millis(50),
        None,
    )?;
    drop(conn);
    configure(&copy)?;
    migrate(&mut copy, migrations)?;
    copy.pragma_update(None, "query_only", "ON")?;
    Ok(Some(copy))
}

fn sidecar(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

pub(in crate::store) fn reject_newer_schema(
    conn: &Connection,
    path: &Path,
    known: usize,
) -> Result<(), StoreError> {
    let found = user_version(conn)?;
    if found as usize > known {
        return Err(StoreError::SchemaFromNewerSnob {
            path: path.display().to_string(),
            found,
            known,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rusqlite_migration::M;

    use super::*;

    #[test]
    fn an_id_survives_the_round_trip() {
        for n in [0, 1, 4_340_136_074, 71_234_567_890, i64::MAX as u64] {
            let pk = Pk::new(n);
            assert_eq!(pk_from_sql(pk_to_sql(pk)), pk);
        }
    }

    #[test]
    fn migrations_are_applied_on_open() {
        let db = Store::in_memory().unwrap();
        let tables: i64 = db
            .conn()
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'users'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 1);
    }

    #[test]
    fn tables_reject_the_wrong_types() {
        let db = Store::in_memory().unwrap();
        let result = db.conn().execute(
            "INSERT INTO users (pk, username, first_seen, last_seen)
             VALUES ('not a number', 'x', 0, 0)",
            [],
        );
        assert!(result.is_err(), "STRICT is not active");
    }

    #[test]
    fn foreign_keys_are_enforced() {
        let db = Store::in_memory().unwrap();
        let result = db.conn().execute(
            "INSERT INTO snapshot_members (snapshot_id, user_pk, ordinal) VALUES (999, 999, 0)",
            [],
        );
        assert!(result.is_err(), "foreign_keys is not active");
    }

    #[test]
    fn a_migration_that_rebuilds_a_table_keeps_its_children() {
        let rebuild_snapshots = "
            DROP VIEW usable_snapshots;
            CREATE TABLE snapshots_new (
              id             INTEGER PRIMARY KEY,
              account_pk     INTEGER NOT NULL REFERENCES accounts(pk) ON DELETE CASCADE,
              kind           TEXT    NOT NULL,
              source         TEXT    NOT NULL DEFAULT 'live',
              started_at     INTEGER NOT NULL,
              taken_at       INTEGER,
              complete       INTEGER NOT NULL DEFAULT 0,
              member_count   INTEGER NOT NULL DEFAULT 0,
              declared_count INTEGER,
              pages          INTEGER NOT NULL DEFAULT 0,
              requests       INTEGER NOT NULL DEFAULT 0,
              next_cursor    TEXT,
              resumes        INTEGER NOT NULL DEFAULT 0,
              stopped_by     TEXT
            ) STRICT;
            INSERT INTO snapshots_new SELECT
              id, account_pk, kind, source, started_at, taken_at, complete,
              member_count, declared_count, pages, requests, next_cursor,
              resumes, stopped_by FROM snapshots;
            DROP TABLE snapshots;
            ALTER TABLE snapshots_new RENAME TO snapshots;
            CREATE VIEW usable_snapshots AS
              SELECT * FROM snapshots WHERE complete = 1 AND taken_at IS NOT NULL;";

        let mut conn = Connection::open_in_memory().unwrap();
        configure(&conn).unwrap();

        let first = Migrations::new(vec![M::up(include_str!("sql/001_initial.sql"))]);
        migrate(&mut conn, &first).unwrap();
        conn.execute_batch(
            "INSERT INTO users (pk, username, first_seen, last_seen) VALUES (1, 'someone', 0, 0);
             INSERT INTO accounts (pk, is_self, added_at) VALUES (1, 1, 0);
             INSERT INTO snapshots (id, account_pk, kind, source, started_at, taken_at, complete)
               VALUES (1, 1, 'followers', 'live', 0, 0, 1);
             INSERT INTO snapshot_members (snapshot_id, user_pk, ordinal) VALUES (1, 1, 0);",
        )
        .unwrap();

        let second = Migrations::new(vec![
            M::up(include_str!("sql/001_initial.sql")),
            M::up(rebuild_snapshots),
        ]);
        migrate(&mut conn, &second).unwrap();

        let members: i64 = conn
            .query_row("SELECT count(*) FROM snapshot_members", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(
            members, 1,
            "the rebuild cascaded the members away and left the snapshot claiming to be complete"
        );

        let orphan = conn.execute(
            "INSERT INTO snapshot_members (snapshot_id, user_pk, ordinal) VALUES (999, 999, 0)",
            [],
        );
        assert!(orphan.is_err(), "migrate left foreign_keys off");
    }

    #[test]
    fn the_file_uses_wal() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Store::open_at(&tmp.path().join("test.db")).unwrap();
        let mode: String = db
            .conn()
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }

    #[test]
    fn a_database_being_made_by_another_is_waited_for() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("test.db");
        let first = Connection::open(&path).unwrap();
        first
            .execute_batch("BEGIN IMMEDIATE; CREATE TABLE made (id INTEGER)")
            .unwrap();
        let held = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            first.execute_batch("COMMIT").unwrap();
        });

        let second = Connection::open(&path).unwrap();
        configure(&second).unwrap();
        held.join().unwrap();
        let mode: String = second
            .query_row("PRAGMA journal_mode", [], |row| row.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }

    #[test]
    fn an_account_without_a_database_is_not_given_one() {
        let tmp = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(tmp.path()).account(Pk::new(42));

        assert!(Store::open_existing(&account).unwrap().is_none());
        assert!(!account.dir().exists(), "nothing was created for it");

        drop(Store::open(&account).unwrap());
        assert!(Store::open_existing(&account).unwrap().is_some());
    }

    #[test]
    fn a_report_reads_the_database_and_leaves_it_as_it_was() {
        let tmp = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(tmp.path()).account(Pk::new(42));
        assert!(Store::read_existing(&account).unwrap().is_none());
        assert!(!account.dir().exists(), "nothing was created for it");

        account.ensure_dirs().unwrap();
        let path = account.db_file();
        {
            let mut conn = Connection::open(&path).unwrap();
            configure(&conn).unwrap();
            let older = Migrations::new(
                migrations::CHAIN[..migrations::COUNT - 2]
                    .iter()
                    .map(|sql| rusqlite_migration::M::up(sql))
                    .collect(),
            );
            migrate(&mut conn, &older).unwrap();
            conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();

        let read = Store::read_existing(&account).unwrap().unwrap();
        assert_eq!(
            user_version(read.conn()).unwrap() as usize,
            migrations::COUNT,
            "the report reads the current schema"
        );
        drop(read);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the file was changed"
        );

        drop(Store::open(&account).unwrap());
        let read = Store::read_existing(&account).unwrap().unwrap();
        assert!(
            read.remember("key", "value").is_err(),
            "a write went through a report's connection"
        );
    }

    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_report_leaves_the_directory_as_it_found_it() {
        let tmp = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(tmp.path()).account(Pk::new(42));
        drop(Store::open(&account).unwrap());
        let before = names_in(&account.dir());
        assert!(
            !before.iter().any(|name| name.ends_with("-wal")),
            "a database closed by its last connection keeps no log: {before:?}"
        );

        let read = Store::read_existing(&account).unwrap().unwrap();
        crate::store::db::accounts::own(read.conn()).unwrap();
        drop(read);
        assert_eq!(names_in(&account.dir()), before);
    }

    #[test]
    fn a_report_beside_a_writer_folds_nothing_in() {
        let tmp = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(tmp.path()).account(Pk::new(42));
        let writer = Store::open(&account).unwrap();
        writer.remember("key", "value").unwrap();
        let before = std::fs::read(account.db_file()).unwrap();
        let names = names_in(&account.dir());

        let read = Store::read_existing(&account).unwrap().unwrap();
        assert_eq!(
            read.remembered("key").unwrap().as_deref(),
            Some("value"),
            "the report reads what the writer committed, log included"
        );
        drop(read);

        assert_eq!(std::fs::read(account.db_file()).unwrap(), before);
        assert_eq!(names_in(&account.dir()), names);
        drop(writer);
    }

    #[test]
    fn a_database_from_a_newer_snob_says_so() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("ahead.db");

        Store::open_at(&path).unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", (migrations::COUNT + 3) as i64)
                .unwrap();
        }

        let Err(error) = Store::open_at(&path) else {
            panic!("a database from a newer snob should be refused");
        };
        assert!(
            matches!(error, StoreError::SchemaFromNewerSnob { .. }),
            "{error}"
        );
        let said = error.to_string();
        assert!(said.contains("newer version of snob"), "{said}");
        assert!(
            !said.contains("Delete"),
            "deleting it throws away every capture: {said}"
        );
    }
}
