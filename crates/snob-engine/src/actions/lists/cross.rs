//! A crossing of one account's two lists (`snob_core::sets::Crossing`):
//! both walked as one account, **the list crossed against first, and only a
//! whole one crossed**, then the two crossed by pk. What `unfollowers`,
//! `fans` and `friends` print and the app's lists of them show; and a scan,
//! both lists whole and their five counts, as `scan` prints and the app's
//! home shows. A crossing's rows are its base list's, so they stand as the
//! base list says.
//!
//! **A stored scan is a pair, not two lists** ([`kept`]): the newest pair of
//! whole captures of one moment, so a list read alone after a scan leaves
//! the scan as it was, dated. **Two lists a run crossed are recorded as a
//! pair** ([`record`]), so a scan that found both unchanged since they were
//! read apart is stored as the scan it showed. Its sets and their counts under each narrowing
//! ([`Scanned::set`], [`Scanned::tallies`]) are crossed here, never by a
//! front.

use crate::store::db::Store;
use crate::store::db::own_writes::Applied;
use crate::store::db::snapshots::{self, Snapshot};
use crate::store::paths::AccountPaths;
use anyhow::Result;
use snob_core::filters::{Filter, Narrow};
use snob_core::model::{ListKind, User};
use snob_core::sets::{Crossing, ScanSet};
use snob_core::{Epoch, Pk};

use super::{ListOutcome, ListQuery, Provenance};
use crate::runtime::app::App;

/// Both lists of a crossing and what it came to.
#[derive(Debug)]
pub struct Crossed {
    pub result: Vec<User>,
    pub base_len: usize,
    pub against_len: usize,
    pub base_outcome: ListOutcome,
    pub against_outcome: ListOutcome,
}

/// The list crossed against was not read whole: every account missing from
/// it would show up in the result without deserving to, so there is none.
#[derive(Debug)]
pub struct Incomplete {
    /// The crossing it was read for; `None` for a scan, which crosses both.
    pub crossing: Option<Crossing>,
    pub kind: ListKind,
    pub outcome: ListOutcome,
}

impl std::fmt::Display for Incomplete {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let what = self.crossing.map_or("crossings", Crossing::as_str);
        write!(
            f,
            "the {} list could not be read in full, so its {what} would be wrong",
            self.kind
        )
    }
}

impl std::error::Error for Incomplete {}

/// Walks both lists of `crossing` as `app`, through `walk` (the engine's
/// `list`, or a front's wrapping of it that shows the walk), and crosses
/// them. An incomplete list crossed against is [`Incomplete`]; two lists not
/// read at the same moment are refused as `cooldown::check_same_moment_dated`
/// refuses them.
pub async fn cross(
    app: &mut App,
    query: &ListQuery,
    crossing: Crossing,
    mut walk: impl AsyncFnMut(&mut App, &ListQuery, ListKind) -> Result<(Vec<User>, ListOutcome)>,
) -> Result<Crossed> {
    let (against, against_outcome) = walk(app, query, crossing.against()).await?;
    if !against_outcome.is_complete() {
        return Err(Incomplete {
            crossing: Some(crossing),
            kind: crossing.against(),
            outcome: against_outcome,
        }
        .into());
    }
    let (base, base_outcome) = walk(app, query, crossing.base()).await?;
    one_moment(app, &against_outcome, &base_outcome)?;
    if base_outcome.is_complete() {
        let (followers, following) = match crossing.base() {
            ListKind::Followers => (&base_outcome, &against_outcome),
            ListKind::Following => (&against_outcome, &base_outcome),
        };
        record(app, followers, following, moment(followers, following))?;
    }
    Ok(Crossed {
        result: crossing.of(&base, &against),
        base_len: base.len(),
        against_len: against.len(),
        base_outcome,
        against_outcome,
    })
}

/// Both lists of one account, read whole, as `scan` reads them.
#[derive(Debug)]
pub struct Scanned {
    pub followers: Vec<User>,
    pub following: Vec<User>,
    pub followers_outcome: ListOutcome,
    pub following_outcome: ListOutcome,
    /// The viewer's own writes applied to its stored following, which a
    /// front says ([`kept`]); empty for lists walked or served by `list`,
    /// which says them itself.
    pub own_writes: Vec<Applied>,
    /// The moment both lists describe ([`moment`]; a stored scan's
    /// `snapshots::Pair::at`).
    pub at: Epoch,
}

