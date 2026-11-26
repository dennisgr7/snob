//! `snob like` and `snob unlike`: a reel's like and its undo, the third write
//! (AGENTS.md, "The write regime").
//!
//! **One reel per run, named by its link or its code**, and no flag that
//! The write is [`snob_engine::actions::writes::like`]: the reel's own page is read,
//! a post is refused before the like is armed, and the like goes from the
//! browser's reels tab at the person's pace, paying no write bucket. This
//! command asks only by handing the engine a front, records an agent's yes,
//! and says what happened.

use anyhow::Result;
use snob_engine::actions::writes::like::{self, Done, Outcome};
use snob_engine::runtime::app::Viewer;
use snob_engine::runtime::exit::ExitCode;
use snob_engine::runtime::paths::AccountPaths;
use snob_engine::runtime::secrets::SessionStore;

use crate::cli::LikeArgs;
use crate::commands::common;
use crate::ui;

pub use snob_engine::actions::writes::like::Verb;

pub async fn run(
    args: LikeArgs,
    verb: Verb,
    secrets: SessionStore,
    paths: &AccountPaths,
) -> Result<ExitCode> {
    // No progress bar: two requests, the reel's page and the like.
    let mut app = common::app(&secrets, paths, false)?;

    // Before an agent's act is recorded: a link that is not a reel's, no
    // browser, a cooldown, or nobody to ask sends nothing and is not an act.
    let code = like::refuse_ahead(&app, verb, &args.target, args.consent.yes)?;

    // **Before the first request**, for a run an agent was told yes to
    // through `snob mcp`: recorded where the person sees it, and refused with
    // nothing sent past the day's cap on an agent's writes, which a like
    // counts toward.
    common::record_agent_act(&mut app, &args.agent, verb.present(), Some(&code), None)?;

    let reel = like::reel_by_link(&app, &code).await?;
    let done = like::write(&mut app, verb, reel, args.consent.yes).await?;
    tell(&args, verb, app.viewer(), &done)?;
    if done.outcome == Outcome::Declined {
        return Ok(ExitCode::Interrupted);
    }
    Ok(ExitCode::Ok)
}

/// Says how the run ended, as a sentence on standard error or, with
/// `--json`, as one object on standard output.
fn tell(args: &LikeArgs, verb: Verb, viewer: &Viewer, done: &Done) -> Result<()> {
    if args.output.json {
        let viewer = Some(viewer.json());
        ui::say!(
            "{}",
            serde_json::to_string_pretty(&as_json(verb, done, viewer))?
        );
    } else if let Some(sentence) = done.outcome.sentence(verb, &done.code) {
        ui::info(&sentence);
    }
    Ok(())
}

/// The `--json` object of a like: the contract a script reads. The reel's pk
/// is text, as a post's is: past 2^53 a number is not read whole everywhere.
fn as_json(verb: Verb, done: &Done, viewer: Option<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({
        "action": verb.present(),
        "reel": {
            "code": done.code,
            "pk": done.pk.get().to_string(),
        },
        "outcome": done.outcome.token(),
        "changed": done.outcome.changed(),
        "liked": done.liked,
        "viewer": viewer,
    })
}

#[cfg(test)]
mod tests {
    use super::{Done, Outcome, Verb, as_json};
    use snob_engine::runtime::shortcode::Shortcode;

    #[test]
    fn a_like_serializes_to_the_contract_shape() {
        let code = "DAbCdEfGhIj";
        let done = Done {
            code: code.into(),
            pk: Shortcode::parse(code).unwrap().pk(),
            outcome: Outcome::Liked,
            liked: Some(true),
        };
        let viewer = serde_json::json!({ "pk": 7, "username": "someone" });
        insta::assert_snapshot!(
            serde_json::to_string_pretty(&as_json(Verb::Like, &done, Some(viewer))).unwrap()
        );
    }
}
