//! `jobs list`: the jobs of an account that have not ended, or every one
//! kept.

use serde::Serialize;
use snob_core::doc::jobs::{Jobs, Listing, Row};

use crate::api::{Cx, Failure, Fronts, Run, Sends, Spec, UseCase, WhenHeld};
use crate::jobs::{self, show};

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
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Listing;

    fn run(cx: Cx, request: Request) -> Run<Listing> {
        let account = super::account(&cx);
        Box::pin(async move {
            let account = super::swept(account)?;
            let now = super::now();
            let seen: Vec<jobs::Seen> = jobs::all(&account, now)
                .map_err(anyhow::Error::from)?
                .into_iter()
                .filter(|seen| request.all || !seen.status.finished())
                .collect();
            let rows = seen
                .iter()
                .map(|seen| super::read_back::<Row>(show::row(seen, now)))
                .collect::<Result<Vec<Row>, Failure>>()?;
            // Beside the listing and never failing it: a store that does
            // not read leaves the pk unknown.
            let target_pks = seen
                .iter()
                .map(|seen| {
                    let walk = seen.walk().filter(|_| !seen.status.is_over())?;
                    jobs::scan::target_pk_of(&account, walk.target.as_deref())
                        .inspect_err(
                            |e| tracing::debug!(error = %e, "a job's target was not found"),
                        )
                        .ok()
                        .flatten()
                })
                .collect();
            Ok(Listing {
                jobs: Jobs { jobs: rows },
                lines: seen.iter().map(|seen| show::line(seen, now)).collect(),
                target_pks,
            })
        })
    }
}
