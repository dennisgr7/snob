//! `scan`: both lists of an account read as one moment, crossed and counted
//! (`actions::lists::scan::read`). The same consent as a list: another
//! account's lists need a yes, asked before the account is resolved, and in
//! a cooldown what is stored is served with its date and nobody is asked.

use serde::Serialize;
use snob_core::filters::Filter;
use snob_core::model::ListKind;

use super::Walk;
use crate::actions::lists::scan;
use crate::api::{
    Act, Ahead, Before, Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld,
};

pub struct Scan;

/// Whose lists, how they are walked, and what is counted of them.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub walk: Walk,
    pub filter: Filter,
}

/// The two lists a scan reads, in the order it walks them.
pub(super) const BOTH: &[ListKind] = &[ListKind::Followers, ListKind::Following];

impl UseCase for Scan {
    const SPEC: Spec = Spec {
        name: "scan",
        sends: Sends::Reads,
        held: WhenHeld::Serve,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app scans as a job it draws while it runs (`jobs::scan`), which runs \
                 this through the command line",
            ),
        },
    };
    type Request = Request;
    type Out = scan::Scan;

    fn act(request: &Request) -> Act {
        Act {
            action: "scan",
            target: request.walk.target.clone(),
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<scan::Scan>, Failure> {
        super::ahead(before, BOTH, &request.walk, None)
    }

    fn run(mut cx: Cx, request: Request) -> Run<scan::Scan> {
        Box::pin(async move {
            let mut app = cx.account()?;
            let mut query = request.walk.query();
            query.yes = cx.given();
            Ok(scan::read(&mut app, &query, &request.filter).await?)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Scan>())
}
