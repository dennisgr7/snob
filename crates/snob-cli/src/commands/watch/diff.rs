//! `snob watch diff`: what changed, out of storage, changing nothing.

use anyhow::Result;
use snob_engine::automation::watch;
use snob_engine::foundations::exit::ExitCode;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::secrets::SecretStore;

use crate::cli::WatchDiffArgs;
use crate::commands::common;

use super::say::describe;
use super::wire::stored_json;

/// Shows what changed, and changes nothing.
pub(super) fn diff(
    args: WatchDiffArgs,
    secrets: SecretStore,
    account: Option<&AccountPaths>,
) -> Result<ExitCode> {
    let account = account.ok_or_else(sentences::no_session)?;
    // Nothing is fetched here, so there is no bar to draw.
    let app = common::app(&secrets.session_of(account), account, false)?;

    let report = watch::from_store(&app, args.target.as_deref())?;

    if args.output.json {
        let out = stored_json(app.viewer(), &report, snob_core::clock::now());
        crate::ui::say!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(ExitCode::Ok);
    }

    for line in describe(&report, false) {
        crate::ui::say!("{line}");
    }
    Ok(ExitCode::Ok)
}
