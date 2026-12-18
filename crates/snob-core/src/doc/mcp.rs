//! The MCP server's settings as this computer keeps them, what a client adds
//! to its configuration to start or reach the server, and the key a person
//! copies. **A client's configuration and the key are for a person alone**,
//! since they hold paths on this computer and the key; an agent is handed
//! the settings without the key's state or any path (`AGENT_DROPS`).

use serde::{Deserialize, Serialize};

use super::{Document, json};
use crate::secret::Secret;
use crate::{EpochMs, Pk};

/// What a yes the agent relays from the chat may confirm, for a client that
/// cannot show a form (`--confirm-in-chat`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatYes {
    /// Nothing: a call that needs a yes needs a client that can ask.
    None,
    /// Reading another account's lists, and not the writes.
    Lists,
    /// The walks and the writes.
    All,
}

impl ChatYes {
    /// As the command line spells it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Lists => "lists",
            Self::All => "all",
        }
    }
}

/// A client snob prints a configuration for.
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
    /// Every client, in the order the command line lists them.
    pub const ALL: [Self; 6] = [
        Self::ClaudeCode,
        Self::ClaudeDesktop,
        Self::Codex,
        Self::Cursor,
        Self::Vscode,
        Self::Agy,
    ];

    /// As the command line spells it.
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

/// Where the key a server started now would take is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyHeld {
    /// The system keyring.
    Keyring,
    /// `SNOB_MCP_KEY`, in the environment of whatever read it.
    Environment,
    /// Nowhere: `snob mcp --listen` refuses to start.
    Nowhere,
    /// Somewhere that does not read: no keyring here, or a key snob did not
    /// make.
    Unreadable,
}

/// The key, named without being shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyState {
    pub held: KeyHeld,
    /// The first characters of an HMAC under the key; `null` unless a key is
    /// held.
    pub fingerprint: Option<String>,
}

/// The server's settings as kept here, which every `snob mcp` started on
/// this computer takes, a flag on its own command line adding to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpSettings {
    /// Some write offered, each after a yes: `allow_follows` and
    /// `allow_likes` say which.
    pub allow_writes: bool,
    /// What a yes relayed from the chat may confirm; `null` is each
    /// transport's own (`all` on standard input and output, `lists` over
    /// HTTP).
    pub confirm_in_chat: Option<ChatYes>,
    /// The writes agents may make in any 24 hours, as kept; `null` is the
    /// default.
    pub max_writes_per_day: Option<u32>,
    /// The cap a server started now holds agents' writes to.
    pub writes_a_day: u32,
    /// The most `max_writes_per_day` may be.
    pub writes_a_day_most: u32,
    /// The tools that manage accounts are offered, and a call may name the
    /// account it acts as. **A call may also name one when two or more
    /// accounts are exposed** (`hidden_accounts`): this stays what was kept.
    pub any_account: bool,
    /// Where an agent's downloads go: the directory kept, else the system's
    /// downloads folder; `null`: none is offered.
    pub downloads_dir: Option<String>,
    /// Whether a client that draws MCP Apps is shown the card a yes is
    /// asked with.
    pub card: bool,
    /// Where `snob mcp --listen` serves when given no address: a loopback
    /// address with its port, or `socket`; `null`: none kept.
    pub listen: Option<String>,
    /// The https address a tunnel serves it at; `null`: none kept.
    pub public_url: Option<String>,
    /// The accounts agents cannot reach, as kept: every other account, signed
    /// in now or later, can be.
    pub hidden_accounts: Vec<Pk>,
    /// Each account signed in here, and whether agents can reach it.
    pub accounts: Vec<ExposedAccount>,
    /// The address a client reaches that server at: the tunnel's, else the
    /// loopback one; `null` when there is neither.
    pub address: Option<String>,
    pub key: KeyState,
    /// Follow and unfollow offered, each after a yes.
    pub allow_follows: bool,
    /// A reel's like and taking it back offered, each after a yes.
    pub allow_likes: bool,
    /// The version of snob these settings are read by.
    pub version: String,
    /// The MCP revisions a server started now answers, oldest first.
    pub revisions: Vec<String>,
    /// Whether something answers at the loopback address kept, now; `null`
    /// when none is kept or it is a socket.
    pub listening: Option<bool>,
    /// What agents may do, action by action, as a server started now holds
    /// them: the person's own acts are never held to it.
    pub permissions: Vec<ActionPermission>,
}

