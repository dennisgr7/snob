//! `snob follow` and `snob unfollow`: two of the three writes, the commands
//! that change anything on Instagram (a reel's like is `commands::like`).
//!
//! **One account per run, and there is no flag that changes it**: a burst is
//! what strains a service, not a daily total, so the shape of this command is
//! the safeguard, not a limit inside it.
//!
//! The write is the engine's use case, `api::writes::Follow`. This command
//! hands it the terminal to ask at and `-y`'s yes, and says what happened.

use anyhow::Result;
use snob_engine::api::{Call, Document, Failure, Yes};
use snob_engine::runtime::exit::ExitCode;

use crate::cli::FollowArgs;
use crate::ui;

pub use snob_engine::actions::writes::follow::Verb;

pub async fn run(args: FollowArgs, verb: Verb) -> Result<ExitCode> {
    let request = snob_engine::api::writes::follow::Request {
        verb,
        target: args.target.clone(),
        writes_a_day: None,
    };
    // No progress bar: two requests, and the write may sit on the write
    // budget for a quarter of an hour, which is a wait to be told about in a
    // sentence rather than animated.
    let call = Call {
        who: crate::front::who(),
        front: crate::front::front(false),
        yes: args.consent.yes.then_some(Yes::Person),
        by: crate::front::by(),
    };
    let followed = crate::front::engine()
        .run::<snob_engine::api::writes::Follow>(call, request)
        .await
        .map_err(|failure| in_advance(failure, &format!("{}ed", verb.present())))?;
    if args.output.json {
        crate::case::print_json(&followed)?;
    } else {
        if let Some(sentence) = followed.outcome.sentence(verb, &followed.target.username) {
            ui::info(&sentence);
        }
        // Answered from the stored following list: a log says nothing was
        // read, rather than sounding as if Instagram was asked.
        if followed.as_stored.is_some()
            && let Some(message) = &followed.message
        {
            ui::info(message);
        }
    }
    Ok(followed.outcome())
}

/// The failure as the command line says it: with nobody to ask and no `-y`,
/// how to answer in advance here.
pub(crate) fn in_advance(failure: Failure, past: &str) -> anyhow::Error {
    if failure.reason() == Some(snob_core::doc::error::Reason::ConsentRequired) {
        return snob_engine::runtime::sentences::refuse_unattended(
            format!("nothing was {past}: it needs confirmation"),
            "Pass -y to confirm in advance.".to_string(),
        );
    }
    failure.into_error()
}
