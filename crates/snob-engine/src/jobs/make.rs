use std::ffi::OsString;
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;
use snob_core::Pk;
use snob_ig::pace::CancelToken;

use super::{Detached, Found, Job, SCHEMA, SUPERVISOR_WITHIN, State, Status, Walk, show};
use crate::foundations::sentences;
use crate::platform::system;
use crate::store::paths::{AccountPaths, JobId};
use crate::store::secrets::SessionStore;

const STOPPED_WITHIN: Duration = Duration::from_secs(10);

const MOST_TOOL: usize = 64;

#[derive(Debug, Clone)]
pub struct Wanted {
    pub walk: Walk,
    pub tool: Option<String>,
    pub arguments: Value,
    pub started_by: Option<String>,
    pub max_wait: Option<Duration>,
    pub settings: Vec<OsString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Made {
    New(JobId),
    Reused(JobId),
}

impl Made {
    pub fn id(&self) -> &JobId {
        match self {
            Self::New(id) | Self::Reused(id) => id,
        }
    }

    pub fn reused(&self) -> bool {
        matches!(self, Self::Reused(_))
    }
}

pub fn globals(account: Pk, settings: &[OsString]) -> Vec<OsString> {
    let mut globals: Vec<OsString> = vec!["--account".into(), account.to_string().into()];
    globals.extend(settings.iter().cloned());
    globals
}

pub fn supervisor(account: Pk, settings: &[OsString], max_wait: Option<Duration>) -> Vec<OsString> {
    let mut args = globals(account, settings);
    if let Some(wait) = max_wait {
        args.push("--max-wait".into());
        args.push(format!("{}s", wait.as_secs()).into());
    }
    args
}

pub fn check(account: &AccountPaths, secrets: &SessionStore, walk: &Walk) -> Result<Found> {
    crate::agents::mcp_acts::session_ahead(secrets, account)?;
    let now = snob_core::clock::now_ms();
    let found = super::check_ahead(account, walk, now.get())?;
    let query = walk.query().map_err(anyhow::Error::msg)?;
    crate::actions::lists::cooldown::refused_if_held(account, walk.kinds, &query, now)?;
    Ok(found)
}

pub fn make(account: &AccountPaths, secrets: &SessionStore, wanted: Wanted) -> Result<Made> {
    crate::agents::mcp_acts::session_ahead(secrets, account)?;
    let query = wanted.walk.query().map_err(anyhow::Error::msg)?;
    let estimate = crate::actions::lists::estimate::estimate_for(
        secrets,
        account,
        &query,
        wanted.walk.kinds,
        crate::foundations::ig::a_client_would_use_a_page(),
    )
    .ok()
    .map(|(_, estimate)| snob_core::doc::json(&crate::actions::lists::estimate::cost(&estimate)));
    let job = Job {
        schema: SCHEMA,
        id: String::new(),
        created_at: snob_core::clock::now_ms().get(),
        viewer_pk: account.pk(),
        tool: wanted.tool.as_deref().map(|tool| {
            snob_core::model::printable(tool)
                .chars()
                .take(MOST_TOOL)
                .collect()
        }),
        arguments: wanted.arguments,
        argv: wanted.walk.args.clone(),
        globals: globals(account.pk(), &wanted.settings)
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect(),
        estimate,
        detached: None,
        started_by: wanted
            .started_by
            .as_deref()
            .and_then(|by| crate::session::app::client_label(by, "")),
        max_wait_seconds: wanted.max_wait.map(|wait| wait.as_secs()),
    };
    let supervisor = supervisor(account.pk(), &wanted.settings, wanted.max_wait);
    start(account, secrets, job, &wanted.walk, supervisor)
}

fn start(
    account: &AccountPaths,
    secrets: &SessionStore,
    mut job: Job,
    walk: &Walk,
    supervisor: Vec<OsString>,
) -> Result<Made> {
    let Some(_lock) = super::lock_jobs(account)? else {
        return Err(sentences::no_session());
    };
    let Some(session) = secrets
        .load()?
        .filter(|session| session.ds_user_id == account.pk())
    else {
        return Err(sentences::no_session());
    };
    if crate::browser::owner::signed_out(account, &session) {
        return Err(sentences::signed_out_here());
    }
    let now = snob_core::clock::now_ms().get();
    super::sweep(account, now);
    if let Found::Reuse(id) = super::vet(&super::all(account, now)?, walk, now)? {
        return Ok(Made::Reused(id));
    }

    let id = super::id::new(u64::try_from(now).unwrap_or(0))?;
    let dir = account.job_dir(&id);
    crate::store::fs_security::create_private_dir(&dir)?;
    super::private_marker(&super::file(&dir, "lock"))?;
    job.id = id.to_string();
    super::write(&dir, "job.json", &job)?;

    let args = system::exe::Work::JobRun { id: id.as_str() }.argv(supervisor);
    let started = system::exe::program().and_then(|exe| {
        system::detach::spawn(&exe, &args, None, &super::file(&dir, "supervisor.log"))
    });
    let started = match started {
        Ok(started) => started,
        Err(e) => {
            let _ = super::write(
                &dir,
                "state.json",
                &State {
                    status: Status::Failed,
                    started_at: now,
                    updated_at: now,
                    finished_at: Some(now),
                    exit_number: None,
                    cancel: false,
                    failure: Some("not_started".into()),
                    supervisor_pid: None,
                    child_pid: None,
                },
            );
            return Err(anyhow::Error::new(e).context("the job's supervisor could not be started"));
        }
    };
    job.detached = Some(if started.left_job {
        Detached::LeftJob
    } else {
        Detached::InClientJob
    });
    super::write(&dir, "job.json", &job)?;
    Ok(Made::New(id))
}

pub async fn settle(
    account: &AccountPaths,
    made: &Made,
    wait: Duration,
    token: &CancelToken,
) -> Result<Option<Value>> {
    let id = made.id();
    let look = || -> Result<super::Seen> {
        super::look(account, id, snob_core::clock::now_ms().get())?
            .ok_or_else(|| show::no_such_job(id.as_str()))
    };
    let mut seen = look()?;
    let taken: fn(Status) -> bool = |status| status != Status::Queued;
    for (within, enough) in [(SUPERVISOR_WITHIN, taken), (wait, Status::is_over)] {
        let (now_seen, canceled) = show::wait_until(account, seen, within, enough, token).await?;
        seen = now_seen;
        if canceled {
            if !made.reused() {
                super::ask_to_stop(&seen)?;
                let until = tokio::time::Instant::now() + STOPPED_WITHIN;
                while !seen.status.is_over() && tokio::time::Instant::now() < until {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    seen = look()?;
                }
            }
            return Ok(None);
        }
    }
    let mut out = show::whole(&seen, snob_core::clock::now_ms().get());
    out["reused"] = Value::Bool(made.reused());
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jobs_globals_name_the_account_by_id_before_the_hosts_settings() {
        let settings = ["--no-keyring", "--strict-roots"].map(OsString::from);
        assert_eq!(
            globals(Pk::new(42), &settings),
            ["--account", "42", "--no-keyring", "--strict-roots"].map(OsString::from)
        );
        assert!(
            !supervisor(Pk::new(42), &settings, None)
                .iter()
                .any(|arg| arg == "--max-wait")
        );
    }

    #[test]
    fn a_supervisor_is_given_the_wait_once() {
        let supervisor = supervisor(Pk::new(42), &[], Some(Duration::from_secs(90)));
        assert_eq!(
            supervisor.iter().filter(|arg| *arg == "--max-wait").count(),
            1
        );
        assert_eq!(
            supervisor.last().map(OsString::as_os_str),
            Some("90s".as_ref())
        );
    }
}
