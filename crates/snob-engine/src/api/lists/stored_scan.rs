//! `scan --offline`: the scan as it is stored here, the newest pair of
//! whole captures of one moment, sending nothing and asking nobody
//! (`actions::lists::scan::read` over storage alone). In a cooldown it is
//! served as any stored list is, with its date.

use std::time::Duration;

use serde::Serialize;
use snob_core::filters::Filter;

use crate::actions::lists::{ListQuery, scan};
use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct StoredScan;

/// Whose scan, and what is counted of it.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account, as typed; `None` is the viewer's own.
    pub target: Option<String>,
    pub filter: Filter,
    /// How old the viewer's own stored following may be and still say who
    /// of it follows the account.
    pub max_age: Duration,
}

impl UseCase for StoredScan {
    const SPEC: Spec = Spec {
        name: "stored_scan",
        sends: Sends::Nothing,
        held: WhenHeld::Serve,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app shows a stored scan from its crossed pair, kept between its pages \
                 (`cross::scan_kept_and_latest`): W5-DESK-SCANS moves it here",
            ),
        },
    };
    type Request = Request;
    type Out = scan::Scan;

    fn run(mut cx: Cx, request: Request) -> Run<scan::Scan> {
        Box::pin(async move {
            let mut app = cx.reader()?;
            let query = ListQuery {
                max_age: request.max_age,
                ..ListQuery::stored(request.target.clone())
            };
            Ok(scan::read(&mut app, &query, &request.filter).await?)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<StoredScan>())
}
