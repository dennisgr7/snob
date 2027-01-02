pub mod id;
pub mod line;
pub mod make;
pub mod scan;
pub mod show;
pub mod supervise;

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::store::fs_security::{
    lock_file, lock_is_held, remove_tree, replace_private, try_lock_file,
};
use crate::store::paths::{AccountPaths, JobId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use snob_core::Pk;
use snob_core::model::ListKind;

pub const COMMAND: &str = crate::platform::system::exe::JOB;

pub const SUPERVISOR_WITHIN: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walk {
    pub args: Vec<String>,
    pub command: &'static str,
    pub kinds: &'static [ListKind],
    pub target: Option<String>,
    pub max_pages: Option<u32>,
}

pub const SCHEMA: u32 = 1;

pub const GRACE: Duration = Duration::from_secs(30);

pub use crate::platform::system::detach::NEVER_INHERITED;

pub const LOST_AFTER: Duration = Duration::from_secs(30);

pub const HEARTBEAT: Duration = Duration::from_secs(30);

pub const KEEP_RESULT: Duration = Duration::from_secs(24 * 3600);

pub const KEEP_JOB: Duration = Duration::from_secs(7 * 24 * 3600);

const MOST_KEPT: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Job {
    pub schema: u32,
    pub id: String,
    pub created_at: i64,
    pub viewer_pk: Pk,
    pub tool: Option<String>,
    pub arguments: Value,
    pub argv: Vec<String>,
    pub globals: Vec<String>,
    pub estimate: Option<Value>,
    pub detached: Option<Detached>,
    pub started_by: Option<String>,
    pub max_wait_seconds: Option<u64>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Detached {
    LeftJob,
    InClientJob,
}

impl Detached {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LeftJob => "left_job",
            Self::InClientJob => "in_client_job",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct State {
    pub status: Status,
    pub started_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
    pub exit_number: Option<i32>,
    pub cancel: bool,
    pub failure: Option<String>,
    pub supervisor_pid: Option<u32>,
    pub child_pid: Option<u32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Queued,
    Running,
    Lost,
    Succeeded,
    Failed,
    Canceled,
    Stopped,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Lost => "lost",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
            Self::Stopped => "stopped",
        }
    }

    pub fn is_over(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }

    pub fn finished(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Canceled | Self::Stopped
        )
    }
}

pub fn derive_around(
    before: Option<&State>,
    held: bool,
    after: Option<&State>,
    created_at: i64,
    now: i64,
) -> Status {
    if let Some(after) = after
        && after.status.is_over()
    {
        return after.status;
    }
    derive(before, held, created_at, now)
}

pub fn derive(state: Option<&State>, held: bool, created_at: i64, now: i64) -> Status {
    if let Some(state) = state
        && state.status.is_over()
    {
        return state.status;
    }
    if held {
        return Status::Running;
    }
    match state {
        Some(_) => Status::Lost,
        None if now.saturating_sub(created_at) > LOST_AFTER.as_millis() as i64 => Status::Lost,
        None => Status::Queued,
    }
}

#[derive(Debug, Clone)]
pub struct Seen {
    pub id: JobId,
    pub dir: PathBuf,
    pub job: Option<Job>,
    pub state: Option<State>,
    pub held: bool,
    pub stop_asked: bool,
    pub status: Status,
}

impl Seen {
    pub fn created_at(&self) -> i64 {
        self.job
            .as_ref()
            .map(|job| job.created_at)
            .unwrap_or_else(|| modified_ms(&self.dir).unwrap_or(0))
    }

    pub fn last_alive(&self) -> i64 {
        let state = self.state.as_ref().map_or(0, |s| s.updated_at);
        state.max(self.created_at())
    }

    pub fn claim_frees_at(&self) -> Option<i64> {
        (self.status == Status::Lost && self.walked() && !self.walk_ended()).then(|| {
            let ttl = crate::store::db::snapshots::CLAIM_TTL_SECS * 1000;
            self.last_alive()
                .saturating_add(HEARTBEAT.as_millis() as i64)
                .saturating_add(ttl)
        })
    }

