use rusqlite::{Connection, OptionalExtension, params};

use super::{StoreError, pk_from_sql, pk_to_sql};
use snob_core::Pk;
use snob_core::clock::now;
use snob_core::model::{USERNAME_MAX, User};

pub fn ensure(conn: &Connection, pk: Pk) -> Result<(), StoreError> {
    let now = now().get();
    conn.execute(
        "INSERT INTO users (pk, username, first_seen, last_seen)
         VALUES (?1, '', ?2, ?2)
         ON CONFLICT(pk) DO UPDATE SET last_seen = excluded.last_seen",
        params![pk_to_sql(pk), now],
    )?;
    Ok(())
}

pub fn upsert(conn: &Connection, u: &User) -> Result<Option<String>, StoreError> {
    let pk = pk_to_sql(u.pk);
    let now = now().get();

    let previous: Option<String> = conn
        .prepare_cached("SELECT username FROM users WHERE pk = ?1")?
        .query_row(params![pk], |row| row.get(0))
        .optional()?;

    conn.prepare_cached(
        "INSERT INTO users (pk, username, full_name, is_verified, is_private, pfp_url,
                            pfp_anonymous, first_seen, last_seen)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
         ON CONFLICT(pk) DO UPDATE SET
             username    = excluded.username,
             -- Metadata is only overwritten when the new response carries it: a
             -- page arriving without full_name must not wipe the one we had.
             full_name   = coalesce(excluded.full_name,   users.full_name),
             is_verified = coalesce(excluded.is_verified, users.is_verified),
             is_private  = coalesce(excluded.is_private,  users.is_private),
             pfp_url     = coalesce(excluded.pfp_url,     users.pfp_url),
             -- A flag goes with the address it came with: a new address that
             -- arrives without one leaves it unknown. SET sees the old row.
             pfp_anonymous = CASE
                 WHEN excluded.pfp_anonymous IS NOT NULL THEN excluded.pfp_anonymous
                 WHEN excluded.pfp_url IS NOT NULL
                      AND excluded.pfp_url IS NOT users.pfp_url THEN NULL
                 ELSE users.pfp_anonymous
             END,
             last_seen   = excluded.last_seen",
    )?
    .execute(params![
        pk,
        u.username,
        u.full_name,
        u.is_verified,
        u.is_private,
        u.pfp_url,
        u.pfp_anonymous,
        now,
    ])?;

    match previous {
        Some(old) if !old.is_empty() && old != u.username => {
            conn.execute(
                "INSERT INTO username_history (pk, username, changed_at) VALUES (?1, ?2, ?3)",
                params![pk, old, now],
            )?;
            Ok(Some(old))
        }
        _ => Ok(None),
    }
}

pub fn name(conn: &Connection, pk: Pk) -> Result<Option<String>, StoreError> {
    Ok(find(conn, pk)?
        .map(|u| u.username)
        .filter(|name| !name.is_empty()))
}

pub fn pk_named(conn: &Connection, name: &str) -> Result<Option<Pk>, StoreError> {
    if name.is_empty() {
        return Ok(None);
    }
    let pk = conn
        .query_row(PK_NAMED, params![name], |row| row.get(0))
        .optional()?;
    Ok(pk.map(pk_from_sql))
}

const PK_NAMED: &str = "SELECT pk FROM users
             WHERE username = ?1 COLLATE NOCASE AND username <> ''
             ORDER BY last_seen DESC, pk LIMIT 1";

pub fn named_from(conn: &Connection, prefix: &str, limit: usize) -> Result<Vec<User>, StoreError> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '.' || c == '_';
    if prefix.is_empty() || prefix.len() > USERNAME_MAX || !prefix.chars().all(allowed) {
        return Ok(Vec::new());
    }
    let below = format!("{prefix}\u{7f}");
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let names = conn
        .prepare(NAMED_FROM)?
        .query_map(params![prefix, below, limit], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    let mut found = Vec::with_capacity(names.len());
    for name in names {
        if let Some(pk) = pk_named(conn, &name)?
            && let Some(user) = find(conn, pk)?
        {
            found.push(user);
        }
    }
    Ok(found)
}

const NAMED_FROM: &str = "SELECT username FROM users
             WHERE username >= ?1 COLLATE NOCASE AND username < ?2 COLLATE NOCASE
               AND username <> ''
             GROUP BY username COLLATE NOCASE
             ORDER BY username COLLATE NOCASE
             LIMIT ?3";

pub(crate) const USER_COLUMNS: &str =
    "pk, username, full_name, is_private, is_verified, pfp_url, pfp_anonymous";

pub(crate) const USER_COLUMN_COUNT: usize = 7;

pub(crate) fn find(conn: &Connection, pk: Pk) -> Result<Option<User>, StoreError> {
    let u = conn
        .query_row(
            &format!("SELECT {USER_COLUMNS} FROM users WHERE pk = ?1"),
            params![pk_to_sql(pk)],
            row_to_user,
        )
        .optional()?;
    Ok(u)
}

