//! The captures of an account's lists stored on this computer, who joined,
//! left or was renamed between two of them, and the scans they make: what
//! `snob snapshots`, `snob changes` and `snob scans` print, the app's Home
//! shows and an agent asks for. **What moved of a scan is between
//! two scans** ([`StoredScan::changes`]), never a scan and a list read alone.
//!
//! **Sends nothing and writes nothing**: the account's database is read with
//! `Store::read_existing`, which neither creates nor migrates it, so this
//! answers in a cooldown too, and no mark moves, so it is not the monitor.
//!
//! **Only whole captures are compared** (`snapshots::usable`): the accounts a
//! walk stopped short of would read as departures.

use std::collections::HashSet;

use crate::store::db::{Store, accounts, snapshots, watch as watch_store};
use crate::store::paths::AccountPaths;
use anyhow::{Result, bail};
use snob_core::model::{ListKind, User, printable};
use snob_core::watch::{ListDiff, Rename};
use snob_core::{Epoch, Pk};

use crate::actions::lists::cross::{self, Counts, Kept};
use crate::runtime::exit::{ExitCode, ExitError};

use crate::store::db::snapshots::Pair;
pub use crate::store::db::snapshots::{Listed, Snapshot};

/// An account's database, read without writing, and the account asked about
/// in it.
pub struct Stored {
    store: Store,
    /// The account the captures are of: the viewer's own, or the one named.
    pub pk: Pk,
    /// The name it was asked by, cleaned; `None` for the viewer's own.
    pub named: Option<String>,
}

/// `account`'s database and the account `target` names in it, by the name
/// the store has for it, or the viewer's own; `None` when nothing of it is
/// stored here.
pub fn open(account: &AccountPaths, target: Option<&str>) -> Result<Option<Stored>> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(None);
    };
    let Some(name) = target else {
        return Ok(Some(Stored {
            store,
            pk: account.pk(),
            named: None,
        }));
    };
    let name = crate::actions::lists::target::clean(name);
    Ok(
        accounts::find_pk_by_username(store.conn(), name)?.map(|pk| Stored {
            store,
            pk,
            named: Some(name.to_string()),
        }),
    )
}

/// `open`, refusing with `nothing_stored` when nothing is stored; the hint
/// names the command line's walk, which a front may say otherwise.
pub fn open_or_refuse(account: &AccountPaths, target: Option<&str>) -> Result<Stored> {
    open(account, target)?.ok_or_else(|| nothing_stored(target))
}

/// Nothing stored to answer from: no list of this account was ever walked
/// here, or of the account named.
pub fn nothing_stored(target: Option<&str>) -> anyhow::Error {
    let (whose, walk) = match target {
        Some(name) => {
            let name = printable(crate::actions::lists::target::clean(name));
            (format!("@{name}"), format!("snob followers {name}"))
        }
        None => ("your account".to_string(), "snob scan".to_string()),
    };
    ExitError::new(
        ExitCode::Error,
        format!("nothing of {whose} is stored on this computer"),
    )
    .with_reason("nothing_stored")
    .with_hint(format!("a walk stores it: \"{walk}\""))
    .into()
}

impl Stored {
    /// Every capture of the account's lists, of `kind` or of both, newest
    /// first, the partial ones too.
    pub fn captures(&self, kind: Option<ListKind>) -> Result<Vec<Listed>> {
        Ok(snapshots::listed(self.store.conn(), self.pk, kind)?)
    }

    /// The members of capture `id`.
    pub fn members(&self, id: i64) -> Result<Vec<snob_core::model::User>> {
        Ok(snapshots::members(self.store.conn(), id)?)
    }

    /// The whole capture `id` of this account's lists, or the refusal saying
    /// why it cannot be compared.
    pub fn usable(&self, id: i64) -> Result<Snapshot> {
        match snapshots::find_usable(self.store.conn(), id)? {
            Some(snapshot) if snapshot.account_pk == self.pk => Ok(snapshot),
            _ => Err(ExitError::new(
                ExitCode::Error,
                format!(
                    "capture {id} is not a whole capture of this account's lists, so it cannot \
                     be compared"
                ),
            )
            .with_reason("no_such_snapshot")
            .with_hint("\"snob snapshots\" lists the captures, and which are whole")
            .into()),
        }
    }

