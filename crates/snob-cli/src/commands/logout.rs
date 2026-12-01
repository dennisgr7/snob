//! `snob logout`: the session and the browser profile of an account, or of
//! every one, removed from this computer, as `api::accounts::SignOut` does
//! it, in docs/engine.md's "Signing out" order.

use anyhow::Result;
use snob_engine::accounts::logout::Leaving;
use snob_engine::api::{self, Call, Failure, Who};
use snob_engine::foundations::exit::ExitCode;

use crate::cli::LogoutArgs;
use crate::ui;

/// Signs out the account this run acts as (`--account`, `SNOB_ACCOUNT`, else
/// the active one, and every account found when there is none to act as),
/// or with `--all` every account.
pub async fn run(args: LogoutArgs) -> Result<ExitCode> {
    // The profile always goes, whatever the flag says: it holds the live
    // session (`snob_engine::accounts::logout`).
    let _ = args.purge_profile;
    let (who, leaving) = if args.all {
        (Who::Nobody, Leaving::All)
    } else {
        let who = crate::front::who();
        let named = match &who {
            Who::Named(name) => Some(name.clone()),
            _ => None,
        };
        (who, Leaving::One(named))
    };
    let call = Call {
        who,
        front: crate::front::front(false),
        yes: None,
        by: crate::front::by(),
    };
    let signed_out = crate::front::engine()
        .run::<api::accounts::SignOut>(call, api::accounts::sign_out::Request { leaving })
        .await
        .map_err(Failure::into_error)?;

    let stopped = signed_out.jobs_stopped;
    if stopped > 0 {
        crate::ui::say!(
            "Stopped {stopped} {} first.",
            if stopped == 1 { "job" } else { "jobs" }
        );
    }
    for (at, line) in signed_out.text.lines().enumerate() {
        crate::ui::say!("{line}");
        if at == 0 && signed_out.had_session {
            // Worth saying: nothing was closed on Instagram's side, because
            // that would be a write and snob does not write.
            ui::info(
                "The session is still active on Instagram. To really close it, use\n\
                 \"Active sessions\" in the app's settings.",
            );
        }
    }
    Ok(ExitCode::Ok)
}
