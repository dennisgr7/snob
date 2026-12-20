use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::api::{Document, Failure, Yes};

use crate::cli::FollowArgs;
use crate::ui;

pub use snob_engine::actions::writes::follow::Verb;

pub async fn run(args: FollowArgs, verb: Verb) -> Result<Outcome> {
    let request = snob_engine::api::writes::follow::Request {
        verb,
        target: args.target.clone(),
        pressed: false,
    };
    let followed = crate::case::try_run_with::<snob_engine::api::writes::Follow>(
        crate::front::who(),
        false,
        args.consent.yes.then_some(Yes::Person),
        request,
    )
    .await
    .map_err(|failure| in_advance(failure, &format!("{}ed", verb.present())))?;
    if args.output.json {
        crate::case::print_json(&followed)?;
    } else {
        if let Some(sentence) = followed.outcome.sentence(verb, &followed.target.username) {
            ui::info(&sentence);
        }
        if followed.as_stored.is_some()
            && let Some(message) = &followed.message
        {
            ui::info(message);
        }
    }
    Ok(followed.outcome())
}

pub(crate) fn in_advance(failure: Failure, past: &str) -> anyhow::Error {
    if failure.reason() == Some(snob_core::doc::error::Reason::ConsentRequired) {
        return snob_engine::foundations::sentences::refuse_unattended(
            format!("nothing was {past}: it needs confirmation"),
            "Pass -y to confirm in advance.".to_string(),
        );
    }
    failure.into_error()
}
