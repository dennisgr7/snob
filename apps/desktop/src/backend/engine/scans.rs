//! Lists, scan jobs, stored scan crossings and scan rows on the engine.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use snob_core::{Epoch, Pk};
use snob_engine::actions::lists::cross::{self, Kept};
use snob_engine::actions::lists::people::FollowedBy;
use snob_engine::platform::log;
use snob_engine::platform::system::sync::lock;
use snob_engine::runtime::account;
use snob_engine::runtime::app::App;
use snob_engine::runtime::paths::{AccountPaths, AppPaths, JobId};
use snob_engine::runtime::{CancelToken, host};
use tokio::sync::watch;

use super::{Engine, acting_as, open_as, paused, unread};
use crate::backend::{
    Answer, Cost, Crossable, Fate, Going, ListCost, Listed, Mutuals, Narrow, NotStarted, Person,
    Scan, ScanEnd, ScanProgress, ScanRow, ScanSet, Scanning, ScansBackend, Short, Tally, Unread,
    Walked,
};
use crate::state::flow::Named;
use crate::state::prefs::Prefs;
use crate::state::profile::Side;

/// What a page shows of a list's account. **One that keeps Instagram's
/// default picture asks the CDN for nothing** and draws its initial.
fn person(user: &snob_core::model::User, picture: Option<PathBuf>) -> Person {
    let printable = snob_core::model::printable;
    let faceless = snob_core::filters::no_pfp(user);
    Person {
        named: Named {
            pk: user.pk,
            username: Some(printable(&user.username)).filter(|name| !name.is_empty()),
        },
        full_name: user
            .full_name
            .as_deref()
            .map(printable)
            .filter(|name| !name.trim().is_empty()),
        is_private: user.is_private.unwrap_or(false),
        is_verified: user.is_verified.unwrap_or(false),
        picture: picture.filter(|_| !faceless),
        picture_from: user
            .pfp_url
            .clone()
            .filter(|address| !address.is_empty() && !faceless),
        you_follow: user.you_follow,
        you_requested: user.you_requested,
    }
}

/// A list walk, shown as it goes: after each page, what the walk saved of
/// it, read from a connection of its own (`history::WalkingReader`).
struct Showing {
    owner: Pk,
    kind: snob_core::model::ListKind,
    reader: Mutex<snob_engine::actions::history::WalkingReader>,
    walked: watch::Sender<Walked>,
}

impl Showing {
    fn show(&self) {
        let mut reader = lock(&self.reader);
        match reader.read(self.owner, self.kind) {
            Ok((users, expected)) if !users.is_empty() => {
                let people = users.iter().map(|user| person(user, None)).collect();
                self.walked.send_replace(Walked { people, expected });
            }
            Ok(_) => {}
            Err(e) => tracing::debug!(error = %e, "a list being read could not be shown"),
        }
    }
}

