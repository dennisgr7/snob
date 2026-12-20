use std::time::Duration;

use crate::store::db::rate_budget::{
    BucketState, BudgetState, DAILY_BURST_MS, DAILY_EMISSION_MS, PACE_BURST_MS, PACE_EMISSION_MS,
};
use crate::store::db::{Store, accounts, snapshots};
use crate::store::paths::AccountPaths;
use crate::store::secrets::SessionStore;
use anyhow::Result;
use snob_core::doc::estimate as doc;
use snob_core::model::ListKind;
use snob_core::{Epoch, EpochMs};
use snob_ig::pace::{ACCOUNTS_PER_PAGE, DWELL_MS, PAGES_PER_SITTING, SITTING_PAUSE_MS, STEP_MS};
use snob_ig::pager::HARD_PAGE_CAP;

use crate::actions::lists::{ListQuery, target, walk};
use crate::session::app::Viewer;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub kind: ListKind,
    pub size: Option<u64>,
    pub taken_at: Option<Epoch>,
    pub declared: Option<u64>,
    pub resumable: Option<u64>,
    pub elsewhere: bool,
    pub limited: Option<snapshots::LimitedCapture>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    pub left: u32,
    pub free_in_ms: u64,
}

impl Bucket {
    fn of(state: &BucketState, now: EpochMs) -> Self {
        Self {
            left: state.left,
            free_in_ms: u64::try_from(state.free_at - now).unwrap_or(0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Inputs {
    pub typed: bool,
    pub pk_known: bool,
    pub browser: bool,
    pub lists: Vec<Stored>,
    pub refresh: bool,
    pub no_resume: bool,
    pub max_age: Duration,
    pub max_pages: Option<u32>,
    pub same_day: bool,
    pub now: Epoch,
    pub pace: Bucket,
    pub daily: Bucket,
    pub accounts_left: u64,
    pub accounts_ceiling: u64,
    pub held: Option<EpochMs>,
    pub into_sitting: u64,
    pub rest_owed_ms: u64,
}

pub use snob_core::doc::estimate::Fate;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEstimate {
    pub kind: ListKind,
    pub fate: Fate,
    pub size: Option<u64>,
    pub taken_at: Option<Epoch>,
    pub to_read: u64,
    pub pages: (u64, u64),
    pub requests: (u64, u64),
    pub truncated: bool,
    pub limited: Option<snapshots::LimitedCapture>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Estimate {
    pub to_find: u64,
    pub lists: Vec<ListEstimate>,
    pub requests: (u64, u64),
    pub accounts: u64,
    pub seconds: (u64, u64),
    pub requests_left: u64,
    pub accounts_left: u64,
    pub pauses: bool,
    pub day_waits: u64,
    pub same_day: bool,
    pub held: Option<EpochMs>,
    pub rest_owed: u64,
}

impl Estimate {
    pub fn unknown(&self) -> bool {
        self.lists.iter().any(|list| list.fate == Fate::Unknown)
    }

    pub fn truncated(&self) -> bool {
        self.lists.iter().any(|list| list.truncated)
    }
}

pub fn finding(browser: bool, pk_known: bool) -> u64 {
    match (browser, pk_known) {
        (true, true) => 4,
        (true, false) => 5,
        (false, _) => 1,
    }
}

pub fn rewalk_requests(browser: bool, pk_known: bool, sizes: &[u64]) -> u64 {
    let walks: u64 = sizes
        .iter()
        .map(|&size| walk::requests_to_walk(size, browser))
        .sum();
    finding(browser, pk_known) + walks + sizes.len().saturating_sub(1) as u64
}

pub fn compute(inputs: &Inputs) -> Estimate {
    let to_find = if inputs.typed {
        finding(inputs.browser, inputs.pk_known)
    } else {
        0
    };
    let plans = plan(inputs);
    let least = Run::through(inputs, &plans, to_find, Scenario::Least);
    let most = Run::through(inputs, &plans, to_find, Scenario::Most);

    let lists = plans
        .iter()
        .enumerate()
        .map(|(at, plan)| ListEstimate {
            kind: plan.stored.kind,
            fate: plan.fate,
            size: plan.stored.size,
            taken_at: plan.stored.taken_at,
            to_read: plan.to_read,
            pages: plan.pages,
            requests: (least.per_list[at], most.per_list[at]),
            truncated: plan.truncated,
            limited: plan.stored.limited,
        })
        .collect();
    let pauses = !inputs.same_day && most.accounts > inputs.accounts_left;
    let day_waits = if pauses {
        (most.accounts - inputs.accounts_left).div_ceil(inputs.accounts_ceiling.max(1))
    } else {
        0
    };
    Estimate {
        to_find,
        lists,
        requests: (least.requests, most.requests),
        accounts: most.accounts,
        seconds: (least.ms / 1000, most.ms.div_ceil(1000)),
        requests_left: u64::from(inputs.daily.left),
        accounts_left: inputs.accounts_left,
        pauses,
        day_waits,
        same_day: inputs.same_day,
        held: inputs.held,
        rest_owed: inputs.rest_owed_ms.div_ceil(1000),
    }
}

pub fn walks_seconds(walks: &[(u64, u64)], into_sitting: u64, rest_owed_ms: u64) -> (u64, u64) {
    let time = |scenario, pick: fn(&(u64, u64)) -> u64| {
        let mut run = Run::unpaced(scenario, into_sitting, rest_owed_ms);
        for walk in walks {
            run.walk(pick(walk), false);
        }
        run.ms
    };
    (
        time(Scenario::Least, |walk| walk.0) / 1000,
        time(Scenario::Most, |walk| walk.1).div_ceil(1000),
    )
}

struct Plan<'a> {
    stored: &'a Stored,
    fate: Fate,
    to_read: u64,
    pages: (u64, u64),
    truncated: bool,
}

fn plan(inputs: &Inputs) -> Vec<Plan<'_>> {
    let cap = |pages: u64| {
        let pages = pages.min(u64::from(HARD_PAGE_CAP));
        match inputs.max_pages {
            Some(most) => pages.min(u64::from(most)),
            None => pages,
        }
    };
    let mut stopped = false;
    let mut plans = Vec::new();
    for stored in &inputs.lists {
        let fresh = !inputs.refresh
            && stored
                .taken_at
                .is_some_and(|taken| taken + inputs.max_age >= inputs.now);
        let fate = if stopped {
            Fate::NotReached
        } else if stored.elsewhere {
            stopped = true;
            Fate::Refused
        } else if stored.size.is_none() {
            Fate::Unknown
        } else if fresh && stored.declared.is_some() {
            Fate::ReusedUnlessMoved
        } else {
            Fate::Walked
        };
        let already = if inputs.no_resume {
            0
        } else {
            stored.resumable.unwrap_or(0)
        };
        let to_read = stored.size.unwrap_or(0).saturating_sub(already);
        let to_read = match stored.limited {
            Some(limited) if matches!(fate, Fate::Walked | Fate::ReusedUnlessMoved) => {
                limited.shown
            }
            _ => to_read,
        };
        let (pages, truncated) = match fate {
            Fate::Unknown => ((cap(1), cap(1)), false),
            Fate::Refused | Fate::NotReached => ((0, 0), false),
            Fate::Walked | Fate::ReusedUnlessMoved if stored.limited.is_some() => {
                ((cap(1), cap(1)), false)
            }
            Fate::Walked | Fate::ReusedUnlessMoved => {
                let fewest = walk::pages_to_walk(to_read);
                let truncated = fewest > u64::from(HARD_PAGE_CAP)
                    && inputs
                        .max_pages
                        .is_none_or(|most| u64::from(most) > u64::from(HARD_PAGE_CAP));
                (
                    (cap(fewest), cap(walk::pages_to_walk_at_most(to_read))),
                    truncated,
                )
            }
        };
        plans.push(Plan {
            stored,
            fate,
            to_read,
            pages,
            truncated,
        });
    }
    plans
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    Least,
    Most,
}

#[derive(Debug, Clone, Copy)]
struct Gcra {
    tat: i64,
    emission: i64,
    burst: i64,
}

impl Gcra {
    fn starting(bucket: Bucket, emission: i64, burst: i64) -> Self {
        let tat = if bucket.left == 0 {
            i64::try_from(bucket.free_in_ms).unwrap_or(i64::MAX / 4) + burst
        } else {
            burst - (i64::from(bucket.left) - 1) * emission
        };
        Self {
            tat,
            emission,
            burst,
        }
    }

    fn free_at(&self) -> i64 {
        self.tat - self.burst
    }

    fn pay(&mut self, at: i64) {
        self.tat = self.tat.max(at) + self.emission;
    }

    const FREE: Self = Self {
        tat: 0,
        emission: 0,
        burst: 0,
    };
}

struct Run {
    scenario: Scenario,
    ms: u64,
    pace: Gcra,
    daily: Gcra,
    sitting: u64,
    owed: Option<u64>,
    requests: u64,
    accounts: u64,
    per_list: Vec<u64>,
}

impl Run {
    fn through(inputs: &Inputs, plans: &[Plan<'_>], to_find: u64, scenario: Scenario) -> Self {
        let mut run = Self {
            scenario,
            ms: 0,
            pace: Gcra::starting(inputs.pace, PACE_EMISSION_MS, PACE_BURST_MS),
            daily: Gcra::starting(inputs.daily, DAILY_EMISSION_MS, DAILY_BURST_MS),
            sitting: inputs.into_sitting,
            owed: (inputs.rest_owed_ms > 0).then_some(inputs.rest_owed_ms),
            requests: 0,
            accounts: 0,
            per_list: Vec::new(),
        };
        for _ in 0..to_find {
            run.send();
        }
        let mut walked_before = false;
        for (at, plan) in plans.iter().enumerate() {
            let before = run.requests;
            if plan.fate != Fate::NotReached {
                let poll = if at == 0 {
                    !inputs.typed
                } else {
                    walked_before
                };
                if poll {
                    run.send();
                }
                let walks = match plan.fate {
                    Fate::Walked | Fate::Unknown => true,
                    Fate::ReusedUnlessMoved => scenario == Scenario::Most,
                    Fate::Refused | Fate::NotReached => false,
                };
                if walks {
                    let pages = match scenario {
                        Scenario::Least => plan.pages.0,
                        Scenario::Most => plan.pages.1,
                    };
                    run.walk(pages, inputs.browser);
                    run.accounts += if plan.stored.limited.is_some() {
                        plan.to_read
                    } else {
                        plan.to_read.min(pages * u64::from(ACCOUNTS_PER_PAGE))
                    };
                    walked_before = true;
                }
            }
            run.per_list.push(run.requests - before);
        }
        run
    }

    fn unpaced(scenario: Scenario, into_sitting: u64, rest_owed_ms: u64) -> Self {
        Self {
            scenario,
            ms: 0,
            pace: Gcra::FREE,
            daily: Gcra::FREE,
            sitting: into_sitting,
            owed: (rest_owed_ms > 0).then_some(rest_owed_ms),
            requests: 0,
            accounts: 0,
            per_list: Vec::new(),
        }
    }

    fn pick(&self, (least, most): (u64, u64)) -> u64 {
        match self.scenario {
            Scenario::Least => least,
            Scenario::Most => most,
        }
    }

    fn wait(&mut self, ms: u64) {
        self.ms += ms;
    }

    fn send(&mut self) {
        let now = i64::try_from(self.ms).unwrap_or(i64::MAX / 4);
        let at = now.max(self.pace.free_at()).max(self.daily.free_at());
        self.ms = u64::try_from(at).unwrap_or(self.ms);
        self.pace.pay(at);
        self.daily.pay(at);
        self.requests += 1;
    }

    fn walk(&mut self, pages: u64, browser: bool) {
        if pages == 0 {
            return;
        }
        self.pay_rest();
        self.wait(self.pick(DWELL_MS));
        if browser {
            self.send();
        }
        for page in 0..pages {
            if page > 0 {
                self.pay_rest();
                self.wait(self.pick(STEP_MS));
            }
            self.send();
            if browser {
                self.send();
            }
            self.sitting += 1;
            if self.sitting >= u64::from(PAGES_PER_SITTING) && self.owed.is_none() {
                self.owed = Some(self.pick(SITTING_PAUSE_MS));
            }
        }
    }

    fn pay_rest(&mut self) {
        if let Some(ms) = self.owed.take() {
            self.wait(ms);
            self.sitting = 0;
        }
    }
}

pub(crate) struct Standing<'a> {
    pub viewer: &'a Viewer,
    pub store: &'a Store,
    pub browser: bool,
    pub budget: &'a BudgetState,
    pub held: Option<EpochMs>,
    pub now: EpochMs,
}

pub(crate) fn gather(
    standing: &Standing<'_>,
    query: &ListQuery,
    kinds: &[ListKind],
) -> Result<Inputs> {
    let pk = match query.target.as_deref() {
        None => Some(standing.viewer.pk),
        Some(typed) => target::known_pk_in(standing.viewer, standing.store, typed)?,
    };
    let conn = standing.store.conn();
    let counters = match pk {
        Some(pk) => accounts::find(conn, pk)?,
        None => None,
    };
    let mut lists = Vec::new();
    for &kind in kinds {
        let Some(pk) = pk else {
            lists.push(Stored {
                kind,
                size: None,
                taken_at: None,
                declared: None,
                resumable: None,
                elsewhere: false,
                limited: None,
            });
            continue;
        };
        let latest = snapshots::latest_complete(conn, pk, kind)?;
        let size = counters
            .as_ref()
            .and_then(|c| c.counter(kind))
            .or_else(|| latest.as_ref().and_then(|s| s.declared_count))
            .or_else(|| latest.as_ref().map(|s| s.member_count));
        lists.push(Stored {
            kind,
            size,
            taken_at: latest.as_ref().and_then(|s| s.taken_at),
            declared: latest.as_ref().and_then(|s| s.declared_count),
            resumable: snapshots::resumable_progress(conn, pk, kind)?,
            elsewhere: snapshots::walked_elsewhere(conn, pk, kind)?,
            limited: snapshots::newest_limited(conn, pk, kind)?,
        });
    }
    let budget = standing.budget;
    let longest_rest = Duration::from_millis(SITTING_PAUSE_MS.1);
    let (into_sitting, rest_owed_ms) = match budget.sitting {
        Some(sitting) => (
            u64::from(sitting.pages_at(standing.now, longest_rest)),
            sitting
                .rest_owed(standing.now)
                .map_or(0, |until| u64::try_from(until - standing.now).unwrap_or(0))
                .min(SITTING_PAUSE_MS.1),
        ),
        None => (0, 0),
    };
    Ok(Inputs {
        typed: query.target.is_some(),
        pk_known: pk.is_some(),
        browser: standing.browser,
        lists,
        refresh: query.refresh,
        no_resume: query.no_resume,
        max_age: query.max_age,
        max_pages: query.max_pages,
        same_day: query.over_budget.is_some(),
        now: standing.now.to_epoch(),
        pace: Bucket::of(&budget.pace, standing.now),
        daily: Bucket::of(&budget.daily, standing.now),
        accounts_left: budget.accounts_left(),
        accounts_ceiling: budget.accounts_ceiling,
        held: standing.held,
        into_sitting,
        rest_owed_ms,
    })
}

pub fn estimate_for(
    secrets: &SessionStore,
    paths: &AccountPaths,
    query: &ListQuery,
    kinds: &[ListKind],
    browser: bool,
) -> Result<(Viewer, Estimate)> {
    let Some(session) = secrets.load()? else {
        return Err(crate::foundations::sentences::no_session());
    };
    if session.ds_user_id != paths.pk() {
        anyhow::bail!(
            "the session stored for account {} is account {}'s; log in again with \
             \"snob login\"",
            paths.pk(),
            session.ds_user_id
        );
    }
    let viewer = Viewer {
        pk: session.ds_user_id,
        username: session.username.clone(),
    };
    let now = snob_core::clock::now_ms();
    let (store, budget) = crate::session::app::standing(paths, now)?;
    let standing = Standing {
        viewer: &viewer,
        store: &store,
        browser,
        budget: &budget,
        held: budget.held_until(now),
        now,
    };
    let estimate = compute(&gather(&standing, query, kinds)?);
    Ok((viewer, estimate))
}

pub fn cost(estimate: &Estimate) -> doc::Cost {
    doc::Cost {
        dry_run: true,
        to_find: estimate.to_find,
        lists: estimate
            .lists
            .iter()
            .map(|list| doc::ListCost {
                list: list.kind,
                fate: list.fate,
                size: list.size,
                taken_at: list.taken_at,
                to_read: list.to_read,
                pages: list.pages.into(),
                requests: list.requests.into(),
                truncated: list.truncated,
                limited: list.limited.map(|limited| doc::Limited {
                    shown: limited.shown,
                    declared: limited.declared,
                    taken_at: limited.taken_at,
                }),
            })
            .collect(),
        requests: estimate.requests.into(),
        accounts: estimate.accounts,
        seconds: estimate.seconds.into(),
        rest_owed_seconds: estimate.rest_owed,
        unknown_pages: estimate.unknown(),
        requests_left: estimate.requests_left,
        accounts_left: estimate.accounts_left,
        pauses: estimate.pauses,
        day_waits: estimate.day_waits,
        sends_now: estimate.held.is_none(),
        cooldown_until: estimate.held.map(|until| until.to_epoch_not_before()),
    }
}

pub fn document(estimate: &Estimate, viewer: &Viewer) -> doc::Estimate {
    doc::Estimate {
        cost: cost(estimate),
        viewer: snob_core::doc::ViewerRef {
            pk: viewer.pk,
            username: viewer.safe_username(),
        },
    }
}

#[derive(Debug, Clone)]
pub struct Priced {
    pub viewer: Viewer,
    pub estimate: Estimate,
}

impl snob_core::doc::Document for Priced {
    const NAME: &'static str = "estimate";
    fn outcome(&self) -> snob_core::outcome::Outcome {
        match self.estimate.held {
            Some(_) => snob_core::outcome::Outcome::RateLimited,
            None => snob_core::outcome::Outcome::Ok,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        snob_core::doc::json(&document(&self.estimate, &self.viewer))
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Priced {
    let taken_at = Epoch::new(1_773_583_200);
    Priced {
        viewer: Viewer {
            pk: snob_core::Pk::new(7),
            username: Some("someone".into()),
        },
        estimate: Estimate {
            to_find: 4,
            lists: vec![
                ListEstimate {
                    kind: ListKind::Followers,
                    fate: Fate::ReusedUnlessMoved,
                    size: Some(600_000),
                    taken_at: Some(taken_at),
                    to_read: 49,
                    pages: (1, 1),
                    requests: (0, 3),
                    truncated: false,
                    limited: Some(snapshots::LimitedCapture {
                        shown: 49,
                        declared: Some(600_000),
                        taken_at,
                    }),
                },
                ListEstimate {
                    kind: ListKind::Following,
                    fate: Fate::Unknown,
                    size: None,
                    taken_at: None,
                    to_read: 0,
                    pages: (1, 1),
                    requests: (3, 4),
                    truncated: false,
                    limited: None,
                },
            ],
            requests: (7, 11),
            accounts: 49,
            seconds: (602, 920),
            requests_left: 180,
            accounts_left: 2_000,
            pauses: false,
            day_waits: 0,
            same_day: false,
            held: Some(EpochMs::new(1_773_590_400_000)),
            rest_owed: 600,
        },
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    let priced: Priced = populated();
    vec![("estimate", priced.to_json())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_priced_estimate_serializes_to_the_contract_shape() {
        use snob_core::doc::Document as _;
        let priced = populated();
        assert_eq!(document(&priced.estimate, &priced.viewer), doc::populated());
        assert_eq!(priced.outcome(), snob_core::outcome::Outcome::RateLimited);
        assert_eq!(samples().len(), 1);
        insta::assert_snapshot!(serde_json::to_string_pretty(&priced.to_json()).unwrap());
    }

    fn at_rest() -> (Bucket, Bucket) {
        let full = |emission: i64, burst: i64| Bucket {
            left: u32::try_from(burst / emission + 1).unwrap_or(u32::MAX),
            free_in_ms: 0,
        };
        (
            full(PACE_EMISSION_MS, PACE_BURST_MS),
            full(DAILY_EMISSION_MS, DAILY_BURST_MS),
        )
    }

    const NOW: Epoch = Epoch::new(1_800_000_000);
    const HOUR: Duration = Duration::from_secs(3600);

    fn stored(kind: ListKind, size: Option<u64>, age: Option<Duration>) -> Stored {
        Stored {
            kind,
            size,
            taken_at: age.map(|age| NOW - age),
            declared: size,
            resumable: None,
            elsewhere: false,
            limited: None,
        }
    }

    fn inputs(typed: bool, browser: bool, lists: Vec<Stored>) -> Inputs {
        let (pace, daily) = at_rest();
        Inputs {
            typed,
            pk_known: true,
            browser,
            lists,
            refresh: false,
            no_resume: false,
            max_age: 24 * HOUR,
            max_pages: None,
            same_day: false,
            now: NOW,
            pace,
            daily,
            accounts_left: 2_000,
            accounts_ceiling: 2_000,
            held: None,
            into_sitting: 0,
            rest_owed_ms: 0,
        }
    }

    #[test]
    fn a_list_to_walk_is_its_pages_and_what_goes_with_them() {
        let list = || vec![stored(ListKind::Followers, Some(120), None)];
        let from_the_browser = compute(&inputs(false, true, list()));
        assert_eq!(from_the_browser.to_find, 0);
        assert_eq!(from_the_browser.lists[0].fate, Fate::Walked);
        assert_eq!(from_the_browser.lists[0].pages, (10, 15));
        assert_eq!(
            from_the_browser.requests,
            (22, 32),
            "1 + 1 + 2 x 10, and 1 + 1 + 2 x 15"
        );
        assert_eq!(from_the_browser.accounts, 120);

        let direct = compute(&inputs(false, false, list()));
        assert_eq!(
            direct.requests,
            (11, 16),
            "the poll and ten to fifteen pages"
        );
    }

    #[test]
    fn a_list_last_shown_in_part_is_priced_as_the_page_it_was_shown() {
        let mut capped = stored(ListKind::Followers, Some(600_000), None);
        capped.limited = Some(snapshots::LimitedCapture {
            shown: 49,
            declared: Some(600_000),
            taken_at: NOW - HOUR,
        });
        let estimate = compute(&inputs(true, true, vec![capped]));
        let list = &estimate.lists[0];
        assert_eq!(list.fate, Fate::Walked);
        assert_eq!(list.pages, (1, 1));
        assert_eq!(list.to_read, 49);
        assert!(!list.truncated);
        assert!(list.limited.is_some());
        assert_eq!(estimate.accounts, 49);
        assert!(!estimate.pauses);

        let whole = compute(&inputs(
            true,
            true,
            vec![stored(ListKind::Followers, Some(600_000), None)],
        ));
        assert!(whole.lists[0].pages.0 > 1);
        assert!(whole.lists[0].limited.is_none());
    }

    #[test]
    fn a_fresh_list_is_a_range_and_a_stale_one_is_a_walk() {
        let fresh = compute(&inputs(
            false,
            true,
            vec![stored(ListKind::Followers, Some(24), Some(HOUR))],
        ));
        assert_eq!(fresh.lists[0].fate, Fate::ReusedUnlessMoved);
        assert_eq!(fresh.requests, (1, 1 + 1 + 2 * 3));
        assert_eq!(fresh.seconds.0, 0, "reused, it takes no time");

        let stale = compute(&inputs(
            false,
            true,
            vec![stored(ListKind::Followers, Some(24), Some(48 * HOUR))],
        ));
        assert_eq!(stale.lists[0].fate, Fate::Walked);
        assert_eq!(stale.requests, (6, 8));

        let mut uncounted = stored(ListKind::Followers, Some(24), Some(HOUR));
        uncounted.declared = None;
        let uncounted = compute(&inputs(false, true, vec![uncounted]));
        assert_eq!(
            uncounted.lists[0].fate,
            Fate::Walked,
            "with no counter stored, the poll cannot match it"
        );

        let mut refreshed = inputs(
            false,
            true,
            vec![stored(ListKind::Followers, Some(24), Some(HOUR))],
        );
        refreshed.refresh = true;
        assert_eq!(compute(&refreshed).lists[0].fate, Fate::Walked);
    }

    #[test]
    fn a_typed_name_costs_its_finding_and_a_crossing_its_second_poll() {
        let both = || {
            vec![
                stored(ListKind::Followers, Some(8), None),
                stored(ListKind::Following, Some(8), None),
            ]
        };
        let crossing = compute(&inputs(true, true, both()));
        assert_eq!(crossing.to_find, 4);
        assert_eq!(crossing.lists[0].requests, (3, 3), "no poll, 1 + 2 x 1");
        assert_eq!(crossing.lists[1].requests, (4, 4), "a poll, 1 + 2 x 1");
        assert_eq!(crossing.requests, (11, 11));

        let mut unknown = inputs(
            true,
            true,
            vec![
                stored(ListKind::Followers, None, None),
                stored(ListKind::Following, None, None),
            ],
        );
        unknown.pk_known = false;
        let unknown = compute(&unknown);
        assert_eq!(unknown.to_find, 5);
        assert!(unknown.lists.iter().all(|l| l.fate == Fate::Unknown));
        assert!(unknown.unknown());
        assert_eq!(
            unknown.lists[1].requests,
            (4, 4),
            "a list never read is walked, so the next one is polled"
        );
    }

    #[test]
    fn what_a_walk_already_has_and_a_page_cap_are_taken_off() {
        let mut list = stored(ListKind::Following, Some(240), None);
        list.resumable = Some(120);
        let resumed = compute(&inputs(false, false, vec![list.clone()]));
        assert_eq!(
            (resumed.lists[0].to_read, resumed.lists[0].pages),
            (120, (10, 15))
        );

        let mut again = inputs(false, false, vec![list.clone()]);
        again.no_resume = true;
        assert_eq!(compute(&again).lists[0].pages, (20, 30));

        let mut capped = inputs(false, false, vec![list.clone()]);
        capped.max_pages = Some(3);
        let capped = compute(&capped);
        assert_eq!(capped.lists[0].pages, (3, 3));
        assert_eq!(capped.accounts, 36);

        let mut none = inputs(false, true, vec![list]);
        none.max_pages = Some(0);
        assert_eq!(compute(&none).requests, (1, 1), "the poll, and no page");
    }

    #[test]
    fn more_than_the_days_accounts_pauses_unless_finished_the_same_day() {
        let big = || vec![stored(ListKind::Followers, Some(5_000), None)];
        let paused = compute(&inputs(false, true, big()));
        assert!(paused.pauses);
        let mut same_day = inputs(false, true, big());
        same_day.same_day = true;
        assert!(!compute(&same_day).pauses);
    }

    #[test]
    fn a_scan_past_the_day_s_accounts_says_how_many_waits_it_takes() {
        let lists = |followers, following| {
            vec![
                stored(ListKind::Followers, Some(followers), None),
                stored(ListKind::Following, Some(following), None),
            ]
        };
        let within = compute(&inputs(false, true, lists(900, 900)));
        assert!(!within.pauses);
        assert_eq!(within.day_waits, 0);

        let past = compute(&inputs(false, true, lists(4_500, 1_000)));
        assert!(past.pauses);
        assert_eq!(past.accounts, 5_500);
        assert_eq!(
            past.day_waits, 2,
            "3,500 past today's 2,000, in days of 2,000"
        );

        let mut pushed_back = inputs(false, true, lists(4_500, 1_000));
        pushed_back.accounts_left = 1_000;
        pushed_back.accounts_ceiling = 1_000;
        assert_eq!(compute(&pushed_back).day_waits, 5);

        let mut same_day = inputs(false, true, lists(4_500, 1_000));
        same_day.same_day = true;
        assert_eq!(compute(&same_day).day_waits, 0);
    }

    #[test]
    fn the_estimate_for_a_front_reads_the_session_and_sends_nothing() {
        use snob_core::Pk;
        use snob_core::session::{Session, SessionOrigin};
        let tmp = tempfile::tempdir().unwrap();
        let paths = crate::store::paths::AppPaths::rooted_at(tmp.path());
        let secrets = crate::store::secrets::SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-estimate-for-{}", std::process::id()));
        let account = paths.account(Pk::new(42));
        let query = ListQuery {
            target: None,
            yes: false,
            refresh: false,
            cache: false,
            max_age: 24 * HOUR,
            no_resume: false,
            max_pages: None,
            over_budget: None,
            walk_at_most_every: None,
        };
        let kinds = [ListKind::Followers, ListKind::Following];
        let store = secrets.session_of(&account);
        let refused = estimate_for(&store, &account, &query, &kinds, true).unwrap_err();
        assert_eq!(
            crate::foundations::exit::from_chain(&refused),
            Some(snob_core::outcome::Outcome::NoSession)
        );

        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        store.save(&session).unwrap();
        let (viewer, estimate) = estimate_for(&store, &account, &query, &kinds, true).unwrap();
        assert_eq!(viewer.pk, Pk::new(42));
        assert_eq!(estimate.lists.len(), 2);
        assert!(estimate.unknown(), "nothing is stored, so nothing is known");
        let (_, without) = estimate_for(&store, &account, &query, &kinds, false).unwrap();
        assert!(
            without.requests.1 < estimate.requests.1,
            "a page adds requests"
        );
        assert!(!account.db_file().exists(), "no database was made");

        let other = paths.account(Pk::new(43));
        let elsewhere = secrets.session_of(&other);
        elsewhere.save(&session).unwrap();
        assert!(estimate_for(&elsewhere, &other, &query, &kinds, true).is_err());
        store.delete().unwrap();
        elsewhere.delete().unwrap();
    }

    #[test]
    fn a_list_walked_elsewhere_stops_the_run() {
        let mut first = stored(ListKind::Followers, Some(500), None);
        first.elsewhere = true;
        let second = stored(ListKind::Following, Some(500), None);
        let refused = compute(&inputs(false, true, vec![first, second]));
        assert_eq!(refused.lists[0].fate, Fate::Refused);
        assert_eq!(refused.lists[1].fate, Fate::NotReached);
        assert_eq!(refused.requests, (1, 1), "the poll, and nothing after");
    }

    #[test]
    fn a_list_past_the_page_cap_is_truncated() {
        let huge = compute(&inputs(
            false,
            false,
            vec![stored(ListKind::Followers, Some(30_000), None)],
        ));
        assert!(huge.truncated());
        assert_eq!(huge.lists[0].pages, (2_000, 2_000));
    }

    #[test]
    fn a_rest_falls_where_the_pacer_puts_it() {
        let seconds = |lists: Vec<Stored>| compute(&inputs(false, false, lists)).seconds;
        let one = seconds(vec![stored(ListKind::Followers, Some(40 * 12), None)]);
        assert!(
            one.0 < 300,
            "forty pages, one sitting that the walk ends on: no rest ({one:?})"
        );
        assert!(
            one.1 >= 900,
            "sixty pages at eight a page: one rest of up to fifteen minutes ({one:?})"
        );

        let crossing = seconds(vec![
            stored(ListKind::Followers, Some(30 * 12), None),
            stored(ListKind::Following, Some(30 * 12), None),
        ]);
        assert!(
            crossing.0 >= 300,
            "sixty pages across two walks rest once: {crossing:?}"
        );
    }

    #[test]
    fn the_estimate_counts_a_rest_already_owed() {
        let one_page = || vec![stored(ListKind::Followers, Some(12), Some(48 * HOUR))];
        let fresh = compute(&inputs(false, false, one_page()));
        assert_eq!(fresh.rest_owed, 0);

        let mut owing = inputs(false, false, one_page());
        owing.rest_owed_ms = 600_000;
        let owing = compute(&owing);
        assert_eq!(owing.rest_owed, 600);
        assert!(
            owing.seconds.0 >= fresh.seconds.0 + 600 && owing.seconds.1 >= fresh.seconds.1 + 600,
            "{owing:?} against {fresh:?}"
        );

        let two_pages = || vec![stored(ListKind::Followers, Some(24), Some(48 * HOUR))];
        let mut far_in = inputs(false, false, two_pages());
        far_in.into_sitting = 39;
        let far_in = compute(&far_in).seconds;
        let near = compute(&inputs(false, false, two_pages())).seconds;
        assert!(far_in.0 >= near.0 + 300, "{far_in:?} against {near:?}");
    }

    #[test]
    fn a_walk_is_timed_from_the_sitting_it_starts_in() {
        let (least, most) = walks_seconds(&[(3, 3)], 0, 0);
        assert_eq!((least, most), (1 + 2, 4 + 2 * 3), "a dwell and two steps");

        assert_eq!(walks_seconds(&[(3, 3)], 0, 60_000), (60 + 3, 60 + 10));
        assert_eq!(
            walks_seconds(&[(2, 2)], 39, 0),
            (1 + 300 + 1, 4 + 900 + 3),
            "the first page fills the sitting, the second waits for the rest"
        );
        assert_eq!(
            walks_seconds(&[(1, 1)], 39, 0),
            (1, 4),
            "a walk that ends on a full sitting leaves the rest owed"
        );
        assert_eq!(
            walks_seconds(&[(0, 0)], 0, 60_000),
            (0, 0),
            "no walk, no rest"
        );
    }

    #[test]
    fn a_spent_day_spaces_the_requests() {
        let list = || vec![stored(ListKind::Followers, Some(12), Some(48 * HOUR))];
        let rested = compute(&inputs(false, false, list())).seconds;
        let mut spent = inputs(false, false, list());
        spent.daily = Bucket {
            left: 0,
            free_in_ms: 600_000,
        };
        let spent = compute(&spent).seconds;
        assert!(spent.0 >= rested.0 + 600, "{spent:?} against {rested:?}");
    }

    fn todays_json(estimate: &Estimate, viewer: &Viewer) -> serde_json::Value {
        use serde_json::json;
        let fate_token = |fate: Fate| match fate {
            Fate::ReusedUnlessMoved => "reused_unless_moved",
            Fate::Walked => "walked",
            Fate::Unknown => "unknown",
            Fate::Refused => "refused",
            Fate::NotReached => "not_reached",
        };
        let lists: Vec<serde_json::Value> = estimate
            .lists
            .iter()
            .map(|list| {
                json!({
                    "list": list.kind.as_str(),
                    "fate": fate_token(list.fate),
                    "size": list.size,
                    "taken_at": list.taken_at,
                    "to_read": list.to_read,
                    "pages": { "least": list.pages.0, "most": list.pages.1 },
                    "requests": { "least": list.requests.0, "most": list.requests.1 },
                    "truncated": list.truncated,
                    "limited": list.limited.map(|limited| json!({
                        "shown": limited.shown,
                        "declared": limited.declared,
                        "taken_at": limited.taken_at,
                    })),
                })
            })
            .collect();
        let mut out = json!({
            "dry_run": true,
            "to_find": estimate.to_find,
            "lists": lists,
            "requests": { "least": estimate.requests.0, "most": estimate.requests.1 },
            "accounts": estimate.accounts,
            "seconds": { "least": estimate.seconds.0, "most": estimate.seconds.1 },
            "rest_owed_seconds": estimate.rest_owed,
            "unknown_pages": estimate.unknown(),
            "requests_left": estimate.requests_left,
            "accounts_left": estimate.accounts_left,
            "pauses": estimate.pauses,
            "day_waits": estimate.day_waits,
            "sends_now": estimate.held.is_none(),
            "cooldown_until": estimate.held.map(|until| until.to_epoch_not_before()),
        });
        out["viewer"] = viewer.json();
        out
    }

    #[test]
    fn the_document_is_the_dry_run_each_front_printed() {
        let viewer = Viewer {
            pk: snob_core::Pk::new(42),
            username: Some(format!("me{}", '\x1b')),
        };
        let mut limited = stored(ListKind::Followers, Some(600_000), Some(HOUR));
        limited.limited = Some(snapshots::LimitedCapture {
            shown: 49,
            declared: Some(600_000),
            taken_at: NOW - HOUR,
        });
        let mut elsewhere = stored(ListKind::Followers, Some(500), None);
        elsewhere.elsewhere = true;
        let mut held = inputs(
            true,
            true,
            vec![limited, stored(ListKind::Following, None, None)],
        );
        held.held = Some(EpochMs::new(1_800_003_600_500));
        held.rest_owed_ms = 120_000;
        for inputs in [
            held,
            inputs(
                false,
                false,
                vec![stored(ListKind::Following, Some(240), Some(2 * HOUR))],
            ),
            inputs(
                false,
                true,
                vec![elsewhere, stored(ListKind::Following, Some(500), None)],
            ),
            inputs(
                false,
                false,
                vec![stored(ListKind::Followers, Some(30_000), None)],
            ),
        ] {
            let estimate = compute(&inputs);
            let document = document(&estimate, &viewer);
            assert_eq!(
                snob_core::doc::Document::to_json(&document),
                todays_json(&estimate, &viewer)
            );
            assert_eq!(
                document.cost.cooldown_until.is_some(),
                estimate.held.is_some()
            );
        }
    }

    #[test]
    fn a_rewalk_costs_its_finding_its_walks_and_a_second_poll() {
        assert_eq!(rewalk_requests(true, true, &[24]), 4 + 5);
        assert_eq!(rewalk_requests(true, false, &[24, 24]), 5 + 5 + 5 + 1);
        assert_eq!(rewalk_requests(false, true, &[24]), 1 + 2);
    }
}