/// An action an agent may take through the MCP server, each with its own
/// [`Permission`]. **Only agents are held to it**: in the app and on the
/// command line the person acts on their own account as they like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentAction {
    /// A post's like and its undo.
    LikePost,
    /// A story's like and its undo.
    LikeStory,
    /// A reel's like and its undo.
    LikeReel,
    /// A post saved and unsaved.
    Save,
    Repost,
    UndoRepost,
    Follow,
    Unfollow,
    /// Taking back a follow request not yet accepted.
    Withdraw,
    /// Turning the desktop app's Incognito off.
    IncognitoOff,
}

impl AgentAction {
    /// Every action, in the order they are listed.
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

    /// As the command line and the JSON spell it.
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

    /// The action `word` spells, as [`Self::as_str`] does.
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.as_str() == word)
    }

    /// What it is until somebody chooses: ask first, but for a save and for
    /// turning Incognito off, which are allowed.
    pub fn default_state(self) -> Permission {
        match self {
            Self::Save | Self::IncognitoOff => Permission::Allow,
            _ => Permission::Ask,
        }
    }

    /// The states it may be given: every one, an agent's like included,
    /// which goes out only under the person's own setting (AGENTS.md).
    pub fn states(self) -> &'static [Permission] {
        &[Permission::Ask, Permission::Allow, Permission::Block]
    }

    /// The group it is listed under.
    pub fn group(self) -> PermissionGroup {
        PermissionGroup::Write
    }
}

/// What an agent's call of an action meets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// The person is asked, each time: the MCP's yes or its card.
    Ask,
    /// It goes with no question, still counted in the day's cap.
    Allow,
    /// Refused, with a reason that says where it is changed.
    Block,
}

impl Permission {
    /// As the command line and the JSON spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Allow => "allow",
            Self::Block => "block",
        }
    }

    /// The state `word` spells, as [`Self::as_str`] does.
    pub fn parse(word: &str) -> Option<Self> {
        [Self::Ask, Self::Allow, Self::Block]
            .into_iter()
            .find(|state| state.as_str() == word)
    }
}

/// The groups the actions are listed in. Reads have no state of their own
/// yet: another account's lists ask their consent whatever is set here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionGroup {
    Write,
}

/// One action of [`McpSettings::permissions`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActionPermission {
    pub action: AgentAction,
    pub group: PermissionGroup,
    /// As a server started now holds it: `block` while the server offers
    /// no tool of its kind (`allow_follows`, `allow_likes`).
    pub state: Permission,
    /// The states it may be given, in the order they are offered.
    pub states: Vec<Permission>,
    /// Whether an agent can ask for it today: the others wait on Instagram's
    /// requests being recorded, and are set ahead of them.
    pub offered: bool,
}

impl Document for McpSettings {
    const NAME: &'static str = "mcp_settings";
    /// The key's state and where downloads go: an agent is shown neither a
    /// secret's trace nor a place on this computer.
    const AGENT_DROPS: &'static [&'static str] = &["downloads_dir", "key"];
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// An account signed in here, and whether agents can reach it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExposedAccount {
    pub pk: Pk,
    pub username: String,
    pub exposed: bool,
}

/// What to add to a client's configuration, and what to do with it, in the
/// order a person reads it: the warnings, the snippet, where it goes, then
/// the advice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpClientConfig {
    pub client: McpClient,
    /// The address of a server already serving the client reaches; `null`
    /// for one the client starts.
    pub remote: Option<String>,
    pub snippet: String,
    pub whereto: String,
    pub warnings: Vec<String>,
    pub advice: Vec<String>,
    /// One command that adds the snippet, for a client that has one;
    /// `null` otherwise.
    pub command: Option<String>,
}

impl Document for McpClientConfig {
    const NAME: &'static str = "mcp_client_config";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// The key, for a person to copy: its fingerprint in the JSON, the key
/// itself beside it and never in it. **Where no key is held** (`held` is
/// `nowhere` or `unreadable`) the fingerprint is `null` in the JSON, and the
/// key is empty.
#[derive(Clone)]
pub struct McpKey {
    pub held: KeyHeld,
    pub fingerprint: String,
    pub key: Secret,
}

impl McpKey {
    /// A key is held, in the keyring or in `SNOB_MCP_KEY`.
    pub fn is_held(&self) -> bool {
        matches!(self.held, KeyHeld::Keyring | KeyHeld::Environment)
    }

