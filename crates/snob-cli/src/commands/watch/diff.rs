//! `snob watch diff`: what changed, out of storage, changing nothing: the use
//! case `api::automations::WatchDiff`.

use anyhow::Result;
use snob_core::doc::Document;
use snob_core::outcome::Outcome;
use snob_engine::api::{self, Call, Failure, Who};
use snob_engine::local::paths::AccountPaths;

use crate::cli::WatchDiffArgs;

use super::say::describe;

/// Shows what changed, and changes nothing, as the account this command
/// resolved: with none, the refusal every command gives with no session.
pub(super) async fn diff(args: WatchDiffArgs, account: Option<&AccountPaths>) -> Result<Outcome> {
    let call = Call {
        who: account.map_or(Who::Nobody, |account| Who::Pk(account.pk())),
        // Nothing is fetched here, so there is no bar to draw.
        front: crate::front::front(false),
        yes: None,
        by: crate::front::by(),
    };
    let unreported = crate::front::engine()
        .run::<api::automations::WatchDiff>(
            call,
            api::automations::watch_diff::Request {
                target: args.target,
            },
        )
        .await
        .map_err(Failure::into_error)?;

    if args.output.json {
        crate::ui::say!("{}", serde_json::to_string_pretty(&unreported.to_json())?);
        return Ok(Outcome::Ok);
    }

    for line in describe(&unreported.report, false) {
        crate::ui::say!("{line}");
    }
    Ok(Outcome::Ok)
}
