use serde::Serialize;
use snob_core::Pk;
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;

use super::Walk;
use crate::actions::lists::{self, Read};
use crate::api::{Act, Ahead, Before, Cx, Failure, Fronts, Run, Sends, Spec, UseCase, WhenHeld};
use crate::foundations::exit::ExitError;
use snob_core::outcome::Outcome;

pub struct List;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub ask: ListAsk,
    pub walk: Walk,
    pub filter: Filter,
    pub is: Option<Pk>,
}

impl UseCase for List {
    const SPEC: Spec = Spec {
        name: "list",
        sends: Sends::Reads,
        held: WhenHeld::Serve,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Read;

    fn act(request: &Request) -> Act {
        Act {
            action: request.ask.as_str(),
            target: request.walk.target.clone(),
        }
    }

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Read>, Failure> {
        super::ahead(
            before,
            request.ask.walks(),
            &request.walk,
            Some(request.ask),
        )
    }

    fn run(mut cx: Cx, request: Request) -> Run<Read> {
        Box::pin(async move {
            let mut app = cx.account()?;
            let mut query = request.walk.query();
            query.yes = cx.given();
            let read = lists::read(&mut app, request.ask, &query, &request.filter).await?;
            same_account(&read, request.is)?;
            Ok(read)
        })
    }
}

pub(super) fn same_account(read: &Read, is: Option<Pk>) -> Result<(), Failure> {
    is_the_account(read.base.outcome.account_pk, is)
}

pub(super) fn is_the_account(found: Pk, is: Option<Pk>) -> Result<(), Failure> {
    match is {
        Some(pk) if found != pk => Err(ExitError::new(
            Outcome::Error,
            "the name now answers to another account; its list is not shown as this one's",
        )
        .with_reason("account_moved")
        .into()),
        _ => Ok(()),
    }
}