    /// No key is held: `held` says whether there is none or it cannot be
    /// read.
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

/// What the keyring held before the key was made or removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyringBefore {
    /// A key.
    Key,
    Nothing,
    /// There is no keyring on this machine.
    Unreachable,
    /// It was not asked: a key made for `SNOB_MCP_KEY` leaves it alone.
    Untouched,
}

/// What making or removing the key left: where the key now is, and a key
/// just made, beside the JSON and never in it, for a person to copy.
#[derive(Clone)]
pub struct McpKeyChanged {
    pub key: KeyState,
    pub made: Option<Secret>,
    /// A key made was kept in the keyring; `false` for one kept nowhere.
    pub kept: bool,
    pub before: KeyringBefore,
    /// The fingerprint of the key the keyring held before, when it was one
    /// snob made.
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

/// Which agent a client of `snob mcp --listen` is, **as far as it can be
/// checked** (`agents::mcp_server::oauth::identify`): never by the name a
/// client gives itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    /// Grok Bot, grok.com and Grok Build.
    Grok,
    Claude,
    /// ChatGPT and Codex.
    Chatgpt,
    /// Any other, and any that cannot be checked.
    Agent,
}

impl AgentKind {
    pub const ALL: [Self; 4] = [Self::Grok, Self::Claude, Self::Chatgpt, Self::Agent];

    /// As a document and a stored act spell it.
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

    /// As a person reads it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Grok => "Grok",
            Self::Claude => "Claude",
            Self::Chatgpt => "ChatGPT",
            Self::Agent => "Agent",
        }
    }
}

/// A client the person allowed to reach `snob mcp --listen` over OAuth. **No
/// token is in it**: the tokens are the client's, and snob keeps their
/// digests alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpGrant {
    /// What `snob mcp grants revoke` names it by.
    pub id: String,
    pub agent: AgentKind,
    /// The client's identifier: the address of its metadata document, or
    /// the one snob gave it when it registered.
    pub client_id: String,
    /// The host its authorization code was sent to.
    pub sends_to: String,
    /// The server address its tokens are good for.
    pub resource: String,
    pub granted_at: EpochMs,
    pub last_used_at: Option<EpochMs>,
    /// When it ends if the client does not come back before.
    pub expires_at: EpochMs,
}

/// A client asking to be allowed, waiting for the person's answer. **The
/// code its consent page shows is not in it**: the person reads that code on
/// the page their own client opened, and whoever is allowed is whoever's
/// page it was, so no list hands one over to be picked from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct McpGrantAsked {
    /// What a front names this request by, to refuse it or to allow it
    /// with the code its page shows: never that code, nor anything a page
    /// is found by.
    pub id: String,
    pub agent: AgentKind,
    pub client_id: String,
    /// The host its authorization code would be sent to.
    pub sends_to: String,
    /// Whether that host is the computer the browser runs on, where any
    /// program may be the one listening.
    pub loopback: bool,
    pub asked_at: EpochMs,
    pub expires_at: EpochMs,
    /// Allowed already, its code not yet collected by the client.
    pub approved: bool,
}

/// The clients allowed over OAuth, and those asking.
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

/// What allowing, refusing or revoking left.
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

/// Settings with every field filled.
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

/// A remote client's configuration.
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

/// A key, as a person copies it.
#[cfg(any(test, feature = "samples"))]
pub fn key() -> McpKey {
    McpKey {
        held: KeyHeld::Keyring,
        fingerprint: "0a1b2c3d4e5f".into(),
        key: Secret::new("snob_mcp_N2u3l9q0aYyK0w7mQxk1vR4cT8bZp5sJdE6fGhIoUjA"),
    }
}

/// A key just made, as a person copies it.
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

/// A client allowed, and one asking.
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

/// A client just allowed.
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

    /// The key is copied by a person from the document's value, and is never
    /// in its JSON nor its debug form.
    #[test]
    fn the_key_is_never_in_its_json_nor_its_debug_form() {
        let told = key().to_json().to_string();
        assert!(!told.contains("snob_mcp_"), "{told}");
        assert!(!format!("{:?}", key()).contains("snob_mcp_"));
        let made = key_changed();
        assert!(!made.to_json().to_string().contains("snob_mcp_"));
        assert!(!format!("{made:?}").contains("snob_mcp_"));
    }

    /// Where no key is held, the document says so and names nothing.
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
