use serde::{Deserialize, Serialize};

use super::{Document, json};
use crate::secret::Secret;
use crate::{EpochMs, Pk};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatYes {
    None,
    Lists,
    All,
}

impl ChatYes {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Lists => "lists",
            Self::All => "all",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpClient {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    Cursor,
    Vscode,
    Agy,
}

impl McpClient {
    pub const ALL: [Self; 6] = [
        Self::ClaudeCode,
        Self::ClaudeDesktop,
        Self::Codex,
        Self::Cursor,
        Self::Vscode,
        Self::Agy,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::ClaudeDesktop => "claude-desktop",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::Vscode => "vscode",
            Self::Agy => "agy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyHeld {
    Keyring,
    Environment,
    Nowhere,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyState {
    pub held: KeyHeld,
    pub fingerprint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpSettings {
    pub allow_writes: bool,
    pub confirm_in_chat: Option<ChatYes>,
    pub max_writes_per_day: Option<u32>,
    pub writes_a_day: u32,
    pub writes_a_day_most: u32,
    pub any_account: bool,
    pub downloads_dir: Option<String>,
    pub card: bool,
    pub listen: Option<String>,
    pub public_url: Option<String>,
    pub hidden_accounts: Vec<Pk>,
    pub accounts: Vec<ExposedAccount>,
    pub address: Option<String>,
    pub key: KeyState,
    pub allow_follows: bool,
    pub allow_likes: bool,
    pub version: String,
    pub revisions: Vec<String>,
    pub listening: Option<bool>,
    pub permissions: Vec<ActionPermission>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAction {
    LikePost,
    LikeStory,
    LikeReel,
    Save,
    Repost,
    UndoRepost,
    Follow,
    Unfollow,
    Withdraw,
    IncognitoOff,
}

impl AgentAction {
    pub const ALL: [Self; 10] = [
        Self::LikePost,
        Self::LikeStory,
        Self::LikeReel,
        Self::Save,
        Self::Repost,
        Self::UndoRepost,
        Self::Follow,
        Self::Unfollow,
        Self::Withdraw,
        Self::IncognitoOff,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::LikePost => "like_post",
            Self::LikeStory => "like_story",
            Self::LikeReel => "like_reel",
            Self::Save => "save",
            Self::Repost => "repost",
            Self::UndoRepost => "undo_repost",
            Self::Follow => "follow",
            Self::Unfollow => "unfollow",
            Self::Withdraw => "withdraw",
            Self::IncognitoOff => "incognito_off",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.as_str() == word)
    }

    pub fn default_state(self) -> Permission {
        match self {
            Self::Save | Self::IncognitoOff => Permission::Allow,
            _ => Permission::Ask,
        }
    }

    pub fn states(self) -> &'static [Permission] {
        &[Permission::Ask, Permission::Allow, Permission::Block]
    }

    pub fn group(self) -> PermissionGroup {
        PermissionGroup::Write
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Ask,
    Allow,
    Block,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Allow => "allow",
            Self::Block => "block",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        [Self::Ask, Self::Allow, Self::Block]
            .into_iter()
            .find(|state| state.as_str() == word)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionGroup {
    Write,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActionPermission {
    pub action: AgentAction,
    pub group: PermissionGroup,
    pub state: Permission,
    pub states: Vec<Permission>,
    pub offered: bool,
}

impl Document for McpSettings {
    const NAME: &'static str = "mcp_settings";
    const AGENT_DROPS: &'static [&'static str] = &["downloads_dir", "key"];
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExposedAccount {
    pub pk: Pk,
    pub username: String,
    pub exposed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpClientConfig {
    pub client: McpClient,
    pub remote: Option<String>,
    pub snippet: String,
    pub whereto: String,
    pub warnings: Vec<String>,
    pub advice: Vec<String>,
    pub command: Option<String>,
}

impl Document for McpClientConfig {
    const NAME: &'static str = "mcp_client_config";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[derive(Clone)]
pub struct McpKey {
    pub held: KeyHeld,
    pub fingerprint: String,
    pub key: Secret,
}

impl McpKey {
    pub fn is_held(&self) -> bool {
        matches!(self.held, KeyHeld::Keyring | KeyHeld::Environment)
    }

    pub fn none(held: KeyHeld) -> Self {
        Self {
            held,
            fingerprint: String::new(),
            key: Secret::new(""),
        }
    }
}

impl std::fmt::Debug for McpKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpKey")
            .field("held", &self.held)
            .field("fingerprint", &self.fingerprint)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize)]
struct Told<'a> {
    held: KeyHeld,
    fingerprint: Option<&'a str>,
}

impl Document for McpKey {
    const NAME: &'static str = "mcp_key";
    fn to_json(&self) -> serde_json::Value {
        json(&Told {
            held: self.held,
            fingerprint: Some(self.fingerprint.as_str()).filter(|print| !print.is_empty()),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyringBefore {
    Key,
    Nothing,
    Unreachable,
    Untouched,
}

#[derive(Clone)]
pub struct McpKeyChanged {
    pub key: KeyState,
    pub made: Option<Secret>,
    pub kept: bool,
    pub before: KeyringBefore,
    pub was: Option<String>,
}

impl std::fmt::Debug for McpKeyChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpKeyChanged")
            .field("key", &self.key)
            .field("made", &self.made.is_some())
            .field("kept", &self.kept)
            .field("before", &self.before)
            .field("was", &self.was)
            .finish()
    }
}

#[derive(Serialize)]
struct Changed<'a> {
    key: &'a KeyState,
    made: bool,
    kept: bool,
    before: KeyringBefore,
    was: &'a Option<String>,
}

impl Document for McpKeyChanged {
    const NAME: &'static str = "mcp_key_changed";
    fn to_json(&self) -> serde_json::Value {
        json(&Changed {
            key: &self.key,
            made: self.made.is_some(),
            kept: self.kept,
            before: self.before,
            was: &self.was,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    Grok,
    Claude,
    Chatgpt,
    Agent,
}

impl AgentKind {
    pub const ALL: [Self; 4] = [Self::Grok, Self::Claude, Self::Chatgpt, Self::Agent];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Grok => "grok",
            Self::Claude => "claude",
            Self::Chatgpt => "chatgpt",
            Self::Agent => "agent",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == word)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Grok => "Grok",
            Self::Claude => "Claude",
            Self::Chatgpt => "ChatGPT",
            Self::Agent => "Agent",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpGrant {
    pub id: String,
    pub agent: AgentKind,
    pub client_id: String,
    pub sends_to: String,
    pub resource: String,
    pub granted_at: EpochMs,
    pub last_used_at: Option<EpochMs>,
    pub expires_at: EpochMs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpGrantAsked {
    pub id: String,
    pub agent: AgentKind,
    pub client_id: String,
    pub sends_to: String,
    pub loopback: bool,
    pub asked_at: EpochMs,
    pub expires_at: EpochMs,
    pub approved: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct McpGrants {
    pub grants: Vec<McpGrant>,
    pub asking: Vec<McpGrantAsked>,
}

impl Document for McpGrants {
    const NAME: &'static str = "mcp_grants";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct McpGrantChanged {
    pub approved: Option<McpGrantAsked>,
    pub denied: Option<McpGrantAsked>,
    pub revoked: Vec<McpGrant>,
    pub now: McpGrants,
}

impl Document for McpGrantChanged {
    const NAME: &'static str = "mcp_grant_changed";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn settings() -> McpSettings {
    McpSettings {
        allow_writes: true,
        confirm_in_chat: Some(ChatYes::Lists),
        max_writes_per_day: Some(5),
        writes_a_day: 5,
        writes_a_day_most: 99,
        any_account: true,
        downloads_dir: Some("/home/me/Downloads/snob".into()),
        card: true,
        listen: Some("127.0.0.1:8750".into()),
        public_url: Some("https://snob.example.com/mcp".into()),
        hidden_accounts: vec![Pk::new(22)],
        accounts: vec![
            ExposedAccount {
                pk: Pk::new(11),
                username: "ana".into(),
                exposed: true,
            },
            ExposedAccount {
                pk: Pk::new(22),
                username: "ben".into(),
                exposed: false,
            },
        ],
        address: Some("https://snob.example.com/mcp".into()),
        key: KeyState {
            held: KeyHeld::Keyring,
            fingerprint: Some("0a1b2c3d4e5f".into()),
        },
        allow_follows: true,
        allow_likes: true,
        version: "1.2.3".into(),
        revisions: vec!["2025-11-25".into(), "2026-07-28".into()],
        listening: Some(true),
        permissions: AgentAction::ALL
            .into_iter()
            .map(|action| ActionPermission {
                action,
                group: action.group(),
                state: match action {
                    AgentAction::Follow => Permission::Allow,
                    AgentAction::Repost => Permission::Block,
                    other => other.default_state(),
                },
                states: action.states().to_vec(),
                offered: !matches!(
                    action,
                    AgentAction::LikePost
                        | AgentAction::LikeStory
                        | AgentAction::Save
                        | AgentAction::Repost
                        | AgentAction::UndoRepost
                ),
            })
            .collect(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn client_config() -> McpClientConfig {
    McpClientConfig {
        client: McpClient::Codex,
        remote: Some("https://snob.example.com/mcp".into()),
        snippet: "[mcp_servers.snob]\nurl = \"https://snob.example.com/mcp\"".into(),
        whereto: "Add it to ~/.codex/config.toml.".into(),
        warnings: vec!["the server answers at /mcp only".into()],
        advice: vec!["Set SNOB_MCP_TOKEN to the key.".into()],
        command: None,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn key() -> McpKey {
    McpKey {
        held: KeyHeld::Keyring,
        fingerprint: "0a1b2c3d4e5f".into(),
        key: Secret::new("snob_mcp_N2u3l9q0aYyK0w7mQxk1vR4cT8bZp5sJdE6fGhIoUjA"),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn key_changed() -> McpKeyChanged {
    McpKeyChanged {
        key: KeyState {
            held: KeyHeld::Keyring,
            fingerprint: Some("0a1b2c3d4e5f".into()),
        },
        made: Some(Secret::new(
            "snob_mcp_N2u3l9q0aYyK0w7mQxk1vR4cT8bZp5sJdE6fGhIoUjA",
        )),
        kept: true,
        before: KeyringBefore::Key,
        was: Some("f0e1d2c3b4a5".into()),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn grants() -> McpGrants {
    McpGrants {
        grants: vec![McpGrant {
            id: "4f2a9c1e".into(),
            agent: AgentKind::Claude,
            client_id: "https://claude.ai/oauth/mcp-oauth-client-metadata".into(),
            sends_to: "claude.ai".into(),
            resource: "https://snob.example.com/mcp".into(),
            granted_at: EpochMs::new(1_796_000_000_000),
            last_used_at: Some(EpochMs::new(1_796_000_600_000)),
            expires_at: EpochMs::new(1_801_184_600_000),
        }],
        asking: vec![McpGrantAsked {
            id: "9b1d3e5f7a2c".into(),
            agent: AgentKind::Grok,
            client_id: "snob_dc_Zm9vYmFyYmF6cXV4MTIzNA".into(),
            sends_to: "grok.com".into(),
            loopback: false,
            asked_at: EpochMs::new(1_796_000_700_000),
            expires_at: EpochMs::new(1_796_001_300_000),
            approved: false,
        }],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn grant_changed() -> McpGrantChanged {
    let now = grants();
    McpGrantChanged {
        approved: now.asking.first().cloned(),
        denied: None,
        revoked: Vec::new(),
        now,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (McpSettings::NAME, settings().to_json()),
        (McpClientConfig::NAME, client_config().to_json()),
        (McpKey::NAME, key().to_json()),
        (McpKeyChanged::NAME, key_changed().to_json()),
        (McpGrants::NAME, grants().to_json()),
        (McpGrantChanged::NAME, grant_changed().to_json()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_documents_serialize_to_the_contract_shape() {
        for (name, told) in samples() {
            insta::assert_snapshot!(name, serde_json::to_string_pretty(&told).unwrap());
        }
    }

    #[test]
    fn the_key_is_never_in_its_json_nor_its_debug_form() {
        let told = key().to_json().to_string();
        assert!(!told.contains("snob_mcp_"), "{told}");
        assert!(!format!("{:?}", key()).contains("snob_mcp_"));
        let made = key_changed();
        assert!(!made.to_json().to_string().contains("snob_mcp_"));
        assert!(!format!("{made:?}").contains("snob_mcp_"));
    }

    #[test]
    fn no_key_held_is_a_document_with_a_null_fingerprint() {
        let none = McpKey::none(KeyHeld::Nowhere);
        assert!(!none.is_held());
        assert_eq!(
            none.to_json(),
            serde_json::json!({ "held": "nowhere", "fingerprint": null })
        );
        assert!(key().is_held());
    }

    #[test]
    fn a_client_is_spelled_as_the_command_line_spells_it() {
        for client in McpClient::ALL {
            assert_eq!(
                serde_json::to_value(client).unwrap(),
                serde_json::json!(client.as_str())
            );
        }
        for kind in AgentKind::ALL {
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(kind.as_str())
            );
            assert_eq!(AgentKind::parse(kind.as_str()), Some(kind));
        }
        for yes in [ChatYes::None, ChatYes::Lists, ChatYes::All] {
            assert_eq!(
                serde_json::to_value(yes).unwrap(),
                serde_json::json!(yes.as_str())
            );
        }
    }
}
