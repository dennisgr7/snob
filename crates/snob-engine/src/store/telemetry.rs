use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use rusqlite::{Connection, params};
use rusqlite_migration::{M, Migrations};
use snob_core::EpochMs;
use snob_core::telemetry::{Event, Front, Op, Record, ShapeId, Skeleton};

use super::db::StoreError;
use super::fs_security;
use super::paths::AppPaths;

const CHAIN: [&str; 1] = [include_str!("db/sql/telemetry/001_events.sql")];

static MIGRATIONS: LazyLock<Migrations<'static>> =
    LazyLock::new(|| Migrations::new(CHAIN.iter().map(|sql| M::up(sql)).collect()));

const FILE: &str = "telemetry.db";

pub const KEPT_FOR: Duration = Duration::from_secs(30 * 24 * 3600);

pub const AT_MOST: u64 = 128 * 1024 * 1024;

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the figure the cap is worked out from, held by a test"
    )
)]
pub const ROW_BYTES: u64 = 250;

pub const SHAPES_AT_MOST: i64 = 4_096;

const SWEEP_EVERY_MS: i64 = 3_600_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    pub kept_for: Duration,
    pub at_most: u64,
}

pub const CAPS: Caps = Caps {
    kept_for: KEPT_FOR,
    at_most: AT_MOST,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meta {
    SweptMs,
    Offer,
    OfferMs,
    OfferShown(Front),
    SuggestedMs,
    AnsweredMs,
}

impl Meta {
    pub const fn as_str(self) -> &'static str {
        match self {
            Meta::SweptMs => "swept_ms",
            Meta::Offer => "offer",
            Meta::OfferMs => "offer_ms",
            Meta::OfferShown(Front::Cli) => "offer_shown_cli",
            Meta::OfferShown(Front::Mcp) => "offer_shown_mcp",
            Meta::OfferShown(Front::App) => "offer_shown_app",
            Meta::OfferShown(Front::Other) => "offer_shown_other",
            Meta::SuggestedMs => "suggested_ms",
            Meta::AnsweredMs => "answered_ms",
        }
    }

    pub fn of_the_offer() -> impl Iterator<Item = Meta> {
        [Meta::Offer, Meta::OfferMs]
            .into_iter()
            .chain(Front::ALL.iter().map(|front| Meta::OfferShown(*front)))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Kept {
    pub id: i64,
    pub record: Record,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeptShape {
    pub id: ShapeId,
    pub op: Option<Op>,
    pub skeleton: Skeleton,
    pub first: EpochMs,
    pub last: EpochMs,
    pub times: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Weight {
    pub events: u64,
    pub bytes: u64,
    pub oldest: Option<EpochMs>,
    pub newest: Option<EpochMs>,
}

pub struct Telemetry {
    conn: Connection,
}

impl Telemetry {
    pub fn open(paths: &AppPaths) -> Result<Option<Self>, StoreError> {
        let dir = paths.telemetry_dir();
        if !fs_security::create_private_inside(&dir)? {
            return Ok(None);
        }
        let path = file(paths);
        match Self::open_at(&path) {
            Err(e) if damaged(&e) => {
                tracing::warn!(error = %e, "the telemetry file was damaged; it is started again");
                for file in [path.clone(), sidecar(&path, "-wal"), sidecar(&path, "-shm")] {
                    match std::fs::remove_file(&file) {
                        Ok(()) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(source) => {
                            return Err(
                                super::paths::PathError::Write { path: file, source }.into()
                            );
                        }
                    }
                }
                Self::open_at(&path).map(Some)
            }
            opened => opened.map(Some),
        }
    }

    pub fn open_existing(paths: &AppPaths) -> Result<Option<Self>, StoreError> {
        let path = file(paths);
        if !path.exists() {
            return Ok(None);
        }
        Self::open_at(&path).map(Some)
    }

    fn open_at(path: &Path) -> Result<Self, StoreError> {
        let mut conn = Connection::open(path)?;
        super::db::configure(&conn)?;
        super::db::reject_newer_schema(&conn, path, CHAIN.len())?;
        if super::db::user_version(&conn)? == 0 {
            conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
        }
        super::db::migrate(&mut conn, &MIGRATIONS)?;
        Ok(Self { conn })
    }

    pub fn write(&mut self, records: &[Record]) -> Result<(), StoreError> {
        let transaction = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        {
            let mut insert = transaction.prepare_cached(
                "INSERT OR IGNORE INTO events (at_ms, run, seq, kind, grade, body)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for record in records {
                insert.execute(params![
                    record.at.get(),
                    record.run as i64,
                    record.seq,
                    record.event.kind().as_str(),
                    record.event.grade() as i64,
                    serde_json::to_string(&record.event).map_err(to_sql)?
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn shape(
        &self,
        op: Op,
        skeleton: &Skeleton,
        at: EpochMs,
        times: u32,
    ) -> Result<ShapeId, StoreError> {
        let id = skeleton.id();
        self.conn.execute(
            "INSERT INTO shapes (id, op, shape, first_ms, last_ms, times)
             VALUES (?1, ?2, ?3, ?4, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET last_ms = excluded.last_ms, times = times + excluded.times",
            params![
                id.get() as i64,
                op.as_str(),
                serde_json::to_string(skeleton).map_err(to_sql)?,
                at.get(),
                times
            ],
        )?;
        self.conn.execute(
            "DELETE FROM shapes WHERE id IN
               (SELECT id FROM shapes ORDER BY last_ms DESC, id LIMIT -1 OFFSET ?1)",
            params![SHAPES_AT_MOST],
        )?;
        Ok(id)
    }

    pub fn sweep(&mut self, now: EpochMs) -> Result<bool, StoreError> {
        let swept = self.moment(Meta::SweptMs)?;
        if swept.is_some_and(|swept| swept <= now && now - swept < SWEEP_EVERY_MS) {
            return Ok(false);
        }
        self.sweep_within(now, CAPS)?;
        Ok(true)
    }

    pub fn sweep_within(&mut self, now: EpochMs, caps: Caps) -> Result<(), StoreError> {
        let before = (now - caps.kept_for).get();
        self.conn
            .execute("DELETE FROM events WHERE at_ms < ?1", params![before])?;
        self.conn
            .execute("DELETE FROM shapes WHERE last_ms < ?1", params![before])?;
        if self.used()? > caps.at_most {
            while self.used()? > caps.at_most / 10 * 9 {
                let gone = self.conn.execute(
                    "DELETE FROM events WHERE id IN
                       (SELECT id FROM events ORDER BY id
                        LIMIT max(1, (SELECT count(*) FROM events) / 10))",
                    [],
                )?;
                if gone == 0 {
                    break;
                }
            }
        }
        self.forget_an_offer_gone_by()?;
        self.conn.execute_batch("PRAGMA incremental_vacuum")?;
        self.set_moment(Meta::SweptMs, now)
    }

    fn forget_an_offer_gone_by(&self) -> Result<(), StoreError> {
        let Some(raised) = self.moment(Meta::OfferMs)? else {
            return Ok(());
        };
        let oldest: Option<i64> =
            self.conn
                .query_row("SELECT min(at_ms) FROM events", [], |row| row.get(0))?;
        if oldest.is_none_or(|oldest| raised.get() < oldest) {
            self.forget_the_offer()?;
        }
        Ok(())
    }

    pub fn forget_the_offer(&self) -> Result<(), StoreError> {
        for key in Meta::of_the_offer() {
            self.set_token(key, None)?;
        }
        Ok(())
    }

    fn used(&self) -> Result<u64, StoreError> {
        let pragma = |name: &str| -> Result<i64, StoreError> {
            Ok(self
                .conn
                .query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))?)
        };
        let pages = pragma("page_count")? - pragma("freelist_count")?;
        Ok(u64::try_from(pages * pragma("page_size")?).unwrap_or(0))
    }

    pub fn newest(&self, n: u32) -> Result<Vec<Kept>, StoreError> {
        let mut kept = self.read(
            "SELECT id, at_ms, run, seq, body FROM events ORDER BY id DESC LIMIT ?1",
            params![n],
        )?;
        kept.reverse();
        Ok(kept)
    }

    pub fn counts(&self) -> Result<Vec<(String, u64)>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT kind, count(*) FROM events GROUP BY kind ORDER BY kind")?;
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut counts = Vec::new();
        for row in rows {
            let (kind, count) = row?;
            counts.push((kind, u64::try_from(count).unwrap_or(0)));
        }
        Ok(counts)
    }

    pub fn all(&self) -> Result<Vec<Kept>, StoreError> {
        self.read(
            "SELECT id, at_ms, run, seq, body FROM events ORDER BY id",
            [],
        )
    }

    pub fn shapes(&self) -> Result<Vec<KeptShape>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, op, shape, first_ms, last_ms, times FROM shapes ORDER BY last_ms DESC, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut shapes = Vec::new();
        for row in rows {
            let (id, op, shape, first, last, times) = row?;
            let Ok(skeleton) = serde_json::from_str(&shape) else {
                continue;
            };
            shapes.push(KeptShape {
                id: ShapeId::new(id as u64),
                op: Op::parse(&op),
                skeleton,
                first: EpochMs::new(first),
                last: EpochMs::new(last),
                times: u64::try_from(times).unwrap_or(0),
            });
        }
        Ok(shapes)
    }

    pub fn weigh(&self) -> Result<Weight, StoreError> {
        let (events, oldest, newest) = self.conn.query_row(
            "SELECT count(*), min(at_ms), max(at_ms) FROM events",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            },
        )?;
        Ok(Weight {
            events: u64::try_from(events).unwrap_or(0),
            bytes: self.used()?,
            oldest: oldest.map(EpochMs::new),
            newest: newest.map(EpochMs::new),
        })
    }

    pub fn moment(&self, key: Meta) -> Result<Option<EpochMs>, StoreError> {
        let value = super::db::meta_get(&self.conn, key.as_str())?;
        Ok(value.and_then(|value| value.parse().ok()).map(EpochMs::new))
    }

    pub fn set_moment(&self, key: Meta, at: EpochMs) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key.as_str(), at.get().to_string()],
        )?;
        Ok(())
    }

    pub fn token(&self, key: Meta) -> Result<Option<String>, StoreError> {
        super::db::meta_get(&self.conn, key.as_str())
    }

    pub fn set_token(&self, key: Meta, token: Option<&'static str>) -> Result<(), StoreError> {
        match token {
            Some(token) => self.conn.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key.as_str(), token],
            )?,
            None => self
                .conn
                .execute("DELETE FROM meta WHERE key = ?1", params![key.as_str()])?,
        };
        Ok(())
    }

    fn read(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<Kept>, StoreError> {
        let mut statement = self.conn.prepare(sql)?;
        let rows = statement.query_map(params, |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        let mut kept = Vec::new();
        for row in rows {
            let (id, at, run, seq, body) = row?;
            let Ok(event) = serde_json::from_str::<Event>(&body) else {
                continue;
            };
            kept.push(Kept {
                id,
                record: Record {
                    at: EpochMs::new(at),
                    run: run as u64,
                    seq: u32::try_from(seq).unwrap_or(u32::MAX),
                    event,
                },
            });
        }
        Ok(kept)
    }
}

pub fn file(paths: &AppPaths) -> PathBuf {
    paths.telemetry_dir().join(FILE)
}

pub fn forget(paths: &AppPaths) -> std::io::Result<()> {
    match fs_security::remove_tree_patiently(&paths.telemetry_dir()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

fn damaged(error: &StoreError) -> bool {
    match error {
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(e, _)) => matches!(
            e.code,
            rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt
        ),
        StoreError::Migration(_) => true,
        _ => false,
    }
}

fn to_sql(error: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::ToSqlConversionFailure(error.into())
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

#[cfg(test)]
mod tests;