/// A scan's counts under one filter: the five, and who of the viewer's
/// following follow the account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tally {
    pub counts: Counts,
    pub followed_by: Option<usize>,
}

/// The five counts of a scan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub followers: usize,
    pub following: usize,
    pub friends: usize,
    pub fans: usize,
    pub unfollowers: usize,
}

impl Scanned {
    /// The five counts of the accounts `allows` keeps ([`counts`]).
    pub fn counts(&self, allows: impl Fn(&User) -> bool) -> Counts {
        counts(&self.followers, &self.following, allows)
    }

    /// The accounts of `set` that `filter` keeps ([`set`]).
    pub fn set(&self, set: ScanSet, followed_by: Option<&[User]>, filter: &Filter) -> Vec<User> {
        self::set(&self.followers, &self.following, set, followed_by, filter)
    }

    /// The [`Tally`] with no filter, then under each [`Narrow`], in
    /// `Narrow::ALL`'s order: what `scan --hide/--only` counts.
    pub fn tallies(&self, followed_by: Option<&[User]>) -> Vec<(Option<Narrow>, Tally)> {
        let friends = Crossing::Friends.of(&self.followers, &self.following);
        let fans = Crossing::Fans.of(&self.followers, &self.following);
        let unfollowers = Crossing::Unfollowers.of(&self.following, &self.followers);

        let mut tallies: Vec<(Option<Narrow>, Tally)> = std::iter::once(None)
            .chain(Narrow::ALL.map(Some))
            .map(|narrow| {
                (
                    narrow,
                    Tally {
                        counts: Counts::default(),
                        followed_by: followed_by.map(|_| 0),
                    },
                )
            })
            .collect();
        let filters: Vec<Filter> = tallies
            .iter()
            .map(|(narrow, _)| narrow.map(Narrow::filter).unwrap_or_default())
            .collect();

        for user in &friends {
            for (filter, (_, tally)) in filters.iter().zip(&mut tallies) {
                if filter.allows(user) {
                    tally.counts.friends += 1;
                    tally.counts.followers += 1;
                    tally.counts.following += 1;
                }
            }
        }
        for user in &fans {
            for (filter, (_, tally)) in filters.iter().zip(&mut tallies) {
                if filter.allows(user) {
                    tally.counts.fans += 1;
                    tally.counts.followers += 1;
                }
            }
        }
        for user in &unfollowers {
            for (filter, (_, tally)) in filters.iter().zip(&mut tallies) {
                if filter.allows(user) {
                    tally.counts.unfollowers += 1;
                    tally.counts.following += 1;
                }
            }
        }
        if let Some(people) = followed_by {
            for user in people {
                for (filter, (_, tally)) in filters.iter().zip(&mut tallies) {
                    if filter.allows(user)
                        && let Some(count) = tally.followed_by.as_mut()
                    {
                        *count += 1;
                    }
                }
            }
        }
        tallies
    }
}

/// The accounts of `set` out of an account's two lists that `filter` keeps:
/// a list as it is, a crossing by pk in its base list's order, or of
/// `followed_by` (the viewer's following among the account's followers, in
/// the order of the viewer's following), none when that is not known. **Crossed
/// first and filtered after**, as each set's own command prints it.
pub fn set(
    followers: &[User],
    following: &[User],
    set: ScanSet,
    followed_by: Option<&[User]>,
    filter: &Filter,
) -> Vec<User> {
    let crossed = match (set, set.crossing()) {
        (ScanSet::Followers, _) => followers.to_vec(),
        (ScanSet::Following, _) => following.to_vec(),
        (ScanSet::FollowedBy, _) => followed_by.map(<[User]>::to_vec).unwrap_or_default(),
        (_, Some(crossing)) => match crossing.base() {
            ListKind::Followers => crossing.of(followers, following),
            ListKind::Following => crossing.of(following, followers),
        },
        (_, None) => Vec::new(),
    };
    filter.apply(crossed)
}

