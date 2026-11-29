//! Scripted lists, scan jobs, stored scan crossings and scan rows.

use std::collections::HashMap;

use snob_core::{Epoch, Pk};
use snob_engine::runtime::CancelToken;
use tokio::sync::{oneshot, watch};

use super::{Asked, Script, Scripted};
use crate::backend::{
    Account, Answer, Cost, Crossable, Fate, Going, ListCost, Listed, Mutuals, Narrow, NotStarted,
    Person, Scan, ScanEnd, ScanProgress, ScanRow, ScanSet, Scanning, ScansBackend, Short, Tally,
    Unread, Walked,
};
use crate::state::flow::Named;
use crate::state::profile::Side;

/// A stored scan a script says there is: its crossings' sizes, from which
/// its rows are invented so they hold ([`scripted_sets`]).
#[derive(Debug, Clone)]
pub(super) struct KeptScan {
    pub(super) tally: Tally,
    pub(super) mutuals: Mutuals,
    pub(super) crossable: Crossable,
    pub(super) unfinished: Option<(Side, Epoch, Short)>,
}

/// When every scripted list is said to have been read.
const SCANNED_AT: Epoch = Epoch::new(1_790_000_000);

/// The job id of the `n`th scan a script starts, in the engine's shape.
fn job_id(n: u64) -> String {
    format!("j{n:026}")
}

/// What a scan costs unless a test says otherwise: both lists read, 1,592
/// accounts in a quarter of an hour to half an hour, with the day's
/// accounts to spare.
fn default_cost() -> Cost {
    Cost {
        accounts: 1_592,
        seconds: (900, 1_800),
        accounts_left: 2_000,
        pauses: false,
        day_waits: 0,
        unknown: false,
        lists: vec![
            ListCost {
                side: Side::Followers,
                fate: Fate::Read,
                size: Some(1_025),
                too_long: false,
            },
            ListCost {
                side: Side::Following,
                fate: Fate::Read,
                size: Some(567),
                too_long: false,
            },
        ],
        held_until: None,
        rest_owed: 0,
    }
}

/// The crossings of a scan whose lists come out of `size` invented accounts.
fn tally_of_size(size: u64) -> Tally {
    let third = size / 3;
    Tally {
        followers: 2 * third,
        following: size - third,
        friends: third,
        fans: third,
        unfollowers: size - 2 * third,
        followed_by: None,
    }
}

/// The rows of each set of a scan, in [`ScanSet::ALL`]'s order: invented
/// accounts, its friends first, then its fans, then those it follows that
/// do not follow back, so every crossing holds.
fn scripted_sets(tally: &Tally) -> HashMap<ScanSet, Vec<Person>> {
    let (friends, fans, unfollowers) = (
        tally.friends as usize,
        tally.fans as usize,
        tally.unfollowers as usize,
    );
    let all = people(friends + fans + unfollowers);
    let (friend_rows, rest) = all.split_at(friends);
    let (fan_rows, unfollower_rows) = rest.split_at(fans);
    let followers: Vec<Person> = friend_rows.iter().chain(fan_rows).cloned().collect();
    let following: Vec<Person> = friend_rows.iter().chain(unfollower_rows).cloned().collect();
    let followed_by = followers
        .iter()
        .take(tally.followed_by.unwrap_or(0) as usize)
        .cloned()
        .collect();
    HashMap::from([
        (ScanSet::Followers, followers),
        (ScanSet::Following, following),
        (ScanSet::Friends, friend_rows.to_vec()),
        (ScanSet::Fans, fan_rows.to_vec()),
        (ScanSet::Unfollowers, unfollower_rows.to_vec()),
        (ScanSet::FollowedBy, followed_by),
    ])
}

/// Whether `person` is kept under `narrow`, as the engine's filter reads an
/// account.
fn keeps(narrow: Option<Narrow>, person: &Person) -> bool {
    match narrow {
        None => true,
        Some(Narrow::Verified) => person.is_verified,
        Some(Narrow::NotVerified) => !person.is_verified,
        Some(Narrow::Public) => !person.is_private,
        Some(Narrow::Private) => person.is_private,
        Some(Narrow::NoPfp) => person.picture_from.is_none(),
    }
}

