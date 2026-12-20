use serde::Serialize;
use snob_core::model::ListKind;

use crate::actions::history::{self, Changed, Pick};
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Changes;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub target: Option<String>,
    #[serde(serialize_with = "super::list_token")]
    pub list: Option<ListKind>,
    pub pick: Pick,
}

impl UseCase for Changes {
    const SPEC: Spec = Spec {
        name: "changes",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No(
                "the app shows what moved between two scans on its Home rows \
                 (`history::scans`), never two captures compared",
            ),
        },
    };
    type Request = Request;
    type Out = Changed;

    fn run(cx: Cx, request: Request) -> Run<Changed> {
        let account = super::account(&cx);
        let viewer = cx.viewer().cloned();
        Box::pin(async move {
            let stored = history::open_or_refuse(&account?, request.target.as_deref())?;
            let kinds = stored.kinds(request.list, &request.pick)?;
            Ok(Changed {
                account: history::whose(&stored, viewer.as_ref()),
                compared: stored.compare_all(&kinds, &request.pick)?,
            })
        })
    }
}
