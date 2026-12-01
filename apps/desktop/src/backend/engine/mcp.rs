//! The MCP server's settings on the engine (`api::mcp`): what every
//! `snob mcp` started on this computer takes, read and changed as
//! `snob mcp settings` does, a client's configuration as `snob mcp config`
//! prints it, and the key, for the clipboard alone. **None of it sends
//! anything**, and the key is never logged or written by the app.

use snob_core::doc::mcp::{McpClient, McpClientConfig, McpSettings};
use snob_core::secret::Secret;
use snob_engine::api::{self, Call, Who};
use snob_engine::platform::log;

use super::EngineBackend;
use crate::backend::{Answer, McpBackend, McpChange, NotKept};

impl McpBackend for EngineBackend {
    fn mcp_settings(&self) -> Answer<Option<McpSettings>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match engine
                .run::<api::mcp::Settings>(
                    Call::quiet(Who::Nobody),
                    api::mcp::settings::Request::Show,
                )
                .await
            {
                Ok(settings) => Some(settings),
                Err(failure) => {
                    log::failed(
                        &failure
                            .into_error()
                            .context("the MCP settings could not be read"),
                    );
                    None
                }
            }
        })
    }

    fn change_mcp(&self, change: McpChange) -> Answer<Result<McpSettings, NotKept>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            tracing::info!(action = "change_mcp_settings", "action");
            engine
                .run::<api::mcp::Settings>(
                    Call::quiet(Who::Nobody),
                    api::mcp::settings::Request::Change(change),
                )
                .await
                .map_err(|failure| {
                    log::failed(
                        &failure
                            .into_error()
                            .context("the MCP settings could not be changed"),
                    );
                    NotKept
                })
        })
    }

    fn mcp_client_config(&self, client: McpClient) -> Answer<Option<McpClientConfig>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match engine
                .run::<api::mcp::ClientConfig>(
                    Call::quiet(Who::Nobody),
                    api::mcp::client_config::Request::starting(client),
                )
                .await
            {
                Ok(config) => Some(config),
                Err(failure) => {
                    log::failed(
                        &failure
                            .into_error()
                            .context("a client's MCP configuration could not be made"),
                    );
                    None
                }
            }
        })
    }

    fn mcp_key(&self) -> Answer<Option<Secret>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            // Its failure says only that there is none, or where it is not:
            // never the key.
            engine
                .run::<api::mcp::Key>(Call::quiet(Who::Nobody), api::mcp::key::Request)
                .await
                .ok()
                .map(|told| told.key)
        })
    }
}
