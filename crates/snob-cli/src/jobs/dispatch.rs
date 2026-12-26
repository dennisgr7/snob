use std::time::Duration;

use anyhow::Result;
use snob_core::doc::Document;
use snob_core::outcome::Outcome;
use snob_engine::api;
use snob_engine::foundations::sentences;
use snob_engine::jobs::supervise;
use snob_engine::local::paths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::account::{self, Registry};

use super::{argv, start};

pub async fn dispatch(
    cli: &crate::cli::Cli,
    store: &SecretStore,
    app: &paths::AppPaths,
) -> anyhow::Result<Outcome> {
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
            let globals = snob_engine::jobs::make::globals(account.pk(), &argv::settings(cli)?);
            supervise::run(&account, &args.id, &globals, cli.max_wait).await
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

pub async fn show(id: &str, wait: Duration, json: bool) -> Result<Outcome> {
    let shown = crate::case::run_quiet::<api::jobs::JobShow>(api::jobs::show::Request {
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
    Ok(Outcome::Ok)
}

pub async fn list(all: bool, json: bool) -> Result<Outcome> {
    let listed =
        crate::case::run_quiet::<api::jobs::JobList>(api::jobs::list::Request { all }).await?;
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
    Ok(Outcome::Ok)
}

pub async fn cancel(id: &str, wait: Duration, json: bool) -> Result<Outcome> {
    let shown = crate::case::run_quiet::<api::jobs::JobCancel>(api::jobs::cancel::Request {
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
    Ok(Outcome::Ok)
}
