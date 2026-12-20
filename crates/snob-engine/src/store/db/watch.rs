use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use super::{StoreError, pk_from_sql, pk_to_sql};
use snob_core::model::ListKind;
use snob_core::outcome::RecordedOutcome;
use snob_core::watch::Rename;
use snob_core::{Epoch, Pk};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub snapshot_id: Option<i64>,
    pub compared_at: Epoch,
}

pub fn mark(conn: &Connection, account_pk: Pk, kind: ListKind) -> Result<Option<Mark>, StoreError> {
    let mark = conn
        .query_row(
            "SELECT snapshot_id, compared_at FROM watch_marks
             WHERE account_pk = ?1 AND kind = ?2",
            params![pk_to_sql(account_pk), kind.as_str()],
            |row| {
                Ok(Mark {
                    snapshot_id: row.get(0)?,
                    compared_at: Epoch::new(row.get(1)?),
                })
            },
        )
        .optional()?;
    Ok(mark)
}

pub(super) const KEEP_FOR_SECS: i64 = 30 * 24 * 3_600;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Swept {
    pub captures: usize,
    pub given_up: usize,
}

pub fn prune(conn: &Connection, now: Epoch) -> Result<Swept, StoreError> {
    let removed = super::snapshots::prune(conn, now)?;

    let given_up = super::deliveries::expire_stale(conn, now)?;
    super::deliveries::forget_settled(conn, now)?;

    conn.execute(
        "DELETE FROM watch_runs
         WHERE started_at < ?1
           AND id NOT IN (SELECT id FROM newest_run)",
        params![(now - Duration::from_secs(KEEP_RUNS_FOR_SECS as u64)).get()],
    )?;

    let posts = super::watch_posts::prune(conn, now)?;

    Ok(Swept {
        captures: removed + posts,
        given_up,
    })
}

const KEEP_RUNS_FOR_SECS: i64 = 30 * 24 * 3_600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub account_pk: Pk,
    pub started_at: Epoch,
    pub finished_at: Option<Epoch>,
    pub requests: u32,
    pub outcome: Option<RecordedOutcome>,
    pub changes: u32,
    pub posts_skipped: Option<String>,
    pub due_at: Option<Epoch>,
    pub began_at: Option<Epoch>,
}

pub fn record_run(conn: &Connection, run: &Run) -> Result<i64, StoreError> {
    conn.execute(
        "INSERT INTO watch_runs
             (account_pk, started_at, finished_at, requests, outcome, changes, posts_skipped,
              due_at, began_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            pk_to_sql(run.account_pk),
            run.started_at.get(),
            run.finished_at.map(Epoch::get),
            run.requests,
            run.outcome.as_ref().map(RecordedOutcome::as_str),
            run.changes,
            run.posts_skipped,
            run.due_at.map(Epoch::get),
            run.began_at.map(Epoch::get),
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn last_runs(conn: &Connection) -> Result<Vec<Run>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT account_pk, started_at, finished_at, requests, outcome, changes, posts_skipped,
                due_at, began_at
         FROM newest_run
         ORDER BY account_pk",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(Run {
            account_pk: pk_from_sql(row.get(0)?),
            started_at: Epoch::new(row.get(1)?),
            finished_at: row.get::<_, Option<i64>>(2)?.map(Epoch::new),
            requests: row.get(3)?,
            outcome: row
                .get::<_, Option<String>>(4)?
                .as_deref()
                .map(RecordedOutcome::from_token),
            changes: row.get(5)?,
            posts_skipped: row.get(6)?,
            due_at: row.get::<_, Option<i64>>(7)?.map(Epoch::new),
            began_at: row.get::<_, Option<i64>>(8)?.map(Epoch::new),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn last_started(conn: &Connection) -> Result<Option<Epoch>, StoreError> {
    let started = conn
        .query_row(LAST_STARTED, [], |row| row.get::<_, i64>(0))
        .optional()?;
    Ok(started.map(Epoch::new))
}

const LAST_STARTED: &str =
    "SELECT started_at FROM watch_runs ORDER BY started_at DESC, id DESC LIMIT 1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountMark {
    pub account_pk: Pk,
    pub kind: ListKind,
    pub snapshot_id: Option<i64>,
    pub compared_at: Epoch,
}

pub fn all_marks(conn: &Connection) -> Result<Vec<AccountMark>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT account_pk, kind, snapshot_id, compared_at
         FROM watch_marks ORDER BY compared_at DESC, account_pk, kind",
    )?;
    let rows = stmt.query_map([], |row| {
        let kind: String = row.get(1)?;
        Ok((
            row.get::<_, i64>(0)?,
            kind,
            row.get(2)?,
            Epoch::new(row.get(3)?),
        ))
    })?;

    let mut marks = Vec::new();
    for row in rows {
        let (pk, kind, snapshot_id, compared_at) = row?;
        let Ok(kind) = kind.parse::<ListKind>() else {
            tracing::warn!(kind, "a watch mark names a list this version does not know");
            continue;
        };
        marks.push(AccountMark {
            account_pk: pk_from_sql(pk),
            kind,
            snapshot_id,
            compared_at,
        });
    }
    Ok(marks)
}