/// A stored scan of an account, as [`kept`] finds it.
#[derive(Debug)]
pub enum Kept {
    /// The newest pair of whole captures of one moment, served as a stored
    /// list is.
    Pair(Scanned),
    /// Both lists are stored whole, but no two of one moment.
    Apart {
        followers: Snapshot,
        following: Snapshot,
    },
    /// This list was never stored whole.
    Missing(ListKind),
}

/// The stored scan of `target` in `account`'s database, as `viewer`: **the
/// newest pair of whole captures of one moment** (`cooldown::same_moment`),
/// not the newest whole capture of each list, so a list read alone after a
/// scan leaves the scan as it was. Its members are served as a stored list
/// is (`own_writes::apply` on the viewer's own following, `own_writes::stand`
/// on every list). **Sends nothing and writes nothing** (`Store::read_existing`).
pub fn kept(account: &AccountPaths, viewer: Pk, target: Pk) -> Result<Kept> {
    match Store::read_existing(account)? {
        Some(store) => kept_in(&store, viewer, target),
        None => Ok(Kept::Missing(ListKind::Followers)),
    }
}

/// [`kept`] in a database already open, as a run that opened one reads it.
pub(crate) fn kept_in(store: &Store, viewer: Pk, target: Pk) -> Result<Kept> {
    let conn = store.conn();
    if let Some(pair) = snapshots::pairs(conn, target, super::cooldown::same_moment)?
        .into_iter()
        .next()
    {
        let (followers, followers_outcome, mut own_writes) =
            super::stored_members(store, viewer, &pair.followers, Provenance::CacheFlag)?;
        let (following, following_outcome, more) =
            super::stored_members(store, viewer, &pair.following, Provenance::CacheFlag)?;
        own_writes.extend(more);
        return Ok(Kept::Pair(Scanned {
            followers,
            following,
            followers_outcome,
            following_outcome,
            own_writes,
            at: pair.at,
        }));
    }
    let newest = |kind| snapshots::latest_complete(conn, target, kind);
    Ok(
        match (newest(ListKind::Followers)?, newest(ListKind::Following)?) {
            (Some(followers), Some(following)) => Kept::Apart {
                followers,
                following,
            },
            (None, _) => Kept::Missing(ListKind::Followers),
            (_, None) => Kept::Missing(ListKind::Following),
        },
    )
}

/// Stored scan of `target` using an already open [`App`] without opening a
/// second store handle.
pub fn kept_for_app(app: &App, viewer: Pk, target: Pk) -> Result<Kept> {
    kept_in(app.db(), viewer, target)
}

/// Snapshot ids `(followers_id, following_id)` of the newest stored pair of
/// `owner`'s lists from one moment (`cooldown::same_moment`).
pub fn newest_pair(account: &AccountPaths, owner: Pk) -> Result<Option<(i64, i64)>> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(None);
    };
    let pairs = snapshots::pairs(store.conn(), owner, super::cooldown::same_moment)?;
    Ok(pairs
        .first()
        .map(|pair| (pair.followers.id, pair.following.id)))
}

/// Snapshot view returned by [`scan_kept_and_latest`] without exposing any
/// database connection.
#[derive(Debug)]
pub struct KeptScanAndLatest {
    pub kept: Kept,
    pub followed_by: Option<super::people::FollowedBy>,
    pub other_latest: Option<Snapshot>,
    pub unfinished: Option<crate::actions::history::Listed>,
}

/// Reads the kept scan state of `owner` in `account`, plus mutual-follower
/// overlap (for pairs), the available single-side capture (when one side is
/// missing), and the newest short capture taken afterward. Sends nothing and
/// writes nothing.
pub fn scan_kept_and_latest(
    account: &AccountPaths,
    viewer: Pk,
    owner: Pk,
) -> Result<Option<KeptScanAndLatest>> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(None);
    };
    let kept = kept_in(&store, viewer, owner)?;
    let now = snob_core::clock::now();
    let (followed_by, other_latest, unfinished) = match &kept {
        Kept::Pair(scanned) => {
            let mutuals = super::people::followed_by_in_store(
                &store,
                viewer,
                &scanned.followers,
                owner == viewer,
                super::DEFAULT_MAX_AGE,
                now,
            )?;
            let short = crate::actions::history::unfinished_after(&store, owner, scanned.at)?;
            (Some(mutuals), None, short)
        }
        Kept::Apart {
            followers,
            following,
        } => {
            let a = followers.taken_at.unwrap_or(followers.started_at);
            let taken_at = following.taken_at.map_or(a, |b| a.max(b));
            let short = crate::actions::history::unfinished_after(&store, owner, taken_at)?;
            (None, None, short)
        }
        Kept::Missing(missing_kind) => {
            let other = match missing_kind {
                ListKind::Followers => ListKind::Following,
                ListKind::Following => ListKind::Followers,
            };
            let read = snapshots::latest_complete(store.conn(), owner, other)?;
            let short = match &read {
                Some(snap) => {
                    let taken_at = snap.taken_at.unwrap_or(snap.started_at);
                    crate::actions::history::unfinished_after(&store, owner, taken_at)?
                }
                None => None,
            };
            (None, read, short)
        }
    };
    Ok(Some(KeptScanAndLatest {
        kept,
        followed_by,
        other_latest,
        unfinished,
    }))
}

