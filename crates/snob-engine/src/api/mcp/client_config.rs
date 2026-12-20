use std::time::Duration;

use serde::Serialize;
use snob_core::doc::mcp::{McpClient, McpClientConfig};

use crate::agents::mcp_server::clients::{self, ServerFlags};
use crate::agents::mcp_server::{MAX_WAIT, longest_call};
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::foundations::exit::ExitError;
use snob_core::outcome::Outcome;

pub struct ClientConfig;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub client: McpClient,
    pub remote: Option<String>,
    pub flags: ServerFlags,
    pub globals: Vec<String>,
    pub max_wait_seconds: Option<u64>,
}

impl Request {
    pub fn starting(client: McpClient) -> Self {
        Self {
            client,
            remote: None,
            flags: ServerFlags::default(),
            globals: Vec::new(),
            max_wait_seconds: None,
        }
    }
}

fn refused(why: String) -> crate::api::Failure {
    anyhow::Error::from(ExitError::new(Outcome::Error, format!("--remote: {why}"))).into()
}

impl UseCase for ClientConfig {
    const SPEC: Spec = Spec {
        name: "mcp_client_config",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = McpClientConfig;

    fn run(_: Cx, request: Request) -> Run<McpClientConfig> {
        Box::pin(async move {
            let max_wait = request
                .max_wait_seconds
                .map_or(MAX_WAIT, Duration::from_secs);
            let within = longest_call(max_wait);
            if let Some(remote) = &request.remote {
                if let Some(why) = clients::remote_unsupported(request.client) {
                    return Err(refused(why.to_string()));
                }
                let url = clients::remote_url(remote).map_err(refused)?;
                return Ok(clients::remote(
                    request.client,
                    &url,
                    &request.globals,
                    within,
                ));
            }
            let exe = crate::platform::system::exe::to_print(
                "a client started from it stops working once an upgrade removes that directory; \
                 print this again after an upgrade, or point the client at a path that survives one",
            )
            .map_err(anyhow::Error::from)?;
            Ok(clients::local(
                request.client,
                &exe.to_string_lossy(),
                &request.globals,
                &request.flags,
                within,
            ))
        })
    }
}