    pub fn walk(&self) -> Option<Walk> {
        self.job.as_ref().and_then(|job| line::read(&job.argv).ok())
    }

    pub fn walked(&self) -> bool {
        self.state.as_ref().is_some_and(|s| s.child_pid.is_some())
    }

    pub fn walk_ended(&self) -> bool {
        self.state
            .as_ref()
            .and_then(|s| s.child_pid)
            .is_some_and(|pid| {
                let alive = self
                    .last_alive()
                    .saturating_add(HEARTBEAT.as_millis() as i64);
                crate::store::db::claim_owner::ended(pid, alive)
            })
    }

    pub(crate) fn ended_at(&self) -> i64 {
        self.state
            .as_ref()
            .and_then(|s| s.finished_at)
            .unwrap_or_else(|| self.last_alive())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Free,
    Reuse(JobId),
}

pub fn vet(jobs: &[Seen], walk: &Walk, now: i64) -> anyhow::Result<Found> {
    use crate::foundations::exit::ExitError;
    use crate::foundations::sentences;
    use snob_core::outcome::Outcome;

    if let Some(running) = jobs.iter().find(|seen| !seen.status.is_over()) {
        if running.stop_asked {
            return Err(ExitError::new(
                Outcome::Error,
                format!(
                    "{} ({}) was asked to stop and is stopping, and one job runs at a time; \
                     nothing was started",
                    running.id,
                    show::walks(running)
                ),
            )
            .with_reason("job_stopping")
            .with_hint(format!(
                "ask again once it has stopped, which \"snob jobs show {}\" tells",
                running.id
            ))
            .into());
        }
        if running
            .walk()
            .is_some_and(|other| other.key() == walk.key())
        {
            return Ok(Found::Reuse(running.id.clone()));
        }
        return Err(ExitError::new(
            Outcome::Error,
            format!(
                "a job is already running for this account ({}, {}), and one runs at a time; \
                 nothing was started",
                running.id,
                show::walks(running)
            ),
        )
        .with_reason("too_many_jobs")
        .with_hint("wait for it to finish, or stop it with \"snob jobs cancel\"")
        .into());
    }
    if let Some((lost, frees_at)) = jobs.iter().find_map(|seen| {
        let frees_at = seen.claim_frees_at().filter(|&at| at > now)?;
        seen.walk()
            .is_some_and(|other| other.overlaps(walk))
            .then_some((seen, frees_at))
    }) {
        let frees = snob_core::EpochMs::new(frees_at).to_epoch_not_before();
        return Err(ExitError::new(
            Outcome::Error,
            format!(
                "{} stopped without letting go of {}, which another walk may not read until \
                 {}; nothing was started",
                lost.id,
                show::walks(lost),
                sentences::stored_on(frees)
            ),
        )
        .with_reason("walked_elsewhere")
        .with_hint("ask again after that, and the walk continues where it stopped")
        .with_retry_at(snob_core::EpochMs::new(frees_at))
        .into());
    }
    Ok(Found::Free)
}

pub fn check_ahead(account: &AccountPaths, walk: &Walk, now: i64) -> anyhow::Result<Found> {
    vet(&all(account, now)?, walk, now)
}

pub fn file(dir: &Path, name: &str) -> PathBuf {
    dir.join(name)
}

pub fn write(dir: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    replace_private(&file(dir, name), &file(dir, &format!("{name}.tmp")), &bytes)
        .map_err(|(_, e)| e)
}

pub fn read<T: serde::de::DeserializeOwned>(dir: &Path, name: &str) -> Option<T> {
    let bytes = std::fs::read(file(dir, name)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn modified_ms(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

pub fn look(account: &AccountPaths, id: &JobId, now: i64) -> io::Result<Option<Seen>> {
    let dir = account.job_dir(id);
    if !dir.is_dir() {
        return Ok(None);
    }
    let job: Option<Job> = read(&dir, "job.json");
    let before: Option<State> = read(&dir, "state.json");
    let held = lock_is_held(&file(&dir, "lock"))?.unwrap_or(false);
    let state: Option<State> = read(&dir, "state.json");
    let stop_asked = file(&dir, "stop").exists();
    let created_at = job
        .as_ref()
        .map(|job| job.created_at)
        .unwrap_or_else(|| modified_ms(&dir).unwrap_or(0));
    let status = derive_around(before.as_ref(), held, state.as_ref(), created_at, now);
    Ok(Some(Seen {
        id: id.clone(),
        dir,
        job,
        state,
        held,
        stop_asked,
        status,
    }))
}

pub fn all(account: &AccountPaths, now: i64) -> io::Result<Vec<Seen>> {
    let mut seen = Vec::new();
    for id in ids(account)? {
        if let Some(job) = look(account, &id, now)? {
            seen.push(job);
        }
    }
    Ok(seen)
}

fn ids(account: &AccountPaths) -> io::Result<Vec<JobId>> {
    let entries = match std::fs::read_dir(account.jobs_dir()) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut ids: Vec<JobId> = entries
        .flatten()
        .filter_map(|entry| JobId::parse(entry.file_name().to_str()?))
        .collect();
    ids.sort();
    Ok(ids)
}

pub fn lock_jobs(account: &AccountPaths) -> io::Result<Option<std::fs::File>> {
    if !account.create_jobs_dir().map_err(io::Error::other)? {
        return Ok(None);
    }
    lock_file(&account.jobs_dir().join(".lock")).map(Some)
}

pub fn sweep_if_free(account: &AccountPaths, now: i64) {
    if !account.jobs_dir().is_dir() {
        return;
    }
    if let Ok(Some(_lock)) = try_lock_file(&account.jobs_dir().join(".lock")) {
        sweep(account, now);
    }
}

pub fn ask_to_stop(seen: &Seen) -> io::Result<()> {
    private_marker(&file(&seen.dir, "stop"))
}

pub fn private_marker(path: &Path) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(false).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map(drop)
}

pub fn sweep(account: &AccountPaths, now: i64) {
    let Ok(jobs) = all(account, now) else {
        return;
    };
    let mut kept = Vec::new();
    for seen in jobs {
        if seen.held || !seen.status.is_over() {
            kept.push(seen);
            continue;
        }
        let age = now.saturating_sub(seen.ended_at());
        if age > KEEP_JOB.as_millis() as i64 {
            let _ = remove_tree(&seen.dir);
            continue;
        }
        if age > KEEP_RESULT.as_millis() as i64 {
            let _ = std::fs::remove_file(file(&seen.dir, "out.json"));
            let _ = std::fs::remove_file(file(&seen.dir, "out.json.partial"));
        }
        kept.push(seen);
    }
    let over = kept.len().saturating_sub(MOST_KEPT);
    for seen in kept
        .iter()
        .filter(|seen| !seen.held && seen.status.is_over())
        .take(over)
    {
        let _ = remove_tree(&seen.dir);
    }
}

pub struct Stopping {
    pub ids: Vec<JobId>,
    account: AccountPaths,
    _lock: Option<std::fs::File>,
}

impl Stopping {
    pub fn every_job_of(account: &AccountPaths) -> Self {
        let lock = match lock_jobs(account) {
            Ok(Some(lock)) => Some(lock),
            Ok(None) => {
                return Self {
                    ids: Vec::new(),
                    account: account.clone(),
                    _lock: None,
                };
            }
            Err(e) => {
                crate::foundations::host::warn(&format!(
                    "could not hold the jobs of {}: {e}; asking them to stop without it",
                    account.dir().display()
                ));
                None
            }
        };
        Self {
            ids: ask_every_job_to_stop(account),
            account: account.clone(),
            _lock: lock,
        }
    }

    pub fn wait(&self, within: Duration) -> bool {
        let deadline = std::time::Instant::now() + within;
        loop {
            let now = snob_core::clock::now_ms().get();
            let settled = self
                .ids
                .iter()
                .all(|id| match look(&self.account, id, now) {
                    Ok(Some(seen)) => seen.status.is_over() && !seen.held,
                    _ => true,
                });
            if settled {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn ask_every_job_to_stop(account: &AccountPaths) -> Vec<JobId> {
    let now = snob_core::clock::now_ms().get();
    let every = ids(account).unwrap_or_else(|e| {
        crate::foundations::host::warn(&format!(
            "could not read the jobs of {}: {e}; going on without stopping them",
            account.dir().display()
        ));
        Vec::new()
    });
    let mut asked = Vec::new();
    for id in every {
        let seen = match look(account, &id, now) {
            Ok(Some(seen)) => seen,
            Ok(None) => continue,
            Err(e) => {
                let sent = private_marker(&file(&account.job_dir(&id), "stop"));
                crate::foundations::host::warn(&format!(
                    "could not read job {}: {e}; {}, and going on",
                    id.as_str(),
                    match sent {
                        Ok(()) => "asked it to stop",
                        Err(_) => "could not ask it to stop either",
                    }
                ));
                continue;
            }
        };
        if seen.status.is_over() {
            continue;
        }
        match ask_to_stop(&seen) {
            Ok(()) => asked.push(seen.id),
            Err(e) => crate::foundations::host::warn(&format!(
                "could not ask job {} to stop: {e}; going on",
                seen.id.as_str()
            )),
        }
    }
    asked
}

pub const STOPPING_WITHIN: Duration = Duration::from_secs(GRACE.as_secs() + 5);

pub async fn stop_every_job(accounts: Vec<AccountPaths>) -> anyhow::Result<(Vec<Stopping>, bool)> {
    Ok(tokio::task::spawn_blocking(move || {
        let stopping: Vec<Stopping> = accounts.iter().map(Stopping::every_job_of).collect();
        let late = stopping
            .iter()
            .filter(|jobs| !jobs.wait(STOPPING_WITHIN))
            .count();
        let settled = late == 0;
        (stopping, settled)
    })
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::fs_security::create_private_dir;
    use crate::store::paths::AppPaths;

    fn state(status: Status) -> State {
        State {
            status,
            started_at: 0,
            updated_at: 0,
            finished_at: None,
            exit_number: None,
            cancel: false,
            failure: None,
            supervisor_pid: None,
            child_pid: None,
        }
    }

    #[test]
    fn a_job_whose_lock_is_free_and_state_unfinished_is_lost() {
        let running = state(Status::Running);
        assert_eq!(derive(Some(&running), false, 0, 1), Status::Lost);
        assert_eq!(derive(Some(&running), true, 0, 1), Status::Running);
        let late = LOST_AFTER.as_millis() as i64 + 1;
        assert_eq!(derive(None, false, 0, late), Status::Lost);
        for over in [
            Status::Succeeded,
            Status::Failed,
            Status::Canceled,
            Status::Stopped,
        ] {
            assert_eq!(derive(Some(&state(over)), true, 0, 1), over);
            assert_eq!(derive(Some(&state(over)), false, 0, late), over);
        }
    }

    #[test]
    fn a_job_read_as_it_ends_or_starts_is_never_lost() {
        let running = state(Status::Running);
        let ended = state(Status::Succeeded);
        assert_eq!(
            derive_around(Some(&running), false, Some(&ended), 0, 1),
            Status::Succeeded
        );
        assert_eq!(
            derive_around(None, false, Some(&running), 1_000, 1_000),
            Status::Queued
        );
        assert_eq!(
            derive_around(Some(&running), false, Some(&running), 0, 1),
            Status::Lost
        );
        assert_eq!(
            derive_around(Some(&running), true, Some(&running), 0, 1),
            Status::Running
        );
    }

    #[test]
    fn a_young_queued_job_is_not_lost() {
        assert_eq!(derive(None, false, 1_000, 1_000), Status::Queued);
        assert_eq!(
            derive(None, false, 1_000, 1_000 + LOST_AFTER.as_millis() as i64),
            Status::Queued
        );
        assert_eq!(derive(None, true, 1_000, 1_000), Status::Running);
    }

    fn account(tmp: &tempfile::TempDir) -> AccountPaths {
        AppPaths::rooted_at(tmp.path()).account(Pk::new(42))
    }

    fn made(account: &AccountPaths, at: i64, over: Option<(Status, i64)>) -> JobId {
        let id = id::new(at as u64).unwrap();
        let dir = account.job_dir(&id);
        create_private_dir(&dir).unwrap();
        let job = Job {
            schema: SCHEMA,
            id: id.to_string(),
            created_at: at,
            viewer_pk: account.pk(),
            tool: None,
            arguments: Value::Null,
            argv: vec!["followers".into()],
            globals: Vec::new(),
            estimate: None,
            detached: None,
            started_by: None,
            max_wait_seconds: None,
        };
        write(&dir, "job.json", &job).unwrap();
        std::fs::write(file(&dir, "out.json"), b"[]").unwrap();
        if let Some((status, finished)) = over {
            let mut ended = state(status);
            ended.finished_at = Some(finished);
            write(&dir, "state.json", &ended).unwrap();
        }
        id
    }

    #[test]
    fn retention_keeps_running_jobs_and_drops_old_ones() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        let day = 24 * 3600 * 1000;
        let now = 100 * day;
        let ancient_running = made(&account, now - 30 * day, None);
        let held = try_lock_file(&file(&account.job_dir(&ancient_running), "lock"))
            .unwrap()
            .unwrap();
        let week_old = made(
            &account,
            now - 9 * day,
            Some((Status::Succeeded, now - 8 * day)),
        );
        let two_days = made(
            &account,
            now - 2 * day,
            Some((Status::Failed, now - 2 * day)),
        );
        let fresh = made(&account, now - 1000, Some((Status::Succeeded, now - 1000)));

        sweep(&account, now);
        assert!(account.job_dir(&ancient_running).join("out.json").exists());
        assert!(!account.job_dir(&week_old).exists());
        assert!(account.job_dir(&two_days).exists());
        assert!(!account.job_dir(&two_days).join("out.json").exists());
        assert!(account.job_dir(&fresh).join("out.json").exists());

        for n in 0..MOST_KEPT {
            made(
                &account,
                now - 500 + n as i64,
                Some((Status::Succeeded, now - 10)),
            );
        }
        sweep(&account, now);
        let left = all(&account, now).unwrap();
        assert_eq!(left.len(), MOST_KEPT);
        assert!(left.iter().any(|seen| seen.id == ancient_running));
        assert!(!left.iter().any(|seen| seen.id == two_days));
        drop(held);
    }

    #[test]
    fn stopping_writes_a_stop_file_into_every_job_that_is_not_over() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        let now = snob_core::clock::now_ms().get();
        let queued = made(&account, now, None);
        let done = made(&account, now, Some((Status::Succeeded, now)));
        let stopping = Stopping::every_job_of(&account);
        assert_eq!(stopping.ids, std::slice::from_ref(&queued));
        assert!(account.job_dir(&queued).join("stop").exists());
        assert!(!account.job_dir(&done).join("stop").exists());
        assert!(!stopping.wait(Duration::from_millis(200)));
    }

    #[test]
    fn a_job_that_cannot_be_read_keeps_no_other_from_being_stopped() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        let now = snob_core::clock::now_ms().get();
        let unreadable = made(&account, now - 1, None);
        let lock = file(&account.job_dir(&unreadable), "lock");
        #[cfg(windows)]
        std::fs::create_dir(&lock).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("lock", &lock).unwrap();
        assert!(look(&account, &unreadable, now).is_err());
        let queued = made(&account, now, None);
        let stopping = Stopping::every_job_of(&account);
        assert_eq!(stopping.ids, std::slice::from_ref(&queued));
        assert!(account.job_dir(&queued).join("stop").exists());
        assert!(account.job_dir(&unreadable).join("stop").exists());
    }

    #[test]
    fn an_account_with_no_jobs_yet_is_held_while_it_is_left() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        account.ensure_dirs().unwrap();
        let stopping = Stopping::every_job_of(&account);
        assert!(stopping.ids.is_empty());
        let lock = account.jobs_dir().join(".lock");
        assert!(try_lock_file(&lock).unwrap().is_none(), "held");
        drop(stopping);
        assert!(try_lock_file(&lock).unwrap().is_some(), "let go of");
    }

    #[tokio::test]
    async fn a_jobs_directory_that_cannot_be_made_stops_nothing_and_fails_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        account.ensure_dirs().unwrap();
        std::fs::write(account.jobs_dir(), b"x").unwrap();
        assert!(lock_jobs(&account).is_err(), "the lock cannot be taken");
        let (stopping, _) = stop_every_job(vec![account.clone()]).await.unwrap();
        assert_eq!(stopping.len(), 1);
        assert!(stopping[0].ids.is_empty());
        assert!(stopping[0]._lock.is_none());
    }

    #[test]
    fn a_jobs_lock_that_cannot_be_taken_still_stops_every_job() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        account.ensure_dirs().unwrap();
        let now = snob_core::clock::now_ms().get();
        let queued = made(&account, now, None);
        let done = made(&account, now, Some((Status::Succeeded, now)));
        std::fs::create_dir(account.jobs_dir().join(".lock")).unwrap();
        assert!(lock_jobs(&account).is_err(), "the lock cannot be taken");
        let stopping = Stopping::every_job_of(&account);
        assert!(stopping._lock.is_none());
        assert_eq!(stopping.ids, std::slice::from_ref(&queued));
        assert!(account.job_dir(&queued).join("stop").exists());
        assert!(!account.job_dir(&done).join("stop").exists());
    }

    #[test]
    fn a_read_sweeps_when_the_lock_is_free() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        let day = 24 * 3600 * 1000;
        let now = 100 * day;
        let old = made(
            &account,
            now - 2 * day,
            Some((Status::Succeeded, now - 2 * day)),
        );
        let held = lock_jobs(&account).unwrap().unwrap();
        sweep_if_free(&account, now);
        assert!(account.job_dir(&old).join("out.json").exists(), "busy");
        drop(held);
        sweep_if_free(&account, now);
        assert!(!account.job_dir(&old).join("out.json").exists());
    }

    const FOLLOWERS: [&str; 4] = ["followers", "--format", "json", "--no-interactive"];

    fn walk(line: &[&str]) -> Walk {
        let line: Vec<String> = line.iter().map(|arg| arg.to_string()).collect();
        line::read(&line).unwrap()
    }

    fn seen(status: Status, stop_asked: bool, line: &[&str]) -> Seen {
        let id = id::new(1).unwrap();
        Seen {
            id: id.clone(),
            dir: PathBuf::new(),
            job: Some(Job {
                schema: SCHEMA,
                id: id.to_string(),
                created_at: 1,
                viewer_pk: Pk::new(42),
                tool: None,
                arguments: Value::Null,
                argv: line.iter().map(|arg| arg.to_string()).collect(),
                globals: Vec::new(),
                estimate: None,
                detached: None,
                started_by: None,
                max_wait_seconds: None,
            }),
            state: None,
            held: true,
            stop_asked,
            status,
        }
    }

    fn reason(vetted: anyhow::Result<Found>) -> Option<&'static str> {
        match vetted {
            Ok(_) => None,
            Err(e) => e
                .downcast_ref::<crate::foundations::exit::ExitError>()
                .and_then(crate::foundations::exit::ExitError::reason),
        }
    }

