pub mod check;
pub mod delivery;
pub mod payload;
pub mod posts;
pub mod preflight;
pub mod run;
pub mod schedule;
pub mod scheduled;
pub mod status;
pub mod stored;
#[cfg(test)]
mod test_fixtures;
mod tick;
pub mod watched;
pub mod webhook;

use crate::store::db::{accounts, snapshots, users, watch as store};
use anyhow::Result;
use snob_core::model::{ListKind, StopReason};
use snob_core::watch::{Basis, Changes, ListDiff, Rename};
use snob_core::{Epoch, Pk};

use self::posts::{PostsReport, PostsSkipped};
use crate::actions::lists::{self, ListOutcome, ListQuery, Provenance, target};
use crate::session::app::{Acting, Viewer};
use snob_core::outcome::Outcome;

use stored::compare;
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub use stored::record_from_store;
pub use stored::{Unreported, from_store, unreported};
#[cfg(test)]
use tick::refusal;
use tick::refused_outcome;
pub use tick::tick;

#[derive(Debug, Clone)]
pub struct ListReport {
    pub kind: ListKind,
    pub basis: Basis,
    pub since: Option<Epoch>,
    pub until: Epoch,
    pub diff: ListDiff,
    pub total: usize,
}

impl ListReport {
    pub fn verified(&self) -> bool {
        matches!(self.basis, Basis::Compare { .. } | Basis::Unchanged { .. })
    }
}

#[derive(Debug, Clone)]
pub struct WatchReport {
    pub account_pk: Pk,
    pub username: Option<String>,
    pub is_self: bool,
    pub followers: Option<ListReport>,
    pub following: Option<ListReport>,
    pub renamed: Vec<Rename>,
    pub posts: Option<PostsReport>,
}

impl WatchReport {
    pub fn has_changes(&self) -> bool {
        self.change_count() > 0
    }

    pub fn change_count(&self) -> usize {
        self.list_change_count() + self.new_posts()
    }

    pub fn list_change_count(&self) -> usize {
        let of = |kind| self.report(kind).map_or(0, |r| r.diff.len());
        of(ListKind::Followers) + of(ListKind::Following) + self.renamed.len()
    }

    pub fn new_posts(&self) -> usize {
        self.posts.as_ref().map_or(0, |posts| posts.news.len())
    }

    pub fn changes(&self) -> Changes {
        Changes {
            followers: self.diff_of(ListKind::Followers),
            following: self.diff_of(ListKind::Following),
            renamed: self.renamed.clone(),
        }
    }

    fn diff_of(&self, kind: ListKind) -> ListDiff {
        self.report(kind)
            .map(|r| r.diff.clone())
            .unwrap_or_default()
    }

    pub fn report(&self, kind: ListKind) -> Option<&ListReport> {
        match kind {
            ListKind::Followers => self.followers.as_ref(),
            ListKind::Following => self.following.as_ref(),
        }
    }
}

const REUSE_WINDOW: std::time::Duration = lists::DEFAULT_MAX_AGE;

