//! Snapshot assembly for `snob status`: everything stored for an account
//! (session, budget, cooldown, lists, monitor runs, answers, agent acts,
//! active jobs, and updater state), read without sending anything to Instagram.

use std::time::Duration;

use crate::store::db::answers::{self, AnswersDay};
use crate::store::db::rate_budget::{self, BudgetState};
use crate::store::db::shared::Shared;
use crate::store::db::{Store, accounts, mcp_acts, snapshots, users, watch as watch_store};
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::registry::Registry;
use crate::store::secrets::SecretStore;
use anyhow::Result;
use snob_core::model::ListKind;
use snob_core::{Epoch, EpochMs};

/// Which sections of `snob status` a caller asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sections {
    pub session: bool,
    pub budget: bool,
    pub answers: bool,
    pub cooldown: bool,
    pub lists: bool,
    pub watch: bool,
    pub agents: bool,
    pub jobs: bool,
}

impl Sections {
    /// Every section included.
    pub const fn all() -> Self {
        Self {
            session: true,
            budget: true,
            answers: true,
            cooldown: true,
            lists: true,
            watch: true,
            agents: true,
            jobs: true,
        }
    }

    /// Whether at least one section is selected.
    pub const fn any(&self) -> bool {
        self.session
            || self.budget
            || self.answers
            || self.cooldown
            || self.lists
            || self.watch
            || self.agents
            || self.jobs
    }

    /// The JSON keys of the sections selected, in the order they appear.
    pub fn names(&self) -> Vec<&'static str> {
        [
            (self.session, "session"),
            (self.budget, "budget"),
            (self.answers, "answers"),
            (self.cooldown, "cooldown"),
            (self.lists, "lists"),
            (self.watch, "watch"),
            (self.agents, "agents"),
            (self.jobs, "jobs"),
        ]
        .into_iter()
        .filter_map(|(shown, name)| shown.then_some(name))
        .collect()
    }
}

/// The answers of the day, and how much longer than its shortest the next
/// step would be for them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answered {
    pub day: AnswersDay,
    pub slowing: Option<Duration>,
}

/// The floor slow answers put under a step, when it is longer than the
/// shortest step the pace draws: only then does it lengthen any.
pub fn slowing(floor: Option<Duration>) -> Option<Duration> {
    let shortest = Duration::from_millis(snob_ig::pace::STEP_MS.0);
    floor.filter(|floor| *floor > shortest)
}

/// One of the account's own lists, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredList {
    pub kind: ListKind,
    pub latest: Option<snapshots::Snapshot>,
    pub resumable: bool,
    pub counter: Option<u64>,
    pub polled_at: Option<Epoch>,
}

/// Everything read for the account's status, ready for a front to render.
#[derive(Debug)]
pub struct Snapshot {
    pub sections: Sections,
    pub session: snob_core::session::Session,
    pub storage: &'static str,
    pub budget: BudgetState,
    pub answered: Answered,
    pub held: Option<EpochMs>,
    pub braked: Vec<String>,
    pub lists: Vec<StoredList>,
    pub runs: Vec<(watch_store::Run, Option<String>)>,
    pub acts: Vec<mcp_acts::Act>,
    pub jobs: Vec<crate::automation::jobs::Seen>,
    pub now: EpochMs,
    pub update: Option<serde_json::Value>,
}

impl Snapshot {
    /// How many of the acts were writes (follows, unfollows and likes): what
    /// the cap counts.
    pub fn agent_writes(&self) -> usize {
        self.acts.iter().filter(|act| act.is_write()).count()
    }
}

/// What reading an account's status produced.
#[derive(Debug)]
pub enum Status {
    /// No usable session is stored here (either missing or signed out on this computer).
    NoSession {
        why: &'static str,
        update: Option<serde_json::Value>,
    },
    /// A usable session and the requested sections.
    Ready(Box<Snapshot>),
}

/// Reads the status snapshot for `account` at the current clock time.
pub fn read(
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
    sections: Sections,
    include_update: bool,
    sandboxed: bool,
) -> Result<Status> {
    read_at(
        secrets,
        paths,
        account,
        sections,
        include_update,
        sandboxed,
        snob_core::clock::now_ms(),
    )
}