    /// The lists to compare: the one `list` names, the one `from` or `to` is
    /// a capture of, or both.
    pub fn kinds(&self, list: Option<ListKind>, pick: &Pick) -> Result<Vec<ListKind>> {
        let id = match *pick {
            Pick::Between { from, .. } => Some(from),
            Pick::UpTo(to) => Some(to),
            Pick::Newest | Pick::Since(_) => None,
        };
        let by_id = match id {
            Some(id) => Some((id, self.usable(id)?.kind)),
            None => None,
        };
        Ok(match (list, by_id) {
            (Some(named), Some((id, by_id))) if named != by_id => {
                bail!("capture {id} is of the {by_id} list, not {named}")
            }
            (_, Some((_, kind))) | (Some(kind), None) => vec![kind],
            (None, None) => vec![ListKind::Followers, ListKind::Following],
        })
    }

    /// Compares two captures of each of `kinds`, as `pick` chooses them. A
    /// friend is in both lists and is one person: renamed once.
    pub fn compare_all(&self, kinds: &[ListKind], pick: &Pick) -> Result<Vec<Compared>> {
        let mut compared = Vec::new();
        for kind in kinds {
            compared.push(self.compare(*kind, pick)?);
        }
        let mut seen = HashSet::new();
        for one in &mut compared {
            one.renamed.retain(|rename| seen.insert(rename.pk));
        }
        Ok(compared)
    }

    /// Picks the two captures of `kind` and compares them.
    pub fn compare(&self, kind: ListKind, pick: &Pick) -> Result<Compared> {
        // Newest first.
        let whole = snapshots::usable(self.store.conn(), self.pk, kind)?;
        let mut oldest_instead = None;
        let mut alone = None;
        let between = match *pick {
            Pick::Between { from, to } => {
                let from = self.usable(from)?;
                let to = match to {
                    Some(to) => self.usable(to)?,
                    None => whole.first().cloned().unwrap_or_else(|| from.clone()),
                };
                if to.kind != from.kind {
                    bail!("captures {} and {} are of different lists", from.id, to.id);
                }
                // A capture against itself is no comparison, as below.
                if from.id == to.id {
                    alone = Some((from, Missing::Later));
                    None
                } else {
                    Some(earlier_first(from, to))
                }
            }
            Pick::UpTo(to) => {
                let to = self.usable(to)?;
                let from = whole
                    .iter()
                    .find(|older| older.taken_at < to.taken_at)
                    .cloned();
                if from.is_none() {
                    alone = Some((to.clone(), Missing::Earlier));
                }
                from.map(|from| (from, to))
            }
            Pick::Newest | Pick::Since(_) => {
                let after = whole.first().cloned();
                let before = match *pick {
                    Pick::Since(at) => {
                        match whole
                            .iter()
                            .find(|capture| capture.taken_at.is_some_and(|t| t <= at))
                        {
                            Some(capture) => Some(capture.clone()),
                            // None that old: the oldest there is, said so.
                            None => {
                                let oldest = whole.last().cloned();
                                // Said only where there is a comparison to
                                // qualify.
                                if whole.len() > 1 {
                                    oldest_instead = oldest.clone();
                                }
                                oldest
                            }
                        }
                    }
                    _ => whole.get(1).cloned(),
                };
                match (before, after) {
                    (Some(before), Some(after)) if before.id != after.id => Some((before, after)),
                    // The newest is as old as `since` reaches: nothing was
                    // taken after it, which is not the same as two never
                    // being stored.
                    (Some(newest), Some(_)) if whole.len() > 1 => {
                        alone = Some((newest, Missing::Later));
                        None
                    }
                    _ => None,
                }
            }
        };

        let Some((before, after)) = between else {
            return Ok(Compared {
                kind,
                between: None,
                diff: ListDiff::default(),
                renamed: Vec::new(),
                oldest_instead,
                alone,
            });
        };
        let diff = ListDiff::between(
            &snapshots::members(self.store.conn(), before.id)?,
            &snapshots::members(self.store.conn(), after.id)?,
        );
        let renamed = watch_store::renames_between(
            self.store.conn(),
            &[before.id, after.id],
            before.taken_at.unwrap_or_default(),
            after.taken_at.unwrap_or_default(),
        )?;
        Ok(Compared {
            kind,
            between: Some((before, after)),
            diff,
            renamed,
            oldest_instead,
            alone: None,
        })
    }
}

