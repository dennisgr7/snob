//! `snob __job …` and `snob jobs …`, as the account this run acts as and on
//! that account's jobs alone, and what `purge` and `logout` say of the jobs
//! they stop. What is past its keeping is swept by the use cases that read
//! the jobs (`api::jobs`); a start sweeps under its lock, and a supervisor
//! touches only its own job.

use std::time::Duration;

use anyhow::Result;
use snob_core::doc::Document;
use snob_engine::api::{self, Call, Failure, UseCase};
use snob_engine::automation::jobs::{self, Stopping, supervise};
use snob_engine::runtime::account::{self, Registry};
use snob_engine::runtime::exit::ExitCode;
use snob_engine::runtime::paths::{self, AccountPaths};
use snob_engine::runtime::secrets::SecretStore;
use snob_engine::runtime::sentences;

use super::{argv, start};

/// [`snob_engine::automation::jobs::stop_every_job`], saying how many were stopped when there were
/// any, and warning when one did not stop in time.
pub async fn stop_before_leaving(accounts: Vec<AccountPaths>) -> Result<Vec<Stopping>> {
    let (stopping, settled) = jobs::stop_every_job(accounts).await?;
    let count: usize = stopping.iter().map(|jobs| jobs.ids.len()).sum();
    if count > 0 {
        crate::ui::say!(
            "Stopped {count} {} first.",
            if count == 1 { "job" } else { "jobs" }
        );
    }
    if !settled {
        crate::ui::warn("a job did not stop in time; what it holds may not all go");
    }
    Ok(stopping)
}

/// Runs `snob __job …` and `snob jobs …`, as the account this run acts as and
/// on that account's jobs alone: `jobs` is the use cases of `api::jobs`.
pub async fn dispatch(
    cli: &crate::cli::Cli,
    store: &SecretStore,
    app: &paths::AppPaths,
) -> anyhow::Result<ExitCode> {
    use crate::cli::{Command, JobCommand, JobsArgs, JobsCommand};

    let env = std::env::var("SNOB_ACCOUNT").ok();
    let registry = Registry::load(app)?;
    let viewer = account::resolve_if_any(cli.account.as_deref(), env.as_deref(), &registry)?
        .ok_or_else(sentences::no_session)?;
    crate::front::act_as(viewer.clone());
    let account = app.account(viewer.pk);

    match &cli.command {
        Command::Job(JobCommand::Start(args)) => start::run(cli, args, store, &account).await,
        Command::Job(JobCommand::Run(args)) => {
            let walk_args = |command: &[String]| argv::walk(cli, account.pk(), command);
            supervise::run(&account, &args.id, argv::walk_of, &walk_args).await
        }
        Command::Jobs(JobsArgs {
            command: Some(JobsCommand::Show(args)),
            ..
        }) => show(&args.id, args.wait, args.output.json).await,
        Command::Jobs(JobsArgs {
            command: Some(JobsCommand::Cancel(args)),
            ..
        }) => cancel(&args.id, args.wait, args.output.json).await,
        Command::Jobs(JobsArgs {
            command: Some(JobsCommand::List(args)),
            ..
        })
        | Command::Jobs(JobsArgs {
            command: None,
            list: args,
        }) => list(args.all, args.output.json).await,
        _ => unreachable!("only the jobs' commands are dispatched here"),
    }
}

/// Runs `U` as this run's account, drawing nothing.
async fn ran<U: UseCase>(request: U::Request) -> Result<U::Out> {
    let call = Call {
        who: crate::front::who(),
        front: crate::front::front(false),
        yes: None,
        by: crate::front::by(),
    };
    crate::front::engine()
        .run::<U>(call, request)
        .await
        .map_err(Failure::into_error)
}

/// `show <id>`: the job, and its result once it has one.
pub async fn show(id: &str, wait: Duration, json: bool) -> Result<ExitCode> {
    let shown = ran::<api::jobs::JobShow>(api::jobs::show::Request {
        id: id.to_string(),
        wait,
    })
    .await?;
    if json {
        crate::ui::say!("{}", serde_json::to_string(&shown.to_json())?);
    } else {
        crate::ui::say!("{}", shown.line);
        if let Some(ended) = &shown.ended {
            crate::ui::say!("  {ended}");
        }
    }
    Ok(ExitCode::Ok)
}

/// `list`: the jobs not yet finished, or every one kept with `all`.
pub async fn list(all: bool, json: bool) -> Result<ExitCode> {
    let listed = ran::<api::jobs::JobList>(api::jobs::list::Request { all }).await?;
    if json {
        crate::ui::say!("{}", serde_json::to_string(&listed.to_json())?);
    } else if listed.lines.is_empty() {
        crate::ui::say!(
            "{}",
            if all {
                "No jobs are kept for this account."
            } else {
                "No job is running for this account."
            }
        );
    } else {
        for line in &listed.lines {
            crate::ui::say!("{line}");
        }
    }
    Ok(ExitCode::Ok)
}

/// `cancel <id>`: asks the job to stop, as Ctrl+C stops a walk, keeping what
/// it read, and waits at most `wait` for it to have.
pub async fn cancel(id: &str, wait: Duration, json: bool) -> Result<ExitCode> {
    let shown = ran::<api::jobs::JobCancel>(api::jobs::cancel::Request {
        id: id.to_string(),
        wait,
    })
    .await?;
    if json {
        crate::ui::say!("{}", serde_json::to_string(&shown.to_json())?);
    } else {
        if shown.asked {
            crate::ui::say!(
                "{} was asked to stop; it keeps what it read.",
                shown.job.row.job_id
            );
        }
        crate::ui::say!("{}", shown.line);
    }
    Ok(ExitCode::Ok)
}
