use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::accounts::logout::Leaving;
use snob_engine::api::{self, Who};

use crate::cli::LogoutArgs;
use crate::ui;

pub async fn run(args: LogoutArgs) -> Result<Outcome> {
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
    let signed_out = crate::case::run_with::<api::accounts::SignOut>(
        who,
        false,
        None,
        api::accounts::sign_out::Request { leaving },
    )
    .await?;
    if args.output.json {
        crate::case::print_json(&signed_out)?;
        return Ok(Outcome::Ok);
    }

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
            ui::info(
                "The session is still active on Instagram. To really close it, use\n\
                 \"Active sessions\" in the app's settings.",
            );
        }
    }
    Ok(Outcome::Ok)
}
