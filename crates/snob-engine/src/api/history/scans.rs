//! `scans`: every account whose lists are stored here, as a scan: the
//! newest pair of whole captures of one moment, its five counts, and what
//! moved since the scan before.

use serde::Serialize;
use snob_core::Pk;

use crate::actions::history;
use crate::actions::lists::cross;
use crate::api::{Cx, Entry, Fronts, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Scans;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// Only this account's scan, read through the engine's crossed pairs
    /// (`history::scan_held`), as the app's page of one scan reads it;
    /// `None` is every account's.
    pub of: Option<Pk>,
}

impl UseCase for Scans {
    const SPEC: Spec = Spec {
        name: "scans",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = history::Scans;

    fn run(cx: Cx, request: Request) -> Run<history::Scans> {
        let account = super::account(&cx);
        let viewer = cx.viewer().cloned();
        let engine = cx.engine().clone();
        Box::pin(async move {
            let account = account?;
            let scans = match request.of {
                None => history::scans(&account, account.pk())?,
                Some(of) => history::scan_held(
                    &account,
                    account.pk(),
                    of,
                    Some(&*engine.kept::<cross::Crossings>()),
                )?
                .into_iter()
                .collect(),
            };
            Ok(history::Scans::named_by(scans, viewer.as_ref()))
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Scans>())
}