/// Loads the newest stored crossed pair of `owner` together with who of
/// `viewer`'s following follow `owner`.
pub fn crossed_scan(
    account: &AccountPaths,
    viewer: Pk,
    owner: Pk,
) -> Result<Option<(Scanned, super::people::FollowedBy)>> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(None);
    };
    let Kept::Pair(scanned) = kept_in(&store, viewer, owner)? else {
        return Ok(None);
    };
    let mutuals = super::people::followed_by_in_store(
        &store,
        viewer,
        &scanned.followers,
        owner == viewer,
        super::DEFAULT_MAX_AGE,
        snob_core::clock::now(),
    )?;
    Ok(Some((scanned, mutuals)))
}

/// The five counts of the accounts `allows` keeps, crossed by pk first and
/// filtered after, so each is what its own command answers with the same
/// filter.
pub fn counts(followers: &[User], following: &[User], allows: impl Fn(&User) -> bool) -> Counts {
    let count = |crossing: Crossing| {
        let (base, against) = match crossing.base() {
            ListKind::Followers => (followers, following),
            ListKind::Following => (following, followers),
        };
        crossing
            .of(base, against)
            .iter()
            .filter(|u| allows(u))
            .count()
    };
    let (friends, fans, unfollowers) = (
        count(Crossing::Friends),
        count(Crossing::Fans),
        count(Crossing::Unfollowers),
    );
    Counts {
        followers: fans + friends,
        following: unfollowers + friends,
        friends,
        fans,
        unfollowers,
    }
}

/// Walks both lists of one account as `app`, followers first so an
/// incomplete list is found out before the second walk is spent; **either
/// read short is [`Incomplete`]**, since every crossing reads both.
pub async fn scan(
    app: &mut App,
    query: &ListQuery,
    mut walk: impl AsyncFnMut(&mut App, &ListQuery, ListKind) -> Result<(Vec<User>, ListOutcome)>,
) -> Result<Scanned> {
    let whole = |kind: ListKind, outcome: ListOutcome| -> Result<ListOutcome> {
        if outcome.is_complete() {
            Ok(outcome)
        } else {
            Err(Incomplete {
                crossing: None,
                kind,
                outcome,
            }
            .into())
        }
    };
    let (followers, outcome) = walk(app, query, ListKind::Followers).await?;
    let followers_outcome = whole(ListKind::Followers, outcome)?;
    let (following, outcome) = walk(app, query, ListKind::Following).await?;
    let following_outcome = whole(ListKind::Following, outcome)?;
    one_moment(app, &followers_outcome, &following_outcome)?;
    let at = moment(&followers_outcome, &following_outcome);
    record(app, &followers_outcome, &following_outcome, at)?;
    Ok(Scanned {
        at,
        followers,
        following,
        followers_outcome,
        following_outcome,
        own_writes: Vec::new(),
    })
}

/// Refuses two lists not of one moment as
/// `cooldown::check_same_moment_dated` refuses them, **but a pair a scan or
/// a crossing recorded** ([`record`]): served from storage, it is crossed
/// as the stored scan it is, whatever its captures' own times.
fn one_moment(app: &App, a: &ListOutcome, b: &ListOutcome) -> Result<()> {
    let checked = super::cooldown::check_same_moment_dated(a, b, || {
        app.held().ok().flatten().map(|held| held.until_ms)
    });
    if checked.is_err() && a.account_pk == b.account_pk {
        let conn = app.db().conn();
        // Which of the two is the followers is the pair's order to ask.
        if snapshots::is_recorded_pair(conn, a.snapshot_id, b.snapshot_id)?
            || snapshots::is_recorded_pair(conn, b.snapshot_id, a.snapshot_id)?
        {
            return Ok(());
        }
    }
    checked
}

