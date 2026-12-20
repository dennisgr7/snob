use crate::store::db::Store;
use crate::store::db::snapshots::{self, Snapshot};
use anyhow::Result;
use snob_core::Pk;
use snob_core::model::{ListKind, User};

use crate::actions::lists::{ListOutcome, ListQuery, Provenance, target};
use crate::foundations::sentences::{self, Blocked};
use crate::session::app::{Acting, Held};

pub fn serve(
    app: &Acting,
    args: &ListQuery,
    kind: ListKind,
    held: &Held,
) -> Result<(Vec<User>, ListOutcome)> {
    let snapshot = stored(app.db(), app.viewer().pk, args, kind, held)?;
    let taken_at = snapshot.taken_at.unwrap_or_default();
    app.warn(&sentences::serving_stored_in_cooldown(held, kind, taken_at));

    super::serve_stored(app, &snapshot, Provenance::Cooldown)
}

pub(crate) fn stored(
    store: &Store,
    viewer: Pk,
    args: &ListQuery,
    kind: ListKind,
    held: &Held,
) -> Result<Snapshot> {
    if args.refresh {
        return Err(sentences::refuse_in_cooldown(held, Blocked::RefreshWanted));
    }

    let pk = match args.target.as_deref() {
        None => viewer,
        Some(typed) => {
            let username = target::clean(typed);
            match crate::store::db::accounts::find_pk_by_username(store.conn(), username)? {
                Some(pk) => pk,
                None => {
                    return Err(sentences::refuse_in_cooldown(
                        held,
                        Blocked::AccountUnknown(username),
                    ));
                }
            }
        }
    };

    snapshots::latest_complete(store.conn(), pk, kind)?
        .ok_or_else(|| sentences::refuse_in_cooldown(held, Blocked::NothingStored(kind)))
}

pub fn refused_if_held(
    account: &crate::store::paths::AccountPaths,
    kinds: &[ListKind],
    args: &ListQuery,
    now: snob_core::EpochMs,
) -> Result<()> {
    let (store, budget) = crate::session::app::standing(account, now)?;
    let Some(held) = crate::session::app::held_in(&budget, account, now) else {
        return Ok(());
    };
    for &kind in kinds {
        stored(&store, account.pk(), args, kind, &held)?;
    }
    Ok(())
}

pub fn check_same_moment(a: &ListOutcome, b: &ListOutcome) -> Result<()> {
    if a.provenance.describes_now() && b.provenance.describes_now() {
        return Ok(());
    }
    if gap((a.started_at, a.taken_at), (b.started_at, b.taken_at)) <= SAME_MOMENT_GAP_SECS {
        return Ok(());
    }

    Err(sentences::refuse_different_moments(
        a.provenance,
        b.provenance,
        a.taken_at,
        b.taken_at,
    ))
}

pub fn check_same_moment_dated(
    a: &ListOutcome,
    b: &ListOutcome,
    held: impl FnOnce() -> Option<snob_core::EpochMs>,
) -> Result<()> {
    check_same_moment(a, b).map_err(|error| {
        if a.provenance != Provenance::Cooldown && b.provenance != Provenance::Cooldown {
            return error;
        }
        match error.downcast::<crate::foundations::exit::ExitError>() {
            Ok(refused) => match held() {
                Some(until) => refused.with_cooldown_until(until).into(),
                None => refused.into(),
            },
            Err(error) => error,
        }
    })
}

const SAME_MOMENT_GAP_SECS: i64 = 15 * 60;

pub fn same_moment(a: &Snapshot, b: &Snapshot) -> bool {
    let interval = |s: &Snapshot| (s.started_at, s.taken_at.unwrap_or(s.started_at));
    gap(interval(a), interval(b)) <= SAME_MOMENT_GAP_SECS
}

