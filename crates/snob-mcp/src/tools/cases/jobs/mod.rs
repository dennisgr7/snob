//! The background walks of an account: the tools of this area that run as use cases.
//!
//! `snob_job` and `snob_job_cancel` are answered on the server's own path
//! (`lib.rs`, `Run::Show` and `Run::Cancel`, and a task's): **their answer is
//! not the job but the walk's**, a page of the list it ended with, or how it
//! stands. Their files read the job through its use case ([`show::job`],
//! [`cancel::job`]) and plan nothing.

pub mod cancel;
pub mod list;
pub mod show;

use serde_json::{Map, Value};
use snob_core::doc::Document;
use snob_core::doc::jobs::Shown;
use snob_engine::api::{By, Call, CancelToken, Failure, UseCase, Who};

use crate::front::{self, McpFront, ServerEnv};
use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    show::parse(name, args, offer)
        .or_else(|| list::parse(name, args, offer))
        .or_else(|| cancel::parse(name, args, offer))
}

/// The job `U` reads, as `acting` (the active account when it names none),
/// on the engine: its document as `snob jobs show --json` prints it.
/// **Dropped, it stops waiting for the job.**
async fn read<U: UseCase<Out = Shown>>(
    env: &ServerEnv,
    acting: Option<&str>,
    request: U::Request,
) -> anyhow::Result<Value> {
    let engine = env.engine().await?.clone();
    let (front, _) = McpFront::new(CancelToken::default(), false);
    let call = Call {
        who: Who::given(acting),
        front: front.to_host(),
        yes: None,
        by: By::Agent,
    };
    front::on_the_engine(&front, move || async move {
        engine
            .run::<U>(call, request)
            .await
            .map(|shown| shown.to_json())
            .map_err(Failure::into_error)
    })
    .await
}
