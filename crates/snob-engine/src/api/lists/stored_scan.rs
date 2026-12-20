use std::time::Duration;

use serde::Serialize;
use snob_core::Pk;
use snob_core::filters::Filter;

use crate::actions::lists::{ListQuery, cross, scan};
use crate::api::{Cx, Fronts, Run, Sends, Spec, UseCase, WhenHeld};

pub struct StoredScan;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub target: Option<String>,
    pub filter: Filter,
    pub max_age: Duration,
    pub is: Option<Pk>,
}

impl UseCase for StoredScan {
    const SPEC: Spec = Spec {
        name: "stored_scan",
        sends: Sends::Nothing,
        held: WhenHeld::Serve,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = scan::Scan;

    fn run(mut cx: Cx, request: Request) -> Run<scan::Scan> {
        Box::pin(async move {
            let engine = cx.engine().clone();
            let mut app = cx.reader()?;
            let query = ListQuery {
                max_age: request.max_age,
                ..ListQuery::stored(request.target.clone())
            };
            let scan = scan::read_through(
                &mut app,
                &query,
                &request.filter,
                Some(&*engine.kept::<cross::Crossings>()),
            )
            .await?;
            super::list::is_the_account(scan.scanned.followers_outcome.account_pk, request.is)?;
            Ok(scan)
        })
    }
}
