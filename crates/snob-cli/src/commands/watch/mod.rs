use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::automation::monitor::webhook;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::SecretStore;

use crate::cli::{SigningKey, WatchArgs, WatchCommand, WebhookArgs};

pub(super) mod setup;
pub(super) mod status;

pub(super) mod say;
pub(super) mod wire;

mod check;
mod deliver;
mod diff;
mod library;
mod once;
mod run;
mod scheduled;
mod unit;

mod preflight;
mod schedule;

#[cfg(test)]
mod fixtures;

use check::check;
use deliver::deliver;
use diff::diff;
pub use library::start;
use once::once;
use scheduled::scheduled;
use unit::unit;

pub(super) fn webhook_given(args: &WebhookArgs) -> webhook::Given {
    webhook::Given {
        webhook: args.webhook.clone(),
        header: args.header.clone(),
        sign_with: args.sign_with.as_ref().and_then(SigningKey::secret),
        heartbeat: args.heartbeat,
        format: args.webhook_format,
    }
}

pub async fn run(
    args: WatchArgs,
    secrets: SecretStore,
    paths: &AppPaths,
    account: Option<AccountPaths>,
) -> Result<Outcome> {
    let in_use = account.as_ref().map(|account| account.pk());
    let account = account.as_ref();
    match args.command {
        Some(WatchCommand::Diff(args)) => diff(args, account).await,
        Some(WatchCommand::Once(args)) => once(args, secrets, paths, in_use).await,
        Some(WatchCommand::Check(args)) => check(args, secrets, paths, account).await,
        Some(WatchCommand::Setup(args)) => setup::setup(args, secrets, paths, account).await,
        Some(WatchCommand::Status(args)) => status::status(args, account).await,
        Some(WatchCommand::Deliver(args)) => deliver(args, secrets, paths).await,
        Some(WatchCommand::Unit(args)) => unit(args, &secrets, paths, account),
        Some(WatchCommand::Automations(args)) => library::automations(args, paths).await,
        Some(WatchCommand::Library(args)) => library::library(args).await,
        Some(WatchCommand::Start(_)) => unreachable!("started before the command is taken apart"),
        None => {
            let in_use = in_use.ok_or_else(sentences::no_session)?;
            scheduled(args.run, secrets, paths, in_use).await
        }
    }
}