/// Which two captures of a list to compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The two newest whole ones.
    Newest,
    /// The newest against the newest taken at or before this moment, else
    /// the oldest stored.
    Since(Epoch),
    /// `from` against `to`, or against the newest.
    Between { from: i64, to: Option<i64> },
    /// The newest taken before `to` against `to`.
    UpTo(i64),
}

/// One list's comparison, or why there is none.
#[derive(Clone, Debug)]
pub struct Compared {
    pub kind: ListKind,
    /// The two captures, earlier first; `None` with fewer than two whole
    /// ones to compare.
    pub between: Option<(Snapshot, Snapshot)>,
    pub diff: ListDiff,
    pub renamed: Vec<Rename>,
    /// The oldest capture, compared from because none was as old as a
    /// `since` asked: a front says so beside the result.
    pub oldest_instead: Option<Snapshot>,
    /// With no comparison, the whole capture there was nothing to compare
    /// with, and on which side the other one is missing; `None` when fewer
    /// than two whole captures are stored at all.
    pub alone: Option<(Snapshot, Missing)>,
}

/// Which capture of a pair there was none of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// None was taken after it.
    Later,
    /// None was taken before it.
    Earlier,
}

fn earlier_first(a: Snapshot, b: Snapshot) -> (Snapshot, Snapshot) {
    if (b.taken_at, b.id) < (a.taken_at, a.id) {
        (b, a)
    } else {
        (a, b)
    }
}

/// The newest capture of `pk`'s lists taken after `after` whose walk ended
/// short: why a stored scan's latest did not finish, beside the whole pair
/// before it. A capture still open is a walk going, never one that ended
/// short. **Reads only**, as `snob snapshots` lists the same captures.
pub(crate) fn unfinished_after(store: &Store, pk: Pk, after: Epoch) -> Result<Option<Listed>> {
    Ok(unfinished_since(store, pk, after)?.into_iter().next())
}

/// [`unfinished_after`] opened read-only over `account`'s database.
pub fn unfinished_after_for_account(
    account: &AccountPaths,
    pk: Pk,
    after: Epoch,
) -> Result<Option<Listed>> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(None);
    };
    unfinished_after(&store, pk, after)
}

/// Reads the members already saved for an in-progress capture of `owner`'s
/// `kind` list without writing or creating any database.
pub fn walking_here(
    account: &AccountPaths,
    owner: Pk,
    kind: ListKind,
) -> Result<(Vec<User>, Option<u64>)> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok((Vec::new(), None));
    };
    Ok(snapshots::walking_here(store.conn(), owner, kind)?)
}

/// Cached read-only reader for [`walking_here`] across progress page ticks so
/// UI views can poll without holding a public `Store` handle.
pub struct WalkingReader {
    account: AccountPaths,
    db: Option<Store>,
}

impl WalkingReader {
    /// Creates a new reader bound to `account`.
    pub fn new(account: AccountPaths) -> Self {
        Self { account, db: None }
    }

    /// Reads the latest members saved so far for `owner`'s `kind` walk.
    pub fn read(&mut self, owner: Pk, kind: ListKind) -> Result<(Vec<User>, Option<u64>)> {
        if self.db.is_none() {
            self.db = Store::read_existing(&self.account)?;
        }
        let Some(db) = self.db.as_ref() else {
            return Ok((Vec::new(), None));
        };
        Ok(snapshots::walking_here(db.conn(), owner, kind)?)
    }
}

