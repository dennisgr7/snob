//! `jobs show`: one job, and its result once it has one, waited for a while
//! when it has not ended yet.

use std::time::Duration;

use serde::Serialize;
use snob_core::doc::jobs::Shown;

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::automation::jobs::{Status, show};

pub struct JobShow;

/// Which job, and how long to wait for it to end.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub id: String,
    pub wait: Duration,
}

impl UseCase for JobShow {
    const SPEC: Spec = Spec {
        name: "job_show",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: super::NOT_IN_THE_APP,
        },
    };
    type Request = Request;
    type Out = Shown;

    fn run(cx: Cx, request: Request) -> Run<Shown> {
        let account = super::account(&cx);
        let stop = super::stop(&cx);
        Box::pin(async move {
            let account = super::swept(account)?;
            let seen = show::find(&account, &request.id)?;
            let (seen, _) =
                show::wait_until(&account, seen, request.wait, Status::is_over, &stop).await?;
            super::shown(&seen, false)
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<JobShow>())
}
