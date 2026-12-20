use anyhow::Result;
use snob_core::model::{ListKind, User};
use snob_core::sets;
use snob_core::{Epoch, Pk};

use crate::session::app::Acting;
use crate::store::db::{Store, own_writes, snapshots};

#[derive(Debug)]
pub struct InCommon {
    pub people: Vec<User>,
    pub taken_at: Epoch,
}

impl InCommon {
    pub fn is_current(&self, max_age: std::time::Duration, now: Epoch) -> bool {
        self.taken_at + max_age >= now
    }
}

#[derive(Debug)]
pub enum FollowedBy {
    Own,
    NothingStored,
    Stale { taken_at: Epoch },
    Current(InCommon),
}

pub(crate) fn followed_by_in_store(
    store: &Store,
    viewer: Pk,
    target_followers: &[User],
    is_own: bool,
    max_age: std::time::Duration,
    now: Epoch,
) -> Result<FollowedBy> {
    if is_own {
        return Ok(FollowedBy::Own);
    }
    Ok(match in_common_in(store, viewer, target_followers)? {
        None => FollowedBy::NothingStored,
        Some(found) if !found.is_current(max_age, now) => FollowedBy::Stale {
            taken_at: found.taken_at,
        },
        Some(found) => FollowedBy::Current(found),
    })
}

pub fn followed_by(
    app: &Acting,
    viewer: Pk,
    target_followers: &[User],
    is_own: bool,
    max_age: std::time::Duration,
    now: Epoch,
) -> Result<FollowedBy> {
    followed_by_in_store(app.db(), viewer, target_followers, is_own, max_age, now)
}

fn in_common_in(store: &Store, viewer: Pk, followers: &[User]) -> Result<Option<InCommon>> {
    let conn = store.conn();
    let Some(snapshot) = snapshots::latest_complete(conn, viewer, ListKind::Following)? else {
        return Ok(None);
    };

    let taken_at = snapshot.taken_at.unwrap_or(snapshot.started_at);
    let mut mine = snapshots::members(conn, snapshot.id)?;
    own_writes::apply(conn, &mut mine, taken_at)?;
    own_writes::stand(conn, &mut mine, snapshot.id, taken_at)?;
    Ok(Some(InCommon {
        people: sets::intersection(&mine, followers),
        taken_at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(taken_at: i64) -> InCommon {
        InCommon {
            people: Vec::new(),
            taken_at: Epoch::new(taken_at),
        }
    }

    const SIX_HOURS: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

    #[test]
    fn followed_by_is_left_out_for_the_own_account_and_when_the_own_following_is_stale_or_missing()
    {
        use snob_core::model::StopReason;
        let me = Pk::new(7);
        let mut store = Store::in_memory().unwrap();
        crate::store::db::users::upsert(store.conn(), &User::named(me, "me")).unwrap();
        crate::store::db::accounts::upsert(store.conn(), me, true).unwrap();
        let theirs = vec![
            User::named(Pk::new(10), "ana"),
            User::named(Pk::new(11), "bo"),
        ];
        let now = snob_core::clock::now();
        let asked = |store: &Store, is_own| {
            followed_by_in_store(store, me, &theirs, is_own, SIX_HOURS, now).unwrap()
        };

        assert!(matches!(asked(&store, true), FollowedBy::Own));
        assert!(matches!(asked(&store, false), FollowedBy::NothingStored));

        let id = snapshots::begin(store.conn(), me, ListKind::Following, None)
            .unwrap()
            .id;
        snapshots::save_page(&mut store, id, &[User::named(Pk::new(11), "bo")], None).unwrap();
        snapshots::close(store.conn(), id, StopReason::Completed).unwrap();
        match asked(&store, false) {
            FollowedBy::Current(found) => {
                assert_eq!(found.people.len(), 1);
                assert_eq!(found.people[0].pk, Pk::new(11));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(asked(&store, true), FollowedBy::Own));

        let old = now - SIX_HOURS - std::time::Duration::from_secs(60);
        store
            .conn()
            .execute(
                "UPDATE snapshots SET started_at = ?1, taken_at = ?1 WHERE id = ?2",
                (old.get(), id),
            )
            .unwrap();
        assert!(matches!(
            asked(&store, false),
            FollowedBy::Stale { taken_at } if taken_at == old
        ));
    }

    #[test]
    fn a_stored_overlap_expires_like_every_other_stored_answer() {
        let now = 1_000_000;

        assert!(found(now).is_current(SIX_HOURS, Epoch::new(now)));
        let six_hours = 6 * 3600;
        assert!(
            found(now - six_hours).is_current(SIX_HOURS, Epoch::new(now)),
            "the boundary is inclusive, like is_still_good's"
        );
        assert!(!found(now - six_hours - 1).is_current(SIX_HOURS, Epoch::new(now)));
    }
}