/// The stored scan a script says there is, as the engine answers one.
fn scan_of(kept: &KeptScan) -> Scan {
    let sets = scripted_sets(&kept.tally);
    let size = |set: ScanSet, narrow| sets[&set].iter().filter(|p| keeps(narrow, p)).count() as u64;
    let tallies = if kept.crossable == Crossable::Yes {
        std::iter::once(None)
            .chain(Narrow::ALL.map(Some))
            .map(|narrow| {
                let tally = Tally {
                    followers: size(ScanSet::Followers, narrow),
                    following: size(ScanSet::Following, narrow),
                    friends: size(ScanSet::Friends, narrow),
                    fans: size(ScanSet::Fans, narrow),
                    unfollowers: size(ScanSet::Unfollowers, narrow),
                    followed_by: (kept.mutuals == Mutuals::Shown)
                        .then(|| size(ScanSet::FollowedBy, narrow)),
                };
                (narrow, tally)
            })
            .collect()
    } else {
        Vec::new()
    };
    Scan {
        taken_at: SCANNED_AT,
        read: (
            size(ScanSet::Followers, None),
            size(ScanSet::Following, None),
        ),
        tallies,
        crossable: kept.crossable,
        followed_by: kept.mutuals,
        unfinished: kept.unfinished,
    }
}

/// A list stored whole, of `people`.
fn kept(people: Vec<Person>) -> Listed {
    Listed {
        people,
        whole: true,
        taken_at: SCANNED_AT,
        limited: None,
    }
}

/// The invented accounts of a list `size` long.
fn people(size: usize) -> Vec<Person> {
    (0..size)
        .map(|n| Person {
            named: Named {
                pk: Pk::new(1000 + n as u64),
                username: Some(format!("user{n}")),
            },
            full_name: Some(format!("Invented user{n}")),
            is_private: n % 7 == 3,
            is_verified: false,
            picture: None,
            picture_from: Some(format!(
                "https://scontent.cdninstagram.com/v/invented/{n}.jpg"
            )),
            you_follow: Some(n % 4 == 0),
            you_requested: Some(n % 9 == 5 && n % 4 != 0),
        })
        .collect()
}

/// The name an invented account goes by: one signed in here says its own,
/// `someone` is 9001, and a list's people are `user<n>` from 1000.
fn scripted_name(pk: Pk, accounts: &[Account]) -> Option<String> {
    if let Some(account) = accounts.iter().find(|account| account.named.pk == pk) {
        return account.named.username.clone();
    }
    match pk.get() {
        9001 => Some("someone".to_string()),
        n if n >= 1000 => Some(format!("user{}", n - 1000)),
        _ => None,
    }
}

impl Scripted {
    /// Whether the last list's walk asked for was told to stop.
    pub fn list_stopped(&self) -> bool {
        self.state()
            .list_stop
            .as_ref()
            .is_some_and(CancelToken::is_canceled)
    }
}

