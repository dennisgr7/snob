//! Scripted MCP settings: kept in memory, changed as the engine changes
//! them (`mcp_server::changed`), with no key unless a test gives one.

use snob_core::doc::mcp::{KeyHeld, KeyState, McpClient, McpClientConfig, McpSettings};
use snob_core::secret::Secret;
use snob_engine::agents::mcp_server;
use snob_engine::session::account::Registry;

use super::{Asked, Script, Scripted, State};
use crate::backend::{Answer, McpBackend, McpChange, NotKept};

/// The key a script says is kept, by its fingerprint.
const FINGERPRINT: &str = "0a1b2c3d4e5f";

impl Script<'_> {
    /// From now on there is a key in the keyring.
    pub fn mcp_key(&mut self) -> &mut Self {
        self.0.mcp_key = true;
        self
    }

    /// From now on Claude Code's configuration has no command to run.
    pub fn mcp_no_command(&mut self) -> &mut Self {
        self.0.mcp_no_command = true;
        self
    }
}

fn settings(state: &State) -> McpSettings {
    mcp_server::settings_doc(
        &state.mcp,
        if state.mcp_key {
            KeyState {
                held: KeyHeld::Keyring,
                fingerprint: Some(FINGERPRINT.into()),
            }
        } else {
            KeyState {
                held: KeyHeld::Nowhere,
                fingerprint: None,
            }
        },
    )
}

impl McpBackend for Scripted {
    fn mcp_settings(&self) -> Answer<Option<McpSettings>> {
        self.answer(Asked::McpSettings, |state| Some(settings(state)))
    }

    fn change_mcp(&self, change: McpChange) -> Answer<Result<McpSettings, NotKept>> {
        self.answer(Asked::ChangeMcp(change.clone()), move |state| {
            // Refused as the engine refuses it.
            let mut registry = Registry::default();
            for account in &state.accounts {
                registry.upsert(
                    account.named.pk,
                    account.named.username.as_deref().unwrap_or_default(),
                    snob_core::Epoch::new(0),
                );
            }
            state.mcp = mcp_server::changed(&state.mcp, &change, &registry).map_err(|_| NotKept)?;
            Ok(settings(state))
        })
    }

    fn mcp_client_config(&self, client: McpClient) -> Answer<Option<McpClientConfig>> {
        self.answer(Asked::McpClientConfig(client), move |state| {
            Some(McpClientConfig {
                client,
                remote: None,
                snippet: format!(
                    "{{\"mcpServers\":{{\"snob\":{{\"command\":\"snob\",\"for\":\"{}\"}}}}}}",
                    client.as_str()
                ),
                whereto: "Add it where the client keeps its servers.".into(),
                warnings: Vec::new(),
                advice: Vec::new(),
                command: (client == McpClient::ClaudeCode && !state.mcp_no_command).then(|| {
                    "claude mcp add --transport stdio --scope user snob -- snob mcp".into()
                }),
            })
        })
    }

    fn mcp_key(&self) -> Answer<Option<Secret>> {
        self.answer(Asked::McpKey, |state| {
            state
                .mcp_key
                .then(|| Secret::new("snob_mcp_N2u3l9q0aYyK0w7mQxk1vR4cT8bZp5sJdE6fGhIoUjA"))
        })
    }

    fn new_mcp_key(&self, replace: bool) -> Answer<Result<Secret, NotKept>> {
        self.answer(Asked::NewMcpKey { replace }, move |state| {
            // Refused as the engine refuses it: one is kept already.
            if state.mcp_key && !replace {
                return Err(NotKept);
            }
            state.mcp_key = true;
            Ok(Secret::new(
                "snob_mcp_M1t2k8p9ZxXj9v6lPwj0uQ3bS7aYo4rIcD5eFgHnTiz",
            ))
        })
    }

    fn revoke_mcp_key(&self) -> Answer<Result<(), NotKept>> {
        self.answer(Asked::RevokeMcpKey, |state| {
            state.mcp_key = false;
            Ok(())
        })
    }
}