impl host::Progress for Showing {
    fn event(&self, event: &snob_engine::runtime::pager::Event) {
        match event {
            snob_engine::runtime::pager::Event::Started { estimated, .. } => {
                let expected = *estimated;
                self.walked.send_modify(|walked| walked.expected = expected);
            }
            snob_engine::runtime::pager::Event::Page { .. } => self.show(),
            _ => {}
        }
    }
    fn warn(&self, text: &str) {
        host::warn(text);
    }
    fn waiting(&self, _: host::Wait, _: std::time::Duration) {}
    fn begin(&self, _: &str) {}
    fn walking(&self, _: snob_core::model::ListKind) {}
    fn served(&self, _: &host::Served<'_>) {}
    fn finish(&self) {}
    fn paused(&self, f: &mut dyn FnMut()) {
        f();
    }
}

/// What a list's walk was told of Instagram's limit, as the app keeps it.
fn limited(limited: snob_engine::actions::lists::Limited) -> crate::state::people::Limited {
    crate::state::people::Limited {
        shown: limited.shown,
        declared: limited.declared,
    }
}

fn kind_of(side: Side) -> snob_core::model::ListKind {
    match side {
        Side::Followers => snob_core::model::ListKind::Followers,
        Side::Following => snob_core::model::ListKind::Following,
    }
}

fn side_of(kind: snob_core::model::ListKind) -> Side {
    match kind {
        snob_core::model::ListKind::Followers => Side::Followers,
        snob_core::model::ListKind::Following => Side::Following,
    }
}

/// The scan of `owner`'s lists as `viewer`: its own by no name, another's by
/// its name, none when it has no name to scan it by.
fn scan_job(viewer: Pk, owner: &Named) -> Option<snob_engine::automation::jobs::scan::ScanJob> {
    let target = if owner.pk == viewer {
        None
    } else {
        Some(owner.username.clone()?)
    };
    Some(snob_engine::automation::jobs::scan::ScanJob { target })
}

/// What a scan would cost, as the dry run's estimate says it.
fn cost_of(estimate: &snob_engine::actions::lists::estimate::Estimate) -> Cost {
    use snob_engine::actions::lists::estimate::Fate as Engine;
    let lists = estimate
        .lists
        .iter()
        .filter_map(|list| {
            let fate = match list.fate {
                Engine::ReusedUnlessMoved => Fate::ReadIfMoved,
                Engine::Walked => Fate::Read,
                Engine::Unknown => Fate::SizeUnknown,
                Engine::Refused => Fate::Elsewhere,
                // Never reached, so nothing to say of it.
                Engine::NotReached => return None,
            };
            Some(ListCost {
                side: side_of(list.kind),
                fate,
                size: list.size,
                too_long: list.truncated,
            })
        })
        .collect();
    Cost {
        accounts: estimate.accounts,
        seconds: estimate.seconds,
        accounts_left: estimate.accounts_left,
        pauses: estimate.pauses,
        day_waits: estimate.day_waits,
        unknown: estimate.unknown(),
        lists,
        held_until: estimate.held.map(snob_core::EpochMs::to_epoch_not_before),
        rest_owed: estimate.rest_owed,
    }
}

/// `owner` named as the job of `viewer`'s reads it: by the name it was
/// started with, or the viewer's own; none when its pk is not known here.
fn named_of(
    paths: &AppPaths,
    viewer: Pk,
    target: Option<String>,
    target_pk: Option<Pk>,
) -> Option<Named> {
    let pk = target_pk?;
    let username = match target {
        Some(name) => Some(name),
        None => account::load_registry(paths)
            .ok()
            .and_then(|registry| account::username(&registry, viewer).map(str::to_string)),
    };
    Some(Named {
        pk,
        username: username.map(|name| snob_core::model::printable(&name)),
    })
}

/// Whether the job `id` of `account`'s ends when the app closes: Windows kept
/// it in the app's job object.
fn ends_with_the_app(account: &AccountPaths, id: &JobId) -> bool {
    use snob_engine::automation::jobs;
    jobs::look(account, id, snob_core::clock::now_ms().get())
        .ok()
        .flatten()
        .and_then(|seen| seen.job?.detached)
        == Some(jobs::Detached::InClientJob)
}

/// What a start's refusal is said as, the other walk named when it is one.
fn not_started(
    paths: &AppPaths,
    viewer: Pk,
    refused: &snob_engine::runtime::exit::ExitError,
) -> NotStarted {
    use snob_engine::automation::jobs::scan;
    use snob_engine::runtime::exit::{ExitCode, code};
    tracing::info!(
        code = refused.code.as_str(),
        reason = refused.reason().unwrap_or(""),
        "a scan was not started"
    );
    let until = |at: Option<snob_core::EpochMs>| at.map(snob_core::EpochMs::to_epoch_not_before);
    match refused.reason() {
        Some("too_many_jobs" | "job_stopping") => {
            let account = paths.account(viewer);
            let other = match scan::going(&account) {
                Ok(Some(scan::Going::Scan {
                    target, target_pk, ..
                })) => named_of(paths, viewer, target, target_pk),
                _ => None,
            };
            NotStarted::Busy(other)
        }
        Some("walked_elsewhere") => NotStarted::Elsewhere(until(refused.retry_at())),
        _ => match refused.code {
            ExitCode::RateLimited | ExitCode::Challenge => {
                NotStarted::Held(until(refused.cooldown_until()).or_else(|| paused(paths, viewer)))
            }
            ExitCode::NoSession => NotStarted::NoSession,
            other => NotStarted::Failed(i32::from(code(other))),
        },
    }
}

/// How a scan's job ended, as the engine tells it from its files
/// (`jobs::scan::Look::end`); none while it goes.
fn end_of(
    look: &snob_engine::automation::jobs::scan::Look,
    reading: Option<Side>,
) -> Option<ScanEnd> {
    use snob_engine::automation::jobs::scan::End;
    Some(match look.end(reading.map(kind_of))? {
        End::Whole => ScanEnd::Whole,
        End::Stopped => ScanEnd::Stopped,
        End::Apart => ScanEnd::Apart,
        End::Failed(exit) => ScanEnd::Failed(i32::from(snob_engine::runtime::exit::code(exit))),
        End::Short { list, why } => ScanEnd::Short {
            side: side_of(list),
            why: short_of(why),
        },
    })
}

fn short_of(why: snob_engine::automation::jobs::scan::Why) -> Short {
    use snob_engine::automation::jobs::scan::Why;
    match why {
        Why::Limited => Short::Limited,
        Why::Truncated => Short::Truncated,
        Why::PushBack { until } => Short::PushBack { until },
        Why::Network => Short::Network,
        Why::Session => Short::Session,
        Why::Stopped => Short::Stopped,
        Why::Elsewhere { until } => Short::Elsewhere { until },
    }
}

/// Where a scan's job is, as its files say it.
fn progress_of(look: &snob_engine::automation::jobs::scan::Look, now: Epoch) -> ScanProgress {
    use snob_engine::automation::jobs::scan::Wait;
    let line = look.progress.as_ref();
    let waits = |wanted: Wait| {
        let line = line?;
        let (wait, seconds) = line.waiting?;
        (wait == wanted)
            .then(|| line.at.to_epoch_not_before() + std::time::Duration::from_secs(seconds))
    };
    let reading = line.and_then(|line| line.list).map(side_of);
    let ended = end_of(look, reading);
    ScanProgress {
        reading: reading.filter(|_| ended.is_none()),
        read: line.map_or(0, |line| line.accounts),
        of: line.and_then(|line| line.of),
        resting_until: waits(Wait::Sitting)
            .or_else(|| line.and_then(|line| line.rest_until))
            .filter(|until| *until > now),
        day_until: waits(Wait::Day).filter(|until| *until > now),
        left: look.left,
        done: look
            .served
            .iter()
            .map(|served| side_of(served.list))
            .collect(),
        ended,
    }
}

/// A stored pair of one moment, crossed: the scan, and who of the viewer's
/// following follow the account when that is shown.
struct Crossed {
    scanned: cross::Scanned,
    followed_by: Option<Vec<snob_core::model::User>>,
    mutuals: Mutuals,
}

/// The viewer and the account a stored scan is of.
type ScanOf = (Pk, Pk);

/// The ids of a pair's captures, followers first.
type PairIds = (i64, i64);

/// The pairs last crossed, by the viewer and the account, with their
/// captures' ids.
#[derive(Default)]
pub(super) struct Scans {
    held: HashMap<ScanOf, (PairIds, Arc<Crossed>)>,
}

/// How many crossed pairs are held at most: the results of a few accounts
/// gone between.
const MOST_SCANS: usize = 4;

impl Scans {
    fn get(&self, whose: (Pk, Pk), ids: (i64, i64)) -> Option<Arc<Crossed>> {
        self.held
            .get(&whose)
            .filter(|(held, _)| *held == ids)
            .map(|(_, crossed)| Arc::clone(crossed))
    }

