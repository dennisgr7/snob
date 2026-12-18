//! Scripted MCP settings: kept in memory, changed as the engine changes
//! them (`mcp_server::changed`), with no key unless a test gives one.

use snob_core::EpochMs;
use snob_core::doc::mcp::{
    AgentKind, KeyHeld, KeyState, McpClient, McpClientConfig, McpGrant, McpGrantAsked, McpGrants,
    McpSettings,
};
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

    /// A client of `agent` asks to be allowed, its code to go to
    /// `sends_to`, and its page shows `code`; named `id`.
    pub fn mcp_client_asking(
        &mut self,
        id: &str,
        agent: AgentKind,
        sends_to: &str,
        code: &str,
    ) -> &mut Self {
        self.0.mcp_grants.asking.push(McpGrantAsked {
            id: id.into(),
            agent,
            client_id: format!("https://{sends_to}/oauth/client"),
            sends_to: sends_to.into(),
            loopback: sends_to == "127.0.0.1" || sends_to == "localhost",
            asked_at: EpochMs::new(ASKED_AT),
            expires_at: EpochMs::new(ASKED_AT + 600_000),
            approved: false,
        });
        self.0.mcp_codes.push((id.into(), code.into()));
        self.0.mcp_grants_changes += 1;
        self
    }

    /// A client of `agent` is allowed already, named `id`.
    pub fn mcp_grant(&mut self, id: &str, agent: AgentKind, sends_to: &str) -> &mut Self {
        self.0.mcp_grants.grants.push(grant(id, agent, sends_to));
        self.0.mcp_grants_changes += 1;
        self
    }
}

/// When every scripted request asked, a fixed moment.
const ASKED_AT: i64 = 1_790_000_000_000;

fn grant(id: &str, agent: AgentKind, sends_to: &str) -> McpGrant {
    McpGrant {
        id: id.into(),
        agent,
        client_id: format!("https://{sends_to}/oauth/client"),
        sends_to: sends_to.into(),
        resource: "https://snob.example/mcp".into(),
        granted_at: EpochMs::new(ASKED_AT),
        last_used_at: None,
        expires_at: EpochMs::new(ASKED_AT + 30 * 86_400_000),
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

    fn mcp_grants(&self) -> Answer<Option<McpGrants>> {
        self.answer(Asked::McpGrants, |state| Some(state.mcp_grants.clone()))
    }

    fn mcp_grants_changed(&self) -> Option<std::time::SystemTime> {
        let changes = self.state().mcp_grants_changes;
        (changes > 0).then(|| std::time::UNIX_EPOCH + std::time::Duration::from_secs(changes))
    }

    fn allow_mcp_client(&self, id: String, code: String) -> Answer<Result<McpGrantAsked, NotKept>> {
        self.answer(Asked::AllowMcpClient(id.clone()), move |state| {
            // Refused as the engine refuses it: not this request's code.
            let typed: String = code.chars().filter(char::is_ascii_alphabetic).collect();
            let theirs = state
                .mcp_codes
                .iter()
                .find(|(asking, _)| *asking == id)
                .map(|(_, code)| code.replace('-', ""))
                .ok_or(NotKept)?;
            if !typed.eq_ignore_ascii_case(&theirs) {
                return Err(NotKept);
            }
            let at = state
                .mcp_grants
                .asking
                .iter()
                .position(|asking| asking.id == id)
                .ok_or(NotKept)?;
            let asked = state.mcp_grants.asking.remove(at);
            state.mcp_codes.retain(|(asking, _)| *asking != id);
            state.mcp_grants.grants.push(grant(
                &format!("g{}", asked.id),
                asked.agent,
                &asked.sends_to,
            ));
            state.mcp_grants_changes += 1;
            Ok(McpGrantAsked {
                approved: true,
                ..asked
            })
        })
    }

    fn deny_mcp_client(&self, id: String) -> Answer<Result<(), NotKept>> {
        self.answer(Asked::DenyMcpClient(id.clone()), move |state| {
            let before = state.mcp_grants.asking.len();
            state.mcp_grants.asking.retain(|asking| asking.id != id);
            state.mcp_codes.retain(|(asking, _)| *asking != id);
            if state.mcp_grants.asking.len() == before {
                return Err(NotKept);
            }
            state.mcp_grants_changes += 1;
            Ok(())
        })
    }

    fn revoke_mcp_grants(&self, id: Option<String>) -> Answer<Result<(), NotKept>> {
        self.answer(Asked::RevokeMcpGrants(id.clone()), move |state| {
            match &id {
                Some(id) => state.mcp_grants.grants.retain(|grant| grant.id != *id),
                None => state.mcp_grants.grants.clear(),
            }
            state.mcp_grants_changes += 1;
            Ok(())
        })
    }
}