pub fn history_head(conn: &Connection) -> Result<i64, StoreError> {
    let head = conn.query_row(
        "SELECT coalesce(MAX(id), 0) FROM username_history",
        [],
        |row| row.get(0),
    )?;
    Ok(head)
}

fn set_mark(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
    snapshot_id: i64,
    at: Epoch,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO watch_marks (account_pk, kind, snapshot_id, compared_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(account_pk, kind) DO UPDATE SET
             snapshot_id    = excluded.snapshot_id,
             compared_at    = excluded.compared_at",
        params![pk_to_sql(account_pk), kind.as_str(), snapshot_id, at.get()],
    )?;
    Ok(())
}

pub fn rename_cursor(conn: &Connection, account_pk: Pk) -> Result<i64, StoreError> {
    let cursor = conn
        .query_row(
            "SELECT cursor FROM watch_renames WHERE account_pk = ?1",
            params![pk_to_sql(account_pk)],
            |row| row.get(0),
        )
        .optional()?;
    Ok(cursor.unwrap_or(0))
}

fn set_rename_cursor(
    conn: &Connection,
    account_pk: Pk,
    cursor: i64,
    at: Epoch,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO watch_renames (account_pk, cursor, marked_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(account_pk) DO UPDATE SET
             cursor    = excluded.cursor,
             marked_at = excluded.marked_at",
        params![pk_to_sql(account_pk), cursor, at.get()],
    )?;
    Ok(())
}

const INTERVAL_SEED: &str = "interval_seeded_at";

pub fn interval_seeded_at(conn: &Connection) -> Result<Option<Epoch>, StoreError> {
    let at = conn
        .query_row(
            "SELECT value FROM watch_state WHERE key = ?1",
            params![INTERVAL_SEED],
            |row| row.get::<_, i64>(0),
        )
        .optional()?;
    Ok(at.map(Epoch::new))
}

pub fn renames_already_sent(
    conn: &Connection,
    account_pk: Pk,
) -> Result<std::collections::HashSet<i64>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT history_id FROM watch_renames_sent WHERE account_pk = ?1")?;
    let rows = stmt.query_map(params![pk_to_sql(account_pk)], |row| row.get::<_, i64>(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn record_renames_sent(
    conn: &Connection,
    account_pk: Pk,
    history_ids: &[i64],
    at: Epoch,
) -> Result<(), StoreError> {
    if history_ids.is_empty() {
        return Ok(());
    }
    let mut insert = conn.prepare(
        "INSERT INTO watch_renames_sent (account_pk, history_id, sent_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(account_pk, history_id) DO NOTHING",
    )?;
    for id in history_ids {
        insert.execute(params![pk_to_sql(account_pk), id, at.get()])?;
    }
    Ok(())
}

pub struct Queued<'a> {
    pub run_id: &'a str,
    pub body: &'a str,
    pub destination: &'a str,
    pub form: Option<&'a super::deliveries::Form>,
}

#[cfg(any(test, feature = "fixtures"))]
#[expect(
    clippy::too_many_arguments,
    reason = "everything one report commits, in the one transaction that has to hold it"
)]
pub fn commit_report(
    store: &mut super::Store,
    account_pk: Pk,
    marks: &[(ListKind, i64)],
    at: Epoch,
    rename_cursor: Option<i64>,
    renames_sent: &[i64],
    posts: Option<&super::watch_posts::Commit>,
    delivery: Option<Queued<'_>>,
) -> Result<Option<i64>, StoreError> {
    let deliveries: Vec<Queued<'_>> = delivery.into_iter().collect();
    Ok(commit_report_all(
        store,
        account_pk,
        marks,
        at,
        rename_cursor,
        renames_sent,
        posts,
        &deliveries,
    )?
    .pop())
}

