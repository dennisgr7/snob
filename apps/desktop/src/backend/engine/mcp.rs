//! The MCP server's settings on the engine (`api::mcp`): what every
//! `snob mcp` started on this computer takes, read and changed as
//! `snob mcp settings` does, a client's configuration as `snob mcp config`
//! prints it, and the key, made or revoked in the keyring and otherwise for
//! the clipboard alone. **None of it sends anything**, and the key is never
//! logged or written by the app.

use snob_core::doc::mcp::{McpClient, McpClientConfig, McpSettings};
use snob_core::secret::Secret;
use snob_engine::api::{self, Call, Who};
use snob_engine::platform::log;

use super::EngineBackend;
use crate::backend::{Answer, McpBackend, McpChange, NotKept};

/// The settings, saying `version` of snob when one is fixed.
fn with_version(mut settings: McpSettings, version: Option<&str>) -> McpSettings {
    if let Some(version) = version {
        settings.version = version.into();
    }
    settings
}

impl McpBackend for EngineBackend {
    fn mcp_settings(&self) -> Answer<Option<McpSettings>> {
        let engine = self.engine.clone();
        let fixed = self.fixed_version();
        self.runtime.run(move || async move {
            match engine
                .run::<api::mcp::Settings>(
                    Call::quiet(Who::Nobody),
                    api::mcp::settings::Request::Show,
                )
                .await
            {
                Ok(settings) => Some(with_version(settings, fixed)),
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
        let fixed = self.fixed_version();
        self.runtime.run(move || async move {
            engine
                .run::<api::mcp::Settings>(
                    Call::quiet(Who::Nobody),
                    api::mcp::settings::Request::Change(change),
                )
                .await
                .map(|settings| with_version(settings, fixed))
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
                .filter(|told| told.is_held())
                .map(|told| told.key)
        })
    }

    fn new_mcp_key(&self, replace: bool) -> Answer<Result<Secret, NotKept>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            change_key(&engine, api::mcp::key_change::Request::New { replace })
                .await
                .and_then(|changed| changed.made.ok_or(NotKept))
        })
    }

    fn revoke_mcp_key(&self) -> Answer<Result<(), NotKept>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            change_key(&engine, api::mcp::key_change::Request::Revoke)
                .await
                .map(drop)
        })
    }
}

/// Makes or removes the key as `request` says; why not goes to the log,
/// which a key made never does.
async fn change_key(
    engine: &snob_engine::Engine,
    request: api::mcp::key_change::Request,
) -> Result<snob_core::doc::mcp::McpKeyChanged, NotKept> {
    engine
        .run::<api::mcp::KeyChange>(Call::quiet(Who::Nobody), request)
        .await
        .map_err(|failure| {
            log::failed(
                &failure
                    .into_error()
                    .context("the MCP key could not be changed"),
            );
            NotKept
        })
}
