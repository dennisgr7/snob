//! What a list command would cost, worked out from what is stored here and sent
//! nowhere: `--dry-run`.
//!
//! **The time is the pacer's, run forward on paper.**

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

/// One list as stored, the inputs of its estimate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub kind: ListKind,
    /// How many accounts it holds, as its counter last said or as its last
    /// walk found. `None` when it was never read here.
    pub size: Option<u64>,
    /// When its last complete walk finished.
    pub taken_at: Option<Epoch>,
    /// What the counter said when that walk was made, which the next run's
    /// counter is compared with: a list stored without one is walked again
    /// however fresh it is (`freshness::is_still_good`).
    pub declared: Option<u64>,
    /// What an interrupted walk the next run would continue has stored.
    pub resumable: Option<u64>,
    /// Whether another process is walking it right now.
    pub elsewhere: bool,
    /// What its newest finished walk was shown, when Instagram said there
    /// that it shows only part of the list (`snapshots::newest_limited`).
    pub limited: Option<snapshots::LimitedCapture>,
}

/// A bucket as it stands: how many it lets through now, and when the next
/// goes once none is left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    pub left: u32,
    /// Milliseconds from now until it lets one through, while `left` is 0.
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

/// Everything [`compute`] needs.
#[derive(Debug, Clone)]
pub struct Inputs {
    /// A name was typed, the viewer's own included: the account is found by its
    /// profile, whose answer carries the counters, so the first list is not
    /// polled.
    pub typed: bool,
    /// Whether the account's id is known here; finding it costs one more.
    pub pk_known: bool,
    /// Whether requests go out from the browser, which adds a navigation
    /// before a list and a `show_many` after each page.
    pub browser: bool,
    /// In the order the command walks them.
    pub lists: Vec<Stored>,
    pub refresh: bool,
    pub no_resume: bool,
    pub max_age: Duration,
    pub max_pages: Option<u32>,
    pub same_day: bool,
    pub now: Epoch,
    /// The two buckets every request pays.
    pub pace: Bucket,
    pub daily: Bucket,
    pub accounts_left: u64,
    /// The day's ceiling on accounts in force now
    /// (`snob_core::budget::accounts_per_day`).
    pub accounts_ceiling: u64,
    pub held: Option<EpochMs>,
    /// Pages already in the account's sitting, which fill it sooner.
    pub into_sitting: u64,
    /// Milliseconds left of a rest the sitting already owes, paid before the
    /// first page; 0 when none is.
    pub rest_owed_ms: u64,
}

/// What would happen to one list, with its token (`Fate::token`).
pub use snob_core::doc::estimate::Fate;

/// One list's estimate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEstimate {
    pub kind: ListKind,
    pub fate: Fate,
    pub size: Option<u64>,
    pub taken_at: Option<Epoch>,
    /// Accounts a walk would read: the size, less what a walk to resume has.
    pub to_read: u64,
    /// The fewest and the most pages a walk of it takes.
    pub pages: (u64, u64),
    /// The fewest and the most requests it could take, its poll included.
    pub requests: (u64, u64),
    /// Past [`HARD_PAGE_CAP`] pages: the walk stops there as truncated, and a
    /// crossing refuses it.
    pub truncated: bool,
    /// Instagram said, when it was last walked, that it shows only part of
    /// it: **priced as the one page it was shown then**, never as the whole
    /// declared size, which no walk reaches.
    pub limited: Option<snapshots::LimitedCapture>,
}

/// The whole command's estimate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Estimate {
    /// Requests to find the account and open its profile, before any list.
    pub to_find: u64,
    pub lists: Vec<ListEstimate>,
    pub requests: (u64, u64),
    /// The most accounts it would read.
    pub accounts: u64,
    /// Seconds, the shortest and the longest, of the requests and the walks;
    /// a pause for the day's accounts is not in it.
    pub seconds: (u64, u64),
    /// What the day's bucket has left now.
    pub requests_left: u64,
    pub accounts_left: u64,
    /// Whether it would pause for the day's accounts, which `--same-day`
    /// overrides.
    pub pauses: bool,
    /// About how many times it waits for the day's accounts, when it
    /// pauses: what is past today's left, in days' ceilings. **About**: the
    /// day's accounts are a rolling 24 hours. 0 when it does not pause.
    pub day_waits: u64,
    pub same_day: bool,
    pub held: Option<EpochMs>,
    /// Seconds left of a rest the sitting already owes, which the time
    /// counts when a page is walked; 0 when none is.
    pub rest_owed: u64,
}

