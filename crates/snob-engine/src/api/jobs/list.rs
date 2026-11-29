//! `jobs list`: the jobs of an account that have not ended, or every one
//! kept.

use serde::Serialize;
use snob_core::doc::jobs::{Jobs, Listing, Row};

use crate::api::{Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::automation::jobs::{self, line, show};

pub struct JobList;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// The jobs that have ended too.
    pub all: bool,
}

impl UseCase for JobList {
    const SPEC: Spec = Spec {
        name: "job_list",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: super::NOT_IN_THE_APP,
        },
    };
    type Request = Request;
    type Out = Listing;

    fn run(cx: Cx, request: Request) -> Run<Listing> {
        let listed = super::account(&cx).and_then(|account| {
            let now = super::now();
            let seen: Vec<jobs::Seen> = jobs::all(&account, now)
                .map_err(anyhow::Error::from)?
                .into_iter()
                .filter(|seen| request.all || !seen.status.finished())
                .collect();
            let rows = seen
                .iter()
                .map(|seen| super::read_back::<Row>(show::row(seen, now, line::read)))
                .collect::<Result<Vec<Row>, Failure>>()?;
            Ok(Listing {
                jobs: Jobs { jobs: rows },
                lines: seen
                    .iter()
                    .map(|seen| show::line(seen, now, line::read))
                    .collect(),
            })
        });
        Box::pin(async move { listed })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<JobList>())
}