/// The moment two whole lists crossed as one describe: now when this run
/// walked each or found its counter unchanged
/// (`Provenance::describes_now`), else the later of the two captures.
fn moment(followers: &ListOutcome, following: &ListOutcome) -> Epoch {
    if followers.provenance.describes_now() && following.provenance.describes_now() {
        snob_core::clock::now()
    } else {
        followers.taken_at.max(following.taken_at)
    }
}

/// Records two whole lists of one account this run crossed as one moment
/// (`snapshots::record_pair`), **when both describe now**: walked, or
/// served because their counters had not moved. Such a pair is a scan
/// whatever its captures' own times, which can be far apart; any other is
/// a pair by those times or none.
fn record(app: &App, followers: &ListOutcome, following: &ListOutcome, at: Epoch) -> Result<()> {
    let both_now = followers.provenance.describes_now() && following.provenance.describes_now();
    if !both_now
        || !followers.is_complete()
        || !following.is_complete()
        || followers.account_pk != following.account_pk
    {
        return Ok(());
    }
    snapshots::record_pair(
        app.db().conn(),
        followers.snapshot_id,
        following.snapshot_id,
        at,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::db::own_writes::{self, Verb};
    use crate::store::db::{accounts, users};
    use snob_core::filters::Attribute;
    use snob_core::model::StopReason;

    fn user(pk: u64) -> User {
        User::named(Pk::new(pk), format!("u{pk}"))
    }

    fn verified(pk: u64) -> User {
        User {
            is_verified: Some(true),
            ..user(pk)
        }
    }

    fn pks(people: &[User]) -> Vec<u64> {
        people.iter().map(|u| u.pk.get()).collect()
    }

    fn scanned(followers: Vec<User>, following: Vec<User>) -> Scanned {
        let outcome = || ListOutcome::for_test(Provenance::CacheFlag, StopReason::Completed);
        Scanned {
            followers,
            following,
            followers_outcome: outcome(),
            following_outcome: outcome(),
            own_writes: Vec::new(),
            at: Epoch::new(0),
        }
    }

    #[test]
    fn a_scan_s_sets_are_its_crossings_in_the_base_list_s_order() {
        let scan = scanned(
            vec![user(3), user(1), user(2), user(5)],
            vec![user(4), user(2), user(1), user(6)],
        );
        let all = Filter::default();
        let of = |set| pks(&scan.set(set, None, &all));
        assert_eq!(of(ScanSet::Followers), [3, 1, 2, 5]);
        assert_eq!(of(ScanSet::Following), [4, 2, 1, 6]);
        assert_eq!(of(ScanSet::Friends), [1, 2], "in the followers' order");
        assert_eq!(of(ScanSet::Fans), [3, 5]);
        assert_eq!(of(ScanSet::Unfollowers), [4, 6], "in the following's order");
        assert!(of(ScanSet::FollowedBy).is_empty(), "not known");
        let known = [user(2)];
        assert_eq!(pks(&scan.set(ScanSet::FollowedBy, Some(&known), &all)), [2]);
    }

    #[test]
    fn a_set_under_a_filter_has_as_many_as_its_count_under_that_filter() {
        let scan = scanned(
            vec![verified(1), user(2), verified(3), user(5)],
            vec![verified(1), user(2), verified(4), user(6)],
        );
        let known = [verified(1), user(2)];
        for (narrow, tally) in scan.tallies(Some(&known)) {
            let filter = narrow.map(Narrow::filter).unwrap_or_default();
            let size = |set| scan.set(set, Some(&known), &filter).len();
            let c = tally.counts;
            assert_eq!(size(ScanSet::Followers), c.followers, "{narrow:?}");
            assert_eq!(size(ScanSet::Following), c.following, "{narrow:?}");
            assert_eq!(size(ScanSet::Friends), c.friends, "{narrow:?}");
            assert_eq!(size(ScanSet::Fans), c.fans, "{narrow:?}");
            assert_eq!(size(ScanSet::Unfollowers), c.unfollowers, "{narrow:?}");
            assert_eq!(Some(size(ScanSet::FollowedBy)), tally.followed_by);
        }
        let tallies = scan.tallies(None);
        let order: Vec<Option<Narrow>> = tallies.iter().map(|(narrow, _)| *narrow).collect();
        assert_eq!(order[0], None);
        assert_eq!(order[1..], Narrow::ALL.map(Some));
        assert!(tallies.iter().all(|(_, tally)| tally.followed_by.is_none()));
    }

    #[test]
    fn a_scan_s_tallies_cross_each_set_from_its_own_base_list() {
        // More fans than accounts not following back, so a crossing taken
        // from the wrong list shows.
        let scan = scanned(
            vec![verified(1), user(2), user(3), user(5), user(7)],
            vec![verified(1), user(2), verified(4)],
        );
        let expected = scan.counts(|_| true);
        assert_eq!(
            (
                expected.followers,
                expected.following,
                expected.friends,
                expected.fans,
                expected.unfollowers
            ),
            (5, 3, 2, 3, 1)
        );
        for (narrow, tally) in scan.tallies(None) {
            let filter = narrow.map(Narrow::filter).unwrap_or_default();
            assert_eq!(
                tally.counts,
                scan.counts(|u| filter.allows(u)),
                "{narrow:?}"
            );
        }
    }

    #[test]
    fn followed_by_is_cut_by_the_same_filter_as_the_counts() {
        let scan = scanned(vec![verified(1), user(2)], vec![]);
        let known = [verified(1), user(2)];
        let hide_verified = Filter {
            hide: vec![Attribute::Verified],
            ..Default::default()
        };
        assert_eq!(
            pks(&scan.set(ScanSet::FollowedBy, Some(&known), &hide_verified)),
            [2]
        );
        let tallies = scan.tallies(Some(&known));
        let under = |narrow| {
            tallies
                .iter()
                .find(|(n, _)| *n == Some(narrow))
                .unwrap()
                .1
                .followed_by
        };
        assert_eq!(under(Narrow::Verified), Some(1));
        assert_eq!(under(Narrow::NotVerified), Some(1));
        assert_eq!(tallies[0].1.followed_by, Some(2));
    }

    const ME: Pk = Pk::new(7);

    /// An account's database on disk, its viewer `ME`.
    fn account() -> (tempfile::TempDir, AccountPaths) {
        let tmp = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(tmp.path()).account(ME);
        let store = Store::open(&account).unwrap();
        users::upsert(store.conn(), &User::named(ME, "me")).unwrap();
        accounts::upsert(store.conn(), ME, true).unwrap();
        (tmp, account)
    }

    /// A whole capture of `ME`'s `kind` holding `pks`, walked from `ago`
    /// seconds before now for `took` seconds.
    fn whole(account: &AccountPaths, kind: ListKind, pks: &[u64], ago: i64, took: i64) -> i64 {
        let mut store = Store::open(account).unwrap();
        let id = snapshots::begin(store.conn(), ME, kind, None).unwrap().id;
        let members: Vec<User> = pks.iter().map(|&pk| user(pk)).collect();
        snapshots::save_page(&mut store, id, &members, None).unwrap();
        snapshots::close(store.conn(), id, StopReason::Completed).unwrap();
        let now = snob_core::clock::now().get();
        store
            .conn()
            .execute(
                "UPDATE snapshots SET started_at = ?2, taken_at = ?3 WHERE id = ?1",
                (id, now - ago, now - ago + took),
            )
            .unwrap();
        id
    }

    fn pair_of(account: &AccountPaths) -> Scanned {
        match kept(account, ME, ME).unwrap() {
            Kept::Pair(scan) => scan,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_kept_scan_is_the_newest_pair_of_one_moment_not_the_newest_of_each_list() {
        let (_tmp, account) = account();
        assert!(matches!(
            kept(&account, ME, ME).unwrap(),
            Kept::Missing(ListKind::Followers)
        ));
        whole(&account, ListKind::Followers, &[1, 2], 20_000, 100);
        assert!(matches!(
            kept(&account, ME, ME).unwrap(),
            Kept::Missing(ListKind::Following)
        ));
        // The following, read hours later: two lists, no scan.
        let late = whole(&account, ListKind::Following, &[2], 5_000, 100);
        assert!(matches!(
            kept(&account, ME, ME).unwrap(),
            Kept::Apart { following, .. } if following.id == late
        ));
        let followers = whole(&account, ListKind::Followers, &[1, 2, 3], 4_000, 100);
        let following = whole(&account, ListKind::Following, &[2, 3], 3_890, 100);
        let scan = pair_of(&account);
        assert_eq!(
            (
                scan.followers_outcome.snapshot_id,
                scan.following_outcome.snapshot_id
            ),
            (followers, following)
        );
        assert_eq!(scan.counts(|_| true).fans, 1);
        assert_eq!(scan.followers_outcome.provenance, Provenance::CacheFlag);
    }

    #[test]
    fn a_single_list_read_after_a_scan_leaves_the_scan_kept_as_it_was() {
        let (_tmp, account) = account();
        let followers = whole(&account, ListKind::Followers, &[1, 2], 10_000, 100);
        let following = whole(&account, ListKind::Following, &[2], 9_890, 100);
        // The followers alone, read again since, with somebody new.
        whole(&account, ListKind::Followers, &[1, 2, 9], 1_000, 100);
        let scan = pair_of(&account);
        assert_eq!(scan.followers_outcome.snapshot_id, followers);
        assert_eq!(scan.following_outcome.snapshot_id, following);
        assert_eq!(pks(&scan.followers), [1, 2], "the scan's own, dated");
        let now = snob_core::clock::now().get();
        let taken = scan.followers_outcome.taken_at.get();
        assert!((now - 9_900 - 5..=now - 9_900).contains(&taken), "{taken}");
    }

    #[test]
    fn the_kept_scan_s_rows_stand_as_the_account_s_own_writes_left_them() {
        let (_tmp, account) = account();
        whole(&account, ListKind::Followers, &[1, 2], 4_000, 100);
        whole(&account, ListKind::Following, &[2, 3], 3_900, 100);
        {
            let store = Store::open(&account).unwrap();
            users::upsert(store.conn(), &user(1)).unwrap();
            let after = snob_core::clock::now() + std::time::Duration::from_secs(5);
            own_writes::record(store.conn(), Pk::new(3), Verb::Unfollow, after).unwrap();
            own_writes::record(store.conn(), Pk::new(1), Verb::Follow, after).unwrap();
        }
        let scan = pair_of(&account);
        assert!(!pks(&scan.following).contains(&3), "unfollowed since");
        assert!(pks(&scan.following).contains(&1), "followed since");
        assert_eq!(scan.own_writes.len(), 2);
        let one = scan.followers.iter().find(|u| u.pk == Pk::new(1)).unwrap();
        assert_eq!(one.you_follow, Some(true), "{one:?}");
        assert_eq!(scan.counts(|_| true).friends, 2);
        // Read as another viewer, no own writes are applied to the list.
        match kept(&account, Pk::new(99), ME).unwrap() {
            Kept::Pair(scan) => {
                assert!(scan.own_writes.is_empty());
                assert!(pks(&scan.following).contains(&3));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reading_the_kept_scan_writes_nothing() {
        let (tmp, account) = account();
        whole(&account, ListKind::Followers, &[1], 4_000, 100);
        whole(&account, ListKind::Following, &[1], 3_900, 100);
        let dir = account.db_file().parent().unwrap().to_path_buf();
        let files = || {
            let mut names: Vec<(String, u64)> = std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .map(|entry| {
                    let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                    (entry.file_name().to_string_lossy().into_owned(), len)
                })
                .collect();
            names.sort();
            names
        };
        let before = files();
        pair_of(&account);
        assert!(matches!(
            kept(&account, ME, Pk::new(55)).unwrap(),
            Kept::Missing(_)
        ));
        assert_eq!(files(), before);
        let nowhere = crate::store::paths::AppPaths::rooted_at(tmp.path().join("none")).account(ME);
        assert!(matches!(kept(&nowhere, ME, ME).unwrap(), Kept::Missing(_)));
        assert!(!nowhere.db_file().exists());
    }
}
