use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::accounts::logout::Leaving;
use snob_engine::api::{self, Who};
use snob_engine::foundations::exit::ExitError;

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
    let request = |dry_run: bool| api::accounts::sign_out::Request {
        leaving: leaving.clone(),
        dry_run,
    };
    if args.dry_run || (!args.consent.yes && ui::can_be_asked()) {
        let surveyed = crate::case::run_with::<api::accounts::SignOut>(
            who.clone(),
            false,
            None,
            request(true),
        )
        .await?;
        if args.dry_run {
            if args.output.json {
                crate::case::print_json(&surveyed)?;
            } else {
                for line in surveyed.text.lines() {
                    crate::ui::say!("{line}");
                }
            }
            return Ok(Outcome::Ok);
        }
        if !surveyed.accounts.is_empty() {
            if let Some(first) = surveyed.text.lines().next() {
                ui::info(first);
            }
            if !ui::confirm("Sign out?", false)? {
                if args.output.json {
                    return Err(
                        ExitError::new(Outcome::Interrupted, "nothing was signed out").into(),
                    );
                }
                crate::ui::say!("Nothing was signed out.");
                return Ok(Outcome::Interrupted);
            }
        }
    }
    let signed_out =
        crate::case::run_with::<api::accounts::SignOut>(who, false, None, request(false)).await?;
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
