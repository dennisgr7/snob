use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::{Store, StoreError, pk_from_sql, pk_to_sql};
use snob_core::clock::{now, now_ms};
use snob_core::model::{ListKind, StopReason, User};
use snob_core::{Epoch, Pk};

pub const RESUME_WINDOW_SECS: i64 = 36 * 3600;

pub const CLAIM_TTL_SECS: i64 = 45 * 60;

const _: () = assert!(CLAIM_TTL_SECS < RESUME_WINDOW_SECS);

fn this_process() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| format!("{}-{}", std::process::id(), now_ms()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub id: i64,
    pub account_pk: Pk,
    pub kind: ListKind,
    pub started_at: Epoch,
    pub taken_at: Option<Epoch>,
    pub member_count: u64,
    pub declared_count: Option<u64>,
    pub next_cursor: Option<String>,
}

const SNAPSHOT_COLUMNS: &str = concat!(
    "id, account_pk, kind, started_at, taken_at, member_count, ",
    "declared_count, next_cursor"
);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SavedPage {
    pub added: usize,
    pub renamed: Vec<(Pk, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opened {
    pub id: i64,
    pub started_at: Epoch,
}

pub fn begin(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
    declared_count: Option<u64>,
) -> Result<Opened, StoreError> {
    let started_at = now();
    conn.execute(
        "INSERT INTO snapshots
            (account_pk, kind, source, started_at, declared_count, claimed_by, claimed_at)
         VALUES (?1, ?2, 'live', ?3, ?4, ?5, ?3)",
        params![
            pk_to_sql(account_pk),
            kind.as_str(),
            started_at.get(),
            declared_count.map(super::count_to_sql),
            this_process(),
        ],
    )?;
    Ok(Opened {
        id: conn.last_insert_rowid(),
        started_at,
    })
}

const RESUMABLE: &str = concat!(
    "account_pk = ?1 AND kind = ?2 AND complete = 0
     AND next_cursor IS NOT NULL AND started_at >= ?3
     AND ",
    claim_available!("?4", "?5", "?6")
);

macro_rules! claim_available {
    ($stale:literal, $process:literal, $ended:literal) => {
        concat!(
            "(claimed_by IS NULL OR claimed_at IS NULL OR claimed_at < ",
            $stale,
            " OR claimed_by = ",
            $process,
            " OR claimed_by IN (SELECT value FROM json_each(",
            $ended,
            ")))"
        )
    };
}
use claim_available;

fn ended_claims(conn: &Connection, account_pk: Pk, kind: ListKind) -> Result<String, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT DISTINCT claimed_by FROM snapshots
         WHERE account_pk = ?1 AND kind = ?2 AND complete = 0 AND claimed_by IS NOT NULL",
    )?;
    let claims = statement
        .query_map(params![pk_to_sql(account_pk), kind.as_str()], |row| {
            row.get::<_, String>(0)
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let ended: Vec<String> = claims
        .into_iter()
        .filter(|claim| claim != this_process() && super::claim_owner::gone(claim))
        .collect();
    Ok(serde_json::Value::from(ended).to_string())
}

fn resume_bounds(now: snob_core::Epoch) -> (i64, i64) {
    (
        (now - Duration::from_secs(RESUME_WINDOW_SECS as u64)).get(),
        (now - Duration::from_secs(CLAIM_TTL_SECS as u64)).get(),
    )
}

pub fn resumable(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
) -> Result<Option<Snapshot>, StoreError> {
    let now = now();

    let snapshot = conn
        .query_row(
            &format!(
                "UPDATE snapshots
                 SET claimed_by = ?5, claimed_at = ?7, resumes = resumes + 1
                 WHERE id = (
                   SELECT id FROM snapshots
                   WHERE {RESUMABLE}
                   ORDER BY started_at DESC, id DESC LIMIT 1
                 )
                 RETURNING {SNAPSHOT_COLUMNS}"
            ),
            params![
                pk_to_sql(account_pk),
                kind.as_str(),
                resume_bounds(now).0,
                resume_bounds(now).1,
                this_process(),
                ended_claims(conn, account_pk, kind)?,
                now.get(),
            ],
            row_to_snapshot,
        )
        .optional()?;
    Ok(snapshot)
}

pub fn is_resumable(conn: &Connection, account_pk: Pk, kind: ListKind) -> Result<bool, StoreError> {
    Ok(resumable_progress(conn, account_pk, kind)?.is_some())
}

pub fn resumable_progress(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
) -> Result<Option<u64>, StoreError> {
    let now = now();
    let found: Option<i64> = conn
        .query_row(
            &format!(
                "SELECT member_count FROM snapshots WHERE {RESUMABLE}
                 ORDER BY started_at DESC, id DESC LIMIT 1"
            ),
            params![
                pk_to_sql(account_pk),
                kind.as_str(),
                resume_bounds(now).0,
                resume_bounds(now).1,
                None::<&str>,
                ended_claims(conn, account_pk, kind)?,
            ],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.map(|members| super::count_from_sql(members).unwrap_or(0)))
}

pub fn walked_elsewhere(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
) -> Result<bool, StoreError> {
    let found: Option<i64> = conn
        .query_row(
            concat!(
                "SELECT 1 FROM snapshots
                 WHERE account_pk = ?1 AND kind = ?2 AND complete = 0 AND NOT ",
                claim_available!("?3", "?4", "?5"),
                " LIMIT 1"
            ),
            params![
                pk_to_sql(account_pk),
                kind.as_str(),
                resume_bounds(now()).1,
                this_process(),
                ended_claims(conn, account_pk, kind)?,
            ],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

pub fn keep_claim(store: &Store, id: i64) -> Result<bool, StoreError> {
    let held = store.conn().execute(
        "UPDATE snapshots SET claimed_at = ?3
         WHERE id = ?1 AND claimed_by = ?2 AND complete = 0",
        params![id, this_process(), now().get()],
    )?;
    Ok(held > 0)
}

pub fn release(conn: &Connection, id: i64) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE snapshots SET claimed_by = NULL, claimed_at = NULL
         WHERE id = ?1 AND claimed_by = ?2 AND complete = 0",
        params![id, this_process()],
    )?;
    Ok(())
}

pub fn save_page(
    store: &mut Store,
    id: i64,
    users: &[User],
    cursor: Option<&str>,
) -> Result<SavedPage, StoreError> {
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;

    let first_ordinal: i64 = tx.query_row(
        "SELECT member_count FROM snapshots WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )?;

    let mut result = SavedPage::default();

    {
        let mut member = tx.prepare_cached(
            "INSERT OR IGNORE INTO snapshot_members (snapshot_id, user_pk, ordinal, standing)
             VALUES (?1, ?2, ?3, ?4)",
        )?;

        for u in users {
            if let Some(old) = super::users::upsert(&tx, u)? {
                result.renamed.push((u.pk, old));
            }

            let inserted = member.execute(params![
                id,
                pk_to_sql(u.pk),
                first_ordinal + result.added as i64,
                super::standing_to_sql(u.you_follow, u.you_requested),
            ])?;
            if inserted > 0 {
                result.added += 1;
            }
        }
    }

    if result.added > 0 {
        tx.execute(
            "INSERT INTO snapshot_pages (snapshot_id, first_ordinal, read_at) VALUES (?1, ?2, ?3)",
            params![id, first_ordinal, now().get()],
        )?;
    }

    let held = tx.execute(
        "UPDATE snapshots
         SET member_count = member_count + ?2,
             pages        = pages + 1,
             requests     = requests + 1,
             next_cursor  = ?3,
             claimed_at   = ?5
         WHERE id = ?1 AND claimed_by = ?4",
        params![id, result.added as i64, cursor, this_process(), now().get()],
    )?;
    if held == 0 {
        return Err(StoreError::ClaimTaken);
    }

    tx.commit()?;
    Ok(result)
}

pub fn close(conn: &Connection, id: i64, reason: StopReason) -> Result<(), StoreError> {
    let complete = reason.yields_complete_list();
    let closed = conn.execute(
        "UPDATE snapshots
         SET complete = ?2, taken_at = ?3, stopped_by = ?4,
             next_cursor = CASE WHEN ?2 = 1 THEN NULL ELSE next_cursor END,
             claimed_by = NULL, claimed_at = NULL
         WHERE id = ?1 AND complete = 0 AND claimed_by = ?5",
        params![id, complete, now().get(), reason.as_str(), this_process()],
    )?;
    if closed == 0 {
        let finished: Option<bool> = conn
            .query_row(
                "SELECT complete = 1 FROM snapshots WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()?;
        if finished != Some(true) {
            return Err(StoreError::ClaimTaken);
        }
    }
    Ok(())
}

pub fn mark_limited(conn: &Connection, id: i64) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE snapshots SET limited = 1 WHERE id = ?1 AND complete = 0",
        params![id],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitedCapture {
    pub shown: u64,
    pub declared: Option<u64>,
    pub taken_at: Epoch,
}

pub fn newest_limited(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
) -> Result<Option<LimitedCapture>, StoreError> {
    let newest: Option<(i64, i64, Option<i64>, i64)> = conn
        .query_row(
            "SELECT limited, member_count, declared_count, taken_at FROM snapshots
             WHERE account_pk = ?1 AND kind = ?2 AND taken_at IS NOT NULL
             ORDER BY taken_at DESC, id DESC LIMIT 1",
            params![pk_to_sql(account_pk), kind.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()?;
    Ok(newest
        .filter(|(limited, ..)| *limited == 1)
        .map(|(_, shown, declared, taken_at)| LimitedCapture {
            shown: super::count_from_sql(shown).unwrap_or(0),
            declared: declared.and_then(super::count_from_sql),
            taken_at: Epoch::new(taken_at),
        }))
}

pub fn latest_complete(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
) -> Result<Option<Snapshot>, StoreError> {
    let snapshot = conn
        .query_row(
            &format!(
                "SELECT {SNAPSHOT_COLUMNS}
                 FROM usable_snapshots
                 WHERE account_pk = ?1 AND kind = ?2
                 ORDER BY taken_at DESC, id DESC LIMIT 1"
            ),
            params![pk_to_sql(account_pk), kind.as_str()],
            row_to_snapshot,
        )
        .optional()?;
    Ok(snapshot)
}

pub fn any_capture(conn: &Connection, account_pk: Pk, kind: ListKind) -> Result<bool, StoreError> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM snapshots WHERE account_pk = ?1 AND kind = ?2 LIMIT 1",
            params![pk_to_sql(account_pk), kind.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

const HELD_IN_NEWEST: &str = "SELECT s.taken_at, EXISTS (
           SELECT 1 FROM snapshot_members m
           WHERE m.snapshot_id = s.id AND m.user_pk = ?3)
         FROM usable_snapshots s
         WHERE s.account_pk = ?1 AND s.kind = ?2
         ORDER BY s.taken_at DESC, s.id DESC LIMIT 1";

pub fn held_in_newest(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
    member: Pk,
) -> Result<Option<(Epoch, bool)>, StoreError> {
    let held = conn
        .query_row(
            HELD_IN_NEWEST,
            params![pk_to_sql(account_pk), kind.as_str(), pk_to_sql(member)],
            |row| Ok((Epoch::new(row.get(0)?), row.get(1)?)),
        )
        .optional()?;
    Ok(held)
}

pub fn find_usable(conn: &Connection, id: i64) -> Result<Option<Snapshot>, StoreError> {
    let snapshot = conn
        .query_row(
            &format!("SELECT {SNAPSHOT_COLUMNS} FROM usable_snapshots WHERE id = ?1"),
            params![id],
            row_to_snapshot,
        )
        .optional()?;
    Ok(snapshot)
}

pub fn members(conn: &Connection, id: i64) -> Result<Vec<User>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {}, m.standing FROM snapshot_members m JOIN users u ON u.pk = m.user_pk
         WHERE m.snapshot_id = ?1
         ORDER BY m.ordinal",
        super::users::USER_COLUMNS
    ))?;
    let rows = stmt.query_map(params![id], row_to_member)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn row_to_member(row: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    let mut user = super::users::row_to_user(row)?;
    let standing = row.get(super::users::USER_COLUMN_COUNT)?;
    (user.you_follow, user.you_requested) = super::standing_from_sql(standing);
    Ok(user)
}

pub fn walking_here(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
) -> Result<(Vec<User>, Option<u64>), StoreError> {
    let walking: Option<(i64, Option<i64>)> = conn
        .query_row(
            "SELECT id, declared_count FROM snapshots
             WHERE account_pk = ?1 AND kind = ?2 AND complete = 0 AND claimed_by = ?3
             ORDER BY started_at DESC, id DESC LIMIT 1",
            params![pk_to_sql(account_pk), kind.as_str(), this_process()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((id, declared)) = walking else {
        return Ok((Vec::new(), None));
    };
    let declared = declared.and_then(super::count_from_sql);
    Ok((members(conn, id)?, declared))
}

pub fn delete_partials(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
) -> Result<usize, StoreError> {
    let deleted = conn.execute(
        concat!(
            "DELETE FROM snapshots
         WHERE account_pk = ?1 AND kind = ?2 AND complete = 0
           AND ",
            claim_available!("?4", "?3", "?5")
        ),
        params![
            pk_to_sql(account_pk),
            kind.as_str(),
            this_process(),
            resume_bounds(now()).1,
            ended_claims(conn, account_pk, kind)?,
        ],
    )?;
    Ok(deleted)
}

const NEWEST_KEPT: i64 = 2;

pub fn prune(conn: &Connection, now: Epoch) -> Result<usize, StoreError> {
    let cutoff = now - Duration::from_secs(super::watch::KEEP_FOR_SECS as u64);
    Ok(conn.execute(
        "DELETE FROM snapshots
         WHERE complete = 1
           AND taken_at IS NOT NULL
           AND taken_at < ?1
           AND id NOT IN (SELECT snapshot_id FROM watch_marks WHERE snapshot_id IS NOT NULL)
           AND id NOT IN (
             SELECT id FROM (
               SELECT id, row_number() OVER (
                 PARTITION BY account_pk, kind ORDER BY taken_at DESC, id DESC
               ) AS rank
               FROM usable_snapshots
             ) WHERE rank <= ?2
           )",
        params![cutoff.get(), NEWEST_KEPT],
    )?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub snapshot: Snapshot,
    pub source: String,
    pub complete: bool,
    pub stopped_by: Option<String>,
    pub limited: bool,
}

pub fn listed(
    conn: &Connection,
    account_pk: Pk,
    kind: Option<ListKind>,
) -> Result<Vec<Listed>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SNAPSHOT_COLUMNS}, source, complete, stopped_by, limited
         FROM snapshots
         WHERE account_pk = ?1 AND (?2 IS NULL OR kind = ?2)
         ORDER BY coalesce(taken_at, started_at) DESC, id DESC"
    ))?;
    let rows = stmt.query_map(
        params![pk_to_sql(account_pk), kind.map(ListKind::as_str)],
        |row| {
            Ok(Listed {
                snapshot: row_to_snapshot(row)?,
                source: row.get(8)?,
                complete: row.get::<_, i64>(9)? == 1,
                stopped_by: row.get(10)?,
                limited: row.get::<_, i64>(11)? == 1,
            })
        },
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn usable(
    conn: &Connection,
    account_pk: Pk,
    kind: ListKind,
) -> Result<Vec<Snapshot>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SNAPSHOT_COLUMNS}
         FROM usable_snapshots
         WHERE account_pk = ?1 AND kind = ?2
         ORDER BY taken_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map(
        params![pk_to_sql(account_pk), kind.as_str()],
        row_to_snapshot,
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    pub followers: Snapshot,
    pub following: Snapshot,
    pub at: Epoch,
}

pub fn record_pair(
    conn: &Connection,
    followers_id: i64,
    following_id: i64,
    at: Epoch,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO scan_pairs (followers_id, following_id, crossed_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT (followers_id, following_id)
         DO UPDATE SET crossed_at = max(crossed_at, excluded.crossed_at)",
        params![followers_id, following_id, at.get()],
    )?;
    Ok(())
}

pub fn is_recorded_pair(
    conn: &Connection,
    followers_id: i64,
    following_id: i64,
) -> Result<bool, StoreError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM scan_pairs WHERE followers_id = ?1 AND following_id = ?2",
            params![followers_id, following_id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn pairs(
    conn: &Connection,
    account_pk: Pk,
    one_moment: impl Fn(&Snapshot, &Snapshot) -> bool,
) -> Result<Vec<Pair>, StoreError> {
    let followers = usable(conn, account_pk, ListKind::Followers)?;
    let following = usable(conn, account_pk, ListKind::Following)?;
    let later = |a: &Snapshot, b: &Snapshot| {
        a.taken_at
            .unwrap_or(a.started_at)
            .max(b.taken_at.unwrap_or(b.started_at))
    };
    let mut found: std::collections::BTreeMap<(i64, i64), Pair> = followers
        .iter()
        .flat_map(|a| following.iter().map(move |b| (a, b)))
        .filter(|(a, b)| one_moment(a, b))
        .map(|(a, b)| {
            let pair = Pair {
                followers: a.clone(),
                following: b.clone(),
                at: later(a, b),
            };
            ((a.id, b.id), pair)
        })
        .collect();
    let mut stmt = conn.prepare(
        "SELECT p.followers_id, p.following_id, p.crossed_at
         FROM scan_pairs p
         JOIN usable_snapshots f ON f.id = p.followers_id
         JOIN usable_snapshots g ON g.id = p.following_id
         WHERE f.account_pk = ?1 AND g.account_pk = ?1
           AND f.kind = 'followers' AND g.kind = 'following'",
    )?;
    let recorded = stmt.query_map(params![pk_to_sql(account_pk)], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get(2)?))
    })?;
    for row in recorded {
        let (followers_id, following_id, crossed_at) = row?;
        let crossed_at = Epoch::new(crossed_at);
        let (Some(a), Some(b)) = (
            followers.iter().find(|s| s.id == followers_id),
            following.iter().find(|s| s.id == following_id),
        ) else {
            continue;
        };
        found
            .entry((a.id, b.id))
            .and_modify(|pair| pair.at = pair.at.max(crossed_at))
            .or_insert_with(|| Pair {
                followers: a.clone(),
                following: b.clone(),
                at: crossed_at.max(later(a, b)),
            });
    }
    let mut pairs: Vec<Pair> = found.into_values().collect();
    let key = |pair: &Pair| {
        let (a, b) = (&pair.followers, &pair.following);
        let (a_at, b_at) = (
            a.taken_at.unwrap_or_default(),
            b.taken_at.unwrap_or_default(),
        );
        (
            pair.at,
            a_at.max(b_at),
            a_at.min(b_at),
            a.id.max(b.id),
            a.id.min(b.id),
        )
    };
    pairs.sort_by_key(|pair| std::cmp::Reverse(key(pair)));
    Ok(pairs)
}

pub fn accounts_with_whole(conn: &Connection) -> Result<Vec<Pk>, StoreError> {
    let mut stmt =
        conn.prepare("SELECT DISTINCT account_pk FROM usable_snapshots ORDER BY account_pk")?;
    let rows = stmt.query_map([], |row| Ok(pk_from_sql(row.get(0)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn row_to_snapshot(row: &rusqlite::Row<'_>) -> rusqlite::Result<Snapshot> {
    let kind: String = row.get(2)?;
    let kind = kind.parse::<ListKind>().map_err(|()| {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Text,
            format!("\"{kind}\" is not a list this version knows").into(),
        )
    })?;
    Ok(Snapshot {
        id: row.get(0)?,
        account_pk: pk_from_sql(row.get(1)?),
        kind,
        started_at: Epoch::new(row.get(3)?),
        taken_at: row.get::<_, Option<i64>>(4)?.map(Epoch::new),
        member_count: super::count_from_sql(row.get(5)?).unwrap_or(0),
        declared_count: row
            .get::<_, Option<i64>>(6)?
            .and_then(super::count_from_sql),
        next_cursor: row.get(7)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::db::{accounts, users};

    fn user(pk: u64) -> User {
        User {
            pk: Pk::new(pk),
            username: format!("user{pk}"),
            full_name: None,
            is_private: None,
            is_verified: None,
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        }
    }

    fn standing(u: &User) -> (Option<bool>, Option<bool>) {
        (u.you_follow, u.you_requested)
    }

    #[test]
    fn the_capture_and_the_member_are_sought_not_scanned_for() {
        let db = base();
        let plan = crate::store::db::plan(db.conn(), HELD_IN_NEWEST);
        assert!(plan.contains("snapshots_lookup"), "{plan}");
        assert!(!plan.contains("SCAN"), "{plan}");
    }

    #[test]
    fn a_member_is_sought_in_the_newest_whole_capture() {
        let mut db = base();
        let me = Pk::new(1);
        assert_eq!(
            held_in_newest(db.conn(), me, ListKind::Followers, Pk::new(10)).unwrap(),
            None
        );
        let whole = begin(db.conn(), me, ListKind::Followers, None).unwrap().id;
        save_page(&mut db, whole, &[user(10)], None).unwrap();
        close(db.conn(), whole, StopReason::Completed).unwrap();
        let (_, held) = held_in_newest(db.conn(), me, ListKind::Followers, Pk::new(10))
            .unwrap()
            .expect("a whole capture");
        assert!(held);
        let (_, held) = held_in_newest(db.conn(), me, ListKind::Followers, Pk::new(11))
            .unwrap()
            .unwrap();
        assert!(!held);
        assert_eq!(
            held_in_newest(db.conn(), me, ListKind::Following, Pk::new(10)).unwrap(),
            None,
            "another list"
        );
        let cut = begin(db.conn(), me, ListKind::Followers, None).unwrap().id;
        save_page(&mut db, cut, &[user(11)], Some("next")).unwrap();
        close(db.conn(), cut, StopReason::RateLimit).unwrap();
        let (_, held) = held_in_newest(db.conn(), me, ListKind::Followers, Pk::new(11))
            .unwrap()
            .unwrap();
        assert!(!held, "a walk cut short is no capture");
    }

    #[test]
    fn a_page_keeps_how_each_row_stood_and_a_repeat_keeps_the_first() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        let stood = |pk, follows, requested| User {
            you_follow: Some(follows),
            you_requested: Some(requested),
            ..user(pk)
        };
        save_page(
            &mut db,
            id,
            &[stood(10, true, false), stood(11, false, true), user(12)],
            Some("next"),
        )
        .unwrap();
        save_page(&mut db, id, &[stood(10, false, false)], None).unwrap();

        let read = members(db.conn(), id).unwrap();
        assert_eq!(read.len(), 3);
        assert_eq!(
            standing(&read[0]),
            (Some(true), Some(false)),
            "the first page's"
        );
        assert_eq!(standing(&read[1]), (Some(false), Some(true)));
        assert_eq!(standing(&read[2]), (None, None));
    }

    #[test]
    fn a_member_saved_without_its_standing_reads_back_unknown() {
        let db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        users::upsert(db.conn(), &user(20)).unwrap();
        users::upsert(db.conn(), &user(21)).unwrap();
        db.conn()
            .execute(
                "INSERT INTO snapshot_members (snapshot_id, user_pk, ordinal, standing)
                 VALUES (?1, 20, 0, NULL)",
                params![id],
            )
            .unwrap();
        let read = members(db.conn(), id).unwrap();
        assert_eq!(standing(&read[0]), (None, None));
        assert!(
            db.conn()
                .execute(
                    "INSERT INTO snapshot_members (snapshot_id, user_pk, ordinal, standing)
                     VALUES (?1, 21, 1, 4)",
                    params![id],
                )
                .is_err(),
            "a value no walk writes is refused"
        );
        assert_eq!(super::super::standing_from_sql(Some(9)), (None, None));
    }

    #[test]
    fn asking_whether_a_walk_can_be_continued_answers_for_the_next_process() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("next")).unwrap();

        let held: Option<String> = db
            .conn()
            .query_row("SELECT claimed_by FROM snapshots", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            held.as_deref(),
            Some(this_process()),
            "the fixture depends on this process holding the claim"
        );

        assert!(
            !is_resumable(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            "the next process will find this claim fresh and refuse it, so the advice \
             must not promise a continuation"
        );
        assert_eq!(
            resumable(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .map(|s| s.id),
            Some(id),
            "and this process picks up its own work, which is what the window is for"
        );
    }

    #[test]
    fn a_walk_this_process_is_making_is_read_as_far_as_it_went_and_no_other_is() {
        let mut db = base();
        assert_eq!(
            walking_here(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            (Vec::new(), None)
        );
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(30))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10), user(11)], Some("next")).unwrap();
        let (users, declared) = walking_here(db.conn(), Pk::new(1), ListKind::Followers).unwrap();
        assert_eq!(users, [user(10), user(11)]);
        assert_eq!(declared, Some(30));
        assert!(
            walking_here(db.conn(), Pk::new(1), ListKind::Following)
                .unwrap()
                .0
                .is_empty(),
            "another list"
        );
        claimed_by_somebody_else(&db, id, now());
        assert!(
            walking_here(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .0
                .is_empty(),
            "another process's walk"
        );
    }

    #[test]
    fn a_capture_whose_kind_is_unreadable_is_refused_rather_than_guessed_at() {
        let db = base();
        let read = db.conn().query_row(
            "SELECT 1, 1, 'sideways', 0, NULL, 0, NULL, NULL",
            [],
            row_to_snapshot,
        );
        assert!(
            matches!(
                &read,
                Err(rusqlite::Error::FromSqlConversionFailure(2, _, _))
            ),
            "a kind this version cannot read answered {read:?}"
        );
    }

    #[test]
    fn the_two_windows_are_the_documented_ones() {
        assert_eq!(RESUME_WINDOW_SECS, 36 * 3600);
        assert_eq!(CLAIM_TTL_SECS, 45 * 60);
    }

    fn base() -> Store {
        let db = Store::in_memory().unwrap();
        users::upsert(db.conn(), &user(1)).unwrap();
        accounts::upsert(db.conn(), Pk::new(1), true).unwrap();
        db
    }

    fn claimed_by_somebody_else(db: &Store, id: i64, at: Epoch) {
        db.conn()
            .execute(
                "UPDATE snapshots SET claimed_by = 'another-process', claimed_at = ?2
                 WHERE id = ?1",
                params![id, at.get()],
            )
            .unwrap();
    }

    #[test]
    fn a_sleeping_walk_keeps_its_claim_and_nobody_elses() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        assert!(keep_claim(&db, id).unwrap(), "the walk's own claim");

        claimed_by_somebody_else(&db, id, now());
        assert!(
            !keep_claim(&db, id).unwrap(),
            "a claim another process took is not refreshed from here"
        );
    }

    #[test]
    fn a_walk_another_process_is_working_on_is_left_alone() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        claimed_by_somebody_else(&db, id, now());

        assert!(
            resumable(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .is_none(),
            "somebody else is walking this one"
        );
        assert!(walked_elsewhere(db.conn(), Pk::new(1), ListKind::Followers).unwrap());
        assert!(
            !walked_elsewhere(db.conn(), Pk::new(1), ListKind::Following).unwrap(),
            "only that list"
        );
    }

    #[test]
    fn only_a_live_claim_of_another_process_is_a_walk_elsewhere() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        assert!(
            !walked_elsewhere(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            "this process's own"
        );
        claimed_by_somebody_else(
            &db,
            id,
            now() - Duration::from_secs(CLAIM_TTL_SECS as u64 + 1),
        );
        assert!(
            !walked_elsewhere(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            "abandoned"
        );
    }

    #[test]
    fn a_walk_abandoned_long_enough_is_adopted() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        claimed_by_somebody_else(
            &db,
            id,
            now() - Duration::from_secs(CLAIM_TTL_SECS as u64 + 1),
        );

        let adopted = resumable(db.conn(), Pk::new(1), ListKind::Followers)
            .unwrap()
            .expect("whoever held it is gone");
        assert_eq!(adopted.id, id);
    }

    fn claimed_by_process(db: &Store, id: i64, pid: u32, made_ms: i64) {
        db.conn()
            .execute(
                "UPDATE snapshots SET claimed_by = ?2, claimed_at = ?3 WHERE id = ?1",
                params![id, format!("{pid}-{made_ms}"), now().get()],
            )
            .unwrap();
    }

    #[test]
    fn a_walk_whose_process_has_ended_is_taken_over_at_once() {
        for list in [ListKind::Followers, ListKind::Following] {
            let mut db = base();
            let id = begin(db.conn(), Pk::new(1), list, Some(10)).unwrap().id;
            save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
            let made = now_ms().get();
            claimed_by_process(
                &db,
                id,
                super::super::claim_owner::tests::exited_child(),
                made,
            );

            assert!(!walked_elsewhere(db.conn(), Pk::new(1), list).unwrap());
            assert!(is_resumable(db.conn(), Pk::new(1), list).unwrap());
            let adopted = resumable(db.conn(), Pk::new(1), list)
                .unwrap()
                .expect("its process has ended");
            assert_eq!(adopted.id, id);
        }
    }

    #[test]
    fn a_partial_whose_process_has_ended_is_cleared() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], None).unwrap();
        let made = now_ms().get();
        claimed_by_process(
            &db,
            id,
            super::super::claim_owner::tests::exited_child(),
            made,
        );
        assert_eq!(
            delete_partials(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            1
        );
    }

    #[test]
    fn a_walk_whose_process_still_runs_is_refused() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        claimed_by_process(&db, id, std::process::id(), now_ms().get() + 1);

        assert!(walked_elsewhere(db.conn(), Pk::new(1), ListKind::Followers).unwrap());
        assert!(
            resumable(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            delete_partials(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            0
        );
    }

    #[test]
    fn a_pid_used_again_since_the_claim_frees_the_walk() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        claimed_by_process(&db, id, std::process::id(), 0);
        assert!(!walked_elsewhere(db.conn(), Pk::new(1), ListKind::Followers).unwrap());
    }

    #[test]
    fn a_failed_walk_is_resumable_at_once() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        assert!(
            !is_resumable(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            "held by the walk that is still running"
        );

        release(db.conn(), id).unwrap();
        assert!(is_resumable(db.conn(), Pk::new(1), ListKind::Followers).unwrap());
    }

    #[test]
    fn resuming_takes_the_claim_in_the_same_breath() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        db.conn()
            .execute(
                "UPDATE snapshots SET claimed_by = NULL, claimed_at = NULL WHERE id = ?1",
                params![id],
            )
            .unwrap();

        assert!(
            resumable(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .is_some()
        );

        let holder: Option<String> = db
            .conn()
            .query_row(
                "SELECT claimed_by FROM snapshots WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(holder.as_deref(), Some(this_process()));
    }

    #[test]
    fn asking_whether_a_walk_is_resumable_does_not_claim_it() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        close(db.conn(), id, StopReason::Canceled).unwrap();

        assert!(
            is_resumable(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            "the walk stopped with a cursor, inside the window"
        );

        let holder: Option<String> = db
            .conn()
            .query_row(
                "SELECT claimed_by FROM snapshots WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(holder, None, "asking is not taking");
    }

    #[test]
    fn a_claim_goes_stale_while_the_partial_is_still_worth_resuming() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();

        let started = now() - Duration::from_secs(CLAIM_TTL_SECS as u64 + 60);
        db.conn()
            .execute(
                "UPDATE snapshots SET started_at = ?2 WHERE id = ?1",
                params![id, started.get()],
            )
            .unwrap();
        claimed_by_somebody_else(&db, id, started + Duration::from_secs(30));

        let adopted = resumable(db.conn(), Pk::new(1), ListKind::Followers)
            .unwrap()
            .expect("the claim is stale and the partial is young");
        assert_eq!(adopted.id, id);
    }

    #[test]
    fn a_page_for_a_walk_somebody_else_took_over_is_refused() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        claimed_by_somebody_else(&db, id, now());

        let refused = save_page(&mut db, id, &[user(11)], Some("further"));
        assert!(matches!(refused, Err(StoreError::ClaimTaken)));

        let (count, cursor): (i64, Option<String>) = db
            .conn()
            .query_row(
                "SELECT member_count, next_cursor FROM snapshots WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(count, 1, "the refused page rolled back");
        assert_eq!(cursor.as_deref(), Some("cursor"), "the cursor is untouched");
    }

    #[test]
    fn closing_a_walk_somebody_else_took_over_is_refused() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("cursor")).unwrap();
        claimed_by_somebody_else(&db, id, now());

        let refused = close(db.conn(), id, StopReason::Completed);
        assert!(
            matches!(refused, Err(StoreError::ClaimTaken)),
            "a close that changed nothing has to say so, or the caller reports a \
             finished capture it does not own: {refused:?}"
        );

        let (complete, claimed): (i64, Option<String>) = db
            .conn()
            .query_row(
                "SELECT complete, claimed_by FROM snapshots WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(complete, 0, "the adopter's walk is still in progress");
        assert_eq!(
            claimed.as_deref(),
            Some("another-process"),
            "and it still holds the claim it took"
        );
    }

    #[test]
    fn resuming_returns_the_partial_it_claimed_and_not_a_newer_dead_one() {
        let mut db = base();

        let wanted = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, wanted, &[user(10)], Some("cursor")).unwrap();

        let abandoned = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;

        db.conn()
            .execute(
                "UPDATE snapshots SET started_at = started_at - 10 WHERE id = ?1",
                params![wanted],
            )
            .unwrap();
        assert!(abandoned > wanted, "the dead one has to be the newer row");

        let adopted = resumable(db.conn(), Pk::new(1), ListKind::Followers)
            .unwrap()
            .expect("there is a partial with a cursor to continue");
        assert_eq!(
            adopted.id, wanted,
            "the row handed back must be the row the claim was taken on"
        );
        assert_eq!(adopted.next_cursor.as_deref(), Some("cursor"));
    }

    #[test]
    fn a_capture_that_stopped_short_is_never_found_by_id() {
        let mut db = base();

        let cut_short = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, cut_short, &[user(10)], Some("cursor")).unwrap();
        close(db.conn(), cut_short, StopReason::RateLimit).unwrap();
        assert!(
            find_usable(db.conn(), cut_short).unwrap().is_none(),
            "a walk that stopped short is not something to compare against"
        );

        let still_open = begin(db.conn(), Pk::new(1), ListKind::Following, Some(10))
            .unwrap()
            .id;
        assert!(find_usable(db.conn(), still_open).unwrap().is_none());

        let whole = begin(db.conn(), Pk::new(1), ListKind::Following, Some(1))
            .unwrap()
            .id;
        save_page(&mut db, whole, &[user(11)], None).unwrap();
        close(db.conn(), whole, StopReason::Completed).unwrap();
        assert!(find_usable(db.conn(), whole).unwrap().is_some());
    }

    #[test]
    fn closing_a_finished_capture_again_cannot_unfinish_it() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], None).unwrap();
        close(db.conn(), id, StopReason::Completed).unwrap();

        close(db.conn(), id, StopReason::RateLimit).unwrap();

        assert!(
            find_usable(db.conn(), id).unwrap().is_some(),
            "a capture that was finished stopped being usable"
        );
    }

    #[test]
    fn clearing_partials_spares_the_one_somebody_is_writing_to() {
        let mut db = base();

        let live = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, live, &[user(10)], Some("cursor")).unwrap();
        claimed_by_somebody_else(&db, live, now());

        let abandoned = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        save_page(&mut db, abandoned, &[user(11)], Some("cursor")).unwrap();
        claimed_by_somebody_else(
            &db,
            abandoned,
            now() - Duration::from_secs(CLAIM_TTL_SECS as u64 + 1),
        );

        assert_eq!(
            delete_partials(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            1
        );

        let left: i64 = db
            .conn()
            .query_row(
                "SELECT count(*) FROM snapshots WHERE id = ?1",
                params![live],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(left, 1, "the walk somebody is in the middle of was deleted");
    }

    #[test]
    fn a_fresh_snapshot_is_not_complete() {
        let db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(10))
            .unwrap()
            .id;
        assert!(
            latest_complete(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .is_none()
        );
        assert_eq!(members(db.conn(), id).unwrap().len(), 0);
    }

    #[test]
    fn saving_pages_accumulates_members_in_order() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, Some(4))
            .unwrap()
            .id;

        save_page(&mut db, id, &[user(10), user(11)], Some("c1")).unwrap();
        save_page(&mut db, id, &[user(12), user(13)], None).unwrap();

        let pks: Vec<_> = members(db.conn(), id)
            .unwrap()
            .into_iter()
            .map(|u| u.pk.get())
            .collect();
        assert_eq!(pks, vec![10, 11, 12, 13]);
    }

    #[test]
    fn repeats_across_pages_are_not_counted_twice() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;

        let first = save_page(&mut db, id, &[user(10), user(11)], Some("c")).unwrap();
        let second = save_page(&mut db, id, &[user(11), user(12)], None).unwrap();

        assert_eq!(first.added, 2);
        assert_eq!(second.added, 1);
        assert_eq!(members(db.conn(), id).unwrap().len(), 3);
    }

    #[test]
    fn repeats_do_not_disturb_the_order_of_what_follows() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;

        save_page(&mut db, id, &[user(10), user(11)], Some("c1")).unwrap();
        save_page(&mut db, id, &[user(10), user(11), user(12)], Some("c2")).unwrap();
        save_page(&mut db, id, &[user(13)], None).unwrap();

        let pks: Vec<_> = members(db.conn(), id)
            .unwrap()
            .into_iter()
            .map(|u| u.pk.get())
            .collect();
        assert_eq!(pks, vec![10, 11, 12, 13]);
    }

    #[test]
    fn a_limited_capture_is_said_until_a_newer_one_is_finished() {
        let mut db = base();
        let (pk, kind) = (Pk::new(1), ListKind::Followers);
        assert_eq!(newest_limited(db.conn(), pk, kind).unwrap(), None);

        let id = begin(db.conn(), pk, kind, Some(60)).unwrap().id;
        save_page(&mut db, id, &[user(10), user(11)], None).unwrap();
        close(db.conn(), id, StopReason::Truncated).unwrap();
        mark_limited(db.conn(), id).unwrap();

        let said = newest_limited(db.conn(), pk, kind)
            .unwrap()
            .expect("limited");
        assert_eq!((said.shown, said.declared), (2, Some(60)));
        assert_eq!(latest_complete(db.conn(), pk, kind).unwrap(), None);
        assert_eq!(
            newest_limited(db.conn(), pk, ListKind::Following).unwrap(),
            None
        );

        let whole = begin(db.conn(), pk, kind, Some(2)).unwrap().id;
        save_page(&mut db, whole, &[user(10), user(11)], None).unwrap();
        close(db.conn(), whole, StopReason::Completed).unwrap();
        mark_limited(db.conn(), whole).unwrap();
        assert_eq!(newest_limited(db.conn(), pk, kind).unwrap(), None);
        let marked: i64 = db
            .conn()
            .query_row(
                "SELECT limited FROM snapshots WHERE id = ?1",
                [whole],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(marked, 0, "a complete capture is never marked");
    }

    #[test]
    fn saving_a_page_advances_the_cursor() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("next")).unwrap();

        let pending = resumable(db.conn(), Pk::new(1), ListKind::Followers)
            .unwrap()
            .unwrap();
        assert_eq!(pending.id, id);
        assert_eq!(pending.next_cursor.as_deref(), Some("next"));

        let pages: i64 = db
            .conn()
            .query_row("SELECT pages FROM snapshots", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pages, 1, "a saved page is a page the capture has paid for");
    }

    #[test]
    fn renames_are_reported_when_saving() {
        let mut db = base();
        users::upsert(db.conn(), &user(10)).unwrap();

        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        let mut renamed = user(10);
        renamed.username = "brand_new_name".into();

        let saved = save_page(&mut db, id, &[renamed], None).unwrap();
        assert_eq!(saved.renamed, vec![(Pk::new(10), "user10".to_string())]);
    }

    #[test]
    fn latest_complete_never_returns_a_partial_one() {
        let mut db = base();

        for reason in [
            StopReason::Canceled,
            StopReason::Truncated,
            StopReason::RateLimit,
            StopReason::Network,
            StopReason::SessionInvalid,
            StopReason::PageLimit,
        ] {
            let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
                .unwrap()
                .id;
            save_page(&mut db, id, &[user(10)], None).unwrap();
            close(db.conn(), id, reason).unwrap();

            assert!(
                latest_complete(db.conn(), Pk::new(1), ListKind::Followers)
                    .unwrap()
                    .is_none(),
                "a snapshot cut short by {reason:?} should not be usable"
            );
        }

        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], None).unwrap();
        close(db.conn(), id, StopReason::Completed).unwrap();
        assert!(
            latest_complete(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn the_newest_of_two_captures_taken_in_one_second_is_the_later_one() {
        let mut db = base();

        let mut ids = Vec::new();
        for _ in 0..2 {
            let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
                .unwrap()
                .id;
            save_page(&mut db, id, &[user(10)], None).unwrap();
            close(db.conn(), id, StopReason::Completed).unwrap();
            ids.push(id);
        }

        db.conn()
            .execute(
                "UPDATE snapshots SET taken_at = 1000 WHERE complete = 1",
                [],
            )
            .unwrap();

        assert_eq!(
            latest_complete(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .unwrap()
                .id,
            ids[1]
        );
    }

    #[test]
    fn every_stop_reason_is_accepted_by_the_schema() {
        let mut db = base();
        for reason in StopReason::ALL {
            let id = begin(db.conn(), Pk::new(1), ListKind::Following, None)
                .unwrap()
                .id;
            save_page(&mut db, id, &[user(10)], None).unwrap();
            close(db.conn(), id, reason)
                .unwrap_or_else(|e| panic!("the schema rejected {reason:?}: {e}"));
        }
    }

    #[test]
    fn closing_cleanly_clears_the_pending_cursor() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("leftover")).unwrap();
        close(db.conn(), id, StopReason::Completed).unwrap();

        let snapshot = latest_complete(db.conn(), Pk::new(1), ListKind::Followers)
            .unwrap()
            .unwrap();
        assert_eq!(snapshot.next_cursor, None);
        assert!(
            resumable(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_interrupted_one_keeps_its_cursor_to_resume() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("from_here")).unwrap();
        close(db.conn(), id, StopReason::Canceled).unwrap();

        let pending = resumable(db.conn(), Pk::new(1), ListKind::Followers)
            .unwrap()
            .unwrap();
        assert_eq!(pending.next_cursor.as_deref(), Some("from_here"));
    }

    #[test]
    fn something_too_old_is_not_resumed() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10)], Some("stale")).unwrap();

        let long_ago = now() - Duration::from_secs(RESUME_WINDOW_SECS as u64 + 1);
        db.conn()
            .execute(
                "UPDATE snapshots SET started_at = ?1 WHERE id = ?2",
                params![long_ago.get(), id],
            )
            .unwrap();

        assert!(
            resumable(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .is_none()
        );
    }

    fn whole(db: &mut Store, kind: ListKind, pks: &[u64], started_at: i64, taken_at: i64) -> i64 {
        let id = begin(db.conn(), Pk::new(1), kind, None).unwrap().id;
        let members: Vec<User> = pks.iter().map(|&pk| user(pk)).collect();
        save_page(db, id, &members, None).unwrap();
        close(db.conn(), id, StopReason::Completed).unwrap();
        db.conn()
            .execute(
                "UPDATE snapshots SET started_at = ?2, taken_at = ?3 WHERE id = ?1",
                params![id, started_at, taken_at],
            )
            .unwrap();
        id
    }

    #[test]
    fn the_pairs_of_one_moment_are_listed_newest_first() {
        let mut db = base();
        let old_followers = whole(&mut db, ListKind::Followers, &[10], 1_000, 1_100);
        let old_following = whole(&mut db, ListKind::Following, &[11], 1_100, 1_200);
        let followers = whole(&mut db, ListKind::Followers, &[10, 12], 9_000, 9_100);
        let following = whole(&mut db, ListKind::Following, &[11], 9_100, 9_200);
        whole(&mut db, ListKind::Followers, &[10], 90_000, 90_100);
        let near = |a: &Snapshot, b: &Snapshot| {
            let gap = (b.started_at - a.taken_at.unwrap())
                .max(a.started_at - b.taken_at.unwrap())
                .max(0);
            gap <= 900
        };
        let found: Vec<(i64, i64)> = pairs(db.conn(), Pk::new(1), near)
            .unwrap()
            .iter()
            .map(|pair| (pair.followers.id, pair.following.id))
            .collect();
        assert_eq!(
            found,
            [(followers, following), (old_followers, old_following)]
        );
        for pair in pairs(db.conn(), Pk::new(1), near).unwrap() {
            assert_eq!(
                (pair.followers.kind, pair.following.kind),
                (ListKind::Followers, ListKind::Following)
            );
            assert_eq!(pair.at, pair.following.taken_at.unwrap(), "the later one");
        }
        assert!(pairs(db.conn(), Pk::new(2), near).unwrap().is_empty());
    }

    #[test]
    fn a_recorded_pair_is_a_scan_whatever_its_captures_times() {
        let mut db = base();
        let followers = whole(&mut db, ListKind::Followers, &[10], 1_000, 1_100);
        let following = whole(&mut db, ListKind::Following, &[11], 50_000, 50_100);
        let never = |_: &Snapshot, _: &Snapshot| false;
        assert!(pairs(db.conn(), Pk::new(1), never).unwrap().is_empty());

        record_pair(db.conn(), followers, following, Epoch::new(60_000)).unwrap();
        record_pair(db.conn(), followers, following, Epoch::new(55_000)).unwrap();
        let found = pairs(db.conn(), Pk::new(1), never).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].followers.id, found[0].following.id),
            (followers, following)
        );
        assert_eq!(found[0].at, Epoch::new(60_000), "the latest moment holds");

        let newer_followers = whole(&mut db, ListKind::Followers, &[10], 70_000, 70_100);
        let newer_following = whole(&mut db, ListKind::Following, &[11], 70_100, 70_200);
        record_pair(
            db.conn(),
            newer_followers,
            newer_following,
            Epoch::new(70_200),
        )
        .unwrap();
        let found: Vec<(i64, i64)> = pairs(db.conn(), Pk::new(1), never)
            .unwrap()
            .iter()
            .map(|pair| (pair.followers.id, pair.following.id))
            .collect();
        assert_eq!(
            found,
            [(newer_followers, newer_following), (followers, following)]
        );
        assert!(pairs(db.conn(), Pk::new(2), never).unwrap().is_empty());
    }

    #[test]
    fn a_recorded_pair_goes_with_either_capture() {
        let mut db = base();
        let followers = whole(&mut db, ListKind::Followers, &[10], 1_000, 1_100);
        let following = whole(&mut db, ListKind::Following, &[11], 50_000, 50_100);
        record_pair(db.conn(), followers, following, Epoch::new(60_000)).unwrap();
        db.conn()
            .execute("DELETE FROM snapshots WHERE id = ?1", [followers])
            .unwrap();
        let left: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM scan_pairs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn the_accounts_with_a_whole_capture_are_those_a_walk_ended_whole_of() {
        let mut db = base();
        assert!(accounts_with_whole(db.conn()).unwrap().is_empty());
        whole(&mut db, ListKind::Following, &[10], 1_000, 1_100);
        users::upsert(db.conn(), &user(2)).unwrap();
        accounts::upsert(db.conn(), Pk::new(2), false).unwrap();
        let short = begin(db.conn(), Pk::new(2), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, short, &[user(10)], Some("more")).unwrap();
        close(db.conn(), short, StopReason::Network).unwrap();
        assert_eq!(accounts_with_whole(db.conn()).unwrap(), [Pk::new(1)]);
        let whole_of_two = begin(db.conn(), Pk::new(2), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, whole_of_two, &[user(10)], None).unwrap();
        close(db.conn(), whole_of_two, StopReason::Completed).unwrap();
        assert_eq!(
            accounts_with_whole(db.conn()).unwrap(),
            [Pk::new(1), Pk::new(2)]
        );
    }

    #[test]
    fn the_two_lists_do_not_mix() {
        let mut db = base();
        let followers = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, followers, &[user(10)], None).unwrap();
        close(db.conn(), followers, StopReason::Completed).unwrap();

        assert!(
            latest_complete(db.conn(), Pk::new(1), ListKind::Following)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn deleting_a_snapshot_deletes_its_members() {
        let mut db = base();
        let id = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, id, &[user(10), user(11)], None).unwrap();

        db.conn()
            .execute("DELETE FROM snapshots WHERE id = ?1", params![id])
            .unwrap();

        let left: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM snapshot_members", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(left, 0, "the foreign key cascade did not fire");
    }

    #[test]
    fn deleting_partials_spares_the_complete_ones() {
        let mut db = base();
        let good = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, good, &[user(10)], None).unwrap();
        close(db.conn(), good, StopReason::Completed).unwrap();

        let bad = begin(db.conn(), Pk::new(1), ListKind::Followers, None)
            .unwrap()
            .id;
        save_page(&mut db, bad, &[user(11)], Some("c")).unwrap();

        assert_eq!(
            delete_partials(db.conn(), Pk::new(1), ListKind::Followers).unwrap(),
            1
        );
        assert!(
            latest_complete(db.conn(), Pk::new(1), ListKind::Followers)
                .unwrap()
                .is_some()
        );
    }
}
