use anyhow::Result;
use serde_json::{Value, json};
use snob_core::outcome::Outcome;
use snob_engine::foundations::exit::ExitError;
use snob_engine::jobs::Found;
use snob_engine::jobs::make::{self, Wanted};
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::platform::system;

use super::argv;
use crate::cli::{Cli, JobStartArgs};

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
    let walk = argv::check(&args.command).map_err(refused)?.line;
    let arguments = match &args.arguments {
        None => json!({}),
        Some(text) => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| refused("--arguments is not a JSON object".into()))?,
    };
    let secrets = store.session_of(account);
    let owned = account.clone();
    if args.check {
        let found =
            tokio::task::spawn_blocking(move || make::check(&owned, &secrets, &walk)).await??;
        return Ok(Some(match found {
            Found::Free => json!({ "would": "start" }),
            Found::Reuse(id) => json!({ "would": "reuse", "job_id": id.as_str() }),
        }));
    }
    let wanted = Wanted {
        walk,
        tool: args.tool.clone(),
        arguments,
        started_by: args.started_by.clone(),
        max_wait: cli.max_wait,
        settings: argv::settings(cli)?,
    };
    let made = tokio::task::spawn_blocking(move || make::make(&owned, &secrets, wanted)).await??;
    make::settle(account, &made, args.wait, &system::interrupt::install()).await
}
