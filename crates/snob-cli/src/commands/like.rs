use anyhow::Result;
use snob_core::outcome::Outcome;
use snob_engine::api::{Document, Yes};

use crate::cli::LikeArgs;
use crate::ui;

pub use snob_engine::actions::writes::like::Verb;

pub async fn run(args: LikeArgs, verb: Verb) -> Result<Outcome> {
    let request = snob_engine::api::writes::like::Request {
        verb,
        reel: args.target.clone(),
    };
    let liked = crate::case::try_run_with::<snob_engine::api::writes::Like>(
        crate::front::who(),
        false,
        args.consent.yes.then_some(Yes::Person),
        request,
    )
    .await
    .map_err(|failure| {
        crate::commands::follow::in_advance(failure, &format!("{}d", verb.present()))
    })?;
    if args.output.json {
        crate::case::print_json(&liked)?;
    } else if let Some(sentence) = liked.outcome.sentence(verb, &liked.reel.code) {
        ui::info(&sentence);
    }
    Ok(liked.outcome())
}
