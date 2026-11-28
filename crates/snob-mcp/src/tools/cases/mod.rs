//! The tools that run as use cases of `snob_engine::api`, one file a tool
//! under the directory of its area.
//!
//! **Consulted before the legacy arms** (`tools::parse_action`): a tool whose
//! file answers is planned from its use case, and its arm in `tools/*.rs` is
//! never reached. Every file answers `None` until its tool moves.

pub mod accounts;
pub mod automations;
pub mod content;
pub mod history;
pub mod jobs;
pub mod lists;
pub mod media;
pub mod writes;

use serde_json::{Map, Value};

use super::{Offer, Plan, ToolAction, Unplannable};

/// What a case's file makes of the call it takes.
pub type Found = (ToolAction, Plan);

/// The call as a use case, when one of the files takes it.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Result<Option<Found>, Unplannable> {
    accounts::parse(name, args, offer)
        .or_else(|| lists::parse(name, args, offer))
        .or_else(|| history::parse(name, args, offer))
        .or_else(|| content::parse(name, args, offer))
        .or_else(|| media::parse(name, args, offer))
        .or_else(|| writes::parse(name, args, offer))
        .or_else(|| automations::parse(name, args, offer))
        .or_else(|| jobs::parse(name, args, offer))
        .transpose()
}
