//! Tracked accounts and the counter poll the cache rests on.

use rusqlite::{Connection, OptionalExtension, params};

use super::{StoreError, pk_to_sql};
use snob_core::clock::now;
use snob_core::model::ListKind;
use snob_core::{Epoch, Pk};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub pk: Pk,
    pub is_self: bool,
    pub polled_at: Option<Epoch>,
    pub follower_count: Option<u64>,
    pub following_count: Option<u64>,
}

impl Account {
    /// The counter for the side we care about, if it has ever been polled.
    pub fn counter(&self, kind: ListKind) -> Option<u64> {
        match kind {
            ListKind::Followers => self.follower_count,
            ListKind::Following => self.following_count,
        }
    }
}

/// Registers the account if it was not there. Does not touch the counters.
pub fn upsert(conn: &Connection, pk: Pk, is_self: bool) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO accounts (pk, is_self, added_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(pk) DO UPDATE SET is_self = excluded.is_self",
        params![pk_to_sql(pk), is_self, now().get()],
    )?;
    Ok(())
}

/// Stores the result of a counter poll.
pub fn record_poll(
    conn: &Connection,
    pk: Pk,
    followers: Option<u64>,
    following: Option<u64>,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE accounts
         SET polled_at = ?2,
             follower_count = coalesce(?3, follower_count),
             following_count = coalesce(?4, following_count)
         WHERE pk = ?1",
        params![
            pk_to_sql(pk),
            now().get(),
            followers.map(super::count_to_sql),
            following.map(super::count_to_sql),
        ],
    )?;
    Ok(())
}

/// The pk behind a username, among tracked accounts only: usernames are not
/// unique over time, so the most recently polled one wins. Case-insensitive.
pub fn find_pk_by_username(conn: &Connection, username: &str) -> Result<Option<Pk>, StoreError> {
    // The empty name is `users::ensure`'s placeholder for "never named", and
    // would match whichever unnamed account was polled last.
    if username.is_empty() {
        return Ok(None);
    }

    let pk = conn
        .query_row(PK_BY_USERNAME, params![username], |row| row.get(0))
        .optional()?;
    Ok(pk.map(super::pk_from_sql))
}

/// Sought in `users_username_nocase` (`021_lookup_indexes.sql`), as
/// `users::pk_named` is.
const PK_BY_USERNAME: &str = "SELECT u.pk FROM users u JOIN accounts a ON a.pk = u.pk
             WHERE u.username = ?1 COLLATE NOCASE
             ORDER BY a.polled_at DESC, u.pk LIMIT 1";

/// The account the session belongs to, as this database recorded it; `None`
/// before anything ran. A login as somebody else leaves the old row behind,
/// so the most recently polled one wins.
pub fn own(conn: &Connection) -> Result<Option<Pk>, StoreError> {
    let pk = conn
        .query_row(
            "SELECT pk FROM accounts WHERE is_self = 1 ORDER BY polled_at DESC, pk LIMIT 1",
            [],
            |row| row.get(0),
        )
        .optional()?;
    Ok(pk.map(super::pk_from_sql))
}

