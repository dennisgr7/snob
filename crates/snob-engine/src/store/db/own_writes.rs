use rusqlite::{Connection, OptionalExtension, params};

use super::{StoreError, pk_from_sql, pk_to_sql, snapshots, users};
use snob_core::model::{ListKind, User};
use snob_core::{Epoch, Pk};

const KEPT_SECS: i64 = 30 * 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Follow,
    Unfollow,
    Request,
}

impl Verb {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Follow => "follow",
            Self::Unfollow => "unfollow",
            Self::Request => "request",
        }
    }

    fn from_sql(verb: &str) -> Self {
        match verb {
            "follow" => Self::Follow,
            "request" => Self::Request,
            _ => Self::Unfollow,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub verb: Verb,
    pub pk: Pk,
    pub username: Option<String>,
}

pub fn record(conn: &Connection, target: Pk, verb: Verb, at: Epoch) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO own_writes (at, target_pk, verb) VALUES (?1, ?2, ?3)",
        params![at.get(), pk_to_sql(target), verb.as_str()],
    )?;
    conn.execute(
        "DELETE FROM own_writes WHERE at < ?1",
        params![at.get() - KEPT_SECS],
    )?;
    Ok(())
}

fn since(conn: &Connection, after: Epoch) -> Result<Vec<(Pk, Verb)>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT target_pk, verb FROM own_writes w
         WHERE at > ?1
           AND id = (SELECT max(id) FROM own_writes v
                     WHERE v.target_pk = w.target_pk AND v.at > ?1)
         ORDER BY at, id",
    )?;
    let rows = stmt.query_map(params![after.get()], |row| {
        let verb: String = row.get(1)?;
        Ok((pk_from_sql(row.get(0)?), Verb::from_sql(&verb)))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    NoCapture,
    No { taken_at: Epoch },
    Yes { user: User, taken_at: Epoch },
}

pub fn followed(
    conn: &Connection,
    viewer: Pk,
    target: Pk,
    not_before: Epoch,
) -> Result<Followed, StoreError> {
    let Some((taken_at, in_the_capture)) =
        snapshots::held_in_newest(conn, viewer, ListKind::Following, target)?
            .filter(|(taken_at, _)| taken_at.get() >= not_before.get())
    else {
        return Ok(Followed::NoCapture);
    };

    let written: Option<String> = conn
        .query_row(
            LAST_WRITE_TO,
            params![pk_to_sql(target), taken_at.get()],
            |row| row.get(0),
        )
        .optional()?;
    let held = match written.as_deref() {
        Some("follow") => true,
        Some(_) => false,
        None => in_the_capture,
    };
    if held && let Some(user) = users::find(conn, target)? {
        return Ok(Followed::Yes { user, taken_at });
    }
    Ok(Followed::No { taken_at })
}

const LAST_WRITE_TO: &str = "SELECT verb FROM own_writes
         WHERE target_pk = ?1 AND at > ?2 ORDER BY id DESC LIMIT 1";

pub fn apply(
    conn: &Connection,
    members: &mut Vec<User>,
    taken_at: Epoch,
) -> Result<Vec<Applied>, StoreError> {
    let mut applied = Vec::new();
    for (pk, verb) in since(conn, taken_at)? {
        let at = members.iter().position(|user| user.pk == pk);
        match (verb, at) {
            (Verb::Unfollow | Verb::Request, Some(at)) => {
                let user = members.remove(at);
                applied.push(Applied {
                    verb,
                    pk,
                    username: Some(user.username),
                });
            }
            (Verb::Follow, None) => {
                if let Some(mut user) = users::find(conn, pk)? {
                    applied.push(Applied {
                        verb,
                        pk,
                        username: Some(user.username.clone()),
                    });
                    user.you_follow = Some(true);
                    user.you_requested = Some(false);
                    members.insert(0, user);
                }
            }
            _ => {}
        }
    }
    Ok(applied)
}

pub fn stand(
    conn: &Connection,
    members: &mut [User],
    snapshot: i64,
    taken_at: Epoch,
) -> Result<(), StoreError> {
    let mut stmt = conn.prepare(AFTER_ITS_PAGE)?;
    let written = stmt.query_map(params![snapshot, taken_at.get()], |row| {
        let verb: String = row.get(1)?;
        Ok((pk_from_sql(row.get(0)?), Verb::from_sql(&verb)))
    })?;
    for found in written {
        let (pk, verb) = found?;
        if let Some(user) = members.iter_mut().find(|user| user.pk == pk) {
            user.you_follow = Some(verb == Verb::Follow);
            user.you_requested = Some(verb == Verb::Request);
        }
    }
    Ok(())
}

const AFTER_ITS_PAGE: &str = "SELECT w.target_pk, w.verb FROM own_writes w
         JOIN snapshot_members m ON m.snapshot_id = ?1 AND m.user_pk = w.target_pk
         WHERE w.id = (SELECT max(id) FROM own_writes v WHERE v.target_pk = w.target_pk)
           AND w.at > coalesce(
             (SELECT p.read_at FROM snapshot_pages p
              WHERE p.snapshot_id = ?1 AND p.first_ordinal <= m.ordinal
              ORDER BY p.first_ordinal DESC LIMIT 1),
             ?2)";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::db::Store;

    fn user(pk: u64, name: &str) -> User {
        User::named(Pk::new(pk), name)
    }

    const ME: Pk = Pk::new(7);

    fn following_of_mine(db: &mut Store, members: &[User]) -> Epoch {
        use crate::store::db::{accounts, snapshots};
        use snob_core::model::{ListKind, StopReason};

        users::ensure(db.conn(), ME).unwrap();
        accounts::upsert(db.conn(), ME, true).unwrap();
        let opened = snapshots::begin(db.conn(), ME, ListKind::Following, None).unwrap();
        snapshots::save_page(db, opened.id, members, None).unwrap();
        snapshots::close(db.conn(), opened.id, StopReason::Completed).unwrap();
        snapshots::find_usable(db.conn(), opened.id)
            .unwrap()
            .unwrap()
            .taken_at
            .unwrap()
    }

    #[test]
    fn one_account_is_asked_about_without_reading_the_list() {
        let mut db = Store::in_memory().unwrap();
        let hour = std::time::Duration::from_secs(3_600);
        assert_eq!(
            followed(db.conn(), ME, Pk::new(1), Epoch::new(0)).unwrap(),
            Followed::NoCapture
        );

        users::upsert(db.conn(), &user(3, "cy")).unwrap();
        let taken_at = following_of_mine(&mut db, &[user(1, "ana"), user(2, "bo")]);
        let asked = |db: &Store, pk: u64, not_before: Epoch| {
            followed(db.conn(), ME, Pk::new(pk), not_before).unwrap()
        };
        let recent = taken_at - hour;

        assert_eq!(
            asked(&db, 1, recent),
            Followed::Yes {
                user: user(1, "ana"),
                taken_at
            }
        );
        assert_eq!(asked(&db, 3, recent), Followed::No { taken_at });
        assert_eq!(asked(&db, 1, taken_at + hour), Followed::NoCapture);

        record(db.conn(), Pk::new(1), Verb::Unfollow, taken_at + hour).unwrap();
        record(db.conn(), Pk::new(3), Verb::Follow, taken_at + hour).unwrap();
        assert_eq!(asked(&db, 1, recent), Followed::No { taken_at });
        assert!(matches!(asked(&db, 3, recent), Followed::Yes { .. }));
        assert_eq!(asked(&db, 2, recent).clone(), {
            let mut members = vec![user(1, "ana"), user(2, "bo")];
            apply(db.conn(), &mut members, taken_at).unwrap();
            let bo = members.into_iter().find(|u| u.pk == Pk::new(2)).unwrap();
            Followed::Yes { user: bo, taken_at }
        });
    }

    #[test]
    fn writes_after_the_walk_are_applied_and_earlier_ones_are_not() {
        let db = Store::in_memory().unwrap();
        for u in [user(1, "ana"), user(2, "bo"), user(3, "cy")] {
            users::upsert(db.conn(), &u).unwrap();
        }
        record(db.conn(), Pk::new(1), Verb::Unfollow, Epoch::new(900)).unwrap();
        record(db.conn(), Pk::new(2), Verb::Unfollow, Epoch::new(1_100)).unwrap();
        record(db.conn(), Pk::new(3), Verb::Follow, Epoch::new(1_200)).unwrap();

        let mut members = vec![user(1, "ana"), user(2, "bo")];
        let applied = apply(db.conn(), &mut members, Epoch::new(1_000)).unwrap();
        let names: Vec<&str> = members.iter().map(|u| u.username.as_str()).collect();
        assert_eq!(names, ["cy", "ana"]);
        assert_eq!(applied.len(), 2);
        assert_eq!(applied[0].verb, Verb::Unfollow);
        assert_eq!(applied[0].username.as_deref(), Some("bo"));
    }

    #[test]
    fn the_last_write_to_an_account_is_the_one_that_counts() {
        let db = Store::in_memory().unwrap();
        users::upsert(db.conn(), &user(2, "bo")).unwrap();
        record(db.conn(), Pk::new(2), Verb::Unfollow, Epoch::new(1_100)).unwrap();
        record(db.conn(), Pk::new(2), Verb::Follow, Epoch::new(1_200)).unwrap();

        let mut members = vec![user(2, "bo")];
        let applied = apply(db.conn(), &mut members, Epoch::new(1_000)).unwrap();
        assert_eq!(members.len(), 1, "followed again: still there");
        assert!(applied.is_empty(), "and nothing changed to say");
    }

    fn standing(u: &User) -> (Option<bool>, Option<bool>) {
        (u.you_follow, u.you_requested)
    }

    fn stood(pk: u64, name: &str, follows: bool, requested: bool) -> User {
        User {
            you_follow: Some(follows),
            you_requested: Some(requested),
            ..user(pk, name)
        }
    }

    fn followers_of_mine(db: &mut Store, pages: &[(&[User], i64)]) -> (i64, Vec<User>) {
        use crate::store::db::{accounts, snapshots};
        use snob_core::model::{ListKind, StopReason};

        users::ensure(db.conn(), ME).unwrap();
        accounts::upsert(db.conn(), ME, true).unwrap();
        let id = snapshots::begin(db.conn(), ME, ListKind::Followers, None)
            .unwrap()
            .id;
        for (page, read_at) in pages {
            let first: i64 = db
                .conn()
                .query_row(
                    "SELECT member_count FROM snapshots WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .unwrap();
            snapshots::save_page(db, id, page, Some("more")).unwrap();
            db.conn()
                .execute(
                    "UPDATE snapshot_pages SET read_at = ?3
                     WHERE snapshot_id = ?1 AND first_ordinal = ?2",
                    params![id, first, read_at],
                )
                .unwrap();
        }
        snapshots::close(db.conn(), id, StopReason::Completed).unwrap();
        (id, snapshots::members(db.conn(), id).unwrap())
    }

    #[test]
    fn a_write_since_the_walk_sets_how_its_row_stands() {
        let mut db = Store::in_memory().unwrap();
        record(db.conn(), Pk::new(1), Verb::Follow, Epoch::new(1_100)).unwrap();
        record(db.conn(), Pk::new(2), Verb::Unfollow, Epoch::new(1_100)).unwrap();
        record(db.conn(), Pk::new(3), Verb::Follow, Epoch::new(900)).unwrap();
        record(db.conn(), Pk::new(5), Verb::Follow, Epoch::new(1_100)).unwrap();
        record(db.conn(), Pk::new(5), Verb::Request, Epoch::new(1_150)).unwrap();

        let page = [
            stood(1, "ana", false, true),
            stood(2, "bo", true, false),
            stood(3, "cy", false, false),
            user(4, "di"),
            stood(5, "ed", false, false),
        ];
        let (id, mut members) = followers_of_mine(&mut db, &[(&page, 1_000)]);
        stand(db.conn(), &mut members, id, Epoch::new(1_000)).unwrap();
        assert_eq!(standing(&members[0]), (Some(true), Some(false)));
        assert_eq!(standing(&members[1]), (Some(false), Some(false)));
        assert_eq!(
            standing(&members[2]),
            (Some(false), Some(false)),
            "a write before the walk is the walk's to show"
        );
        assert_eq!(standing(&members[3]), (None, None), "nothing written");
        assert_eq!(
            standing(&members[4]),
            (Some(false), Some(true)),
            "a follow that became a request is requested"
        );
        assert_eq!(members.len(), 5, "no row comes or goes");
    }

    #[test]
    fn a_write_made_while_the_walk_ran_reaches_the_rows_read_before_it_alone() {
        let mut db = Store::in_memory().unwrap();
        let first = [stood(1, "ana", false, false), stood(2, "bo", true, false)];
        let second = [stood(3, "cy", true, false), stood(4, "di", true, false)];
        let (id, mut members) = followers_of_mine(&mut db, &[(&first, 1_000), (&second, 2_000)]);
        record(db.conn(), Pk::new(1), Verb::Follow, Epoch::new(1_500)).unwrap();
        record(db.conn(), Pk::new(2), Verb::Unfollow, Epoch::new(1_500)).unwrap();
        record(db.conn(), Pk::new(3), Verb::Unfollow, Epoch::new(1_500)).unwrap();
        record(db.conn(), Pk::new(4), Verb::Request, Epoch::new(1_500)).unwrap();

        stand(db.conn(), &mut members, id, Epoch::new(3_000)).unwrap();
        assert_eq!(standing(&members[0]), (Some(true), Some(false)));
        assert_eq!(standing(&members[1]), (Some(false), Some(false)));
        assert_eq!(
            standing(&members[2]),
            (Some(true), Some(false)),
            "read after the write: followed again elsewhere, as its page said"
        );
        assert_eq!(
            standing(&members[3]),
            (Some(true), Some(false)),
            "read after the request: accepted, as its page said"
        );

        record(db.conn(), Pk::new(3), Verb::Unfollow, Epoch::new(2_500)).unwrap();
        stand(db.conn(), &mut members, id, Epoch::new(3_000)).unwrap();
        assert_eq!(standing(&members[2]), (Some(false), Some(false)));
    }

    #[test]
    fn a_capture_without_its_pages_times_stands_by_the_writes_since_it_was_taken() {
        let mut db = Store::in_memory().unwrap();
        let page = [stood(1, "ana", false, false), stood(2, "bo", false, false)];
        let (id, mut members) = followers_of_mine(&mut db, &[(&page, 1_000)]);
        db.conn().execute("DELETE FROM snapshot_pages", []).unwrap();
        record(db.conn(), Pk::new(1), Verb::Follow, Epoch::new(1_500)).unwrap();
        record(db.conn(), Pk::new(2), Verb::Follow, Epoch::new(2_500)).unwrap();

        stand(db.conn(), &mut members, id, Epoch::new(2_000)).unwrap();
        assert_eq!(standing(&members[0]), (Some(false), Some(false)));
        assert_eq!(standing(&members[1]), (Some(true), Some(false)));
    }

    #[test]
    fn a_rows_page_and_the_row_are_sought_not_scanned_for() {
        let db = Store::in_memory().unwrap();
        let plan = crate::store::db::plan(db.conn(), AFTER_ITS_PAGE);
        assert!(!plan.contains("SCAN m"), "{plan}");
        assert!(!plan.contains("SCAN p"), "{plan}");
        assert!(plan.contains("SEARCH p USING PRIMARY KEY"), "{plan}");
    }

    #[test]
    fn an_account_put_back_in_the_own_following_is_followed() {
        let db = Store::in_memory().unwrap();
        users::upsert(db.conn(), &user(3, "cy")).unwrap();
        record(db.conn(), Pk::new(3), Verb::Follow, Epoch::new(1_200)).unwrap();

        let mut members = vec![user(1, "ana")];
        apply(db.conn(), &mut members, Epoch::new(1_000)).unwrap();
        assert_eq!(members[0].username, "cy");
        assert_eq!(standing(&members[0]), (Some(true), Some(false)));
    }

    #[test]
    fn a_request_since_the_walk_is_not_a_follow() {
        let mut db = Store::in_memory().unwrap();
        users::upsert(db.conn(), &user(2, "bo")).unwrap();
        let taken_at = following_of_mine(&mut db, &[user(1, "ana"), user(2, "bo")]);
        let later = taken_at + std::time::Duration::from_secs(60);
        record(db.conn(), Pk::new(2), Verb::Unfollow, later).unwrap();
        record(db.conn(), Pk::new(2), Verb::Request, later).unwrap();
        users::upsert(db.conn(), &user(3, "cy")).unwrap();
        record(db.conn(), Pk::new(3), Verb::Request, later).unwrap();

        let mut members = vec![user(1, "ana"), user(2, "bo")];
        let applied = apply(db.conn(), &mut members, taken_at).unwrap();
        let names: Vec<&str> = members.iter().map(|u| u.username.as_str()).collect();
        assert_eq!(names, ["ana"]);
        assert_eq!(applied.len(), 1);
        assert_eq!(applied[0].verb, Verb::Request);
        assert_eq!(
            followed(db.conn(), ME, Pk::new(2), taken_at).unwrap(),
            Followed::No { taken_at }
        );
    }
}