impl Script<'_> {
    /// A scan's results' filters remembered as open.
    pub fn filters_open(&mut self, open: bool) -> &mut Self {
        self.0.filters_open = open;
        self
    }

    /// How many accounts every list holds.
    pub fn list_size(&mut self, size: usize) -> &mut Self {
        self.0.list_size = size;
        self
    }

    /// `pk`'s `side` list was read before, `size` accounts long, and is
    /// stored.
    pub fn kept_list(&mut self, pk: u64, side: Side, size: usize) -> &mut Self {
        self.0
            .kept_lists
            .insert((pk.into(), side), kept(people(size)));
        self
    }

    /// What was stored of `pk`'s `side` list: `size` accounts from the
    /// `first`th of those a read finds, as if the ones before came since.
    pub fn kept_list_from(&mut self, pk: u64, side: Side, first: usize, size: usize) -> &mut Self {
        let mut rows = people(first + size);
        self.0
            .kept_lists
            .insert((pk.into(), side), kept(rows.split_off(first)));
        self
    }

    /// What a scan of `pk`'s lists costs.
    pub fn scan_cost(&mut self, pk: u64, cost: Cost) -> &mut Self {
        self.0.scan_costs.insert(pk.into(), cost);
        self
    }

    /// `pk`'s lists were scanned whole: its friends, fans and those not
    /// following back as `tally` counts them, its rows invented so the
    /// crossings hold, and with `tally.followed_by` who of the account in
    /// use's following follow it.
    pub fn scanned(&mut self, pk: u64, tally: Tally) -> &mut Self {
        let pk = Pk::new(pk);
        let own = self.0.viewer() == pk;
        let mutuals = match (own, tally.followed_by) {
            (true, _) => Mutuals::Own,
            (false, Some(_)) => Mutuals::Shown,
            (false, None) => Mutuals::Nothing,
        };
        self.0.kept_scans.insert(
            pk,
            KeptScan {
                tally,
                mutuals,
                crossable: Crossable::Yes,
                unfinished: None,
            },
        );
        self
    }

    /// Who of the account in use's following follow `pk`, as its stored
    /// scan says: `n` of them when they are shown.
    pub fn followed_by(&mut self, pk: u64, mutuals: Mutuals, n: u64) -> &mut Self {
        let kept = self.kept_scan(pk);
        kept.mutuals = mutuals;
        kept.tally.followed_by = (mutuals == Mutuals::Shown).then_some(n);
        self
    }

    /// `pk`'s lists were both read whole, at different moments.
    pub fn apart(&mut self, pk: u64) -> &mut Self {
        self.kept_scan(pk).crossable = Crossable::Apart;
        self
    }

    /// A scan of `pk`'s after the one stored did not finish.
    pub fn unfinished(&mut self, pk: u64, side: Side, why: Short) -> &mut Self {
        self.kept_scan(pk).unfinished =
            Some((side, SCANNED_AT + std::time::Duration::from_secs(3600), why));
        self
    }

    fn kept_scan(&mut self, pk: u64) -> &mut KeptScan {
        let size = self.0.list_size as u64;
        self.0
            .kept_scans
            .entry(Pk::new(pk))
            .or_insert_with(|| KeptScan {
                tally: tally_of_size(size),
                mutuals: Mutuals::Nothing,
                crossable: Crossable::Yes,
                unfinished: None,
            })
    }

    /// A scan of `pk`'s goes through `steps`, one each [`Scripted::release`]:
    /// the last one stays.
    pub fn scan_goes(&mut self, pk: u64, steps: Vec<ScanProgress>) -> &mut Self {
        self.0.scan_steps.insert(pk.into(), steps);
        self
    }

    /// The next `reads` reads of a scan's job fail, as a file being
    /// written can, and say nothing of it.
    pub fn scan_reads_fail(&mut self, reads: u32) -> &mut Self {
        self.0.scan_reads_failing = reads;
        self
    }

    /// A scan of `pk`'s ends with `end`, after the steps it goes through.
    pub fn scan_ends(&mut self, pk: u64, end: ScanEnd) -> &mut Self {
        let steps = self.0.scan_steps.entry(pk.into()).or_default();
        let last = steps.last().cloned().unwrap_or_default();
        steps.push(ScanProgress {
            reading: None,
            ended: Some(end),
            ..last
        });
        self
    }

    /// The next scans are not started: another job of the account is going,
    /// a scan of `of` when it is one.
    pub fn scan_busy(&mut self, of: Option<Named>) -> &mut Self {
        self.0.start_fails = Some(NotStarted::Busy(of));
        self
    }

    /// The next scans are not started, for this reason.
    pub fn start_fails(&mut self, why: NotStarted) -> &mut Self {
        self.0.start_fails = Some(why);
        self
    }

    /// No `snob` is beside the app: no scan is started.
    pub fn no_snob(&mut self) -> &mut Self {
        self.start_fails(NotStarted::NoSnob)
    }

    /// Another walk of the account in use reads `pk`'s `sides`.
    pub fn walk_going(&mut self, pk: u64, sides: Vec<Side>) -> &mut Self {
        self.0.going = Going::Walk {
            owner_pk: Some(pk.into()),
            sides,
        };
        self
    }

    /// A scan of `owner`'s is going already, as a job of the account in use.
    pub fn scan_going(&mut self, owner: Named) -> &mut Self {
        let viewer = self.0.viewer();
        self.0.scans_made += 1;
        self.0.going = Going::Scan(Scanning {
            id: job_id(self.0.scans_made),
            viewer,
            owner,
            ends_with_the_app: self.0.scan_ends_with_the_app,
        });
        self
    }

    /// Home lists `rows`, whatever scans are stored.
    pub fn scans(&mut self, rows: Vec<ScanRow>) -> &mut Self {
        self.0.scan_rows = Some(rows);
        self
    }

    /// A scan started stops if the app is closed.
    pub fn ends_with_the_app(&mut self) -> &mut Self {
        self.0.scan_ends_with_the_app = true;
        self
    }
}

