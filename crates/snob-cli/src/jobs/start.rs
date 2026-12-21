use std::ffi::OsString;
use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};
use snob_core::outcome::Outcome;
use snob_engine::foundations::exit::ExitError;
use snob_engine::foundations::sentences;
use snob_engine::jobs::{self, Detached, Found, Job, SCHEMA, SUPERVISOR_WITHIN, Status, show};
use snob_engine::local::paths::{AccountPaths, JobId};
use snob_engine::local::secrets::{SecretStore, SessionStore};
use snob_engine::platform::system;

use super::argv;
use crate::cli::{Cli, JobStartArgs};

const STOPPED_WITHIN: Duration = Duration::from_secs(10);

enum Made {
    New(JobId),
    Reused(JobId),
}

fn refused(why: String) -> anyhow::Error {
    ExitError::new(Outcome::Error, format!("{why}; nothing was started"))
        .with_reason("refused_argv")
        .into()
}

pub async fn run(
    cli: &Cli,
    args: &JobStartArgs,
    store: &SecretStore,
    account: &AccountPaths,
) -> Result<Outcome> {
    match start(cli, args, store, account).await? {
        Some(out) => {
            crate::ui::say!("{}", serde_json::to_string(&out)?);
            Ok(Outcome::Ok)
        }
        None => Ok(Outcome::Interrupted),
    }
}

pub async fn start(
    cli: &Cli,
    args: &JobStartArgs,
    store: &SecretStore,
    account: &AccountPaths,
) -> Result<Option<Value>> {
    let checked = argv::check(&args.command).map_err(refused)?;
    let arguments = match &args.arguments {
        None => json!({}),
        Some(text) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| refused("--arguments is not a JSON object".into()))?,
    };
    let secrets = store.session_of(account);
    snob_engine::agents::mcp_acts::session_ahead(&secrets, account)?;
    if args.check {
        let account = account.clone();
        let found = tokio::task::spawn_blocking(move || {
            let now = snob_core::clock::now_ms();
            let found = jobs::check_ahead(&account, &checked.line, now.get())?;
            refused_in_cooldown(&account, &checked, now)?;
            Ok::<_, anyhow::Error>(found)
        })
        .await??;
        return Ok(Some(match found {
            Found::Free => json!({ "would": "start" }),
            Found::Reuse(id) => json!({ "would": "reuse", "job_id": id.as_str() }),
        }));
    }
    let estimate = snob_engine::actions::lists::estimate::estimate_for(
        &secrets,
        account,
        &crate::commands::common::query(&checked.typed, &checked.walk),
        checked.line.kinds,
        snob_engine::foundations::ig::a_client_would_use_a_page(),
    )
    .ok()
    .map(|(_, estimate)| {
        snob_core::doc::json(&snob_engine::actions::lists::estimate::cost(&estimate))
    });

    let globals = argv::globals(cli, account.pk())?;
    let now = snob_core::clock::now_ms().get();
    let job = Job {
        schema: SCHEMA,
        id: String::new(),
        created_at: now,
        viewer_pk: account.pk(),
        tool: args
            .tool
            .as_deref()
            .map(|tool| snob_core::model::printable(tool).chars().take(64).collect()),
        arguments,
        argv: checked.line.args.clone(),
        globals: globals
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect(),
        estimate,
        detached: None,
        started_by: args
            .started_by
            .as_deref()
            .and_then(|by| snob_engine::session::app::client_label(by, "")),
        max_wait_seconds: cli.max_wait.map(|wait| wait.as_secs()),
    };
    let supervisor = argv::supervisor(cli, account.pk())?;
    let made = {
        let account = account.clone();
        tokio::task::spawn_blocking(move || make(&account, &secrets, job, &checked, supervisor))
            .await??
    };
    let (id, ours) = match made {
        Made::New(id) => (id, true),
        Made::Reused(id) => (id, false),
    };

    let token = system::interrupt::install();
    let look = || -> Result<jobs::Seen> {
        jobs::look(account, &id, snob_core::clock::now_ms().get())?
            .ok_or_else(|| show::no_such_job(id.as_str()))
    };
    let mut seen = look()?;
    let taken: fn(Status) -> bool = |status| status != Status::Queued;
    for (within, enough) in [(SUPERVISOR_WITHIN, taken), (args.wait, Status::is_over)] {
        let (now_seen, canceled) = show::wait_until(account, seen, within, enough, &token).await?;
        seen = now_seen;
        if canceled {
            if ours {
                jobs::ask_to_stop(&seen)?;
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
    out["reused"] = Value::Bool(!ours);
    Ok(Some(out))
}

fn refused_in_cooldown(
    account: &AccountPaths,
    checked: &argv::Checked,
    now: snob_core::EpochMs,
) -> Result<()> {
    let query = crate::commands::common::query(&checked.typed, &checked.walk);
    snob_engine::actions::lists::cooldown::refused_if_held(account, checked.line.kinds, &query, now)
}

fn make(
    account: &AccountPaths,
    secrets: &SessionStore,
    mut job: Job,
    checked: &argv::Checked,
    supervisor_globals: Vec<OsString>,
) -> Result<Made> {
    let Some(_lock) = jobs::lock_jobs(account)? else {
        return Err(sentences::no_session());
    };
    let Some(session) = secrets
        .load()?
        .filter(|session| session.ds_user_id == account.pk())
    else {
        return Err(sentences::no_session());
    };
    if snob_engine::browser::owner::signed_out(account, &session) {
        return Err(sentences::signed_out_here());
    }
    let now = snob_core::clock::now_ms().get();
    jobs::sweep(account, now);
    if let Found::Reuse(id) = jobs::vet(&jobs::all(account, now)?, &checked.line, now)? {
        return Ok(Made::Reused(id));
    }

    let id = jobs::id::new(u64::try_from(now).unwrap_or(0))?;
    let dir = account.job_dir(&id);
    snob_engine::local::fs_security::create_private_dir(&dir)?;
    jobs::private_marker(&jobs::file(&dir, "lock"))?;
    job.id = id.to_string();
    jobs::write(&dir, "job.json", &job)?;

    let args = system::exe::Work::JobRun { id: id.as_str() }.argv(supervisor_globals);
    let exe = system::exe::program()?;
    let started = system::detach::spawn(&exe, &args, None, &jobs::file(&dir, "supervisor.log"));
    let started = match started {
        Ok(started) => started,
        Err(e) => {
            let _ = jobs::write(
                &dir,
                "state.json",
                &jobs::State {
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
    jobs::write(&dir, "job.json", &job)?;
    Ok(Made::New(id))
}
