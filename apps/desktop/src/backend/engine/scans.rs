//! Lists, scan jobs, stored scan crossings and scan rows on the engine.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use snob_core::doc::error::Reason;
use snob_core::doc::jobs::Detached;
use snob_core::doc::lists::ListAsk;
use snob_core::{Epoch, Pk};
use snob_engine::actions::lists::cross;
use snob_engine::actions::lists::people::FollowedBy;
use snob_engine::actions::lists::scan::Scan as StoredScan;
use snob_engine::api::CancelToken;
use snob_engine::api::{self, By, Call, WhenHeld, Who, Yes};
use snob_engine::foundations::host;
use snob_engine::local::paths::AppPaths;
use snob_engine::platform::log;
use snob_engine::platform::system::sync::lock;
use snob_engine::session::account;
use tokio::sync::watch;

use super::{Engine, acting_as, found_as, paused, said_as};
use crate::backend::{
    Answer, Cost, Crossable, Fate, Going, ListCost, Listed, Mutuals, Narrow, NotStarted, Person,
    Scan, ScanEnd, ScanProgress, ScanRow, ScanSet, Scanning, ScansBackend, Short, Tally, Unread,
    Walked,
};
use crate::state::flow::Named;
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
    fn event(&self, event: &snob_engine::foundations::pager::Event) {
        match event {
            snob_engine::foundations::pager::Event::Started { estimated, .. } => {
                let expected = *estimated;
                self.walked.send_modify(|walked| walked.expected = expected);
            }
            snob_engine::foundations::pager::Event::Page { .. } => self.show(),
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

/// The list a side of a profile's page is, as the engine is asked for it.
fn ask_of(side: Side) -> ListAsk {
    ListAsk::from(kind_of(side))
}

/// A list the engine read (`api::lists::List`, `api::lists::StoredList`)
/// as a page shows it, each account with the picture kept of it.
fn listed(
    paths: &AppPaths,
    viewer: Pk,
    read: &snob_engine::actions::lists::Read,
    fixed: Option<Epoch>,
) -> Listed {
    let outcome = &read.base.outcome;
    Listed {
        people: read
            .accounts
            .iter()
            .map(|user| {
                person(
                    user,
                    snob_engine::session::cache::picture(paths, viewer, user.pk),
                )
            })
            .collect(),
        whole: outcome.is_complete(),
        taken_at: fixed.unwrap_or(outcome.taken_at),
        limited: outcome.limited.map(limited),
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

/// The target of `owner`'s scan as `viewer`: `Some(None)` for its own,
/// `Some(Some(username))` for another's, `None` when it has no name to scan it by.
fn scan_target(viewer: Pk, owner: &Named) -> Option<Option<String>> {
    if owner.pk == viewer {
        Some(None)
    } else {
        Some(Some(owner.username.clone()?))
    }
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

/// The job of `viewer`'s currently running, read through `api::jobs::JobList`.
async fn going_of(engine: &snob_engine::Engine, paths: &AppPaths, viewer: Pk) -> Going {
    let listed = match engine
        .run::<api::jobs::JobList>(
            Call::quiet(Who::Pk(viewer)),
            api::jobs::list::Request { all: false },
        )
        .await
    {
        Ok(listed) => listed,
        Err(failure) => {
            tracing::debug!(error = %failure.error(), "the account's jobs were not read");
            return Going::Nothing;
        }
    };
    let Some((row, target_pk)) = listed
        .jobs
        .jobs
        .into_iter()
        .zip(listed.target_pks)
        .find(|(row, _)| !row.status.is_over())
    else {
        return Going::Nothing;
    };
    let Some(command) = row.command.as_deref() else {
        return Going::Nothing;
    };
    if command == "scan" {
        match named_of(paths, viewer, row.account, target_pk) {
            Some(owner) => Going::Scan(Scanning {
                id: row.job_id,
                viewer,
                owner,
                ends_with_the_app: row.detached == Some(Detached::InClientJob),
            }),
            // Of an account this one has no pk of: it holds both
            // lists of whoever it is.
            None => Going::Walk {
                owner_pk: None,
                sides: vec![Side::Followers, Side::Following],
            },
        }
    } else {
        Going::Walk {
            owner_pk: target_pk,
            sides: snob_engine::jobs::scan::command_kinds(command)
                .iter()
                .copied()
                .map(side_of)
                .collect(),
        }
    }
}

/// How often the `snob` beside the app is looked for again while a view
/// asks and there is none: the question comes with every frame a scan's
/// button is drawn on, and the answer is one look in the app's folder. Often
/// enough that the button comes back while the person still looks at it; a
/// start looks at once, whenever it is pressed (`Engine::helper_needed`).
const SNOB_LOOKED_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// What a start's refusal is said as, the other walk named when it is one.
async fn not_started(
    engine: &snob_engine::Engine,
    paths: &AppPaths,
    viewer: Pk,
    failure: &api::Failure,
) -> NotStarted {
    use snob_core::outcome::Outcome;
    let doc = &failure.doc;
    if doc.reason == Some(Reason::NoHelper) {
        tracing::info!("no snob beside the app to start a scan");
        return NotStarted::NoSnob;
    }
    tracing::info!(
        code = doc.code.as_str(),
        reason = doc.reason.map(Reason::as_str).unwrap_or(""),
        why = %doc.message,
        "a scan was not started"
    );
    match doc.reason {
        Some(Reason::TooManyJobs | Reason::JobStopping) => {
            let other = match going_of(engine, paths, viewer).await {
                Going::Scan(scanning) => Some(scanning.owner),
                _ => None,
            };
            NotStarted::Busy(other)
        }
        Some(Reason::WalkedElsewhere) => NotStarted::Elsewhere(doc.retry_at),
        _ => match doc.code {
            Outcome::RateLimited | Outcome::Challenge => {
                NotStarted::Held(doc.cooldown_until.or_else(|| paused(paths, viewer)))
            }
            Outcome::NoSession => NotStarted::NoSession,
            _ => NotStarted::Failed(i32::from(doc.exit())),
        },
    }
}

/// How a scan's job ended, as the engine tells it from its files
/// (`jobs::scan::Look::end`); none while it goes.
fn end_of(look: &snob_engine::jobs::scan::Look, reading: Option<Side>) -> Option<ScanEnd> {
    use snob_engine::jobs::scan::End;
    Some(match look.end(reading.map(kind_of))? {
        End::Whole => ScanEnd::Whole,
        End::Unchanged => ScanEnd::Unchanged,
        End::Stopped => ScanEnd::Stopped,
        End::Apart => ScanEnd::Apart,
        End::Failed(exit) => ScanEnd::Failed(i32::from(snob_engine::foundations::exit::code(exit))),
        End::Short { list, why } => ScanEnd::Short {
            side: side_of(list),
            why: short_of(why),
        },
    })
}

fn short_of(why: snob_engine::jobs::scan::Why) -> Short {
    use snob_engine::jobs::scan::Why;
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
fn progress_of(look: &snob_engine::jobs::scan::Look, now: Epoch) -> ScanProgress {
    use snob_engine::jobs::scan::Wait;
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

/// Who of the viewer's following follow a scan's account, as the page
/// says it.
fn mutuals_of(found: &FollowedBy) -> Mutuals {
    match found {
        FollowedBy::Own => Mutuals::Own,
        FollowedBy::NothingStored => Mutuals::Nothing,
        FollowedBy::Stale { .. } => Mutuals::Stale,
        FollowedBy::Current(_) => Mutuals::Shown,
    }
}

/// The stored scan of `owner` as `viewer`, crossed by the engine through the
/// pairs it last crossed (`api::lists::StoredScan`): its own by no name,
/// another's by `name`, refused when that name is now another account's
/// (`is`). **From storage alone**, served in a pause too.
async fn stored_scan(
    engine: &snob_engine::Engine,
    viewer: Pk,
    owner: Pk,
    name: Option<String>,
) -> Option<StoredScan> {
    let target = if owner == viewer { None } else { Some(name?) };
    let request = api::lists::stored_scan::Request {
        target,
        filter: Default::default(),
        max_age: snob_engine::actions::lists::DEFAULT_MAX_AGE,
        is: Some(owner),
    };
    match engine
        .run::<api::lists::StoredScan>(Call::quiet(Who::Pk(viewer)), request)
        .await
    {
        Ok(scan) => Some(scan),
        // Two lists of different moments, or none stored whole: no crossing.
        Err(failure) => {
            tracing::debug!(error = %failure, "no stored scan was crossed");
            None
        }
    }
}

/// The stored scans as `viewer` (`api::history::Scans`): `of` alone, or
/// every account's. Nothing sent, nothing written.
async fn stored_scans(
    engine: &snob_engine::Engine,
    viewer: Pk,
    of: Option<Pk>,
) -> Vec<snob_engine::actions::history::StoredScan> {
    let request = api::history::scans::Request { of };
    match engine
        .run::<api::history::Scans>(Call::quiet(Who::Pk(viewer)), request)
        .await
    {
        Ok(found) => found.scans,
        Err(failure) => {
            tracing::debug!(error = %failure, "the stored scans were not read");
            Vec::new()
        }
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
    let why = short_of(snob_engine::jobs::scan::Why::of_stop(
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
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            let target = if owner.pk == viewer {
                None
            } else {
                Some(owner.username.clone()?)
            };
            // **From storage alone**, which asks nobody anything, and is
            // served in a pause too, as `--offline` serves it. A name
            // stored as one account's and now another's is no list of
            // this one's (`is`).
            let request = api::lists::stored_list::Request {
                ask: ask_of(side),
                target,
                filter: Default::default(),
                is: Some(owner.pk),
            };
            let call = Call::quiet(Who::Pk(viewer));
            match engine.run::<api::lists::StoredList>(call, request).await {
                Ok(read) => Some(listed(&paths, viewer, &read, fixed)),
                // Nothing whole stored is the usual answer, and no failure.
                Err(failure) => {
                    tracing::debug!(error = %failure, "no stored list was served");
                    None
                }
            }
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
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let kind = kind_of(side);
            let viewer = acting_as(&paths, viewer).ok_or(Unread::NoSession)?;
            let said =
                |failure: api::Failure| said_as(&paths, viewer, &failure.doc, failure.error());
            // **In a pause the app walks nothing and shows no list as
            // read now**: refused before anything is opened, where the
            // list itself would serve what is stored.
            found_as(&paths, viewer, engine.account(&Who::Pk(viewer)))?
                .refused(WhenHeld::Refuse)
                .map_err(said)?;
            let showing = Arc::new(Showing {
                owner: owner.pk,
                kind,
                reader: Mutex::new(snob_engine::actions::history::WalkingReader::new(
                    paths.account(viewer),
                )),
                walked: walked.clone(),
            });
            let target = if owner.pk == viewer {
                None
            } else {
                Some(owner.username.clone().ok_or(Unread::Nobody)?)
            };
            let call = Call {
                who: Who::Pk(viewer),
                front: host::Front {
                    progress: showing,
                    notices: host::current_notices(),
                    cancel: Some(stop),
                    ..host::Front::quiet()
                },
                // **The yes the app asked for before this was called**:
                // never given for another account's list without it.
                yes: Some(Yes::Person),
                by: By::Person,
            };
            // A name that has moved to another account since its row was
            // drawn is refused (`is`): that account's list is never shown
            // as this one's.
            let request = api::lists::list::Request {
                ask: ask_of(side),
                walk: api::lists::Walk::of(target),
                filter: Default::default(),
                is: Some(owner.pk),
            };
            let read = engine
                .run::<api::lists::List>(call, request)
                .await
                .map_err(said)?;
            let listed = listed(&paths, viewer, &read, fixed);
            walked.send_modify(|shown| shown.people = listed.people.clone());
            Ok(listed)
        })
    }

    fn scan_cost(&self, owner: Named, viewer: Pk) -> Answer<Result<Cost, Unread>> {
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer).ok_or(Unread::NoSession)?;
            let target = scan_target(viewer, &owner).ok_or(Unread::Nobody)?;
            // The scan's own dry run, as the command line and the MCP
            // server price it.
            let request = api::lists::dry_run::Request {
                walks: api::lists::dry_run::Walks::Scan,
                walk: api::lists::Walk::of(target),
            };
            let priced = engine
                .run::<api::lists::DryRun>(Call::quiet(Who::Pk(viewer)), request)
                .await
                .map_err(|failure| said_as(&paths, viewer, &failure.doc, failure.error()))?;
            Ok(cost_of(&priced.estimate))
        })
    }

    fn start_scan(&self, owner: Named, viewer: Pk) -> Answer<Result<Scanning, NotStarted>> {
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer).ok_or(NotStarted::NoSession)?;
            let Some(target) = scan_target(viewer, &owner) else {
                return Err(NotStarted::Failed(1));
            };
            let started_by = format!("snob-desktop {}", env!("CARGO_PKG_VERSION"));
            let request = api::jobs::start::Request { target, started_by };
            let call = Call::quiet(Who::Pk(viewer)).with_yes(Yes::Person);
            match engine.run::<api::jobs::JobStart>(call, request).await {
                Ok(started) => {
                    tracing::info!(reused = started.reused, "a scan was started");
                    Ok(Scanning {
                        id: started.job_id,
                        viewer,
                        owner,
                        ends_with_the_app: started.detached == Some(Detached::InClientJob),
                    })
                }
                Err(failure) => Err(not_started(&engine, &paths, viewer, &failure).await),
            }
        })
    }

    fn scan_going(&self, viewer: Pk) -> Answer<Going> {
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let Some(viewer) = acting_as(&paths, viewer) else {
                return Going::Nothing;
            };
            going_of(&engine, &paths, viewer).await
        })
    }

    fn scan_progress(&self, scan: Scanning) -> Answer<Result<Option<ScanProgress>, Unread>> {
        let engine = self.engine.clone();
        // A test build told one moment says a scan's rests against it, so
        // a picture of one is the same whenever it is taken.
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let request = api::jobs::show::Request {
                id: scan.id,
                wait: std::time::Duration::ZERO,
            };
            let shown = match engine
                .run::<api::jobs::JobShow>(Call::quiet(Who::Pk(scan.viewer)), request)
                .await
            {
                Ok(shown) => shown,
                Err(failure) if failure.reason() == Some(Reason::NoSuchJob) => return Ok(None),
                Err(failure) => {
                    tracing::debug!(error = %failure.error(), "a scan's job was not read");
                    return Err(Unread::Failed("scan_unread".into()));
                }
            };
            let look = snob_engine::jobs::scan::Look::from_shown(&shown);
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
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let request = api::jobs::cancel::Request {
                id: scan.id,
                wait: std::time::Duration::ZERO,
            };
            match engine
                .run::<api::jobs::JobCancel>(Call::quiet(Who::Pk(scan.viewer)), request)
                .await
            {
                Ok(shown) => {
                    tracing::info!(stopped = shown.asked, "a scan was asked to stop");
                    shown.asked
                }
                Err(failure) if failure.reason() == Some(Reason::NoSuchJob) => false,
                Err(failure) => {
                    log::failed(
                        &failure
                            .into_error()
                            .context("a scan could not be asked to stop"),
                    );
                    false
                }
            }
        })
    }

    fn scan_kept(&self, owner: Named, viewer: Pk) -> Answer<Option<Scan>> {
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            let at = |when: Epoch| fixed.unwrap_or(when);
            // Home's row of it says what is stored: a pair, two lists apart,
            // or one list alone.
            let row = stored_scans(&engine, viewer, Some(owner.pk))
                .await
                .into_iter()
                .next()?;
            let unfinished = unfinished_of(row.unfinished.into_iter().next())
                .map(|(side, when, why)| (side, at(when), why));
            let alone = if owner.pk == viewer {
                Mutuals::Own
            } else {
                Mutuals::Nothing
            };
            let scan = match (row.followers, row.following) {
                _ if row.one_moment => {
                    let name = owner.username.clone().or(row.username);
                    let scan = stored_scan(&engine, viewer, owner.pk, name).await?;
                    let tallies = scan
                        .scanned
                        .tallies(scan.followed_by.as_deref())
                        .iter()
                        .map(|(narrow, tally)| (*narrow, tally_of(tally)))
                        .collect();
                    Scan {
                        // The moment the pair describes, which a scan that
                        // found both lists unchanged makes later than either.
                        taken_at: at(scan.scanned.at),
                        read: (
                            count(scan.scanned.followers.len()),
                            count(scan.scanned.following.len()),
                        ),
                        tallies,
                        crossable: Crossable::Yes,
                        followed_by: mutuals_of(&scan.in_common),
                        unfinished,
                    }
                }
                (Some(followers), Some(following)) => Scan {
                    taken_at: at(followers.taken_at.max(following.taken_at)),
                    read: (followers.count, following.count),
                    tallies: Vec::new(),
                    crossable: Crossable::Apart,
                    followed_by: alone,
                    unfinished,
                },
                (Some(followers), None) => Scan {
                    taken_at: at(followers.taken_at),
                    read: (followers.count, 0),
                    tallies: Vec::new(),
                    crossable: Crossable::Missing(Side::Following),
                    followed_by: alone,
                    unfinished,
                },
                (None, Some(following)) => Scan {
                    taken_at: at(following.taken_at),
                    read: (0, following.count),
                    tallies: Vec::new(),
                    crossable: Crossable::Missing(Side::Followers),
                    followed_by: alone,
                    unfinished,
                },
                // Neither list read whole: no scan to show.
                (None, None) => return None,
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
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let viewer = acting_as(&paths, viewer)?;
            // The pair the engine holds, read again only once a new one is
            // stored, and always the pair it says it is.
            let scan = stored_scan(&engine, viewer, owner.pk, owner.username.clone()).await?;
            let filter = narrow.map(Narrow::filter).unwrap_or_default();
            let users = scan.scanned.set(set, scan.followed_by.as_deref(), &filter);
            let people = users
                .iter()
                .map(|user| {
                    person(
                        user,
                        snob_engine::session::cache::picture(&paths, viewer, user.pk),
                    )
                })
                .collect();
            Some(Listed {
                people,
                whole: true,
                taken_at: fixed.unwrap_or(scan.scanned.at),
                limited: None,
            })
        })
    }

    fn has_snob(&self) -> bool {
        if self.engine.has_helper() {
            return true;
        }
        let mut looked = lock(&self.snob_looked);
        if looked.is_none_or(|at| at.elapsed() >= SNOB_LOOKED_EVERY) {
            *looked = Some(std::time::Instant::now());
            let engine = self.engine.clone();
            // Said on a frame after it: this one is not held for a file.
            drop(self.runtime.run(move || async move {
                engine.look_for_the_helper();
            }));
        }
        false
    }

    fn scans(&self, viewer: Pk) -> Answer<Vec<ScanRow>> {
        let paths = self.paths.clone();
        let engine = self.engine.clone();
        let fixed = self.fixed_scan();
        self.runtime.run(move || async move {
            let Some(viewer) = acting_as(&paths, viewer) else {
                return Vec::new();
            };
            stored_scans(&engine, viewer, None)
                .await
                .into_iter()
                .map(|scan| scan_row(&paths, viewer, scan, fixed))
                .collect()
        })
    }

    fn remember_filters_open(&self, open: bool) {
        self.remember(move |prefs| prefs.filters_open = open);
    }
}