fn gap(a: (snob_core::Epoch, snob_core::Epoch), b: (snob_core::Epoch, snob_core::Epoch)) -> i64 {
    (b.0 - a.1).max(a.0 - b.1).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Epoch;
    use snob_core::outcome::Outcome;

    fn gap_between(a: &ListOutcome, b: &ListOutcome) -> i64 {
        gap((a.started_at, a.taken_at), (b.started_at, b.taken_at))
    }

    #[test]
    fn two_captures_are_one_moment_as_two_stored_lists_are() {
        for (a, b) in [((0, 1_200), (1_260, 3_600)), ((0, 3_600), (10_000, 10_000))] {
            let (sa, sb) = (stored(a.0, a.1), stored(b.0, b.1));
            let crossed = check_same_moment(
                &ListOutcome::cached(&sa, Provenance::CacheFlag),
                &ListOutcome::cached(&sb, Provenance::CacheFlag),
            )
            .is_ok();
            assert_eq!(same_moment(&sa, &sb), crossed, "{a:?} {b:?}");
            assert_eq!(same_moment(&sb, &sa), crossed);
        }
    }

    #[test]
    fn the_gap_two_lists_may_have_is_the_documented_one() {
        assert_eq!(SAME_MOMENT_GAP_SECS, 15 * 60);
    }

    fn stored(started_at: i64, taken_at: i64) -> snapshots::Snapshot {
        crate::actions::lists::stored_snapshot(Epoch::new(started_at), Epoch::new(taken_at), None)
    }

    fn outcome(provenance: Provenance, taken_at: i64) -> ListOutcome {
        walked(provenance, taken_at, taken_at)
    }

    fn walked(provenance: Provenance, started_at: i64, taken_at: i64) -> ListOutcome {
        ListOutcome::cached(&stored(started_at, taken_at), provenance)
    }

    #[test]
    fn a_verified_pair_may_be_any_distance_apart() {
        let a = outcome(Provenance::CounterVerified, 0);
        let b = outcome(Provenance::CounterVerified, 999_999);
        assert!(check_same_moment(&a, &b).is_ok());
    }

    #[test]
    fn an_unverified_pair_far_apart_is_refused() {
        let june = 0;
        let august = 5_000_000;
        for provenance in [
            Provenance::CacheFlag,
            Provenance::PollFailed,
            Provenance::Cooldown,
        ] {
            let error = check_same_moment(&outcome(provenance, june), &outcome(provenance, august))
                .expect_err(&format!("{provenance:?} carries no evidence"));
            assert!(error.to_string().contains("different moments"), "{error}");
        }
    }

    #[test]
    fn an_unverified_pair_within_the_window_still_describes_one_moment() {
        let a = outcome(Provenance::CacheFlag, 1_000);
        let b = outcome(Provenance::CacheFlag, 1_800);
        assert!(check_same_moment(&a, &b).is_ok());
    }

    #[test]
    fn two_walks_run_back_to_back_are_one_moment_however_long_they_took() {
        let followers = walked(Provenance::CacheFlag, 0, 1_200);
        let following = walked(Provenance::CacheFlag, 1_260, 3_600);

        assert!(
            (following.taken_at - followers.taken_at).abs() > SAME_MOMENT_GAP_SECS,
            "the finishing times are far apart; that is the point"
        );
        assert!(check_same_moment(&followers, &following).is_ok());
    }

    #[test]
    fn overlapping_walks_have_no_gap_at_all() {
        let a = walked(Provenance::CacheFlag, 0, 2_000);
        let b = walked(Provenance::CacheFlag, 1_000, 3_000);
        assert_eq!(gap_between(&a, &b), 0);
        assert!(check_same_moment(&a, &b).is_ok());
    }

    #[test]
    fn a_long_walk_is_not_a_license_for_a_stale_partner() {
        let hour_long = walked(Provenance::CacheFlag, 0, 3_600);
        let much_later = outcome(Provenance::CacheFlag, 10_000);
        assert!(check_same_moment(&hour_long, &much_later).is_err());
    }

    #[test]
    fn a_resumed_walk_is_one_interval_from_its_first_page() {
        let resumed = walked(Provenance::CacheFlag, 0, 2_000);

        let just_after = walked(Provenance::CacheFlag, 2_010, 2_100);
        assert!(check_same_moment(&resumed, &just_after).is_ok());

        let much_later = outcome(Provenance::CacheFlag, 20_000);
        assert!(check_same_moment(&resumed, &much_later).is_err());
    }

    #[test]
    fn one_unverified_side_is_enough_to_refuse() {
        let walked = ListOutcome {
            provenance: Provenance::Walked,
            ..outcome(Provenance::CacheFlag, 0)
        };
        let stale = outcome(Provenance::CacheFlag, 5_000_000);
        assert!(check_same_moment(&walked, &stale).is_err());
    }

    #[test]
    fn the_code_matches_why_nobody_checked() {
        let throttled = check_same_moment(
            &outcome(Provenance::Cooldown, 0),
            &outcome(Provenance::Cooldown, 5_000_000),
        )
        .unwrap_err();
        assert_eq!(
            crate::foundations::exit::from_chain(&throttled),
            Some(Outcome::RateLimited)
        );

        let asked_for = check_same_moment(
            &outcome(Provenance::CacheFlag, 0),
            &outcome(Provenance::CacheFlag, 5_000_000),
        )
        .unwrap_err();
        assert_eq!(
            crate::foundations::exit::from_chain(&asked_for),
            Some(Outcome::Error)
        );
    }

    #[test]
    fn a_refusal_over_lists_a_cooldown_served_says_when_it_lifts() {
        let until = snob_core::EpochMs::new(7_000_000_000);
        let throttled = check_same_moment_dated(
            &outcome(Provenance::Cooldown, 0),
            &outcome(Provenance::CounterVerified, 5_000_000),
            || Some(until),
        )
        .unwrap_err();
        let refused = throttled
            .downcast_ref::<crate::foundations::exit::ExitError>()
            .unwrap();
        assert_eq!(refused.cooldown_until(), Some(until));
        assert_eq!(
            crate::foundations::exit::from_chain(&throttled),
            Some(Outcome::RateLimited)
        );

        let asked_for = check_same_moment_dated(
            &outcome(Provenance::CacheFlag, 0),
            &outcome(Provenance::CacheFlag, 5_000_000),
            || panic!("no cooldown is behind it"),
        )
        .unwrap_err();
        let refused = asked_for
            .downcast_ref::<crate::foundations::exit::ExitError>()
            .unwrap();
        assert_eq!(refused.cooldown_until(), None);
    }
}