impl ScansBackend for Scripted {
    // Not among what was asked: it reads files alone.
    fn list_kept(&self, owner: Named, side: Side, viewer: Pk) -> Answer<Option<Listed>> {
        let (answer, answered) = oneshot::channel();
        let backend = self.clone();
        let send = move || {
            let state = backend.state();
            let kept = (state.viewer() == viewer)
                .then(|| state.kept_lists.get(&(owner.pk, side)).cloned())
                .flatten();
            drop(state);
            let _ = answer.send(kept);
        };
        let mut state = self.state();
        if state.holding_kept {
            state.held.push(Box::new(send));
        } else {
            drop(state);
            send();
        }
        answered
    }

    fn list(
        &self,
        owner: Named,
        side: Side,
        viewer: Pk,
        walked: watch::Sender<Walked>,
        stop: CancelToken,
    ) -> Answer<Result<Listed, Unread>> {
        if self.state().viewer() != viewer {
            return self.answer(Asked::List(owner.pk, side), |_| Err(Unread::NoSession));
        }
        let all = {
            let mut state = self.state();
            state.list_stop = Some(stop.clone());
            people(state.list_size)
        };
        let expected = Some(all.len() as u64);
        // The first page at once; the rest, and the end, when the answer is
        // let go.
        let first: Vec<Person> = all.iter().take(12).cloned().collect();
        let _ = walked.send(Walked {
            people: first,
            expected,
        });
        self.answer(Asked::List(owner.pk, side), move |state| {
            if state.private == Some(owner.pk) {
                return Err(Unread::Hidden);
            }
            let whole = !stop.is_canceled();
            let _ = walked.send(Walked {
                people: all.clone(),
                expected,
            });
            if whole {
                state.kept_lists.insert((owner.pk, side), kept(all.clone()));
            }
            Ok(Listed {
                people: all,
                whole,
                taken_at: SCANNED_AT,
                limited: None,
            })
        })
    }

    fn scan_cost(&self, owner: Named, viewer: Pk) -> Answer<Result<Cost, Unread>> {
        self.answer(Asked::ScanCost(owner.pk), move |state| {
            if state.viewer() != viewer {
                return Err(Unread::NoSession);
            }
            Ok(state
                .scan_costs
                .get(&owner.pk)
                .cloned()
                .unwrap_or_else(default_cost))
        })
    }

    fn start_scan(&self, owner: Named, viewer: Pk) -> Answer<Result<Scanning, NotStarted>> {
        self.answer(Asked::StartScan(owner.pk), move |state| {
            if state.viewer() != viewer {
                return Err(NotStarted::NoSession);
            }
            if let Some(why) = state.start_fails.clone() {
                return Err(why);
            }
            if state.private == Some(owner.pk) {
                return Err(NotStarted::Hidden);
            }
            state.scans_made += 1;
            let scanning = Scanning {
                id: job_id(state.scans_made),
                viewer,
                owner,
                ends_with_the_app: state.scan_ends_with_the_app,
            };
            state.going = Going::Scan(scanning.clone());
            Ok(scanning)
        })
    }

    fn scan_going(&self, viewer: Pk) -> Answer<Going> {
        self.answer(Asked::ScanGoing, move |state| {
            if state.viewer() != viewer {
                return Going::Nothing;
            }
            state.going.clone()
        })
    }

