use serde::Serialize;
use snob_core::filters::Filter;
use snob_core::model::ListKind;

use super::Walk;
use crate::actions::lists::scan;
use crate::api::{
    Act, Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld,
};

pub struct Scan;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub walk: Walk,
    pub filter: Filter,
}

pub(in crate::api) const BOTH: &[ListKind] = &[ListKind::Followers, ListKind::Following];

impl UseCase for Scan {
    const SPEC: Spec = Spec {
        name: "scan",
        sends: Sends::Reads,
        held: WhenHeld::Serve,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app scans as a job it draws while it runs (`api::jobs::JobStart`), which \
                 runs this through the command line",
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