#[expect(
    clippy::too_many_arguments,
    reason = "everything one report commits, in the one transaction that has to hold it"
)]
pub fn commit_report_all(
    store: &mut super::Store,
    account_pk: Pk,
    marks: &[(ListKind, i64)],
    at: Epoch,
    rename_cursor: Option<i64>,
    renames_sent: &[i64],
    posts: Option<&super::watch_posts::Commit>,
    deliveries: &[Queued<'_>],
) -> Result<Vec<i64>, StoreError> {
    let tx = store.conn_mut().transaction()?;

    let mut queued = Vec::new();
    for one in deliveries {
        queued.push(super::deliveries::enqueue_as(
            &tx,
            one.run_id,
            account_pk,
            one.body,
            at,
            one.destination,
            one.form,
        )?);
    }

    for &(kind, snapshot_id) in marks {
        set_mark(&tx, account_pk, kind, snapshot_id, at)?;
    }

    if let Some(posts) = posts {
        super::watch_posts::write(&tx, account_pk, posts, at)?;
    }

    if let Some(cursor) = rename_cursor {
        set_rename_cursor(&tx, account_pk, cursor, at)?;
    }

    record_renames_sent(&tx, account_pk, renames_sent, at)?;
    if let Some(cursor) = rename_cursor {
        tx.execute(
            "DELETE FROM watch_renames_sent WHERE account_pk = ?1 AND history_id <= ?2",
            params![pk_to_sql(account_pk), cursor],
        )?;
    }

    tx.commit()?;
    Ok(queued)
}

pub fn renames_since(
    conn: &Connection,
    snapshot_id: i64,
    since: i64,
    head: i64,
) -> Result<Vec<Rename>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT h.pk, h.id, h.username, u.username, h.changed_at
         FROM username_history h
         JOIN users u            ON u.pk = h.pk
         JOIN snapshot_members m ON m.user_pk = h.pk AND m.snapshot_id = ?1
         WHERE h.id > ?2 AND h.id <= ?3
           AND h.id = (
             SELECT MIN(e.id) FROM username_history e
             WHERE e.pk = h.pk AND e.id > ?2 AND e.id <= ?3
           )
         ORDER BY h.id",
    )?;

    moved(stmt.query_map(params![snapshot_id, since, head], row_to_rename)?)
}

fn row_to_rename(row: &rusqlite::Row<'_>) -> rusqlite::Result<Rename> {
    Ok(Rename {
        pk: pk_from_sql(row.get(0)?),
        history_id: row.get(1)?,
        from: row.get(2)?,
        to: row.get(3)?,
        at: Epoch::new(row.get(4)?),
    })
}

fn moved(rows: impl Iterator<Item = rusqlite::Result<Rename>>) -> Result<Vec<Rename>, StoreError> {
    let mut renames = Vec::new();
    for rename in rows {
        let rename = rename?;
        if rename.from != rename.to {
            renames.push(rename);
        }
    }
    Ok(renames)
}

pub fn renames_between(
    conn: &Connection,
    snapshots: &[i64],
    after: Epoch,
    until: Epoch,
) -> Result<Vec<Rename>, StoreError> {
    let mut stmt = conn.prepare(RENAMES_BETWEEN)?;
    let ids = serde_json::to_string(snapshots).unwrap_or_else(|_| "[]".into());
    moved(stmt.query_map(params![ids, after.get(), until.get()], row_to_rename)?)
}

const RENAMES_BETWEEN: &str = "SELECT h.pk, h.id, h.username,
                coalesce(
                  (SELECT n.username FROM username_history n
                   WHERE n.pk = h.pk AND n.changed_at > ?3
                   ORDER BY n.changed_at, n.id LIMIT 1),
                  u.username),
                h.changed_at
         FROM username_history h
         JOIN users u ON u.pk = h.pk
         WHERE h.changed_at > ?2 AND h.changed_at <= ?3
           AND h.id = (
             SELECT MIN(e.id) FROM username_history e
             WHERE e.pk = h.pk AND e.changed_at > ?2 AND e.changed_at <= ?3
           )
           AND EXISTS (
             SELECT 1 FROM snapshot_members m, json_each(?1) j
             WHERE m.user_pk = h.pk AND m.snapshot_id = j.value
           )
         ORDER BY h.changed_at, h.id";

#[cfg(test)]
mod tests;