impl Estimate {
    /// Whether a list of unknown size is in it, whose pages past the first
    /// are not counted.
    pub fn unknown(&self) -> bool {
        self.lists.iter().any(|list| list.fate == Fate::Unknown)
    }

    /// Whether a list in it would stop as truncated.
    pub fn truncated(&self) -> bool {
        self.lists.iter().any(|list| list.truncated)
    }
}

/// What finding an account by its name costs, before any list: from the
/// browser its profile, the query and the three reads the app sends beside it
/// (`IgClient::profile_burst`), plus the name's lookup when its id is not
/// known here; without it, one read either way.
pub fn finding(browser: bool, pk_known: bool) -> u64 {
    match (browser, pk_known) {
        (true, true) => 4,
        (true, false) => 5,
        (false, _) => 1,
    }
}

/// About how many requests walking lists of these `sizes` takes, of an account
/// found by its name: its finding, then each walk, every list after the first
/// polled again since the first one's walk began an action.
pub fn rewalk_requests(browser: bool, pk_known: bool, sizes: &[u64]) -> u64 {
    let walks: u64 = sizes
        .iter()
        .map(|&size| walk::requests_to_walk(size, browser))
        .sum();
    finding(browser, pk_known) + walks + sizes.len().saturating_sub(1) as u64
}

/// The arithmetic.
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

/// The time the pace alone gives walks one after the other in seconds, as a
/// crossing reads its two lists: each its dwell, and the sitting carried from
/// one to the next, since it is the account's.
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

/// What each list would be, before anything is timed.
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
        // A list last shown in part is likely shown the same part again: one
        // page (`pager::Limited` ends a walk on it).
        let to_read = match stored.limited {
            Some(limited) if matches!(fate, Fate::Walked | Fate::ReusedUnlessMoved) => {
                limited.shown
            }
            _ => to_read,
        };
        let (pages, truncated) = match fate {
            // At least the first page; the rest is not known.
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

/// Which end of the range a run works out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    /// A fresh list reused, the fewest pages, the shortest waits.
    Least,
    /// A fresh list walked, the most pages, the longest waits.
    Most,
}

/// One bucket of the request budget, run forward: GCRA, as `rate_budget.rs`
/// decides a request.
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

    /// A bucket that never makes a request wait, for the pace alone.
    const FREE: Self = Self {
        tat: 0,
        emission: 0,
        burst: 0,
    };
}

/// The command, run on paper: the requests it sends, in order, each paid
/// from both buckets, and the waits between them.
struct Run {
    scenario: Scenario,
    ms: u64,
    pace: Gcra,
    daily: Gcra,
    /// Pages walked since the last rest, across walks and runs, as the
    /// pacer counts.
    sitting: u64,
    /// Milliseconds of a rest owed and not yet paid, which the next page
    /// pays first.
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
        // Whether a list before this one was walked, which begins an action
        // and makes the next list's counters a request again.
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
                    // A page Instagram limits holds what it shows, past a
                    // page's worth (49 to a request for 12 on 2026-11-21).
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

    /// A run of nothing but walks, whose requests no bucket holds up.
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

    /// One of the two ends of a pace range.
    fn pick(&self, (least, most): (u64, u64)) -> u64 {
        match self.scenario {
            Scenario::Least => least,
            Scenario::Most => most,
        }
    }

    fn wait(&mut self, ms: u64) {
        self.ms += ms;
    }