    #[test]
    fn a_job_asked_to_stop_is_never_reused() {
        for status in [Status::Queued, Status::Running] {
            let stopping = [seen(status, true, &FOLLOWERS)];
            assert_eq!(
                reason(vet(&stopping, &walk(&FOLLOWERS), 2)),
                Some("job_stopping")
            );
            assert_eq!(
                reason(vet(&stopping, &walk(&["following", "--format", "json"]), 2)),
                Some("job_stopping")
            );
        }
        let stopped = [seen(Status::Canceled, true, &FOLLOWERS)];
        assert_eq!(vet(&stopped, &walk(&FOLLOWERS), 2).unwrap(), Found::Free);
    }

    #[test]
    fn the_same_walk_is_reused_whatever_its_yes_and_another_is_refused() {
        let running = [seen(
            Status::Running,
            false,
            &[
                "followers",
                "someone",
                "-y",
                "--format",
                "json",
                "--confirmed-via=elicitation",
                "--confirmed-for=test 0",
            ],
        )];
        for line in [
            &["followers", "someone", "-y", "--format", "json"][..],
            &[
                "followers",
                "someone",
                "-y",
                "--format",
                "json",
                "--confirmed-via=chat",
            ][..],
        ] {
            assert!(
                matches!(vet(&running, &walk(line), 2), Ok(Found::Reuse(_))),
                "{line:?}"
            );
        }
        assert_eq!(
            reason(vet(&running, &walk(&FOLLOWERS), 2)),
            Some("too_many_jobs")
        );
    }

