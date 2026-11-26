//! `snob follow` and `snob unfollow`: two of the three writes, the commands
//! that change anything on Instagram (a reel's like is `commands::like`).
//!
//! **One account per run, and there is no flag that changes it.** The reasoning
//! is in `AGENTS.md` with the rest of the write regime, and the short version is
//! that a burst is what strains a service, not a daily total — so the shape of
//! this command is the safeguard, not a limit inside it.
//!
//! The write is [`snob_engine::actions::writes::follow`]. This command asks only by handing the
//! engine a front, records an agent's yes, and says what happened.

use anyhow::Result;
use snob_core::model::printable;
use snob_engine::actions::writes::follow::{self, Outcome};
use snob_engine::runtime::app::Viewer;
use snob_engine::runtime::exit::ExitCode;
use snob_engine::runtime::ig::{FriendshipStatus, WebProfileInfo};
use snob_engine::runtime::mcp_acts;
use snob_engine::runtime::paths::AccountPaths;
use snob_engine::runtime::secrets::SessionStore;

use crate::cli::FollowArgs;
use crate::commands::common;
use crate::ui;

pub use snob_engine::actions::writes::follow::Verb;

pub async fn run(
    args: FollowArgs,
    verb: Verb,
    secrets: SessionStore,
    paths: &AccountPaths,
) -> Result<ExitCode> {
    // No progress bar: two requests, and the write may sit on the write
    // budget for a quarter of an hour (from the browser, before the profile
    // is loaded), which is a wait to be told about in a sentence rather than
    // animated.
    let mut app = common::app(&secrets, paths, false)?;

    // Before an agent's act is recorded: a session that cannot write, a
    // cooldown, or nobody to ask sends nothing and is not an act.
    follow::refuse_ahead(&app, verb, args.consent.yes)?;

    // **Before the first request**, for a run an agent was told yes to through
    // `snob mcp`: recorded where the person sees it, and refused with nothing
    // sent past the day's cap on an agent's writes.
    let act = common::record_agent_act(
        &mut app,
        &args.agent,
        verb.present(),
        Some(&args.target),
        None,
    )?;

    let profile = follow::profile_of(&app, &args.target).await?;
    // Named by its pk as soon as it is known, so an act whose write then
    // fails is audited by the account it was about.
    mcp_acts::resolved(&app, act, profile.id);
    let done = follow::write(&mut app, verb, profile, args.consent.yes).await?;

    let name = printable(&done.profile.username);
    if done.outcome == Outcome::Declined {
        tell(
            &args,
            verb,
            app.viewer(),
            &done.profile,
            &name,
            done.outcome,
            None,
        )?;
        return Ok(ExitCode::Interrupted);
    }
    tell(
        &args,
        verb,
        app.viewer(),
        &done.profile,
        &name,
        done.outcome,
        done.status.as_ref(),
    )
}

/// Says how the run ended, as a sentence on standard error or, with `--json`,
/// as one object on standard output.
fn tell(
    args: &FollowArgs,
    verb: Verb,
    viewer: &Viewer,
    profile: &WebProfileInfo,
    name: &str,
    outcome: Outcome,
    status: Option<&FriendshipStatus>,
) -> Result<ExitCode> {
    if args.output.json {
        // What the relationship is now: Instagram's answer to the write when
        // there was one, and the profile's own fields when there was not
        // (`null` where the profile left them out, as `already_done` reads
        // them).
        let (following, requested) = match status {
            Some(status) => (Some(status.following), Some(status.outgoing_request)),
            None => (profile.followed_by_viewer, profile.requested_by_viewer),
        };
        ui::say!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "action": verb.present(),
                "target": {
                    "pk": profile.id,
                    "username": name,
                    "is_private": profile.is_private,
                },
                "outcome": outcome.token(),
                "changed": outcome.changed(),
                "following": following,
                "requested": requested,
                "viewer": Some(viewer.json()),
            }))?
        );
    } else if let Some(sentence) = outcome.sentence(verb, name) {
        ui::info(&sentence);
    }
    Ok(ExitCode::Ok)
}