    /// One request, sent once both buckets let it through.
    fn send(&mut self) {
        let now = i64::try_from(self.ms).unwrap_or(i64::MAX / 4);
        let at = now.max(self.pace.free_at()).max(self.daily.free_at());
        self.ms = u64::try_from(at).unwrap_or(self.ms);
        self.pace.pay(at);
        self.daily.pay(at);
        self.requests += 1;
    }

    /// A walk of `pages`, as the pager makes it: a rest owed paid first, the
    /// dwell, the navigation from the browser, then each page (and its
    /// `show_many`) a step apart, with the rest a full sitting owes paid before
    /// the page after it.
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

    /// The rest owed, if one is, and a new sitting after it.
    fn pay_rest(&mut self) {
        if let Some(ms) = self.owed.take() {
            self.wait(ms);
            self.sitting = 0;
        }
    }
}

/// What the command stands on now, read and not charged.
pub(crate) struct Standing<'a> {
    pub viewer: &'a Viewer,
    pub store: &'a Store,
    /// Whether requests would go out from the browser.
    pub browser: bool,
    pub budget: &'a BudgetState,
    pub held: Option<EpochMs>,
    pub now: EpochMs,
}

/// Reads [`Inputs`] for `query` and the lists `kinds`, in order, out of the
/// store and the budget. Sends nothing and writes nothing.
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

/// What walking `kinds` for `query` would cost, out of what is stored here
/// and the session, **sending nothing and writing nothing**: what `--dry-run`
/// prints, what a job is started with, and what the app's scan says before
/// its question. `browser` is whether the run would send through a page
/// (`snob_ig::client::page::a_client_would_use_a_page`), passed in because a
/// process that has not opened an `Acting` has no page factory installed.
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
    // An account that has never sent anything has no database, and its
    // budget is at rest: read over an empty one rather than making its file.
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

/// The cost as its document says it, without the viewer: what a job is
/// started with and keeps in its file.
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

/// The dry run's document, as every front prints or answers it: the cost,
/// and `viewer`, the account it was priced as.
pub fn document(estimate: &Estimate, viewer: &Viewer) -> doc::Estimate {
    doc::Estimate {
        cost: cost(estimate),
        viewer: snob_core::doc::ViewerRef {
            pk: viewer.pk,
            username: viewer.safe_username(),
        },
    }
}

/// A dry run as a front is handed it: the estimate, and the account it was
/// priced as.
#[derive(Debug, Clone)]
pub struct Priced {
    pub viewer: Viewer,
    pub estimate: Estimate,
}