    fn keep(&mut self, whose: (Pk, Pk), ids: (i64, i64), crossed: Arc<Crossed>) {
        if self.held.len() >= MOST_SCANS && !self.held.contains_key(&whose) {
            self.held.clear();
        }
        self.held.insert(whose, (ids, crossed));
    }
}

fn mutuals_of(found: Option<FollowedBy>) -> (Mutuals, Option<Vec<snob_core::model::User>>) {
    match found {
        Some(FollowedBy::Own) => (Mutuals::Own, None),
        Some(FollowedBy::NothingStored) | None => (Mutuals::Nothing, None),
        Some(FollowedBy::Stale { .. }) => (Mutuals::Stale, None),
        Some(FollowedBy::Current(found)) => (Mutuals::Shown, Some(found.people)),
    }
}

fn unfinished_of(
    capture: Option<snob_engine::actions::history::Listed>,
) -> Option<(Side, Epoch, Short)> {
    let capture = capture?;
    let at = capture
        .snapshot
        .taken_at
        .unwrap_or(capture.snapshot.started_at);
    let why = short_of(snob_engine::automation::jobs::scan::Why::of_stop(
        capture.stopped_by.as_deref()?,
        capture.limited,
        None,
    )?);
    Some((side_of(capture.snapshot.kind), at, why))
}

/// A count as the views take it.
fn count(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

fn tally_of(tally: &cross::Tally) -> Tally {
    let c = tally.counts;
    Tally {
        followers: count(c.followers),
        following: count(c.following),
        friends: count(c.friends),
        fans: count(c.fans),
        unfollowers: count(c.unfollowers),
        followed_by: tally.followed_by.map(count),
    }
}

/// When the newer list of a scan was read.
fn newer(a: Epoch, b: Option<Epoch>) -> Epoch {
    b.map_or(a, |b| a.max(b))
}

/// A stored scan as Home lists it: its counts with no subfilter, who of the
/// viewer's following follow it left to its profile; every moment the fixed
/// one under `fixed`.
fn scan_row(
    paths: &AppPaths,
    viewer: Pk,
    scan: snob_engine::actions::history::StoredScan,
    fixed: Option<Epoch>,
) -> ScanRow {
    let username = scan.username.clone().or_else(|| {
        (scan.pk == viewer)
            .then(|| {
                account::load_registry(paths)
                    .ok()
                    .and_then(|registry| account::username(&registry, viewer).map(str::to_string))
            })
            .flatten()
    });
    let missing = match (scan.followers, scan.following) {
        (None, _) => Some(Side::Followers),
        (_, None) => Some(Side::Following),
        _ => None,
    };
    let moved =
        |diff: &snob_core::watch::ListDiff| (count(diff.gained.len()), count(diff.lost.len()));
    ScanRow {
        owner: Named {
            pk: scan.pk,
            username: username.map(|name| snob_core::model::printable(&name)),
        },
        own: scan.own,
        taken_at: scan.at().map(|at| fixed.unwrap_or(at)),
        counts: scan.counts.map(|c| Tally {
            followers: count(c.followers),
            following: count(c.following),
            friends: count(c.friends),
            fans: count(c.fans),
            unfollowers: count(c.unfollowers),
            followed_by: None,
        }),
        changes: scan.changes.as_ref().map(|[followers, following]| {
            let (followers, following) = (moved(followers), moved(following));
            vec![
                (Side::Followers, followers.0, followers.1),
                (Side::Following, following.0, following.1),
            ]
        }),
        apart: missing.is_none() && !scan.one_moment,
        missing,
        unfinished: !scan.unfinished.is_empty(),
    }
}

impl ScansBackend for Engine {
    fn list_kept(&self, owner: Named, side: Side, viewer: Pk) -> Answer<Option<Listed>> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let kind = kind_of(side);
            let viewer = acting_as(&paths, viewer)?;
            let account = paths.account(viewer);
            // Not `opened_as`: what was stored is served in a pause too, as
            // `--offline` serves it.
            let opened = App::open(&secrets.session_of(&account), &account, || host::Front {
                notices: host::current_notices(),
                ..host::Front::quiet()
            });
            let mut app = match opened {
                Ok(Some(app)) => app,
                Ok(None) => return None,
                Err(e) => {
                    tracing::debug!(error = %e, "a stored list could not be read");
                    return None;
                }
            };
            let target = if owner.pk == viewer {
                None
            } else {
                Some(owner.username.clone()?)
            };
            let query = snob_engine::actions::lists::ListQuery {
                target,
                // **From storage alone**, which asks nobody anything: no yes
                // is given here for a list to be walked.
                yes: false,
                refresh: false,
                cache: true,
                max_age: snob_engine::actions::lists::DEFAULT_MAX_AGE,
                no_resume: false,
                max_pages: None,
                over_budget: None,
                walk_at_most_every: None,
            };
            let (users, outcome) =
                match snob_engine::actions::lists::list(&mut app, &query, kind).await {
                    Ok(served) => served,
                    // Nothing whole stored is the usual answer, and no failure.
                    Err(e) => {
                        tracing::debug!(error = %e, "no stored list was served");
                        return None;
                    }
                };
            // A name stored as one account's and now another's.
            if outcome.account_pk != owner.pk {
                return None;
            }
            let people = users
                .iter()
                .map(|user| {
                    person(
                        user,
                        snob_engine::runtime::cache::picture(&paths, viewer, user.pk),
                    )
                })
                .collect();
            Some(Listed {
                people,
                whole: outcome.is_complete(),
                taken_at: fixed.unwrap_or(outcome.taken_at),
                limited: outcome.limited.map(limited),
            })
        })
    }

    fn list(
        &self,
        owner: Named,
        side: Side,
        viewer: Pk,
        walked: watch::Sender<Walked>,
        stop: CancelToken,
    ) -> Answer<Result<Listed, Unread>> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let kind = kind_of(side);
            let viewer = acting_as(&paths, viewer).ok_or(Unread::NoSession)?;
            let showing = Arc::new(Showing {
                owner: owner.pk,
                kind,
                reader: Mutex::new(snob_engine::actions::history::WalkingReader::new(
                    paths.account(viewer),
                )),
                walked: walked.clone(),
            });
            let progress: Arc<dyn host::Progress> = showing;
            let (viewer, mut app) = open_as(&paths, &secrets, viewer, Some(stop), Some(progress))?;
            let own = owner.pk == viewer;
            let target = if own {
                None
            } else {
                Some(owner.username.clone().ok_or(Unread::Nobody)?)
            };
            let query = snob_engine::actions::lists::ListQuery {
                target,
                // **The yes the app asked for before this was called**: never
                // given for another account's list without it.
                yes: true,
                refresh: false,
                cache: false,
                max_age: snob_engine::actions::lists::DEFAULT_MAX_AGE,
                no_resume: false,
                max_pages: None,
                over_budget: None,
                walk_at_most_every: None,
            };
            let (users, outcome) = snob_engine::actions::lists::list(&mut app, &query, kind)
                .await
                .map_err(|e| unread(&paths, viewer, &e))?;
            // A name that has moved to another account since its row was
            // drawn: that account's list is never shown as this one's.
            if outcome.account_pk != owner.pk {
                tracing::info!("the name now answers to another account");
                return Err(Unread::Nobody);
            }
            let people: Vec<Person> = users
                .iter()
                .map(|user| {
                    person(
                        user,
                        snob_engine::runtime::cache::picture(&paths, viewer, user.pk),
                    )
                })
                .collect();
            walked.send_modify(|shown| shown.people = people.clone());
            Ok(Listed {
                people,
                whole: outcome.is_complete(),
                taken_at: fixed.unwrap_or(outcome.taken_at),
                limited: outcome.limited.map(limited),
            })
        })
    }

    fn scan_cost(&self, owner: Named, viewer: Pk) -> Answer<Result<Cost, Unread>> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        self.runtime.run(move || async move {
            use snob_core::model::ListKind;
            let viewer = acting_as(&paths, viewer).ok_or(Unread::NoSession)?;
            let account = paths.account(viewer);
            let job = scan_job(viewer, &owner).ok_or(Unread::Nobody)?;
            // Whether the walk sends from a page, as the command line's dry
            // run and the MCP server ask it.
            let (_, estimate) = snob_engine::actions::lists::estimate::estimate_for(
                &secrets.session_of(&account),
                &account,
                &job.query(),
                &[ListKind::Followers, ListKind::Following],
                snob_engine::runtime::ig::a_client_would_use_a_page(),
            )
            .map_err(|e| unread(&paths, viewer, &e))?;
            Ok(cost_of(&estimate))
        })
    }

    fn start_scan(&self, owner: Named, viewer: Pk) -> Answer<Result<Scanning, NotStarted>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            use snob_engine::automation::jobs::scan;
            let viewer = acting_as(&paths, viewer).ok_or(NotStarted::NoSession)?;
            let account = paths.account(viewer);
            let Some(job) = scan_job(viewer, &owner) else {
                return Err(NotStarted::Failed(1));
            };
            let started_by = format!("snob-desktop {}", env!("CARGO_PKG_VERSION"));
            match scan::start(&account, &job, &started_by) {
                Ok(started) => {
                    tracing::info!(reused = started.reused, "a scan was started");
                    Ok(Scanning {
                        id: started.id.to_string(),
                        viewer,
                        owner,
                        ends_with_the_app: started.ends_with_the_client,
                    })
                }
                Err(scan::NotStarted::NoSnob) => {
                    tracing::info!("no snob beside the app to start a scan");
                    Err(NotStarted::NoSnob)
                }
                Err(scan::NotStarted::Refused(refused)) => {
                    Err(not_started(&paths, viewer, &refused))
                }
            }
        })
    }

    fn scan_going(&self, viewer: Pk) -> Answer<Going> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            use snob_engine::automation::jobs::scan;
            let Some(viewer) = acting_as(&paths, viewer) else {
                return Going::Nothing;
            };
            let account = paths.account(viewer);
            match scan::going(&account) {
                Ok(Some(scan::Going::Scan {
                    id,
                    target,
                    target_pk,
                })) => match named_of(&paths, viewer, target, target_pk) {
                    Some(owner) => Going::Scan(Scanning {
                        id: id.to_string(),
                        viewer,
                        owner,
                        ends_with_the_app: ends_with_the_app(&account, &id),
                    }),
                    // Of an account this one has no pk of: it holds both
                    // lists of whoever it is.
                    None => Going::Walk {
                        owner_pk: None,
                        sides: vec![Side::Followers, Side::Following],
                    },
                },
                Ok(Some(scan::Going::Walk {
                    target_pk, kinds, ..
                })) => Going::Walk {
                    owner_pk: target_pk,
                    sides: kinds.iter().copied().map(side_of).collect(),
                },
                Ok(None) => Going::Nothing,
                Err(e) => {
                    tracing::debug!(error = %e, "the account's jobs were not read");
                    Going::Nothing
                }
            }
        })
    }

    fn scan_progress(&self, scan: Scanning) -> Answer<Result<Option<ScanProgress>, Unread>> {
        let paths = self.paths.clone();
        // A test build told one moment says a scan's rests against it, so
        // a picture of one is the same whenever it is taken.
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let account = paths.account(scan.viewer);
            let Some(id) = JobId::parse(&scan.id) else {
                return Ok(None);
            };
            let look = match snob_engine::automation::jobs::scan::look(&account, &id) {
                Ok(Some(look)) => look,
                Ok(None) => return Ok(None),
                Err(e) => {
                    tracing::debug!(error = %e, "a scan's job was not read");
                    return Err(Unread::Failed("scan_unread".into()));
                }
            };
            let mut progress = progress_of(&look, fixed.unwrap_or_else(snob_core::clock::now));
            // How long is left depends on the machine's clock: not said in
            // a picture.
            if fixed.is_some() {
                progress.left = None;
            }
            Ok(Some(progress))
        })
    }

    fn stop_scan(&self, scan: Scanning) -> Answer<bool> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let account = paths.account(scan.viewer);
            let Some(id) = JobId::parse(&scan.id) else {
                return false;
            };
            match snob_engine::automation::jobs::scan::stop(&account, &id) {
                Ok(stopped) => {
                    tracing::info!(stopped, "a scan was asked to stop");
                    stopped
                }
                Err(e) => {
                    log::failed(&e.context("a scan could not be asked to stop"));
                    false
                }
            }
        })
    }

    fn scan_kept(&self, owner: Named, viewer: Pk) -> Answer<Option<Scan>> {
        let (paths, held) = (self.paths.clone(), Arc::clone(&self.scans));
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            let account = paths.account(viewer);
            let found = match cross::scan_kept_and_latest(&account, viewer, owner.pk) {
                Ok(found) => found?,
                Err(e) => {
                    tracing::debug!(error = %e, "a stored scan was not read");
                    return None;
                }
            };
            let own = owner.pk == viewer;
            let at = |when: Epoch| fixed.unwrap_or(when);
            let unfinished =
                unfinished_of(found.unfinished).map(|(side, when, why)| (side, at(when), why));
            let scan = match found.kept {
                Kept::Pair(scanned) => {
                    let ids = (
                        scanned.followers_outcome.snapshot_id,
                        scanned.following_outcome.snapshot_id,
                    );
                    // The moment the pair describes, which a scan that
                    // found both lists unchanged makes later than either.
                    let taken_at = scanned.at;
                    let (mutuals, followed_by) = mutuals_of(found.followed_by);
                    let crossed = Arc::new(Crossed {
                        scanned,
                        followed_by,
                        mutuals,
                    });
                    let tallies = crossed
                        .scanned
                        .tallies(crossed.followed_by.as_deref())
                        .iter()
                        .map(|(narrow, tally)| (*narrow, tally_of(tally)))
                        .collect();
                    let scan = Scan {
                        taken_at: at(taken_at),
                        read: (
                            count(crossed.scanned.followers.len()),
                            count(crossed.scanned.following.len()),
                        ),
                        tallies,
                        crossable: Crossable::Yes,
                        followed_by: crossed.mutuals,
                        unfinished,
                    };
                    lock(&held).keep((viewer, owner.pk), ids, crossed);
                    scan
                }
                Kept::Apart {
                    followers,
                    following,
                } => {
                    let taken_at = newer(
                        followers.taken_at.unwrap_or(followers.started_at),
                        following.taken_at,
                    );
                    Scan {
                        taken_at: at(taken_at),
                        read: (followers.member_count, following.member_count),
                        tallies: Vec::new(),
                        crossable: Crossable::Apart,
                        followed_by: if own { Mutuals::Own } else { Mutuals::Nothing },
                        unfinished,
                    }
                }
                Kept::Missing(kind) => {
                    use snob_core::model::ListKind;
                    let other = match kind {
                        ListKind::Followers => ListKind::Following,
                        ListKind::Following => ListKind::Followers,
                    };
                    // Neither list read whole: no scan to show.
                    let read = found.other_latest?;
                    let taken_at = read.taken_at.unwrap_or(read.started_at);
                    let counts = match other {
                        ListKind::Followers => (read.member_count, 0),
                        ListKind::Following => (0, read.member_count),
                    };
                    Scan {
                        taken_at: at(taken_at),
                        read: counts,
                        tallies: Vec::new(),
                        crossable: Crossable::Missing(side_of(kind)),
                        followed_by: if own { Mutuals::Own } else { Mutuals::Nothing },
                        unfinished,
                    }
                }
            };
            Some(scan)
        })
    }

    fn scan_set(
        &self,
        owner: Named,
        set: ScanSet,
        narrow: Option<Narrow>,
        viewer: Pk,
    ) -> Answer<Option<Listed>> {
        let (paths, held) = (self.paths.clone(), Arc::clone(&self.scans));
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            let account = paths.account(viewer);
            let ids = cross::newest_pair(&account, owner.pk).ok().flatten()?;
            let whose = (viewer, owner.pk);
            let held_now = lock(&held).get(whose, ids);
            let crossed = match held_now {
                Some(crossed) => crossed,
                None => {
                    let (scanned, found_mutuals) = cross::crossed_scan(&account, viewer, owner.pk)
                        .ok()
                        .flatten()?;
                    let (mutuals, followed_by) = mutuals_of(Some(found_mutuals));
                    let crossed = Arc::new(Crossed {
                        scanned,
                        followed_by,
                        mutuals,
                    });
                    lock(&held).keep(whose, ids, Arc::clone(&crossed));
                    crossed
                }
            };
            let filter = narrow.map(Narrow::filter).unwrap_or_default();
            let users = crossed
                .scanned
                .set(set, crossed.followed_by.as_deref(), &filter);
            let taken_at = crossed.scanned.at;
            let people = users
                .iter()
                .map(|user| {
                    person(
                        user,
                        snob_engine::runtime::cache::picture(&paths, viewer, user.pk),
                    )
                })
                .collect();
            Some(Listed {
                people,
                whole: true,
                taken_at: fixed.unwrap_or(taken_at),
                limited: None,
            })
        })
    }

    fn has_snob(&self) -> bool {
        snob_engine::platform::system::exe::was_named()
    }

    fn scans(&self, viewer: Pk) -> Answer<Vec<ScanRow>> {
        let paths = self.paths.clone();
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let Some(viewer) = acting_as(&paths, viewer) else {
                return Vec::new();
            };
            match snob_engine::actions::history::scans(&paths.account(viewer), viewer) {
                Ok(stored) => stored
                    .into_iter()
                    .map(|scan| scan_row(&paths, viewer, scan, fixed))
                    .collect(),
                Err(e) => {
                    tracing::debug!(error = %e, "the stored scans were not read");
                    Vec::new()
                }
            }
        })
    }

    fn remember_filters_open(&self, open: bool) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            Prefs::change(&paths, |prefs| prefs.filters_open = open);
        }));
    }
}
