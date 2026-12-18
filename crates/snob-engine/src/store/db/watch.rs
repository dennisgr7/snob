//! The monitor's own tables: what has been reported, and what each run did.
//!
//! `snapshots` records that a list was walked; `watch_marks` that a walk was
//! reported. The diff reads the receipt, never guesses it from the captures.

use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use super::{StoreError, pk_from_sql, pk_to_sql};
use snob_core::model::ListKind;
use snob_core::outcome::RecordedOutcome;
use snob_core::watch::Rename;
use snob_core::{Epoch, Pk};

/// The receipt for one account and list: what was reported, and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    /// The capture that was reported against. `None` once it has been pruned,
    /// which means the baseline is gone and the next run has to lay a new one.
    pub snapshot_id: Option<i64>,
    /// When the report was made. The rename window is bounded by
    /// [`rename_cursor`] instead.
    pub compared_at: Epoch,
}

/// The receipt for this account and list, if there is one.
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

/// How long a capture is kept once nothing needs it: thirty days to look back
/// over, since the diff only compares against the last reported capture. The
/// posts the monitor has seen are kept as long (`watch_posts::prune`).
pub(super) const KEEP_FOR_SECS: i64 = 30 * 24 * 3_600;

/// What one sweep of the retention rules settled. `captures` is housekeeping;
/// `given_up` is news lost for good, which somebody has to be told.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Swept {
    /// Captures deleted because nothing needs them any more, and posts the
    /// monitor no longer needs to remember.
    pub captures: usize,
    /// Reports abandoned by this sweep because they grew too old to be news.
    pub given_up: usize,
}