impl snob_core::doc::Document for Priced {
    const NAME: &'static str = "estimate";
    /// In a cooldown the dry run still answers, and says a run now would
    /// be refused.
    fn outcome(&self) -> crate::foundations::exit::ExitCode {
        match self.estimate.held {
            Some(_) => crate::foundations::exit::ExitCode::RateLimited,
            None => crate::foundations::exit::ExitCode::Ok,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        snob_core::doc::json(&document(&self.estimate, &self.viewer))
    }
}

/// The estimate document's own sample (`doc::populated`), as the engine
/// holds it.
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

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`,
/// this engine value's included.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    use snob_core::doc::Document as _;
    let priced: Priced = populated();
    vec![("estimate", priced.to_json())]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The engine's value prints the estimate document, and its sample is
    /// the document's own, field for field, so the two cannot drift apart.
    #[test]
    fn a_priced_estimate_serializes_to_the_contract_shape() {
        use snob_core::doc::Document as _;
        let priced = populated();
        assert_eq!(document(&priced.estimate, &priced.viewer), doc::populated());
        assert_eq!(
            priced.outcome(),
            crate::foundations::exit::ExitCode::RateLimited
        );
        assert_eq!(samples().len(), 1);
        insta::assert_snapshot!(serde_json::to_string_pretty(&priced.to_json()).unwrap());
    }

    /// The budget of an account with nothing spent: both buckets at rest.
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

    /// Your own list, never walked: one poll, a navigation and two requests
    /// a page from the browser; one a page and the poll without it. At eight
    /// accounts a page it is half as many pages again.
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

    /// A list Instagram last showed only part of is priced as the one page it
    /// was shown, never as a walk of the whole size it declares, and no
    /// pause for the day is promised for it.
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

    /// A fresh list is one request if nothing moved and a walk if it did; a
    /// stale one, one stored with no counter to compare, or `--refresh`, is
    /// a walk for certain.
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

    /// A typed name costs its finding, which carries the first list's
    /// counter; the second list is polled again only if the first was walked.
    /// The viewer's own name typed is found the same way.
    #[test]
    fn a_typed_name_costs_its_finding_and_a_crossing_its_second_poll() {
        // Eight each: one page however few a page brings back.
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

    /// A walk left to resume is what is left of it; `--no-resume` is the
    /// whole list; `--max-pages` caps the pages, and none sends nothing.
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

    /// More than the day's accounts pauses, unless `--same-day`.
    #[test]
    fn more_than_the_days_accounts_pauses_unless_finished_the_same_day() {
        let big = || vec![stored(ListKind::Followers, Some(5_000), None)];
        let paused = compute(&inputs(false, true, big()));
        assert!(paused.pauses);
        let mut same_day = inputs(false, true, big());
        same_day.same_day = true;
        assert!(!compute(&same_day).pauses);
    }

    /// What is past today's accounts is waited for in days' ceilings, of
    /// the ceiling in force: half of it for a week after a push-back.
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
            Some(crate::foundations::exit::ExitCode::NoSession)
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

        // A session stored under another account's directory is refused.
        let other = paths.account(Pk::new(43));
        let elsewhere = secrets.session_of(&other);
        elsewhere.save(&session).unwrap();
        assert!(estimate_for(&elsewhere, &other, &query, &kinds, true).is_err());
        store.delete().unwrap();
        elsewhere.delete().unwrap();
    }

    /// Another process walking the list: a run spends its poll and stops,
    /// and the list after it is never reached.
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

    /// Past the hard page cap a walk is truncated.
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

    /// A sitting rests between sittings and not after the last, and the
    /// sitting is the account's: a second walk carries on the first one's.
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

        // Two lists of thirty pages each: a rest inside the second walk.
        let crossing = seconds(vec![
            stored(ListKind::Followers, Some(30 * 12), None),
            stored(ListKind::Following, Some(30 * 12), None),
        ]);
        assert!(
            crossing.0 >= 300,
            "sixty pages across two walks rest once: {crossing:?}"
        );
    }

    /// The sitting stored for the account is where the run starts: a rest
    /// it already owes comes before the first page, even of a walk of one
    /// page, and pages already in it fill it sooner.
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

        // Thirty-nine pages in, the fortieth fills the sitting, and the
        // forty-first waits for its rest.
        let two_pages = || vec![stored(ListKind::Followers, Some(24), Some(48 * HOUR))];
        let mut far_in = inputs(false, false, two_pages());
        far_in.into_sitting = 39;
        let far_in = compute(&far_in).seconds;
        let near = compute(&inputs(false, false, two_pages())).seconds;
        assert!(far_in.0 >= near.0 + 300, "{far_in:?} against {near:?}");
    }

    /// The pace alone, for a walk under way: its dwell and steps, a rest
    /// owed paid first, and one for every sitting it fills before its last
    /// page.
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

    /// The day's bucket moves the time once it runs out.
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

    /// `snob ... --dry-run --format json` as `commands/dry_run.rs::as_json`
    /// builds it by hand, copied whole, MCP's copy being the same.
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

    /// The document is the dry run each front printed, key for key and
    /// value for value: a list walked, reused, never read, refused, not
    /// reached, last shown in part, in a cooldown and out of one.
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

    /// Re-walking as another account counts as the estimate counts.
    #[test]
    fn a_rewalk_costs_its_finding_its_walks_and_a_second_poll() {
        assert_eq!(rewalk_requests(true, true, &[24]), 4 + 5);
        assert_eq!(rewalk_requests(true, false, &[24, 24]), 5 + 5 + 5 + 1);
        assert_eq!(rewalk_requests(false, true, &[24]), 1 + 2);
    }
}