pub fn find(conn: &Connection, pk: Pk) -> Result<Option<Account>, StoreError> {
    let account = conn
        .query_row(
            "SELECT pk, is_self, polled_at, follower_count, following_count
             FROM accounts WHERE pk = ?1",
            params![pk_to_sql(pk)],
            |row| {
                Ok(Account {
                    pk: super::pk_from_sql(row.get(0)?),
                    is_self: row.get(1)?,
                    polled_at: row.get::<_, Option<i64>>(2)?.map(Epoch::new),
                    follower_count: row
                        .get::<_, Option<i64>>(3)?
                        .and_then(super::count_from_sql),
                    following_count: row
                        .get::<_, Option<i64>>(4)?
                        .and_then(super::count_from_sql),
                })
            },
        )
        .optional()?;
    Ok(account)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::db::{Store, users};
    use snob_core::model::User;

    /// A cast turned a negative count, which only a damaged file holds, into
    /// eighteen quintillion followers. It reads as a counter never polled.
    #[test]
    fn a_negative_counter_reads_as_not_known() {
        let db = Store::in_memory().unwrap();
        with_account(&db, Pk::new(7));
        upsert(db.conn(), Pk::new(7), true).unwrap();
        db.conn()
            .execute(
                "UPDATE accounts SET follower_count = -1, following_count = 12",
                [],
            )
            .unwrap();

        let account = find(db.conn(), Pk::new(7)).unwrap().unwrap();
        assert_eq!(account.follower_count, None);
        assert_eq!(account.following_count, Some(12));
    }

    /// Whichever table the plan starts from, `users` is never read whole: it
    /// is sought by name in the index, or by the pk of a tracked account.
    #[test]
    fn a_tracked_account_is_found_by_name_without_scanning_users() {
        let db = Store::in_memory().unwrap();
        let plan = crate::store::db::plan(db.conn(), PK_BY_USERNAME);
        assert!(plan.contains("users_username_nocase"), "{plan}");
        assert!(!plan.contains("SCAN u"), "{plan}");
    }

    fn with_account(db: &Store, pk: Pk) {
        users::upsert(
            db.conn(),
            &User {
                pk,
                username: format!("account{pk}"),
                full_name: None,
                is_private: None,
                is_verified: None,
                pfp_url: None,
                pfp_anonymous: None,
                you_follow: None,
                you_requested: None,
            },
        )
        .unwrap();
        upsert(db.conn(), pk, true).unwrap();
    }

    #[test]
    fn a_new_account_has_no_counters() {
        let db = Store::in_memory().unwrap();
        with_account(&db, Pk::new(1));

        let a = find(db.conn(), Pk::new(1)).unwrap().unwrap();
        assert!(a.is_self);
        assert_eq!(a.polled_at, None);
        assert_eq!(a.counter(ListKind::Followers), None);
    }

    #[test]
    fn a_poll_stores_both_counters() {
        let db = Store::in_memory().unwrap();
        with_account(&db, Pk::new(1));
        record_poll(db.conn(), Pk::new(1), Some(1200), Some(340)).unwrap();

        let a = find(db.conn(), Pk::new(1)).unwrap().unwrap();
        assert_eq!(a.counter(ListKind::Followers), Some(1200));
        assert_eq!(a.counter(ListKind::Following), Some(340));
        assert!(a.polled_at.is_some());
    }

    #[test]
    fn a_partial_poll_does_not_wipe_the_counter_it_omits() {
        let db = Store::in_memory().unwrap();
        with_account(&db, Pk::new(1));
        record_poll(db.conn(), Pk::new(1), Some(1200), Some(340)).unwrap();
        record_poll(db.conn(), Pk::new(1), Some(1201), None).unwrap();

        let a = find(db.conn(), Pk::new(1)).unwrap().unwrap();
        assert_eq!(a.counter(ListKind::Followers), Some(1201));
        assert_eq!(a.counter(ListKind::Following), Some(340));
    }

    #[test]
    fn an_account_requires_its_user_to_exist() {
        let db = Store::in_memory().unwrap();
        // Without the users row, the foreign key must refuse it.
        assert!(upsert(db.conn(), Pk::new(999), false).is_err());
    }

    #[test]
    fn find_pk_by_username_ignores_case() {
        let db = Store::in_memory().unwrap();
        with_account(&db, Pk::new(7));

        assert_eq!(
            find_pk_by_username(db.conn(), "ACCOUNT7").unwrap(),
            Some(Pk::new(7))
        );
    }

    #[test]
    fn an_unknown_username_is_not_found() {
        let db = Store::in_memory().unwrap();
        assert_eq!(find_pk_by_username(db.conn(), "nobody").unwrap(), None);
    }

    #[test]
    fn a_user_without_an_accounts_row_is_not_found() {
        let db = Store::in_memory().unwrap();
        users::upsert(
            db.conn(),
            &User {
                pk: Pk::new(5),
                username: "loose".into(),
                full_name: None,
                is_private: None,
                is_verified: None,
                pfp_url: None,
                pfp_anonymous: None,
                you_follow: None,
                you_requested: None,
            },
        )
        .unwrap();

        assert_eq!(find_pk_by_username(db.conn(), "loose").unwrap(), None);
    }

    /// Usernames are not unique across pks; the account with the most recent
    /// poll has the freshest claim to the name.
    #[test]
    fn a_duplicated_username_prefers_the_polled_account() {
        let db = Store::in_memory().unwrap();
        for pk in [Pk::new(1), Pk::new(2)] {
            users::upsert(
                db.conn(),
                &User {
                    pk,
                    username: "ghost".into(),
                    full_name: None,
                    is_private: None,
                    is_verified: None,
                    pfp_url: None,
                    pfp_anonymous: None,
                    you_follow: None,
                    you_requested: None,
                },
            )
            .unwrap();
            upsert(db.conn(), pk, false).unwrap();
        }
        record_poll(db.conn(), Pk::new(2), Some(10), None).unwrap();

        assert_eq!(
            find_pk_by_username(db.conn(), "ghost").unwrap(),
            Some(Pk::new(2))
        );
    }
}
