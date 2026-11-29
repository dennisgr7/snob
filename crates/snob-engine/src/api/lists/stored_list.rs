//! `--offline`: a list or a crossing as it is stored here, sending nothing
//! and asking nobody (`actions::lists::read` over storage alone). In a
//! cooldown it is served as any stored list is, with its date.

use serde::Serialize;
use snob_core::Pk;
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;

use crate::actions::lists::{self, ListQuery, Read};
use crate::api::{Cx, Entry, Fronts, Run, Sends, Spec, UseCase, WhenHeld};

pub struct StoredList;

/// Which list or crossing, of whom, and what is kept of it.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub ask: ListAsk,
    /// The account, as typed; `None` is the viewer's own.
    pub target: Option<String>,
    pub filter: Filter,
    /// As `list::Request::is`.
    pub is: Option<Pk>,
}

impl UseCase for StoredList {
    const SPEC: Spec = Spec {
        name: "stored_list",
        sends: Sends::Nothing,
        held: WhenHeld::Serve,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Read;

    fn run(mut cx: Cx, request: Request) -> Run<Read> {
        Box::pin(async move {
            let mut app = cx.reader()?;
            let query = ListQuery::stored(request.target.clone());
            let read = lists::read(&mut app, request.ask, &query, &request.filter).await?;
            super::list::same_account(&read, request.is)?;
            Ok(read)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<StoredList>())
}
