use std::time::Duration;

use serde::Serialize;
use snob_core::doc::jobs::Shown;

use crate::api::{Cx, Fronts, Run, Sends, Spec, UseCase, WhenHeld};
use crate::jobs::{self, Status, show};

pub struct JobCancel;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub id: String,
    pub wait: Duration,
}

impl UseCase for JobCancel {
    const SPEC: Spec = Spec {
        name: "job_cancel",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts::ALL,
    };
    type Request = Request;
    type Out = Shown;

    fn run(cx: Cx, request: Request) -> Run<Shown> {
        let account = super::account(&cx);
        let stop = super::stop(&cx);
        Box::pin(async move {
            let account = super::swept(account)?;
            let seen = show::find(&account, &request.id)?;
            let asked = !seen.status.is_over();
            if asked {
                jobs::ask_to_stop(&seen).map_err(anyhow::Error::from)?;
            }
            let (seen, _) =
                show::wait_until(&account, seen, request.wait, Status::is_over, &stop).await?;
            super::shown(&seen, asked)
        })
    }
}