/// Returns whether an incomplete capture for `owner` and `kind` is resumable
/// in `account`'s database.
pub fn is_resumable(account: &AccountPaths, owner: Pk, kind: ListKind) -> Result<bool> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(false);
    };
    Ok(snapshots::resumable(store.conn(), owner, kind)?.is_some())
}

/// Returns `(kind, member_count, taken_at)` for each of `owner`'s follower and
/// following lists that has a complete stored capture.
pub fn latest_complete_lists(
    account: &AccountPaths,
    owner: Pk,
) -> Result<Vec<(ListKind, u64, Epoch)>> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for kind in [ListKind::Followers, ListKind::Following] {
        if let Some(snap) = snapshots::latest_complete(store.conn(), owner, kind)? {
            let at = snap.taken_at.unwrap_or(snap.started_at);
            found.push((kind, snap.member_count, at));
        }
    }
    Ok(found)
}

/// Every capture of `pk`'s lists taken after `after` whose walk ended short,
/// newest first ([`unfinished_after`]).
fn unfinished_since(store: &Store, pk: Pk, after: Epoch) -> Result<Vec<Listed>> {
    Ok(snapshots::listed(store.conn(), pk, None)?
        .into_iter()
        .filter(|capture| {
            let at = capture
                .snapshot
                .taken_at
                .unwrap_or(capture.snapshot.started_at);
            at > after && !capture.complete && capture.stopped_by.is_some()
        })
        .collect())
}

/// One list of a stored scan as it was read whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read {
    pub snapshot_id: i64,
    pub taken_at: Epoch,
    /// Its accounts, as the scan serves them: the viewer's own writes stand.
    pub count: u64,
}

/// An account's scan as it is stored: what `snob scans` prints and the
/// app's Home lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredScan {
    pub pk: Pk,
    /// Its username as the store has it, printable.
    pub username: Option<String>,
    /// It is the viewer's own.
    pub own: bool,
    /// The lists of its scan: **the newest pair of one moment**
    /// (`cross::kept`) when there is one, else the newest whole capture of
    /// each list; `None` for a list never read whole.
    pub followers: Option<Read>,
    pub following: Option<Read>,
    /// The two are a pair of one moment, so they are crossed.
    pub one_moment: bool,
    /// The moment the pair describes (`snapshots::Pair::at`): when a scan
    /// or a crossing last read it as one, which can be after both captures;
    /// `None` unless [`Self::one_moment`].
    pub crossed_at: Option<Epoch>,
    /// The five counts of the pair, its own writes standing; `None` unless
    /// [`Self::one_moment`].
    pub counts: Option<Counts>,
    /// Who came and went of the followers and of the following between this
    /// pair and the pair of one moment before it, captures as they were;
    /// `None` with no pair before. **Between two scans**, never a scan and a
    /// list read alone.
    pub changes: Option<[ListDiff; 2]>,
    /// The captures after it whose walk ended short, newest first.
    pub unfinished: Vec<Listed>,
}

impl StoredScan {
    /// When its newer list was read.
    pub fn taken_at(&self) -> Option<Epoch> {
        [self.followers, self.following]
            .into_iter()
            .flatten()
            .map(|read| read.taken_at)
            .max()
    }

    /// The moment it describes: [`Self::crossed_at`] for a pair, else when
    /// its newer list was read.
    pub fn at(&self) -> Option<Epoch> {
        self.crossed_at.or_else(|| self.taken_at())
    }
}

/// The scan stored of `target` in `account`'s database, as `viewer`: `None`
/// when neither of its lists was ever read whole. **Sends nothing and
/// writes nothing.**
pub fn scan_of(account: &AccountPaths, viewer: Pk, target: Pk) -> Result<Option<StoredScan>> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(None);
    };
    stored_scan(&store, viewer, target)
}

