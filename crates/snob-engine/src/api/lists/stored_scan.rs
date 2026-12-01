//! `scan --offline`: the scan as it is stored here, the newest pair of
//! whole captures of one moment, sending nothing and asking nobody
//! (`actions::lists::scan::read` over storage alone). In a cooldown it is
//! served as any stored list is, with its date. The pair is read through
//! the engine's `cross::Crossings`, so the app's page of a scan reads its
//! lists once for every set it shows.

use std::time::Duration;

use serde::Serialize;
use snob_core::Pk;
use snob_core::filters::Filter;

use crate::actions::lists::{ListQuery, cross, scan};
use crate::api::{Cx, Entry, Fronts, Run, Sends, Spec, UseCase, WhenHeld};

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
    /// As `list::Request::is`.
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
            // Through the pairs this engine last crossed: a view showing one
            // set of a scan after another reads its lists once.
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

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<StoredScan>())
}