    fn scan_progress(&self, scan: Scanning) -> Answer<Result<Option<ScanProgress>, Unread>> {
        let id = scan.id.clone();
        self.answer(Asked::ScanProgress(id), move |state| {
            if state.scan_reads_failing > 0 {
                state.scan_reads_failing -= 1;
                return Err(Unread::Failed("scan_unread".into()));
            }
            let going = matches!(&state.going, Going::Scan(now) if now.id == scan.id);
            let mut step = state
                .scan_steps
                .get(&scan.owner.pk)
                .and_then(|steps| steps.first().cloned())
                .unwrap_or_else(|| ScanProgress {
                    reading: Some(Side::Followers),
                    ..ScanProgress::default()
                });
            if state.stopped_scans.contains(&scan.id) {
                step = ScanProgress {
                    reading: None,
                    resting_until: None,
                    day_until: None,
                    ended: Some(ScanEnd::Stopped),
                    ..step
                };
            }
            if !going && step.ended.is_none() {
                // Its job is gone, and nothing says how it ended.
                return Ok(None);
            }
            if let Some(end) = &step.ended {
                if going {
                    state.going = Going::Nothing;
                }
                if *end == ScanEnd::Whole && !state.kept_scans.contains_key(&scan.owner.pk) {
                    let tally = tally_of_size(state.list_size as u64);
                    state.kept_scans.insert(
                        scan.owner.pk,
                        KeptScan {
                            tally,
                            mutuals: Mutuals::Nothing,
                            crossable: Crossable::Yes,
                            unfinished: None,
                        },
                    );
                }
            }
            Ok(Some(step))
        })
    }

    fn stop_scan(&self, scan: Scanning) -> Answer<bool> {
        let id = scan.id.clone();
        self.answer(Asked::StopScan(id), move |state| {
            if !matches!(&state.going, Going::Scan(now) if now.id == scan.id) {
                return false;
            }
            state.stopped_scans.push(scan.id);
            true
        })
    }

    fn scan_kept(&self, owner: Named, viewer: Pk) -> Answer<Option<Scan>> {
        self.answer(Asked::ScanKept(owner.pk), move |state| {
            if state.viewer() != viewer {
                return None;
            }
            state.kept_scans.get(&owner.pk).map(scan_of)
        })
    }

    fn scan_set(
        &self,
        owner: Named,
        set: ScanSet,
        narrow: Option<Narrow>,
        viewer: Pk,
    ) -> Answer<Option<Listed>> {
        self.answer(Asked::ScanSet(owner.pk, set, narrow), move |state| {
            if state.viewer() != viewer {
                return None;
            }
            let stored = state.kept_scans.get(&owner.pk)?;
            if stored.crossable != Crossable::Yes {
                return None;
            }
            let people = scripted_sets(&stored.tally)
                .remove(&set)
                .unwrap_or_default()
                .into_iter()
                .filter(|person| keeps(narrow, person))
                .collect();
            Some(kept(people))
        })
    }

    fn has_snob(&self) -> bool {
        self.state().start_fails != Some(NotStarted::NoSnob)
    }

    fn scans(&self, viewer: Pk) -> Answer<Vec<ScanRow>> {
        self.answer(Asked::Scans, move |state| {
            if state.viewer() != viewer {
                return Vec::new();
            }
            if let Some(rows) = &state.scan_rows {
                return rows.clone();
            }
            let mut rows: Vec<ScanRow> = state
                .kept_scans
                .iter()
                .map(|(pk, kept)| {
                    let scan = scan_of(kept);
                    ScanRow {
                        owner: Named {
                            pk: *pk,
                            username: scripted_name(*pk, &state.accounts),
                        },
                        own: *pk == viewer,
                        taken_at: Some(scan.taken_at),
                        counts: scan.tally(None).map(|tally| Tally {
                            followed_by: None,
                            ..*tally
                        }),
                        changes: None,
                        apart: kept.crossable == Crossable::Apart,
                        missing: match kept.crossable {
                            Crossable::Missing(side) => Some(side),
                            _ => None,
                        },
                        unfinished: kept.unfinished.is_some(),
                    }
                })
                .collect();
            rows.sort_by_key(|row| (!row.own, row.owner.pk));
            rows
        })
    }

    fn remember_filters_open(&self, open: bool) {
        let mut state = self.state();
        state.asked.push(Asked::RememberFiltersOpen(open));
        state.filters_open = open;
    }
}