    #[test]
    fn a_lost_job_that_never_walked_holds_no_list() {
        let state = |child_pid| State {
            status: Status::Lost,
            started_at: 1,
            updated_at: 1,
            finished_at: Some(2),
            exit_number: None,
            cancel: false,
            failure: Some("started_late".into()),
            supervisor_pid: Some(7),
            child_pid,
        };
        let lost = |state| {
            let mut seen = seen(Status::Lost, false, &FOLLOWERS);
            seen.held = false;
            seen.state = state;
            [seen]
        };
        for never in [None, Some(state(None))] {
            assert_eq!(
                vet(&lost(never), &walk(&FOLLOWERS), 2).unwrap(),
                Found::Free,
                "a job that never walked"
            );
        }
        let mut running = state(Some(std::process::id()));
        running.updated_at = snob_core::clock::now_ms().get();
        assert_eq!(
            reason(vet(&lost(Some(running)), &walk(&FOLLOWERS), 2)),
            Some("walked_elsewhere")
        );
    }

    #[test]
    fn a_lost_job_whose_walk_has_ended_holds_no_list() {
        let now = snob_core::clock::now_ms().get();
        let pid = crate::store::db::claim_owner::tests::exited_child();
        let mut seen = seen(Status::Lost, false, &FOLLOWERS);
        seen.held = false;
        seen.state = Some(State {
            status: Status::Lost,
            started_at: now,
            updated_at: now,
            finished_at: None,
            exit_number: None,
            cancel: false,
            failure: None,
            supervisor_pid: None,
            child_pid: Some(pid),
        });
        assert!(seen.walk_ended());
        assert_eq!(seen.claim_frees_at(), None);
        assert_eq!(vet(&[seen], &walk(&FOLLOWERS), now).unwrap(), Found::Free);
    }

    #[test]
    fn a_check_ahead_reads_the_jobs_and_writes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        let now = snob_core::clock::now_ms().get();
        assert_eq!(
            check_ahead(&account, &walk(&FOLLOWERS), now).unwrap(),
            Found::Free
        );
        assert!(!account.jobs_dir().exists());
        let day = 24 * 3600 * 1000;
        let old = made(
            &account,
            now - 2 * day,
            Some((Status::Succeeded, now - 2 * day)),
        );
        check_ahead(&account, &walk(&FOLLOWERS), now).unwrap();
        assert!(account.job_dir(&old).join("out.json").exists(), "not swept");
        assert!(!account.jobs_dir().join(".lock").exists());
    }

    #[test]
    fn an_account_with_no_jobs_has_none_to_stop_and_gets_no_directory() {
        let tmp = tempfile::tempdir().unwrap();
        let account = account(&tmp);
        let stopping = Stopping::every_job_of(&account);
        assert!(stopping.ids.is_empty());
        assert!(stopping.wait(Duration::ZERO));
        assert!(!account.jobs_dir().exists());
    }
}