/// Every account of this database with a whole capture of either list, as
/// `viewer`: **its own first**, then by when the newer list of each was
/// read, newest first. **Sends nothing and writes nothing.**
pub fn scans(account: &AccountPaths, viewer: Pk) -> Result<Vec<StoredScan>> {
    let Some(store) = Store::read_existing(account)? else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for pk in snapshots::accounts_with_whole(store.conn())? {
        found.extend(stored_scan(&store, viewer, pk)?);
    }
    found.sort_by_key(|scan| (!scan.own, std::cmp::Reverse(scan.at())));
    Ok(found)
}

fn stored_scan(store: &Store, viewer: Pk, target: Pk) -> Result<Option<StoredScan>> {
    let conn = store.conn();
    let username = crate::store::db::users::name(conn, target)?.map(|name| printable(&name));
    let whole = |snapshot: &Snapshot| Read {
        snapshot_id: snapshot.id,
        taken_at: snapshot.taken_at.unwrap_or(snapshot.started_at),
        count: snapshot.member_count,
    };
    let (followers, following, counts, changes, crossed_at) =
        match cross::kept_in(store, viewer, target)? {
            Kept::Pair(scanned) => {
                let read = |outcome: &crate::actions::lists::ListOutcome,
                            people: &[snob_core::model::User]| Read {
                    snapshot_id: outcome.snapshot_id,
                    taken_at: outcome.taken_at,
                    count: u64::try_from(people.len()).unwrap_or(u64::MAX),
                };
                let followers = read(&scanned.followers_outcome, &scanned.followers);
                let following = read(&scanned.following_outcome, &scanned.following);
                let changes = changes_before(store, target, (followers, following))?;
                (
                    Some(followers),
                    Some(following),
                    Some(scanned.counts(|_| true)),
                    changes,
                    Some(scanned.at),
                )
            }
            Kept::Apart {
                followers,
                following,
            } => (
                Some(whole(&followers)),
                Some(whole(&following)),
                None,
                None,
                None,
            ),
            Kept::Missing(kind) => {
                let other = match kind {
                    ListKind::Followers => ListKind::Following,
                    ListKind::Following => ListKind::Followers,
                };
                let Some(read) = snapshots::latest_complete(conn, target, other)? else {
                    return Ok(None);
                };
                match other {
                    ListKind::Followers => (Some(whole(&read)), None, None, None, None),
                    ListKind::Following => (None, Some(whole(&read)), None, None, None),
                }
            }
        };
    let mut scan = StoredScan {
        pk: target,
        username,
        own: target == viewer,
        one_moment: counts.is_some(),
        crossed_at,
        followers,
        following,
        counts,
        changes,
        unfinished: Vec::new(),
    };
    if let Some(after) = scan.at() {
        scan.unfinished = unfinished_since(store, target, after)?;
    }
    Ok(Some(scan))
}

/// Who came and went between the pair of one moment `now` and the newest
/// pair before it, captures as they were: each of its captures `now`'s own
/// or read before it, never both `now`'s.
fn changes_before(store: &Store, target: Pk, now: (Read, Read)) -> Result<Option<[ListDiff; 2]>> {
    let conn = store.conn();
    let pairs = snapshots::pairs(conn, target, crate::actions::lists::cooldown::same_moment)?;
    let same = |snapshot: &Snapshot, read: &Read| snapshot.id == read.snapshot_id;
    // Two captures of one second are told apart by their ids, which grow
    // as captures are begun.
    let before = |snapshot: &Snapshot, read: &Read| {
        same(snapshot, read)
            || (
                snapshot.taken_at.unwrap_or(snapshot.started_at),
                snapshot.id,
            ) < (read.taken_at, read.snapshot_id)
    };
    let Some(Pair {
        followers,
        following,
        ..
    }) = pairs.iter().find(|pair| {
        !(same(&pair.followers, &now.0) && same(&pair.following, &now.1))
            && before(&pair.followers, &now.0)
            && before(&pair.following, &now.1)
    })
    else {
        return Ok(None);
    };
    let diff = |before: &Snapshot, after: i64| -> Result<ListDiff> {
        Ok(ListDiff::between(
            &snapshots::members(conn, before.id)?,
            &snapshots::members(conn, after)?,
        ))
    };
    Ok(Some([
        diff(followers, now.0.snapshot_id)?,
        diff(following, now.1.snapshot_id)?,
    ]))
}

