//! `scans`: every account whose lists are stored here, as a scan: the
//! newest pair of whole captures of one moment, its five counts, and what
//! moved since the scan before.

use serde::Serialize;

use crate::actions::history;
use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Scans;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {}

impl UseCase for Scans {
    const SPEC: Spec = Spec {
        name: "scans",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app's Home lists the stored scans with their pictures, from the same \
                 rows (`history::scans`): W5-DESK-SCANS moves it here",
            ),
        },
    };
    type Request = Request;
    type Out = history::Scans;

    fn run(cx: Cx, _: Request) -> Run<history::Scans> {
        let account = super::account(&cx);
        let viewer = cx.viewer().cloned();
        Box::pin(async move {
            let account = account?;
            let scans = history::scans(&account, account.pk())?;
            Ok(history::Scans::named_by(scans, viewer.as_ref()))
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Scans>())
}
