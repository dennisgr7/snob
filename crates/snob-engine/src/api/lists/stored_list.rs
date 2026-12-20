use serde::Serialize;
use snob_core::Pk;
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;

use crate::actions::lists::{self, ListQuery, Read};
use crate::api::{Cx, Fronts, Run, Sends, Spec, UseCase, WhenHeld};

pub struct StoredList;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub ask: ListAsk,
    pub target: Option<String>,
    pub filter: Filter,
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
