//! `snob __job start`: checks a walk, makes it a job, starts its supervisor,
//! and answers with **exactly one compact JSON document** on standard output.
//!
//! - under the account's jobs lock, so two starts at once make one job:
//!   checks the session again (a purge or a logout deletes it holding that
//!   lock, so a start that waited makes nothing); sweeps (`jobs::sweep`);
//!   answers with the job already running the same walk (`reused`), or the
//!   refusal the engine's `jobs::vet` gives; and makes the job's directory
//!   and record;
//!
//! **`--check` makes nothing**: past the command's and the session's checks it
//! answers `{"would": "start"}`, or `{"would": "reuse", "job_id": …}`, or the
//! refusal a start would meet now, reading the jobs and writing nothing, and in
//! a cooldown the refusal the walk itself would meet then (a refresh, or
//! nothing stored to serve).
//!
//! **A job is left running only once its id has been handed over.**

use std::ffi::OsString;
use std::time::Duration;

use anyhow::Result;
use serde_json::{Value, json};
use snob_engine::automation::jobs::{
    self, COMMAND, Detached, Found, Job, SCHEMA, SUPERVISOR_WITHIN, Status, show,
};
use snob_engine::platform::system;
use snob_engine::runtime::exit::{ExitCode, ExitError};
use snob_engine::runtime::paths::{AccountPaths, JobId};
use snob_engine::runtime::secrets::{SecretStore, SessionStore};
use snob_engine::runtime::sentences;

use super::argv;
use crate::cli::{Cli, JobStartArgs};

/// How long the start waits for the job it asks to stop to have stopped,
/// before it exits anyway; the job stops on its own either way.
const STOPPED_WITHIN: Duration = Duration::from_secs(10);

/// Re-exports [`argv::settings`] for the binary crate's `mcp_globals`.
pub fn settings(cli: &Cli) -> std::io::Result<Vec<OsString>> {
    argv::settings(cli)
}

/// What the jobs lock was taken for.
enum Made {
    New(JobId),
    Reused(JobId),
}

fn refused(why: String) -> anyhow::Error {
    ExitError::new(ExitCode::Error, format!("{why}; nothing was started"))
        .with_reason("refused_argv")
        .into()
}

pub async fn run(
    cli: &Cli,
    args: &JobStartArgs,
    store: &SecretStore,
    account: &AccountPaths,
) -> Result<ExitCode> {
    match start(cli, args, store, account).await? {
        Some(out) => {
            crate::ui::say!("{}", serde_json::to_string(&out)?);
            Ok(ExitCode::Ok)
        }
        None => Ok(ExitCode::Interrupted),
    }
}

/// What [`run`] prints, or `None` when it was stopped before the job's id could
/// be handed over (the job it made then asked to stop).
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
    snob_engine::runtime::mcp_acts::session_ahead(&secrets, account)?;
    if args.check {
        let account = account.clone();
        let found = tokio::task::spawn_blocking(move || {
            let now = snob_core::clock::now_ms();
            let found = jobs::check_ahead(&account, &checked.walk(), now.get())?;
            refused_in_cooldown(&account, &checked, now)?;
            Ok::<_, anyhow::Error>(found)
        })
        .await??;
        return Ok(Some(match found {
            Found::Free => json!({ "would": "start" }),
            Found::Reuse(id) => json!({ "would": "reuse", "job_id": id.as_str() }),
        }));
    }
    // What it would cost, said with the job; nothing is sent to know it, and
    // a job is still started when it cannot be told.
    let estimate = snob_engine::actions::lists::estimate::estimate_for(
        &secrets,
        account,
        &crate::commands::common::query(&checked.typed, &checked.walk),
        checked.kinds,
        snob_engine::runtime::ig::a_client_would_use_a_page(),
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
        argv: checked.args.clone(),
        globals: globals
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect(),
        estimate,
        detached: None,
        started_by: args
            .started_by
            .as_deref()
            .and_then(|by| snob_engine::runtime::app::client_label(by, "")),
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
    // The supervisor taking the job, then the walk ending.
    let taken: fn(Status) -> bool = |status| status != Status::Queued;
    for (within, enough) in [(SUPERVISOR_WITHIN, taken), (args.wait, Status::is_over)] {
        let (now_seen, canceled) = show::wait_until(account, seen, within, enough, &token).await?;
        seen = now_seen;
        if canceled {
            if ours {
                // Not handed over yet: nobody would ever ask for it.
                jobs::ask_to_stop(&seen)?;
                // Waited for without the token, which is canceled now and
                // would end every wait at once.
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

/// For `--check`: the refusal the walk `checked` would meet now in a cooldown,
/// **reading only**: a refresh, an account never resolved here, or a list with
/// nothing stored, each refused as the walk's own run refuses it
/// (`actions::lists::cooldown::stored`).
fn refused_in_cooldown(
    account: &AccountPaths,
    checked: &argv::Checked,
    now: snob_core::EpochMs,
) -> Result<()> {
    let query = crate::commands::common::query(&checked.typed, &checked.walk);
    snob_engine::actions::lists::cooldown::refused_if_held(account, checked.kinds, &query, now)
}

/// Under the account's jobs lock: sweeps, finds a job to reuse or a reason to
/// refuse (`jobs::vet`), or makes the job and starts its supervisor.
///
/// **The session is asked about again under the lock**, which a purge or a
/// logout holds while it deletes the session (`snob_engine::automation::jobs::Stopping`): a start that
/// passed the first check and then waited on the lock finds the session gone
/// and makes nothing (exit 3), rather than a job in what is being removed.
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
    // Asked again under the lock, as the session is: a logout may have
    // signed it out while this waited on it.
    if snob_engine::browser::owner::signed_out(account, &session) {
        return Err(sentences::signed_out_here());
    }
    let now = snob_core::clock::now_ms().get();
    jobs::sweep(account, now);
    if let Found::Reuse(id) = jobs::vet(&jobs::all(account, now)?, &checked.walk(), now)? {
        return Ok(Made::Reused(id));
    }

    let id = jobs::id::new(u64::try_from(now).unwrap_or(0))?;
    let dir = account.job_dir(&id);
    snob_engine::runtime::fs_security::create_private_dir(&dir)?;
    // The lock the supervisor holds, there before it is: a job whose lock
    // file is missing reads as nobody running it.
    jobs::private_marker(&jobs::file(&dir, "lock"))?;
    job.id = id.to_string();
    jobs::write(&dir, "job.json", &job)?;

    let mut args = supervisor_globals;
    args.extend([COMMAND.into(), "run".into(), id.as_str().into()]);
    // The program is this one, never a path read from anywhere (AGENTS.md,
    // "The MCP server": a supervisor runs itself).
    let exe = system::exe::program()?;
    let started = system::detach::spawn(&exe, &args, None, &jobs::file(&dir, "supervisor.log"));
    let started = match started {
        Ok(started) => started,
        Err(e) => {
            // Nobody will run it, so its ending is written here: the one
            // state.json no supervisor writes.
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