pub(crate) fn row_to_user(row: &rusqlite::Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        pk: pk_from_sql(row.get(0)?),
        username: row.get(1)?,
        full_name: row.get(2)?,
        is_private: row.get(3)?,
        is_verified: row.get(4)?,
        pfp_url: row.get(5)?,
        pfp_anonymous: row.get(6)?,
        you_follow: None,
        you_requested: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::db::Store;

    #[test]
    fn a_name_is_sought_in_the_index_not_scanned_for() {
        let db = Store::in_memory().unwrap();
        let plan = crate::store::db::plan(db.conn(), PK_NAMED);
        assert!(plan.contains("users_username_nocase"), "{plan}");
        assert!(!plan.contains("SCAN users"), "{plan}");
    }

    fn previous_usernames(conn: &Connection, pk: Pk) -> Vec<String> {
        let mut stmt = conn
            .prepare("SELECT username FROM username_history WHERE pk = ?1 ORDER BY id")
            .unwrap();
        let rows = stmt
            .query_map(params![pk_to_sql(pk)], |row| row.get::<_, String>(0))
            .unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    }

    fn user(pk: u64, name: &str) -> User {
        User {
            pk: Pk::new(pk),
            username: name.into(),
            full_name: Some("Full Name".into()),
            is_private: Some(false),
            is_verified: Some(false),
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        }
    }

    #[test]
    fn a_run_that_does_not_know_the_name_never_overwrites_one() {
        let db = Store::in_memory().unwrap();

        ensure(db.conn(), Pk::new(7)).unwrap();
        upsert(db.conn(), &user(7, "realname")).unwrap();
        ensure(db.conn(), Pk::new(7)).unwrap();

        assert_eq!(
            find(db.conn(), Pk::new(7)).unwrap().unwrap().username,
            "realname"
        );
        assert!(
            previous_usernames(db.conn(), Pk::new(7)).is_empty(),
            "nothing was renamed, so nothing may be filed as a rename"
        );
    }

    #[test]
    fn learning_a_name_for_the_first_time_is_not_a_rename() {
        let db = Store::in_memory().unwrap();
        ensure(db.conn(), Pk::new(7)).unwrap();

        assert_eq!(upsert(db.conn(), &user(7, "realname")).unwrap(), None);
        assert!(previous_usernames(db.conn(), Pk::new(7)).is_empty());

        assert_eq!(
            upsert(db.conn(), &user(7, "newname")).unwrap().as_deref(),
            Some("realname")
        );
    }

    #[test]
    fn an_unnamed_account_cannot_be_looked_up_by_name() {
        let db = Store::in_memory().unwrap();
        ensure(db.conn(), Pk::new(7)).unwrap();
        crate::store::db::accounts::upsert(db.conn(), Pk::new(7), true).unwrap();

        let found = crate::store::db::accounts::find_pk_by_username(db.conn(), "").unwrap();
        assert_eq!(found, None);
    }

    #[test]
    fn inserting_twice_leaves_a_single_row() {
        let db = Store::in_memory().unwrap();
        upsert(db.conn(), &user(1, "one")).unwrap();
        upsert(db.conn(), &user(1, "one")).unwrap();

        let rows: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM users", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn a_rename_is_recorded() {
        let db = Store::in_memory().unwrap();
        upsert(db.conn(), &user(1, "old_name")).unwrap();

        let previous = upsert(db.conn(), &user(1, "new_name")).unwrap();
        assert_eq!(previous.as_deref(), Some("old_name"));
        assert_eq!(previous_usernames(db.conn(), Pk::new(1)), vec!["old_name"]);

        let unchanged = upsert(db.conn(), &user(1, "new_name")).unwrap();
        assert_eq!(unchanged, None);
    }

    #[test]
    fn a_partial_response_does_not_wipe_existing_metadata() {
        let db = Store::in_memory().unwrap();
        upsert(db.conn(), &user(1, "one")).unwrap();

        let sparse = User {
            pk: Pk::new(1),
            username: "one".into(),
            full_name: None,
            is_private: None,
            is_verified: None,
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        };
        upsert(db.conn(), &sparse).unwrap();

        let stored = find(db.conn(), Pk::new(1)).unwrap().unwrap();
        assert_eq!(stored.full_name.as_deref(), Some("Full Name"));
        assert_eq!(stored.is_verified, Some(false));
    }

    #[test]
    fn the_column_count_is_the_columns_named() {
        assert_eq!(USER_COLUMNS.split(',').count(), USER_COLUMN_COUNT);
    }

    #[test]
    fn the_default_picture_flag_goes_with_the_address_it_came_with() {
        let db = Store::in_memory().unwrap();
        let read = |db: &Store| find(db.conn(), Pk::new(1)).unwrap().unwrap().pfp_anonymous;
        let at = |address: Option<&str>, flag: Option<bool>| User {
            pfp_url: address.map(Into::into),
            pfp_anonymous: flag,
            ..user(1, "one")
        };

        upsert(
            db.conn(),
            &at(Some("https://cdn.test/default.jpg"), Some(true)),
        )
        .unwrap();
        assert_eq!(read(&db), Some(true));

        upsert(db.conn(), &at(Some("https://cdn.test/default.jpg"), None)).unwrap();
        assert_eq!(read(&db), Some(true), "the same address keeps its flag");
        upsert(db.conn(), &at(None, None)).unwrap();
        assert_eq!(read(&db), Some(true), "no address says nothing of it");

        upsert(db.conn(), &at(Some("https://cdn.test/own.jpg"), None)).unwrap();
        assert_eq!(read(&db), None, "a new address leaves it unknown");

        upsert(
            db.conn(),
            &at(Some("https://cdn.test/own.jpg"), Some(false)),
        )
        .unwrap();
        assert_eq!(read(&db), Some(false));
        upsert(db.conn(), &at(None, Some(true))).unwrap();
        assert_eq!(read(&db), Some(true), "a flag said is kept as said");
    }

    #[test]
    fn first_seen_stays_put_and_last_seen_moves() {
        let db = Store::in_memory().unwrap();
        upsert(db.conn(), &user(1, "one")).unwrap();
        db.conn()
            .execute("UPDATE users SET first_seen = 100, last_seen = 100", [])
            .unwrap();

        upsert(db.conn(), &user(1, "one")).unwrap();

        let (first, last): (i64, i64) = db
            .conn()
            .query_row("SELECT first_seen, last_seen FROM users", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        assert_eq!(first, 100, "first_seen should not move");
        assert!(last > 100, "last_seen should have been updated");
    }

    #[test]
    fn a_user_that_does_not_exist_returns_nothing() {
        let db = Store::in_memory().unwrap();
        assert!(find(db.conn(), Pk::new(999)).unwrap().is_none());
    }

    #[test]
    fn a_pk_is_named_in_any_case_by_the_latest_holder_of_the_name() {
        let db = Store::in_memory().unwrap();
        upsert(db.conn(), &user(7, "someone")).unwrap();
        upsert(db.conn(), &user(8, "Someone")).unwrap();
        db.conn()
            .execute("UPDATE users SET last_seen = 100 WHERE pk = 8", [])
            .unwrap();
        assert_eq!(pk_named(db.conn(), "SOMEONE").unwrap(), Some(Pk::new(7)));
        db.conn()
            .execute("UPDATE users SET last_seen = 100 WHERE pk = 7", [])
            .unwrap();
        db.conn()
            .execute("UPDATE users SET last_seen = 200 WHERE pk = 8", [])
            .unwrap();
        assert_eq!(pk_named(db.conn(), "someone").unwrap(), Some(Pk::new(8)));
        assert_eq!(pk_named(db.conn(), "nobody").unwrap(), None);
    }

    #[test]
    fn accounts_are_found_by_their_first_letters_in_any_case_once_each() {
        let db = Store::in_memory().unwrap();
        for (pk, name) in [
            (1, "someone"),
            (2, "Someone"),
            (3, "somebody"),
            (4, "some_one"),
            (5, "other"),
            (6, "SOMETHING"),
        ] {
            upsert(db.conn(), &user(pk, name)).unwrap();
        }
        ensure(db.conn(), Pk::new(7)).unwrap();
        db.conn()
            .execute("UPDATE users SET last_seen = 100 WHERE pk = 1", [])
            .unwrap();
        let pks = |prefix: &str, limit: usize| -> Vec<u64> {
            named_from(db.conn(), prefix, limit)
                .unwrap()
                .iter()
                .map(|u| u.pk.get())
                .collect()
        };

        assert_eq!(pks("SoMe", 10), [4, 3, 2, 6], "the latest holder of a name");
        assert_eq!(pks("some", 2), [4, 3]);
        assert_eq!(pks("someone", 10), [2]);
        assert_eq!(pks("x", 10), Vec::<u64>::new());
        assert_eq!(pks("s_", 10), Vec::<u64>::new());
        for nobody in ["", "@some", "s%", "some one", "some\u{7f}"] {
            assert_eq!(pks(nobody, 10), Vec::<u64>::new(), "{nobody:?}");
        }
        assert_eq!(pks("some", 0), Vec::<u64>::new());

        upsert(db.conn(), &user(9, "tied")).unwrap();
        upsert(db.conn(), &user(8, "TIED")).unwrap();
        db.conn()
            .execute("UPDATE users SET last_seen = 200 WHERE pk IN (8, 9)", [])
            .unwrap();
        assert_eq!(pks("ti", 10), [8]);
        assert_eq!(pk_named(db.conn(), "tied").unwrap(), Some(Pk::new(8)));
    }

    #[test]
    fn the_search_by_first_letters_uses_the_username_index() {
        let db = Store::in_memory().unwrap();
        let plan = crate::store::db::plan(db.conn(), NAMED_FROM);
        assert!(plan.contains("users_username_nocase"), "{plan}");
        assert!(!plan.contains("SCAN users"), "{plan}");
        assert!(!plan.contains("TEMP B-TREE"), "{plan}");
    }

    #[test]
    fn the_empty_name_names_nobody() {
        let db = Store::in_memory().unwrap();
        ensure(db.conn(), Pk::new(9)).unwrap();
        assert_eq!(pk_named(db.conn(), "").unwrap(), None);
    }
}
