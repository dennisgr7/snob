//! What the tool can still answer while the account is in cooldown, and the
//! rule that stops two stored lists from being crossed when they should not be.

use crate::store::db::Store;
use crate::store::db::snapshots::{self, Snapshot};
use anyhow::Result;
use snob_core::Pk;
use snob_core::model::{ListKind, User};

use crate::actions::lists::{ListOutcome, ListQuery, Provenance, target};
use crate::foundations::sentences::{self, Blocked};
use crate::session::app::{Acting, Held};

/// Serves what is stored, or explains why nothing can be.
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

/// The stored capture a cooldown serves the list of `kind` that `args` asks
/// for from, as `viewer`, or the refusal when there is none to serve.
/// **Reads only**: [`serve`]'s decision, and what `snob __job start --check`
/// and `snob mcp` ask ([`refused_if_held`]) before the person is asked for a
/// yes to a walk, so nobody says yes to one a cooldown then refuses.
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

/// Checks whether a job for `kinds` and `args` would be refused right now under
/// an active cooldown, reading only without opening a session or writing.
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

/// Two lists may only be crossed if they describe roughly the same moment.
///
/// What is measured is the time **between** the two walks, not between the two
/// moments they finished at.
pub fn check_same_moment(a: &ListOutcome, b: &ListOutcome) -> Result<()> {
    // Both sides have to carry evidence, not just neither side being a
    // cooldown: `--offline` and a failed poll are not cooldowns either, and
    // nothing checked their lists.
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

/// [`check_same_moment`] for a run, with a refusal over a list a cooldown
/// served dated by when that cooldown lifts (`held`, asked only then), as every
/// refusal a cooldown is behind is (`ExitError::with_cooldown_until`).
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

/// How much dead time there may be between two walks and still be one moment:
/// fifteen minutes of an account's life, the drift this tool treats as a single
/// instant.
const SAME_MOMENT_GAP_SECS: i64 = 15 * 60;

/// Whether two whole captures are one moment by the rule [`check_same_moment`]
/// holds stored lists to: at most [`SAME_MOMENT_GAP_SECS`] between their walks.
/// What a stored scan is paired by (`cross::kept`).
pub fn same_moment(a: &Snapshot, b: &Snapshot) -> bool {
    let interval = |s: &Snapshot| (s.started_at, s.taken_at.unwrap_or(s.started_at));
    gap(interval(a), interval(b)) <= SAME_MOMENT_GAP_SECS
}

/// The seconds during which neither walk was looking.
///
/// So this is the distance **between** the intervals: zero when they overlap or
/// touch, however long either of them took.
fn gap(a: (snob_core::Epoch, snob_core::Epoch), b: (snob_core::Epoch, snob_core::Epoch)) -> i64 {
    (b.0 - a.1).max(a.0 - b.1).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundations::exit::ExitCode;
    use snob_core::Epoch;

    fn gap_between(a: &ListOutcome, b: &ListOutcome) -> i64 {
        gap((a.started_at, a.taken_at), (b.started_at, b.taken_at))
    }

    /// The rule a stored scan is paired by is the one two stored lists are
    /// crossed by.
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

    /// The drift two stored lists may have between them, written out.
    ///
    /// Every other test refers to it by name, so it could be set to a day and
    /// the suite would still pass — while two walks half a day apart were
    /// crossed as though they described one moment, which is what invents an
    /// arrival that never happened.
    ///
    /// Deliberately not tied to `snapshots::RESUME_WINDOW_SECS`: the
    /// constant's own doc says they are two questions and two numbers.
    #[test]
    fn the_gap_two_lists_may_have_is_the_documented_one() {
        assert_eq!(SAME_MOMENT_GAP_SECS, 15 * 60);
    }

    /// A stored row, which is what the outcomes under test are built from.
    ///
    /// The two moments arrive as plain seconds and become [`Epoch`] here, at
    /// the edge, so every assertion below reads as the number of seconds
    /// between two walks rather than as a constructor repeated forty times.
    fn stored(started_at: i64, taken_at: i64) -> snapshots::Snapshot {
        crate::actions::lists::stored_snapshot(Epoch::new(started_at), Epoch::new(taken_at), None)
    }

    /// A capture with no duration, which real ones never are.
    fn outcome(provenance: Provenance, taken_at: i64) -> ListOutcome {
        walked(provenance, taken_at, taken_at)
    }

    fn walked(provenance: Provenance, started_at: i64, taken_at: i64) -> ListOutcome {
        ListOutcome::cached(&stored(started_at, taken_at), provenance)
    }

    /// A counter checked in this run is what makes age harmless, so any skew
    /// passes — that is the whole point of the cache.
    #[test]
    fn a_verified_pair_may_be_any_distance_apart() {
        let a = outcome(Provenance::CounterVerified, 0);
        let b = outcome(Provenance::CounterVerified, 999_999);
        assert!(check_same_moment(&a, &b).is_ok());
    }

    /// What `Provenance` exists for: `snob unfollowers --offline` must not
    /// cross a followers list from June against a following list from August
    /// and call the difference unfollowers.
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

    /// Close enough together and it is still one moment, whatever the reason
    /// nobody checked.
    #[test]
    fn an_unverified_pair_within_the_window_still_describes_one_moment() {
        let a = outcome(Provenance::CacheFlag, 1_000);
        let b = outcome(Provenance::CacheFlag, 1_800);
        assert!(check_same_moment(&a, &b).is_ok());
    }

    /// The shape of every correct crossing on an account of any size.
    ///
    /// `taken_at` is when a walk **finished**. Walking six thousand accounts
    /// takes hours of sittings and rests at the documented pace, and days
    /// under the daily ceiling on accounts, so the two lists of one perfectly
    /// good `snob unfollowers` run finish far more than fifteen minutes apart,
    /// and reading that pair back with `--offline`, where neither side carries
    /// evidence, must still be one moment.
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

    /// Two walks that were running at the same time left no unobserved stretch
    /// at all.
    #[test]
    fn overlapping_walks_have_no_gap_at_all() {
        let a = walked(Provenance::CacheFlag, 0, 2_000);
        let b = walked(Provenance::CacheFlag, 1_000, 3_000);
        assert_eq!(gap_between(&a, &b), 0);
        assert!(check_same_moment(&a, &b).is_ok());
    }

    /// Measuring the gap rather than the distance must not become permission.
    /// A long walk widens its own interval; it does not excuse a partner from
    /// hours later.
    #[test]
    fn a_long_walk_is_not_a_license_for_a_stale_partner() {
        let hour_long = walked(Provenance::CacheFlag, 0, 3_600);
        let much_later = outcome(Provenance::CacheFlag, 10_000);
        assert!(check_same_moment(&hour_long, &much_later).is_err());
    }

    /// A resumed walk keeps the moment its first page was asked for, so its
    /// interval is wider by however long it was paused. That is not a second
    /// concession: `RESUME_WINDOW_SECS` has already decided a pause of that
    /// length leaves one capture, and this treats exactly that span as one
    /// moment. It still expires.
    #[test]
    fn a_resumed_walk_is_one_interval_from_its_first_page() {
        let resumed = walked(Provenance::CacheFlag, 0, 2_000);

        let just_after = walked(Provenance::CacheFlag, 2_010, 2_100);
        assert!(check_same_moment(&resumed, &just_after).is_ok());

        let much_later = outcome(Provenance::CacheFlag, 20_000);
        assert!(check_same_moment(&resumed, &much_later).is_err());
    }

    /// One side without evidence is enough to lose it, even against a walk.
    #[test]
    fn one_unverified_side_is_enough_to_refuse() {
        let walked = ListOutcome {
            provenance: Provenance::Walked,
            ..outcome(Provenance::CacheFlag, 0)
        };
        let stale = outcome(Provenance::CacheFlag, 5_000_000);
        assert!(check_same_moment(&walked, &stale).is_err());
    }

    /// The code has to match the cause, because `exit.rs` says these exist so a
    /// service can tell "wait a while" from everything else without reading the
    /// sentence. What the sentence says is `report`'s test: this module hands
    /// over the provenances and stops there.
    #[test]
    fn the_code_matches_why_nobody_checked() {
        let throttled = check_same_moment(
            &outcome(Provenance::Cooldown, 0),
            &outcome(Provenance::Cooldown, 5_000_000),
        )
        .unwrap_err();
        assert_eq!(
            crate::foundations::exit::from_chain(&throttled),
            Some(ExitCode::RateLimited)
        );

        let asked_for = check_same_moment(
            &outcome(Provenance::CacheFlag, 0),
            &outcome(Provenance::CacheFlag, 5_000_000),
        )
        .unwrap_err();
        assert_eq!(
            crate::foundations::exit::from_chain(&asked_for),
            Some(ExitCode::Error)
        );
    }

    /// Lists a cooldown served, too far apart to cross, are refused with
    /// when it lifts, so the refusal reads as the cooldown's and not as a
    /// push-back the run met; a refusal no cooldown is behind is not dated,
    /// and the cooldown is not even asked about.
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
            Some(ExitCode::RateLimited)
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
