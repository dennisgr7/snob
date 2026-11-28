//! The follows and unfollows the account made through snob, so that a stored
//! following list can be handed out with them applied.
//!
//! **Applied and said, never passed off as a walk** (`actions::lists::serve_stored`):
//! only to a stored list of the account's own following, only the writes
//! newer than its walk, and the run says how many it applied. One row per
//! write Instagram took that changed the relationship, a follow that became
//! a request included (`request`), which follows nobody; a follow already
//! requested changed nothing.
//!
//! **How a row of any list stands is set from them too** ([`stand`]), by the
//! writes made after the page that read it, on a walk's own result as on a
//! stored list, and quietly, since no row comes or goes.

use rusqlite::{Connection, OptionalExtension, params};

use super::{StoreError, pk_from_sql, pk_to_sql, users};
use snob_core::model::User;
use snob_core::{Epoch, Pk};

/// How long a row is kept. By then a newer walk has read the list, and a
/// list that old is not served without a warning about its age anyway.
const KEPT_SECS: i64 = 30 * 86_400;

/// Which of the two writes, and what it left: a follow of a private account
/// is a request.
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

/// A change applied to a stored list: what was done, and to whom, by the
/// name the store has for them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub verb: Verb,
    pub pk: Pk,
    pub username: Option<String>,
}

/// Records a write Instagram took, at `at`, and forgets the rows past
/// their keeping. In a transaction of the caller's, or on its own.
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

/// The last write to each account made after `after`, oldest first: a
/// follow and then an unfollow of one account is the unfollow.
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

/// What the account's stored following says of one account ([`followed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Followed {
    /// No whole capture of the account's own following is recent enough to
    /// say.
    NoCapture,
    /// The capture taken at `taken_at`, with the writes made since, does not
    /// hold it.
    No { taken_at: Epoch },
    /// It holds it.
    Yes { user: User, taken_at: Epoch },
}

/// Whether `viewer`'s own following holds `target`: by its newest whole
/// capture, when that was taken at or after `not_before`, with the writes
/// made since applied as [`apply`] applies them.
///
/// **A seek for the capture and one for the member.** Reading the list to
/// look for one account read a row for every account followed.
pub fn followed(
    conn: &Connection,
    viewer: Pk,
    target: Pk,
    not_before: Epoch,
) -> Result<Followed, StoreError> {
    let newest: Option<(i64, bool)> = conn
        .query_row(
            HELD_IN_NEWEST,
            params![pk_to_sql(viewer), pk_to_sql(target)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((taken_at, in_the_capture)) =
        newest.filter(|(taken_at, _)| *taken_at >= not_before.get())
    else {
        return Ok(Followed::NoCapture);
    };
    let taken_at = Epoch::new(taken_at);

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
    // A followed account the store has no row for is left out, as `apply`
    // leaves it out.
    if held && let Some(user) = users::find(conn, target)? {
        return Ok(Followed::Yes { user, taken_at });
    }
    Ok(Followed::No { taken_at })
}

/// `?1` the account whose following it is, `?2` the account asked about.
/// The newest whole capture is sought in `snapshots_lookup` and the member in
/// the primary key of `snapshot_members`.
const HELD_IN_NEWEST: &str = "SELECT s.taken_at, EXISTS (
           SELECT 1 FROM snapshot_members m
           WHERE m.snapshot_id = s.id AND m.user_pk = ?2)
         FROM usable_snapshots s
         WHERE s.account_pk = ?1 AND s.kind = 'following'
         ORDER BY s.taken_at DESC, s.id DESC LIMIT 1";

/// The last write to `?1` made after `?2`, as [`since`] picks it. Over a
/// table of a month of the account's own writes, a few hundred rows at most.
const LAST_WRITE_TO: &str = "SELECT verb FROM own_writes
         WHERE target_pk = ?1 AND at > ?2 ORDER BY id DESC LIMIT 1";

/// Applies to `members`, the account's own following as a walk that ended
/// at `taken_at` read it, the writes made since, and says which changed it:
/// an unfollowed or only requested account taken out, a followed one put
/// first, where Instagram lists the newest. A write the list already shows changes
/// nothing and is not said; a followed account the store has no row for is
/// left out, having no name to show.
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

/// Sets how each of `members`, rows of the capture `snapshot` of any list,
/// stands after the last write made to it **since the page that read it was
/// saved**: a follow is followed and not requested, a request requested and
/// not followed, an unfollow neither. A write made while the walk ran, or
/// between an interrupted walk and its resume, reaches the rows read before
/// it and leaves those read after it, which show it, as their page said.
/// A row whose page has no time, in a capture from before migration 025,
/// stands by the writes made after `taken_at`, when the walk ended.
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

/// The last write to each member of the capture `?1` made after the page
/// that read the member was saved, or after `?2` where the page has no time.
/// Driven from the month of writes; the member and its page are sought in
/// their primary keys.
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

    /// A whole capture of `ME`'s following holding `members`, taken now.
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

        // The account's own writes since the walk, as `apply` applies them.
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
    fn the_capture_and_the_member_are_sought_not_scanned_for() {
        let db = Store::in_memory().unwrap();
        let plan = crate::store::db::plan(db.conn(), HELD_IN_NEWEST);
        assert!(plan.contains("snapshots_lookup"), "{plan}");
        assert!(!plan.contains("SCAN"), "{plan}");
    }

    #[test]
    fn writes_after_the_walk_are_applied_and_earlier_ones_are_not() {
        let db = Store::in_memory().unwrap();
        for u in [user(1, "ana"), user(2, "bo"), user(3, "cy")] {
            users::upsert(db.conn(), &u).unwrap();
        }
        // Before the walk: the walk already shows it.
        record(db.conn(), Pk::new(1), Verb::Unfollow, Epoch::new(900)).unwrap();
        // After it: bo unfollowed, cy followed.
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

    /// A whole capture of `ME`'s followers, one page each of `pages`, and
    /// each page saved at the time beside it; its rows as walked.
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
        // The walk read its first page at 1,000 and its second at 2,000, and
        // ended at 3,000; the writes were made at 1,500, between the two.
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

        // And a write after both pages reaches both.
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
        // bo unfollowed, then asked for again once private: a request.
        record(db.conn(), Pk::new(2), Verb::Unfollow, later).unwrap();
        record(db.conn(), Pk::new(2), Verb::Request, later).unwrap();
        // A request of an account the list never held adds nobody.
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
