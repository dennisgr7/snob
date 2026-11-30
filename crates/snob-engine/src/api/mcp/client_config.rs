//! `mcp_client_config`: what to add to a client's configuration so it starts
//! `snob mcp`, or reaches one already serving (`runtime::mcp_server::clients`).
//! Printed or copied, **never written**: the snippet names this computer's
//! `snob` and the server's flags, and for a remote server holds no key.

use std::time::Duration;

use serde::Serialize;
use snob_core::doc::mcp::{McpClient, McpClientConfig};

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::runtime::exit::{ExitCode, ExitError};
use crate::runtime::mcp_server::clients::{self, ServerFlags};
use crate::runtime::mcp_server::{MAX_WAIT, longest_call};

pub struct ClientConfig;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub client: McpClient,
    /// The address of a server already serving, for the client to reach
    /// rather than start one.
    pub remote: Option<String>,
    /// The flags the server is started with, after `mcp`.
    pub flags: ServerFlags,
    /// The command line's global flags, ahead of `mcp`.
    pub globals: Vec<String>,
    /// The `--max-wait` the server's children are handed, in seconds; none
    /// is [`MAX_WAIT`].
    pub max_wait_seconds: Option<u64>,
}

impl Request {
    /// For `client` to start a server that takes the settings kept here.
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

/// Why a client's configuration could not be made, as a usage error.
fn refused(why: String) -> crate::api::Failure {
    anyhow::Error::from(ExitError::new(ExitCode::Error, format!("--remote: {why}"))).into()
}

impl UseCase for ClientConfig {
    const SPEC: Spec = Spec {
        name: "mcp_client_config",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::No(super::NOT_IN_THE_APP_YET),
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

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<ClientConfig>())
}
