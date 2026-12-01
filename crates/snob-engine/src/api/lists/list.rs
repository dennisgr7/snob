//! `followers`, `following`, `unfollowers`, `fans`, `friends`: a list, or a
//! crossing of an account's two, walked when what is stored no longer
//! answers (`actions::lists::read`). **Another account's lists need a yes,
//! asked before the account is resolved**: at the walk's own point where a
//! person can be asked, with the call otherwise; an agent's walk past the
//! day's accounts needs one before the call. In a cooldown what is stored is
//! served with its date and nobody is asked.

use serde::Serialize;
use snob_core::Pk;
use snob_core::doc::lists::ListAsk;
use snob_core::filters::Filter;

use super::Walk;
use crate::actions::lists::{self, Read};
use crate::api::{
    Act, Ahead, Before, Cx, Entry, Failure, Fronts, Run, Sends, Spec, UseCase, WhenHeld,
};
use crate::foundations::exit::ExitError;
use snob_core::outcome::Outcome;

pub struct List;

/// Which list or crossing, how it is walked, and what is kept of it.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub ask: ListAsk,
    pub walk: Walk,
    pub filter: Filter,
    /// The account the front believes the name is: a list that turns out to
    /// be another account's is refused (`account_moved`), never shown as
    /// this one's.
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

    /// Recorded under the list's own name, with the account as typed.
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

/// Refuses `read` when it is of another account than the one the front
/// took its name for.
pub(super) fn same_account(read: &Read, is: Option<Pk>) -> Result<(), Failure> {
    is_the_account(read.base.outcome.account_pk, is)
}

/// Refuses an answer about `found` when the front took its name for
/// another account (`is`).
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

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<List>())
}
