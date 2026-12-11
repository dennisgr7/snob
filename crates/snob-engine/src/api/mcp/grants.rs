//! `mcp_grants`: the clients allowed to reach `snob mcp --listen --oauth`
//! with a token of their own, and the ones asking to be
//! (`agents::mcp_server::oauth`). **Nothing in it is a secret**: a grant is
//! told by its id, who its client is and where that client's authorization
//! code was sent, and no token is kept to tell. **Nor is the code a consent
//! page shows**: a client asking is found by the code the person typed
//! ([`Request::code`]), or listed by an id that allows nothing without that
//! code (`mcp_grant_change`). The app reads it every few seconds to tell the
//! person a client is asking.

use serde::Serialize;
use snob_core::doc::mcp::McpGrants;

use crate::agents::mcp_server::oauth::Oauth;
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Grants;

/// What is asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Request {
    /// With a page code, `asking` holds the client asking under it alone, or
    /// nobody: what a front shows the person before it sends their answer.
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
            app: Offer::No(super::NOT_IN_THE_APP),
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
