//! `watch automations`: each automation, its schedules, its problems and its
//! runs, from files alone.

use serde::Serialize;
use snob_core::doc::automations::Automations;

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::automation::automations::kept;

pub struct AutomationsList;

/// It takes nothing.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {}

impl UseCase for AutomationsList {
    const SPEC: Spec = Spec {
        name: "automations",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app edits the automations themselves (`automations::all`), their steps \
                 and arrows, which the listing does not carry",
            ),
        },
    };
    type Request = Request;
    type Out = Automations;

    fn run(cx: Cx, _: Request) -> Run<Automations> {
        let paths = cx.engine().paths().clone();
        Box::pin(async move { Ok(kept::list(&paths, snob_core::clock::now())?.document()) })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<AutomationsList>())
}