/// [`read`] evaluated at `now`.
pub fn read_at(
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
    sections: Sections,
    include_update: bool,
    sandboxed: bool,
    now: EpochMs,
) -> Result<Status> {
    let update = include_update.then(|| crate::platform::update::report(paths, sandboxed));
    // Where the session was found, not where this run would put a new one:
    // on a machine with no keyring, `login` fell back to the file, and every
    // later run reads it from there.
    let located = match account {
        Some(account) => secrets.session_of(account).load_located()?,
        None => None,
    };
    let (Some((session, storage)), Some(account)) = (located, account) else {
        return Ok(Status::NoSession {
            why: "no session is stored on this computer",
            update,
        });
    };
    // A session this computer no longer sends as is no session to report on
    // either, and is said as what it is: every command refuses it at its
    // start (`App::open`), with the same code.
    if crate::browser::owner::signed_out(paths, &session) {
        return Ok(Status::NoSession {
            why: crate::runtime::sentences::SIGNED_OUT_HERE,
            update,
        });
    }

    // An account that has never sent anything has no database, and its
    // budget is at rest: read over an empty one rather than making its file.
    let store = match Store::read_existing(account)? {
        Some(store) => store,
        None => Store::in_memory()?,
    };
    let shared = Shared::read_existing(paths).unwrap_or_else(|e| {
        tracing::debug!(error = %e, "shared.db could not be read; no brake is reported");
        None
    });
    let budget = rate_budget::state(store.conn(), shared.as_ref(), now)?;
    let held = budget.held_until(now);
    let braked = braked_names(&budget, held, paths);

    let pk = account.pk();
    let mut lists = Vec::new();
    if sections.lists {
        let counters = accounts::find(store.conn(), pk)?;
        for kind in [ListKind::Followers, ListKind::Following] {
            lists.push(StoredList {
                kind,
                latest: snapshots::latest_complete(store.conn(), pk, kind)?,
                resumable: snapshots::is_resumable(store.conn(), pk, kind)?,
                counter: counters.as_ref().and_then(|c| c.counter(kind)),
                polled_at: counters.as_ref().and_then(|c| c.polled_at),
            });
        }
    }
    let mut runs = Vec::new();
    if sections.watch {
        for run in watch_store::last_runs(store.conn())? {
            let name = users::name(store.conn(), run.account_pk)?;
            runs.push((run, name));
        }
    }

    // How long Instagram's answers took, and the floor the pace would put
    // under the next step from the latest of them (`Pacer::slowed`).
    let answered = if sections.answers {
        let rule = snob_ig::pace::Pace::default().slow;
        let recent = answers::recent_waits(store.conn(), rule.since(now), rule.samples)?;
        Answered {
            day: answers::last_day(store.conn(), now)?,
            slowing: slowing(rule.floor(&recent)),
        }
    } else {
        Answered::default()
    };

    // What agents were told yes to, through `snob mcp`: the day the cap on
    // their writes counts.
    let acts = if sections.agents {
        mcp_acts::last_day(store.conn(), now)?
    } else {
        Vec::new()
    };
    // The walks agents left running, read from their files and their locks,
    // which asking does not write (`crate::automation::jobs::look`).
    let jobs = if sections.jobs {
        crate::automation::jobs::all(account, now.get())?
            .into_iter()
            .filter(|seen| !seen.status.finished())
            .collect()
    } else {
        Vec::new()
    };

    Ok(Status::Ready(Box::new(Snapshot {
        sections,
        session,
        storage: storage.as_str(),
        budget,
        answered,
        held,
        braked,
        lists,
        runs,
        acts,
        jobs,
        now,
        update,
    })))
}

/// The accounts whose push-backs braked every account, named from the
/// registry, when the brake is what holds this one.
fn braked_names(budget: &BudgetState, held: Option<EpochMs>, paths: &AppPaths) -> Vec<String> {
    let Some(brake) = &budget.brake else {
        return Vec::new();
    };
    if held != Some(brake.until) {
        return Vec::new();
    }
    let registry = Registry::load(paths).unwrap_or_default();
    brake
        .accounts
        .iter()
        .map(|&pk| {
            crate::runtime::sentences::label(pk, registry.get(pk).map(|r| r.username.as_str()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Pk;
    use snob_core::session::{Session, SessionOrigin};

    #[test]
    fn slowing_only_keeps_floors_above_the_shortest_step() {
        assert_eq!(slowing(Some(Duration::from_millis(900))), None);
        assert_eq!(
            slowing(Some(Duration::from_millis(6_400))),
            Some(Duration::from_millis(6_400))
        );
    }

    #[test]
    fn missing_and_signed_out_sessions_report_no_session() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-status-{}", std::process::id()));
        let now = snob_core::clock::now_ms();

        let status = read_at(&secrets, &paths, None, Sections::all(), true, true, now).unwrap();
        match status {
            Status::NoSession { why, update } => {
                assert_eq!(why, "no session is stored on this computer");
                assert!(update.is_some());
            }
            Status::Ready(_) => panic!("expected NoSession"),
        }

        let account = paths.account(Pk::new(42));
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        secrets.session_of(&account).save(&session).unwrap();
        // Saved without `admit_session` => signed out on this computer.
        let status = read_at(
            &secrets,
            &paths,
            Some(&account),
            Sections::all(),
            false,
            true,
            now,
        )
        .unwrap();
        match status {
            Status::NoSession { why, update } => {
                assert_eq!(why, crate::runtime::sentences::SIGNED_OUT_HERE);
                assert!(update.is_none());
            }
            Status::Ready(_) => panic!("expected NoSession for signed out session"),
        }

        account.admit_session(session.created_at).unwrap();
        let status = read_at(
            &secrets,
            &paths,
            Some(&account),
            Sections::all(),
            true,
            true,
            now,
        )
        .unwrap();
        match status {
            Status::Ready(snapshot) => {
                assert_eq!(snapshot.session.ds_user_id, Pk::new(42));
                assert_eq!(snapshot.storage, "file");
                assert_eq!(snapshot.lists.len(), 2);
                assert!(snapshot.update.is_some());
            }
            Status::NoSession { .. } => panic!("expected Ready"),
        }
        secrets.session_of(&account).delete().unwrap();
    }
}