/// The monitor's sweep: the captures nothing needs any more
/// ([`super::snapshots::prune`], which says what is kept), the reports too
/// old to be news, the runs past their keeping and the posts no longer
/// remembered.
pub fn prune(conn: &Connection, now: Epoch) -> Result<Swept, StoreError> {
    let removed = super::snapshots::prune(conn, now)?;

    // The outbox's own rules, in its own module. The count of reports given
    // up comes back out: that is news lost, not housekeeping.
    let given_up = super::deliveries::expire_stale(conn, now)?;
    super::deliveries::forget_settled(conn, now)?;

    // The newest run of each account is kept whatever its age: `status` reads
    // it to decide whether the monitor works, and a run that ended in
    // `no_session` must not age into "it has not run yet".
    conn.execute(
        // Through the view `last_runs` reads, so both break a tie alike.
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

/// How long the run log is kept: enough for `status` to describe a bad week.
const KEEP_RUNS_FOR_SECS: i64 = 30 * 24 * 3_600;

/// What one run of the monitor did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub account_pk: Pk,
    pub started_at: Epoch,
    pub finished_at: Option<Epoch>,
    pub requests: u32,
    /// What came of it, in the vocabulary of `snob_core::watch`, parsed once
    /// in the row mapping; a token this build does not know arrives as
    /// [`RecordedOutcome::Unknown`].
    pub outcome: Option<RecordedOutcome>,
    pub changes: u32,
    /// Why the run drew no conclusion about the account's posts, as a
    /// report's `run.posts.skipped` says it; `None` when it looked at them or
    /// does not watch them.
    pub posts_skipped: Option<String>,
    /// The moment the schedule said the run was for; `None` for one started
    /// by hand.
    pub due_at: Option<Epoch>,
    /// When the run began, before any of its work; `None` for a row written
    /// before it was recorded.
    pub began_at: Option<Epoch>,
}

/// Records a run, whatever came of it, the ones that reported nothing
/// included: the marks say when something was last reported, this says when
/// the monitor last ran.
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

/// The newest run of every account that ever ran. The accounts come from this
/// table, not from the marks: one whose every run was refused has no mark.
pub fn last_runs(conn: &Connection) -> Result<Vec<Run>, StoreError> {
    let mut stmt = conn.prepare(
        // The view `prune` exempts from its sweep, so both break a tie alike.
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

/// When the monitor last started a run, for any account: one loop covers
/// every watched account. The scheduled loop seeds its `--every` clock from
/// it, so that a restart does not start the interval again.
pub fn last_started(conn: &Connection) -> Result<Option<Epoch>, StoreError> {
    let started = conn
        .query_row(LAST_STARTED, [], |row| row.get::<_, i64>(0))
        .optional()?;
    Ok(started.map(Epoch::new))
}

/// Read off the end of `watch_runs_started` (`021_lookup_indexes.sql`).
const LAST_STARTED: &str =
    "SELECT started_at FROM watch_runs ORDER BY started_at DESC, id DESC LIMIT 1";

/// One receipt, with what it is a receipt for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountMark {
    pub account_pk: Pk,
    pub kind: ListKind,
    pub snapshot_id: Option<i64>,
    pub compared_at: Epoch,
}

/// Every receipt there is, newest first.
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
        // Skipped rather than guessed at: a default would answer about a list
        // nobody asked about.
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

/// The newest id in the rename history; zero when it is empty. Ids rather
/// than whole-second timestamps make "already reported" decidable.
pub fn history_head(conn: &Connection) -> Result<i64, StoreError> {
    let head = conn.query_row(
        "SELECT coalesce(MAX(id), 0) FROM username_history",
        [],
        |row| row.get(0),
    )?;
    Ok(head)
}

/// Records that everything up to this capture has been reported. Runs inside
/// the caller's transaction ([`commit_report_all`]); `at` is one moment for every
/// list of a report.
///
/// **Unconditional on purpose.** Two overlapping runs can put the mark back on
/// the older capture, which costs a duplicate report (receivers deduplicate
/// on `run_id`) and never loses a window. A `WHERE` on `compared_at` orders
/// nothing (`at` is stamped before the comparison), and one on `snapshot_id`
/// would refuse for ever a mark whose capture was pruned to NULL.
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

/// How far along the rename history this account has been reported; zero
/// when it never has. One number per account, not one per list.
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

/// Records that the rename history has been reported up to `cursor`. Only
/// when a window was actually read: moving it otherwise steps over a rename
/// another walk filed meanwhile.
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

/// When an interval schedule started counting, as an account's database kept
/// it before `shared.db` did. Read only to copy it there once.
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

/// Which renames in the open window have already gone out for this account.
/// The cursor says how far was scanned; a run with one list refused announces
/// what it sees without moving it, and must not announce it again
/// (`007_renames_sent.sql`).
pub fn renames_already_sent(
    conn: &Connection,
    account_pk: Pk,
) -> Result<std::collections::HashSet<i64>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT history_id FROM watch_renames_sent WHERE account_pk = ?1")?;
    let rows = stmt.query_map(params![pk_to_sql(account_pk)], |row| row.get::<_, i64>(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Files the renames this report is announcing, so no later one repeats them.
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

/// A report ready to be made durable: the bytes, since the signature covers
/// bytes and a retry sends the same string.
pub struct Queued<'a> {
    pub run_id: &'a str,
    pub body: &'a str,
    /// Where it is addressed, which [`super::deliveries::due`] filters on. A
    /// report with nowhere to go is never queued.
    pub destination: &'a str,
    /// The event and the type it goes as; `None` is snob's JSON, its event
    /// read from the body.
    pub form: Option<&'a super::deliveries::Form>,
}

/// [`commit_report_all`] with at most one delivery.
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

/// Commits a report in **one transaction**: queues it for each of
/// `deliveries`, then moves the marks it makes stale. The report has to be
/// durable with the mark that retires it, or a process killed in between
/// loses a window for good; delivery is at-least-once, deduplicated on
/// `run_id`.
///
/// `marks` names only the lists the report spoke about, `posts` what it
/// concluded about the account's posts (written nowhere else), and
/// `rename_cursor` is `None` when no rename window was read.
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

    // Rows below the cursor are never read again, so they go.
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

/// Renames filed after history id `since` and up to `head`, among the members
/// of one capture, each account once: `from` is the earliest name in the
/// window, `to` the name it has now. Ids, not timestamps, bound the window
/// (`changed_at` is in whole seconds), and `head` closes it so that a rename
/// another process files meanwhile is not announced under two `run_id`s.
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

/// One row of either rename query: the pk, the history id, the old name, the
/// new one and when.
fn row_to_rename(row: &rusqlite::Row<'_>) -> rusqlite::Result<Rename> {
    Ok(Rename {
        pk: pk_from_sql(row.get(0)?),
        history_id: row.get(1)?,
        from: row.get(2)?,
        to: row.get(3)?,
        at: Epoch::new(row.get(4)?),
    })
}

/// The renames among `rows`: a name changed and changed back is none.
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

/// The renames among the members of `snapshots` noticed after `after` and up
/// to `until`, each once, for `snob changes`: no cursor, nothing recorded.
///
/// `username_history` files the name an account **had**, so the new name is
/// the first row filed after the window, or the current one.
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

/// `?1` the captures, as a JSON array of ids, `?2` and `?3` the window. The
/// window is sought in `username_history_changed` (`021_lookup_indexes.sql`).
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
