//! `snob like` and `snob unlike`: a reel's like and its undo, the third write.
//!
//! **One reel per run, named by its link or its code**, and no flag that
//! batches. The write is the engine's use case, `api::writes::Like`: the
//! reel's own page is read, a post is refused before the like is armed, and
//! the like goes from the browser's reels tab at the person's pace, paying no
//! write bucket. This command hands it the terminal to ask at and `-y`'s
//! yes, and says what happened.

use anyhow::Result;
use snob_engine::api::{Call, Document, Yes};
use snob_engine::runtime::exit::ExitCode;

use crate::cli::LikeArgs;
use crate::ui;

pub use snob_engine::actions::writes::like::Verb;

pub async fn run(args: LikeArgs, verb: Verb) -> Result<ExitCode> {
    let request = snob_engine::api::writes::like::Request {
        verb,
        reel: args.target.clone(),
        writes_a_day: None,
    };
    // No progress bar: two requests, the reel's page and the like.
    let call = Call {
        who: crate::front::who(),
        front: crate::front::front(false),
        yes: args.consent.yes.then_some(Yes::Person),
        by: crate::front::by(),
    };
    let liked = crate::front::engine()
        .run::<snob_engine::api::writes::Like>(call, request)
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
