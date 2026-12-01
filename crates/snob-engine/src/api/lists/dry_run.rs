//! `--dry-run`: what the walks of a list, a crossing or a scan would cost
//! against what today has left (`actions::lists::estimate`), **sending
//! nothing, asking nobody and writing nothing**. In a cooldown it still
//! answers, and its outcome says a run now would send nothing.

use serde::Serialize;
use snob_core::doc::lists::ListAsk;
use snob_core::model::ListKind;

use super::Walk;
use crate::actions::lists::estimate::{self, Priced};
use crate::api::{Cx, Entry, Fronts, Run, Sends, Spec, UseCase, WhenHeld};

pub struct DryRun;

/// What would be walked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Walks {
    /// One list, or a crossing's two in the order it walks them.
    List(ListAsk),
    /// A scan: followers, then following.
    Scan,
}

impl Walks {
    /// The lists it walks, in the order they are walked and priced.
    pub const fn kinds(self) -> &'static [ListKind] {
        match self {
            Self::List(ask) => ask.walks(),
            Self::Scan => &[ListKind::Followers, ListKind::Following],
        }
    }
}

/// What would be walked, and how.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub walks: Walks,
    pub walk: Walk,
}

impl UseCase for DryRun {
    const SPEC: Spec = Spec {
        name: "dry_run",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Priced;

    fn run(cx: Cx, request: Request) -> Run<Priced> {
        Box::pin(async move {
            let account = cx
                .account_paths()
                .ok_or_else(crate::foundations::sentences::no_session)?;
            let engine = cx.engine();
            let (viewer, estimate) = estimate::estimate_for(
                &engine.secrets().session_of(&account),
                &account,
                &request.walk.query(),
                request.walks.kinds(),
                // As the walk it prices decides it: a client built now.
                crate::foundations::ig::a_client_would_use_a_page(),
            )?;
            Ok(Priced { viewer, estimate })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<DryRun>())
}