/// Shifts snapshot timestamps backward by `seconds` for integration tests.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn shift_snapshot_times_for_test(
    account: &AccountPaths,
    owner: Option<Pk>,
    kind: Option<ListKind>,
    seconds: i64,
) -> Result<()> {
    let store = Store::open(account)?;
    let owner_pk = owner.map(|pk| pk.get() as i64);
    let kind_str = kind.map(ListKind::as_str);
    store.conn().execute(
        "UPDATE snapshots SET started_at = started_at - ?1, taken_at = taken_at - ?1
         WHERE (?2 IS NULL OR account_pk = ?2) AND (?3 IS NULL OR kind = ?3)",
        (seconds, owner_pk, kind_str),
    )?;
    Ok(())
}

/// Rewrites the newest complete capture of `owner`'s `kind` by mapping each
/// member row and storing a fresh complete capture without exposing `Store`.
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn rewrite_latest_snapshot_for_test(
    account: &AccountPaths,
    owner: Pk,
    kind: ListKind,
    mut rewrite: impl FnMut(&mut User),
) -> Result<()> {
    let mut store = Store::open(account)?;
    let walked = snapshots::latest_complete(store.conn(), owner, kind)?
        .ok_or_else(|| anyhow::anyhow!("no whole list of {owner} was stored"))?;
    let mut rows = snapshots::members(store.conn(), walked.id)?;
    for row in &mut rows {
        rewrite(row);
    }
    let opened = snapshots::begin(store.conn(), owner, kind, walked.declared_count)?;
    snapshots::save_page(&mut store, opened.id, &rows, None)?;
    snapshots::close(
        store.conn(),
        opened.id,
        snob_core::model::StopReason::Completed,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::model::{StopReason, User};

    const ME: Pk = Pk::new(7);

    fn store() -> (tempfile::TempDir, Store) {
        let tmp = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(tmp.path()).account(ME);
        let store = Store::open(&account).unwrap();
        crate::store::db::users::upsert(store.conn(), &User::named(ME, "me")).unwrap();
        accounts::upsert(store.conn(), ME, true).unwrap();
        (tmp, store)
    }

    /// A capture of `ME`'s `kind` ended by `reason` at `at`, or left open.
    fn capture(store: &mut Store, kind: ListKind, reason: Option<StopReason>, at: i64) -> i64 {
        let id = snapshots::begin(store.conn(), ME, kind, None).unwrap().id;
        snapshots::save_page(store, id, &[User::named(Pk::new(1), "one")], None).unwrap();
        if let Some(reason) = reason {
            snapshots::close(store.conn(), id, reason).unwrap();
        }
        store
            .conn()
            .execute(
                "UPDATE snapshots SET started_at = ?2, taken_at = \
                 CASE WHEN taken_at IS NULL THEN NULL ELSE ?2 END WHERE id = ?1",
                (id, at),
            )
            .unwrap();
        id
    }

    const THEM: Pk = Pk::new(9);
    const OTHER: Pk = Pk::new(10);

    /// A whole capture of `pk`'s `kind` holding `members`, walked from
    /// `started` to `taken`.
    fn walked(store: &mut Store, pk: Pk, kind: ListKind, members: &[u64], at: (i64, i64)) -> i64 {
        if pk != ME {
            crate::store::db::users::upsert(store.conn(), &User::named(pk, format!("u{pk}")))
                .unwrap();
            accounts::upsert(store.conn(), pk, false).unwrap();
        }
        let id = snapshots::begin(store.conn(), pk, kind, None).unwrap().id;
        let people: Vec<User> = members
            .iter()
            .map(|&n| User::named(Pk::new(n), format!("p{n}")))
            .collect();
        snapshots::save_page(store, id, &people, None).unwrap();
        snapshots::close(store.conn(), id, StopReason::Completed).unwrap();
        store
            .conn()
            .execute(
                "UPDATE snapshots SET started_at = ?2, taken_at = ?3 WHERE id = ?1",
                (id, at.0, at.1),
            )
            .unwrap();
        id
    }

    fn paths(tmp: &tempfile::TempDir) -> AccountPaths {
        crate::store::paths::AppPaths::rooted_at(tmp.path()).account(ME)
    }

    #[test]
    fn scans_list_the_own_account_first_and_then_the_newest() {
        let (tmp, mut store) = store();
        walked(&mut store, ME, ListKind::Followers, &[1, 2], (1_000, 1_100));
        walked(&mut store, ME, ListKind::Following, &[2, 3], (1_100, 1_200));
        walked(&mut store, THEM, ListKind::Followers, &[4], (5_000, 5_100));
        walked(
            &mut store,
            THEM,
            ListKind::Following,
            &[4, 5],
            (5_100, 5_200),
        );
        // Only its followers were ever read whole.
        walked(&mut store, OTHER, ListKind::Followers, &[6], (3_000, 3_100));
        drop(store);

        let found = scans(&paths(&tmp), ME).unwrap();
        let order: Vec<Pk> = found.iter().map(|scan| scan.pk).collect();
        assert_eq!(order, [ME, THEM, OTHER]);
        let own = &found[0];
        assert!(own.own && own.one_moment);
        assert_eq!(own.username.as_deref(), Some("me"));
        let counts = own.counts.unwrap();
        assert_eq!((counts.friends, counts.fans, counts.unfollowers), (1, 1, 1));
        assert_eq!(own.followers.map(|read| read.count), Some(2));
        assert_eq!(own.taken_at(), Some(Epoch::new(1_200)));
        assert_eq!(own.changes, None, "no scan before it");
        let other = &found[2];
        assert!(!other.own && !other.one_moment);
        assert_eq!(other.counts, None);
        assert_eq!(other.following, None);
        assert_eq!(other.followers.map(|read| read.count), Some(1));
        assert_eq!(
            scan_of(&paths(&tmp), ME, THEM).unwrap().as_ref(),
            found.get(1)
        );
        assert_eq!(scan_of(&paths(&tmp), ME, Pk::new(77)).unwrap(), None);
    }

    #[test]
    fn two_lists_more_than_fifteen_minutes_apart_are_not_one_scan() {
        let (tmp, mut store) = store();
        walked(&mut store, ME, ListKind::Followers, &[1], (1_000, 1_100));
        walked(&mut store, ME, ListKind::Following, &[1], (2_001, 2_100));
        drop(store);
        let scan = scan_of(&paths(&tmp), ME, ME).unwrap().unwrap();
        assert!(!scan.one_moment);
        assert_eq!(scan.counts, None);
        assert!(scan.followers.is_some() && scan.following.is_some());
    }

    #[test]
    fn what_moved_is_between_two_scans_never_a_scan_and_a_list_read_alone() {
        let (tmp, mut store) = store();
        walked(&mut store, ME, ListKind::Followers, &[1, 2], (1_000, 1_100));
        walked(&mut store, ME, ListKind::Following, &[2], (1_100, 1_200));
        // The followers alone, read a day later: no scan of its own.
        walked(
            &mut store,
            ME,
            ListKind::Followers,
            &[1, 2, 3, 4],
            (90_000, 90_100),
        );
        walked(
            &mut store,
            ME,
            ListKind::Followers,
            &[2, 5],
            (200_000, 200_100),
        );
        walked(
            &mut store,
            ME,
            ListKind::Following,
            &[2, 6],
            (200_100, 200_200),
        );
        // A walk after it that ended short.
        let short = snapshots::begin(store.conn(), ME, ListKind::Following, None)
            .unwrap()
            .id;
        snapshots::close(store.conn(), short, StopReason::Truncated).unwrap();
        store
            .conn()
            .execute(
                "UPDATE snapshots SET started_at = 300000 WHERE id = ?1",
                [short],
            )
            .unwrap();
        drop(store);

        let scan = scan_of(&paths(&tmp), ME, ME).unwrap().unwrap();
        let [followers, following] = scan.changes.expect("a scan before it");
        let pks = |people: &[User]| people.iter().map(|u| u.pk.get()).collect::<Vec<_>>();
        assert_eq!(
            pks(&followers.gained),
            [5],
            "against the scan, not the list read alone"
        );
        assert_eq!(pks(&followers.lost), [1]);
        assert_eq!(pks(&following.gained), [6]);
        assert!(following.lost.is_empty());
        assert_eq!(scan.unfinished.len(), 1);
        assert_eq!(scan.unfinished[0].snapshot.id, short);
    }

    #[test]
    fn a_list_read_twice_in_one_second_is_a_scan_on_the_later_read_and_moved_from_the_first() {
        let (tmp, mut store) = store();
        walked(&mut store, ME, ListKind::Followers, &[1, 2], (1_000, 1_100));
        let later = walked(&mut store, ME, ListKind::Followers, &[1, 3], (1_000, 1_100));
        walked(&mut store, ME, ListKind::Following, &[1], (1_100, 1_200));
        drop(store);

        let scan = scan_of(&paths(&tmp), ME, ME).unwrap().unwrap();
        assert_eq!(scan.followers.map(|read| read.snapshot_id), Some(later));
        let [followers, following] = scan.changes.expect("the first read is a scan before it");
        let pks = |people: &[User]| people.iter().map(|u| u.pk.get()).collect::<Vec<_>>();
        assert_eq!(pks(&followers.gained), [3]);
        assert_eq!(pks(&followers.lost), [2]);
        assert!(following.gained.is_empty() && following.lost.is_empty());
    }

    #[test]
    fn reading_the_scans_writes_nothing() {
        let (tmp, mut store) = store();
        walked(&mut store, ME, ListKind::Followers, &[1], (1_000, 1_100));
        walked(&mut store, ME, ListKind::Following, &[1], (1_100, 1_200));
        drop(store);
        let account = paths(&tmp);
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
        assert_eq!(scans(&account, ME).unwrap().len(), 1);
        assert_eq!(files(), before, "no -wal or -shm made, nothing written");
        let nowhere = crate::store::paths::AppPaths::rooted_at(tmp.path().join("none")).account(ME);
        assert!(scans(&nowhere, ME).unwrap().is_empty());
        assert!(!nowhere.db_file().exists());
    }

    #[test]
    fn the_unfinished_capture_after_a_scan_is_the_newest_that_ended_short_never_one_still_open() {
        let (_tmp, mut store) = store();
        let pair = 1_000;
        capture(
            &mut store,
            ListKind::Followers,
            Some(StopReason::Completed),
            pair,
        );
        capture(
            &mut store,
            ListKind::Following,
            Some(StopReason::Truncated),
            500,
        );
        assert_eq!(
            unfinished_after(&store, ME, Epoch::new(pair)).unwrap(),
            None,
            "ended short before the scan"
        );
        let short = capture(
            &mut store,
            ListKind::Following,
            Some(StopReason::Truncated),
            2_000,
        );
        capture(
            &mut store,
            ListKind::Followers,
            Some(StopReason::Completed),
            2_500,
        );
        capture(&mut store, ListKind::Followers, None, 3_000);
        let found = unfinished_after(&store, ME, Epoch::new(pair))
            .unwrap()
            .expect("the following ended short after it");
        assert_eq!(found.snapshot.id, short);
        assert_eq!(found.stopped_by.as_deref(), Some("truncated"));
        assert!(!found.limited);

        snapshots::mark_limited(store.conn(), short).unwrap();
        assert!(
            unfinished_after(&store, ME, Epoch::new(pair))
                .unwrap()
                .is_some_and(|capture| capture.limited)
        );
    }
}