#[derive(Debug, Clone)]
pub struct Watched {
    viewer: Option<Pk>,
    target: Option<String>,
    consent: Option<Consent>,
    lists: bool,
    posts: Option<PostsWatch>,
    only: snob_core::automation::Filters,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostsWatch {
    pub save_to: Option<std::path::PathBuf>,
    pub quality: Option<crate::store::config::VideoQuality>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Consent;

impl Watched {
    pub fn own() -> Self {
        Self {
            viewer: None,
            target: None,
            consent: None,
            lists: true,
            posts: None,
            only: snob_core::automation::Filters::default(),
        }
    }

    pub fn asking(username: String) -> Self {
        Self {
            viewer: None,
            target: Some(username),
            consent: None,
            lists: true,
            posts: None,
            only: snob_core::automation::Filters::default(),
        }
    }

    pub fn consented(username: String, consent: Consent) -> Self {
        Self {
            viewer: None,
            target: Some(username),
            consent: Some(consent),
            lists: true,
            posts: None,
            only: snob_core::automation::Filters::default(),
        }
    }

    #[must_use]
    pub fn read_as(self, viewer: Option<Pk>) -> Self {
        Self { viewer, ..self }
    }

    #[must_use]
    pub fn watching(self, lists: bool, posts: Option<PostsWatch>) -> Self {
        Self {
            lists,
            posts,
            ..self
        }
    }

    #[must_use]
    pub fn filtered(self, only: snob_core::automation::Filters) -> Self {
        Self { only, ..self }
    }

    pub fn only(&self) -> &snob_core::automation::Filters {
        &self.only
    }

    pub fn lists(&self) -> bool {
        self.lists
    }

    pub fn posts(&self) -> Option<&PostsWatch> {
        self.posts.as_ref()
    }

    pub fn viewer(&self) -> Option<Pk> {
        self.viewer
    }

    pub fn name(&self) -> Option<&str> {
        self.target.as_deref()
    }

    pub fn may_run_unattended(&self) -> bool {
        self.target.is_none() || self.consent.is_some() || !self.lists
    }

    fn list_args(&self) -> ListQuery {
        ListQuery {
            target: self.target.clone(),
            yes: self.consent.is_some(),
            refresh: false,
            cache: false,
            max_age: REUSE_WINDOW,
            no_resume: false,
            max_pages: None,
            over_budget: Some(snob_ig::pager::OverBudget::Pause),
            walk_at_most_every: Some(REUSE_WINDOW),
        }
    }
}

pub fn group_by_viewer(watched: &[Watched]) -> Vec<(Option<Pk>, Vec<Watched>)> {
    let mut groups: Vec<(Option<Pk>, Vec<Watched>)> = Vec::new();
    for entry in watched {
        match groups
            .iter_mut()
            .find(|(viewer, _)| *viewer == entry.viewer)
        {
            Some((_, group)) => group.push(entry.clone()),
            None => groups.push((entry.viewer, vec![entry.clone()])),
        }
    }
    groups
}

#[derive(Debug, Clone)]
pub struct TickList {
    pub kind: ListKind,
    pub skipped: Option<Skipped>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunTiming {
    pub due_at: Option<Epoch>,
    pub began_at: Epoch,
    pub ended_at: Option<Epoch>,
    pub allowed: std::time::Duration,
}

pub const LATE_AFTER: std::time::Duration = std::time::Duration::from_secs(30 * 60);

impl RunTiming {
    pub fn by_hand(began_at: Epoch) -> Self {
        Self {
            due_at: None,
            began_at,
            ended_at: None,
            allowed: std::time::Duration::ZERO,
        }
    }

    pub fn due(due_at: Option<Epoch>, began_at: Epoch, allowed: std::time::Duration) -> Self {
        Self {
            due_at,
            began_at,
            ended_at: None,
            allowed,
        }
    }

    pub fn late_by(&self) -> Option<i64> {
        self.due_at.map(|due| (self.began_at - due).max(0))
    }

    pub fn late(&self) -> bool {
        let allowed = LATE_AFTER.saturating_add(self.allowed).as_secs();
        let allowed = i64::try_from(allowed).unwrap_or(i64::MAX);
        self.late_by().is_some_and(|late| late > allowed)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickPosts {
    pub skipped: Option<PostsSkipped>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skipped {
    NobodyLooked(Provenance),
    Incomplete(StopReason, Option<Outcome>),
    Limited(crate::actions::lists::Limited),
}

#[derive(Debug)]
pub struct TickReport {
    pub viewer: Viewer,
    pub report: WatchReport,
    pub requests: u32,
    pub lists: Vec<TickList>,
    pub posts: Option<TickPosts>,
    pub timing: Option<RunTiming>,
    pub read_posts: Vec<crate::actions::posts::Post>,
    posts_commit: Option<crate::store::db::watch_posts::Commit>,
    committable: Vec<(ListKind, i64)>,
    at: Epoch,
    rename_cursor: Option<i64>,
    renames_sent: Vec<i64>,
}

pub fn commit(
    app: &mut Acting,
    tick: &TickReport,
    delivery: Option<store::Queued<'_>>,
) -> Result<Option<i64>> {
    let queued: Vec<store::Queued<'_>> = delivery.into_iter().collect();
    Ok(commit_all(app, tick, &queued)?.pop())
}

pub fn commit_all(
    app: &mut Acting,
    tick: &TickReport,
    deliveries: &[store::Queued<'_>],
) -> Result<Vec<i64>> {
    let pk = tick.report.account_pk;
    let at = tick.at;
    let (_, db, _) = app.parts();

    let queued = store::commit_report_all(
        db,
        pk,
        &tick.committable,
        at,
        tick.rename_cursor,
        &tick.renames_sent,
        tick.posts_commit.as_ref(),
        deliveries,
    )?;

    let record = store::record_run(
        db.conn(),
        &store::Run {
            account_pk: pk,
            started_at: at,
            finished_at: Some(snob_core::clock::now()),
            requests: tick.requests,
            outcome: Some(tick.outcome().into()),
            changes: tick.report.change_count() as u32,
            posts_skipped: tick
                .posts_skipped()
                .map(|skipped| skipped.as_str().to_string()),
            due_at: tick.timing.and_then(|timing| timing.due_at),
            began_at: tick.timing.map(|timing| timing.began_at),
        },
    );
    if let Err(e) = record {
        tracing::warn!(error = %e, "the run could not be recorded");
    }

    Ok(queued)
}

impl TickReport {
    #[must_use]
    pub fn narrowed(&self, only: &snob_core::automation::Filters) -> Self {
        let mut report = self.report.clone();
        for list in [report.followers.as_mut(), report.following.as_mut()]
            .into_iter()
            .flatten()
        {
            list.diff.gained = only.apply(std::mem::take(&mut list.diff.gained));
            list.diff.lost = only.apply(std::mem::take(&mut list.diff.lost));
        }
        Self {
            viewer: self.viewer.clone(),
            report,
            requests: self.requests,
            lists: self.lists.clone(),
            posts: self.posts,
            timing: self.timing,
            read_posts: Vec::new(),
            posts_commit: None,
            committable: Vec::new(),
            at: self.at,
            rename_cursor: None,
            renames_sent: Vec::new(),
        }
    }

    #[cfg(any(test, feature = "fixtures"))]
    #[doc(hidden)]
    pub fn for_test(report: WatchReport, requests: u32, at: Epoch) -> Self {
        Self {
            viewer: Viewer {
                pk: report.account_pk,
                username: report.username.clone(),
            },
            report,
            requests,
            lists: Vec::new(),
            posts: None,
            timing: None,
            read_posts: Vec::new(),
            posts_commit: None,
            committable: Vec::new(),
            at,
            rename_cursor: None,
            renames_sent: Vec::new(),
        }
    }

    pub fn at(&self) -> Epoch {
        self.at
    }

    pub fn looked(&self) -> bool {
        self.lists.iter().any(|l| l.skipped.is_none())
            || self.posts.is_some_and(|posts| posts.skipped.is_none())
    }

    pub fn posts_skipped(&self) -> Option<PostsSkipped> {
        self.posts.and_then(|posts| posts.skipped)
    }

    pub fn record_saves(
        &mut self,
        done: Vec<snob_ig::shortcode::MediaPk>,
        saved: Vec<posts::SavedPost>,
    ) {
        if let Some(commit) = &mut self.posts_commit {
            commit.saved.extend(done.into_iter().map(|pk| pk.get()));
        }
        if let Some(posts) = &mut self.report.posts {
            posts.saved = saved;
        }
    }

    pub fn outcome(&self) -> Outcome {
        if self.looked() {
            return Outcome::Ok;
        }
        if self.lists.is_empty() && self.posts_skipped() == Some(PostsSkipped::ReadRecently) {
            return Outcome::Ok;
        }
        refused_outcome(&self.lists, self.posts_skipped())
    }
}

struct Compared {
    report: WatchReport,
    marks: Vec<(ListKind, i64)>,
    rename_cursor: Option<i64>,
    renames_sent: Vec<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(provenance: Provenance, reason: StopReason) -> ListOutcome {
        ListOutcome {
            requests: 0,
            started_at: Epoch::new(1_000),
            taken_at: Epoch::new(1_100),
            account_pk: Pk::new(42),
            snapshot_id: 7,
            ..ListOutcome::for_test(provenance, reason)
        }
    }

    #[test]
    fn an_unchanged_capture_outlives_the_gap_to_the_next_run() {
        assert_eq!(REUSE_WINDOW, std::time::Duration::from_secs(24 * 3600));
        assert_eq!(
            watched_own_max_age(),
            REUSE_WINDOW,
            "the tick is what reads it"
        );

        let every = std::time::Duration::from_secs(6 * 3600);
        let schedule = snob_core::watch::schedule::Schedule::every(every).unwrap();
        let pace = snob_ig::pace::Pace::default();
        let accounts = snob_core::budget::accounts_per_day(None, snob_core::clock::EpochMs::new(0));
        let pages = u64::from(accounts.div_ceil(pace.per_page));
        let rests = pages / u64::from(pace.pages_per_sitting);
        let longest_walk = std::time::Duration::from_millis(
            pace.dwell_ms.1 + pages * pace.step_ms.1 + rests * pace.sitting_pause_ms.1,
        );
        let worst_gap = every + schedule.jitter() + longest_walk;
        assert!(
            REUSE_WINDOW > worst_gap,
            "a capture taken on one run has to still be servable on the next: {worst_gap:?}"
        );
    }

    fn watched_own_max_age() -> std::time::Duration {
        Watched::own().list_args().max_age
    }

    #[test]
    fn a_walk_that_came_back_short_is_refused_as_incomplete() {
        for reason in [
            StopReason::RateLimit,
            StopReason::Truncated,
            StopReason::Canceled,
            StopReason::PageLimit,
            StopReason::Network,
            StopReason::SessionInvalid,
        ] {
            assert!(
                matches!(
                    refusal(&outcome(Provenance::Walked, reason)),
                    Some(Skipped::Incomplete(got, _)) if got == reason
                ),
                "a walk that ended {reason:?} was accepted as a basis for comparison"
            );
        }

        assert!(matches!(
            refusal(&outcome(Provenance::Cooldown, StopReason::Completed)),
            Some(Skipped::NobodyLooked(Provenance::Cooldown))
        ));

        assert!(
            refusal(&outcome(Provenance::Walked, StopReason::Completed)).is_none(),
            "a complete walk this run made is exactly what may be compared"
        );
    }

    #[test]
    fn a_list_instagram_limits_is_refused_as_limited_not_as_incomplete() {
        let limited = lists::Limited {
            shown: 49,
            declared: Some(60),
        };
        let capped = ListOutcome {
            limited: Some(limited),
            ..outcome(Provenance::Walked, StopReason::Truncated)
        };
        assert_eq!(refusal(&capped), Some(Skipped::Limited(limited)));

        let lists = [TickList {
            kind: ListKind::Followers,
            skipped: refusal(&capped),
        }];
        assert_eq!(
            refused_outcome(&lists, None),
            crate::foundations::exit::from_stop_reason(StopReason::Truncated)
        );
        assert_eq!(refused_outcome(&lists, None), Outcome::Error);
    }

    #[test]
    fn a_run_whose_lists_all_came_back_short_does_not_exit_zero() {
        let report = WatchReport {
            account_pk: Pk::new(42),
            username: None,
            is_self: true,
            followers: None,
            following: None,
            renamed: Vec::new(),
            posts: None,
        };
        let mut tick = TickReport::for_test(report, 1, Epoch::default());
        tick.lists = vec![TickList {
            kind: ListKind::Followers,
            skipped: Some(Skipped::Incomplete(
                StopReason::RateLimit,
                Some(Outcome::RateLimited),
            )),
        }];

        assert!(!tick.looked());
        assert_eq!(
            tick.outcome(),
            crate::foundations::exit::from_stop_reason(StopReason::RateLimit)
        );
    }

    #[test]
    fn a_run_is_late_past_half_an_hour_beyond_its_jitter() {
        let due = Epoch::new(1_700_000_000);
        let minutes = |n: u64| std::time::Duration::from_secs(n * 60);
        let on_time = RunTiming::due(Some(due), due + minutes(29), std::time::Duration::ZERO);
        assert_eq!(on_time.late_by(), Some(29 * 60));
        assert!(!on_time.late(), "a timer's quarter of an hour, and some");
        let late = RunTiming::due(Some(due), due + minutes(31), std::time::Duration::ZERO);
        assert!(late.late());
        let jittered = RunTiming::due(Some(due), due + minutes(40), minutes(15));
        assert!(
            !jittered.late(),
            "the jitter the loop rolled is no lateness"
        );
        assert!(!RunTiming::by_hand(due + minutes(600)).late());
        assert_eq!(RunTiming::by_hand(due).late_by(), None);
        let early = RunTiming::due(Some(due), due - minutes(1), std::time::Duration::ZERO);
        assert_eq!(early.late_by(), Some(0));
    }

    #[test]
    fn a_challenge_keeps_its_own_code_through_a_tick() {
        let short = |said| {
            let report = WatchReport {
                account_pk: Pk::new(42),
                username: None,
                is_self: true,
                followers: None,
                following: None,
                renamed: Vec::new(),
                posts: None,
            };
            let mut tick = TickReport::for_test(report, 1, Epoch::default());
            tick.lists = vec![TickList {
                kind: ListKind::Followers,
                skipped: Some(Skipped::Incomplete(StopReason::SessionInvalid, said)),
            }];
            tick
        };

        assert_eq!(
            short(Some(Outcome::Challenge)).outcome(),
            Outcome::Challenge,
            "what Instagram said beats what the store had to record"
        );
        assert_eq!(
            short(Some(Outcome::NoSession)).outcome(),
            Outcome::NoSession,
            "and the other half of the same reason still answers 3"
        );
        assert_eq!(
            short(None).outcome(),
            crate::foundations::exit::from_stop_reason(StopReason::SessionInvalid),
            "with nothing said, the reason is the whole answer"
        );
    }
}
