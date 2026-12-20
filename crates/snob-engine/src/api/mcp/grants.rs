use serde::Serialize;
use snob_core::doc::mcp::McpGrants;

use crate::agents::mcp_server::oauth::Oauth;
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Grants;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Request {
    pub code: Option<String>,
}

impl UseCase for Grants {
    const SPEC: Spec = Spec {
        name: "mcp_grants",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = McpGrants;

    fn run(cx: Cx, request: Request) -> Run<McpGrants> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let oauth = Oauth::at(engine.paths());
            let now = snob_core::clock::now_ms();
            let mut told = oauth.told(now)?;
            if let Some(code) = &request.code {
                told.asking = oauth.asking(code, now)?.into_iter().collect();
            }
            Ok(told)
        })
    }
}
