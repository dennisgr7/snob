pub mod client_document;
pub mod clients;
pub mod key;
pub mod oauth;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use snob_core::Pk;
use snob_core::doc::mcp::{
    ActionPermission, AgentAction, ChatYes, ExposedAccount, KeyHeld, KeyState, McpSettings,
    Permission,
};
use url::Url;

use crate::agents::mcp_acts::{MOST_WRITES_A_DAY, WRITES_A_DAY};
use crate::local::paths::AppPaths;
use crate::local::secrets::SecretStore;
use crate::session::account::{self, Registry};

pub const HTTP_PATH: &str = "/mcp";

pub const MAX_WAIT: Duration = Duration::from_secs(5 * 60);

pub const JOB_MAX_WAIT: Duration = Duration::from_secs(60 * 60);

pub const ANSWER_WITHIN: Duration = Duration::from_secs(10 * 60);

pub const MOST_WAIT_SECONDS: u64 = 50;

pub const MOST_GRID_PAGES: u64 = 3;

pub const MOST_FEED_PAGES: u64 = 3;

pub const MOST_UNTIL: usize = 24;

pub const SAVE_AT_MOST: u64 = 1 << 30;

pub const SAVE_WITHIN: Duration = Duration::from_secs(120);

pub const MOST_ITEMS: usize = 20;

pub const MOST_TRAY_ITEMS: usize = 100;

pub const LEAST_MAX_AGE: Duration = Duration::from_secs(60);
pub const MOST_MAX_AGE: Duration = Duration::from_secs(365 * 24 * 3600);

const FILE: &str = "mcp.json";

pub const REVISIONS: [&str; 5] = [
    "2024-11-05",
    "2025-03-26",
    "2025-06-18",
    "2025-11-25",
    "2026-07-28",
];

const LOOK_WITHIN: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Writes {
    pub follows: bool,
    pub likes: bool,
}

impl Writes {
    pub const fn both(on: bool) -> Self {
        Self {
            follows: on,
            likes: on,
        }
    }

    pub const fn any(self) -> bool {
        self.follows || self.likes
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stored {
    pub allow_writes: bool,
    pub allow_follows: Option<bool>,
    pub allow_likes: Option<bool>,
    pub confirm_in_chat: Option<ChatYes>,
    pub max_writes_per_day: Option<u32>,
    pub any_account: bool,
    pub downloads_dir: Option<String>,
    pub card: Option<bool>,
    pub listen: Option<String>,
    pub public_url: Option<String>,
    pub hidden_accounts: Vec<Pk>,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub permissions: std::collections::BTreeMap<AgentAction, Permission>,
}

impl Stored {
    pub fn exposes(&self, pk: Pk) -> bool {
        !self.hidden_accounts.contains(&pk)
    }

    pub fn writes(&self) -> Writes {
        Writes {
            follows: self.allow_follows.unwrap_or(self.allow_writes),
            likes: self.allow_likes.unwrap_or(self.allow_writes),
        }
    }

    pub fn permission(&self, action: AgentAction) -> Permission {
        let kept = self
            .permissions
            .get(&action)
            .copied()
            .unwrap_or_else(|| action.default_state());
        if action.states().contains(&kept) {
            kept
        } else {
            Permission::Ask
        }
    }

    pub fn state(&self, action: AgentAction, writes: Writes) -> Permission {
        if offered_by(action, writes) {
            self.permission(action)
        } else {
            Permission::Block
        }
    }

    fn keep_writes(&mut self, writes: Writes) {
        if writes.follows == writes.likes {
            self.allow_writes = writes.follows;
            self.allow_follows = None;
            self.allow_likes = None;
        } else {
            self.allow_writes = false;
            self.allow_follows = Some(writes.follows);
            self.allow_likes = Some(writes.likes);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Change {
    pub allow_writes: Option<bool>,
    pub allow_follows: Option<bool>,
    pub allow_likes: Option<bool>,
    pub confirm_in_chat: Option<Option<ChatYes>>,
    pub max_writes_per_day: Option<Option<u32>>,
    pub any_account: Option<bool>,
    pub downloads_dir: Option<Option<String>>,
    pub card: Option<bool>,
    pub listen: Option<Option<String>>,
    pub public_url: Option<Option<String>>,
    pub expose: Vec<String>,
    pub hide: Vec<String>,
    pub permissions: Vec<(AgentAction, Permission)>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

pub fn stored(paths: &AppPaths) -> Result<Stored> {
    let path = paths.config_dir().join(FILE);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} does not read as snob's MCP settings", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Stored::default()),
        Err(e) => Err(e).with_context(|| format!("could not read {}", path.display())),
    }
}

pub fn changed(stored: &Stored, change: &Change, registry: &Registry) -> Result<Stored, String> {
    let mut next = stored.clone();
    let named = |names: &[String]| -> Result<Vec<Pk>, String> {
        names
            .iter()
            .map(|name| {
                account::named(name, registry)
                    .map(|viewer| viewer.pk)
                    .map_err(|why| why.into_error().to_string())
            })
            .collect()
    };
    let (expose, hide) = (named(&change.expose)?, named(&change.hide)?);
    if let Some(both) = expose.iter().find(|pk| hide.contains(pk)) {
        return Err(format!("account {both} is both exposed and hidden"));
    }
    next.hidden_accounts.retain(|pk| !expose.contains(pk));
    next.hidden_accounts.extend(hide);
    next.hidden_accounts.sort();
    next.hidden_accounts.dedup();
    let mut writes = stored.writes();
    if let Some(allow) = change.allow_writes {
        writes = Writes::both(allow);
    }
    if let Some(allow) = change.allow_follows {
        writes.follows = allow;
    }
    if let Some(allow) = change.allow_likes {
        writes.likes = allow;
    }
    for (action, state) in &change.permissions {
        if !action.states().contains(state) {
            return Err(format!("{} cannot be {}", action.as_str(), state.as_str()));
        }
        if *state != Permission::Block && !offered_by(*action, writes) {
            for other in AgentAction::ALL {
                if same_kind(other, *action)
                    && other != *action
                    && !change.permissions.iter().any(|(given, _)| *given == other)
                {
                    next.permissions.insert(other, Permission::Block);
                }
            }
            match action {
                AgentAction::LikeReel => writes.likes = true,
                _ => writes.follows = true,
            }
        }
        next.permissions.insert(*action, *state);
    }
    next.permissions
        .retain(|action, state| *state != action.default_state());
    next.keep_writes(writes);
    if let Some(what) = change.confirm_in_chat {
        next.confirm_in_chat = what;
    }
    if let Some(writes) = change.max_writes_per_day {
        if let Some(writes) = writes {
            writes_a_day(writes)?;
        }
        next.max_writes_per_day = writes;
    }
    if let Some(any) = change.any_account {
        next.any_account = any;
    }
    if let Some(directory) = &change.downloads_dir {
        next.downloads_dir = match directory {
            Some(directory) => Some(downloads_dir(directory)?),
            None => None,
        };
    }
    if let Some(card) = change.card {
        next.card = (!card).then_some(false);
    }
    if let Some(listen) = &change.listen {
        next.listen = match listen {
            Some(listen) => Some(listen_at(listen)?.to_string()),
            None => None,
        };
    }
    if let Some(url) = &change.public_url {
        next.public_url = match url {
            Some(url) => Some(public_url(url)?.to_string()),
            None => None,
        };
    }
    Ok(next)
}

pub fn loosened(
    stored: &Stored,
    change: &Change,
    registry: &Registry,
) -> Result<Vec<String>, String> {
    let next = changed(stored, change, registry)?;
    let mut more = Vec::new();
    let (was, now) = (stored.writes(), next.writes());
    if now.follows && !was.follows {
        more.push("follow and unfollow accounts".to_string());
    }
    if now.likes && !was.likes {
        more.push("like reels and take likes back".to_string());
    }
    let rank = |state: Permission| match state {
        Permission::Block => 0,
        Permission::Ask => 1,
        Permission::Allow => 2,
    };
    for action in AgentAction::ALL {
        let (before, after) = (stored.state(action, was), next.state(action, now));
        let with_its_kind = !offered_by(action, was) && after == Permission::Ask;
        if rank(after) > rank(before) && !with_its_kind {
            more.push(format!("{}: {}", action.as_str(), after.as_str()));
        }
    }
    let writes = |kept: &Stored| kept.max_writes_per_day.unwrap_or(WRITES_A_DAY);
    if writes(&next) > writes(stored) {
        more.push(format!(
            "make up to {} writes a day, where {} is kept now",
            writes(&next),
            writes(stored)
        ));
    }
    let rank = |yes: ChatYes| match yes {
        ChatYes::None => 0,
        ChatYes::Lists => 1,
        ChatYes::All => 2,
    };
    let widest = next.confirm_in_chat.unwrap_or(ChatYes::All);
    if next.confirm_in_chat != stored.confirm_in_chat
        && rank(widest) > rank(stored.confirm_in_chat.unwrap_or(ChatYes::Lists))
    {
        more.push(
            match widest {
                ChatYes::All => "take a yes relayed from the chat for every call, writes included",
                _ => "take a yes relayed from the chat for reading other accounts' lists",
            }
            .to_string(),
        );
    }
    if next.any_account && !stored.any_account {
        more.push("act as any account signed in here, and manage them".to_string());
    }
    if next.card == Some(false) && stored.card != Some(false) {
        more.push("ask a write's yes without the card".to_string());
    }
    for pk in stored
        .hidden_accounts
        .iter()
        .filter(|pk| next.exposes(**pk))
    {
        more.push(match registry.get(*pk) {
            Some(account) => format!(
                "reach the account @{}",
                snob_core::model::printable(&account.username)
            ),
            None => format!("reach the account {pk}"),
        });
    }
    Ok(more)
}

fn offered_by(action: AgentAction, writes: Writes) -> bool {
    match action {
        AgentAction::Follow | AgentAction::Unfollow | AgentAction::Withdraw => writes.follows,
        AgentAction::LikeReel => writes.likes,
        _ => true,
    }
}

fn same_kind(a: AgentAction, b: AgentAction) -> bool {
    let kind = |action| match action {
        AgentAction::Follow | AgentAction::Unfollow | AgentAction::Withdraw => 1,
        AgentAction::LikeReel => 2,
        _ => 0,
    };
    kind(a) != 0 && kind(a) == kind(b)
}

fn agents_can_ask(action: AgentAction) -> bool {
    matches!(
        action,
        AgentAction::Follow
            | AgentAction::Unfollow
            | AgentAction::Withdraw
            | AgentAction::LikeReel
            | AgentAction::IncognitoOff
    )
}

pub fn permission(paths: &AppPaths, action: AgentAction) -> Permission {
    stored(paths).map_or(Permission::Block, |kept| kept.permission(action))
}

pub fn keep(paths: &AppPaths, settings: &Stored) -> Result<()> {
    let dir = paths.config_dir();
    crate::store::fs_security::create_private_dir(dir)?;
    let path = dir.join(FILE);
    let text = serde_json::to_string_pretty(settings)?;
    crate::store::fs_security::replace_private_alone(
        &path,
        &path.with_extension("json.new"),
        text.as_bytes(),
    )
    .map_err(|(path, source)| anyhow::anyhow!("could not write {}: {source}", path.display()))
}

pub type Given = clients::ServerFlags;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub writes: Writes,
    pub confirm_in_chat: Option<ChatYes>,
    pub max_writes_per_day: Option<u32>,
    pub any_account: bool,
    pub downloads_dir: Option<String>,
    pub card: bool,
}

pub fn resolve(stored: &Stored, given: &Given, pinned: bool) -> Resolved {
    let kept_dir = stored
        .downloads_dir
        .as_deref()
        .and_then(|dir| match downloads_dir(dir) {
            Ok(dir) => Some(dir),
            Err(why) => {
                tracing::warn!(
                    target: "snob_engine::mcp",
                    "the downloads directory kept for the MCP server is not used: {why}"
                );
                None
            }
        });
    Resolved {
        writes: {
            let kept = stored.writes();
            Writes {
                follows: given.allow_writes || given.allow_follows || kept.follows,
                likes: given.allow_writes || given.allow_likes || kept.likes,
            }
        },
        confirm_in_chat: given.confirm_in_chat.or(stored.confirm_in_chat),
        max_writes_per_day: given.max_writes_per_day.or(stored.max_writes_per_day),
        any_account: given.any_account || (stored.any_account && !pinned),
        downloads_dir: given.downloads_dir.clone().or(kept_dir),
        card: !given.no_ui && stored.card != Some(false),
    }
}

pub fn naming(any_account: bool, pinned: bool, exposed: usize) -> bool {
    !pinned && (any_account || exposed >= 2)
}

pub fn exposed_count(paths: &AppPaths, stored: &Stored) -> usize {
    Registry::load(paths)
        .map(|registry| {
            registry
                .accounts
                .iter()
                .filter(|a| stored.exposes(a.pk) && paths.account(a.pk).anybody_signed_in())
                .count()
        })
        .unwrap_or(0)
}

pub use snob_core::doc::accounts::NOT_ALLOWED;

pub fn unreachable(paths: &AppPaths, pk: Pk) -> Option<String> {
    match stored(paths) {
        Ok(kept) if kept.exposes(pk) => None,
        Ok(_) => Some(format!(
            "agents may not act as the account {pk}. {NOT_ALLOWED} Nothing was done; it is the \
             person's to allow, and no other account is used in its place."
        )),
        Err(_) => Some(
            "the MCP settings could not be read, so no account can be reached; \
             \"snob mcp settings\" says why"
                .into(),
        ),
    }
}

pub fn split_for_agent(paths: &AppPaths) -> (Vec<Pk>, Vec<Pk>) {
    let everyone = Registry::known_accounts(paths);
    match stored(paths) {
        Ok(kept) => everyone.into_iter().partition(|pk| kept.exposes(*pk)),
        Err(_) => (Vec::new(), everyone),
    }
}

fn exposure(stored: &Stored, paths: &AppPaths) -> Vec<ExposedAccount> {
    Registry::load(paths)
        .map(|registry| {
            registry
                .accounts
                .iter()
                .filter(|a| paths.account(a.pk).anybody_signed_in())
                .map(|a| ExposedAccount {
                    pk: a.pk,
                    username: a.username.clone(),
                    exposed: stored.exposes(a.pk),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn document(stored: &Stored, secrets: &SecretStore, paths: &AppPaths) -> McpSettings {
    let key = match key::load(secrets) {
        Ok(Some((key, source))) => KeyState {
            held: source.held(),
            fingerprint: Some(key.fingerprint()),
        },
        Ok(None) => KeyState {
            held: KeyHeld::Nowhere,
            fingerprint: None,
        },
        Err(_) => KeyState {
            held: KeyHeld::Unreadable,
            fingerprint: None,
        },
    };
    McpSettings {
        accounts: exposure(stored, paths),
        ..settings_doc(stored, key)
    }
}

pub fn settings_doc(stored: &Stored, key: KeyState) -> McpSettings {
    let writes = stored.writes();
    McpSettings {
        allow_writes: writes.any(),
        allow_follows: writes.follows,
        allow_likes: writes.likes,
        confirm_in_chat: stored.confirm_in_chat,
        max_writes_per_day: stored.max_writes_per_day,
        writes_a_day: stored.max_writes_per_day.unwrap_or(WRITES_A_DAY),
        writes_a_day_most: MOST_WRITES_A_DAY,
        any_account: stored.any_account,
        downloads_dir: stored.downloads_dir.clone(),
        card: stored.card != Some(false),
        listen: stored.listen.clone(),
        public_url: stored.public_url.clone(),
        hidden_accounts: stored.hidden_accounts.clone(),
        accounts: Vec::new(),
        address: address(stored),
        key,
        version: env!("CARGO_PKG_VERSION").to_string(),
        revisions: REVISIONS
            .iter()
            .map(|revision| (*revision).to_string())
            .collect(),
        listening: None,
        permissions: AgentAction::ALL
            .into_iter()
            .map(|action| ActionPermission {
                action,
                group: action.group(),
                state: stored.state(action, writes),
                states: action.states().to_vec(),
                offered: agents_can_ask(action),
            })
            .collect(),
    }
}

pub async fn listening(stored: &Stored) -> Option<bool> {
    let ListenAt::Address(at) = listen_at(stored.listen.as_deref()?).ok()? else {
        return None;
    };
    Some(matches!(
        tokio::time::timeout(LOOK_WITHIN, tokio::net::TcpStream::connect(at)).await,
        Ok(Ok(_))
    ))
}

pub fn address(stored: &Stored) -> Option<String> {
    if let Some(url) = &stored.public_url {
        return Some(url.clone());
    }
    match listen_at(stored.listen.as_deref()?).ok()? {
        ListenAt::Address(at) => Some(format!("http://{at}{HTTP_PATH}")),
        ListenAt::Socket => None,
    }
}

pub fn writes_a_day(writes: u32) -> Result<u32, String> {
    if (1..=MOST_WRITES_A_DAY).contains(&writes) {
        Ok(writes)
    } else {
        Err(format!(
            "the writes a day are 1 to {MOST_WRITES_A_DAY}, what the write budget allows in a \
             day anyway"
        ))
    }
}

pub fn downloads_dir(value: &str) -> Result<String, String> {
    let path = std::path::Path::new(value);
    if !path.is_dir() {
        return Err("that is not a directory that exists; make it first".into());
    }
    let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
    absolute
        .to_str()
        .map(str::to_string)
        .ok_or_else(|| "its path is not valid UTF-8".to_string())
}

pub fn system_downloads(paths: &AppPaths) -> Option<String> {
    if paths.is_a_sandbox() {
        return None;
    }
    let dirs = directories::UserDirs::new()?;
    downloads_dir(dirs.download_dir()?.to_str()?).ok()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListenAt {
    Address(SocketAddr),
    Socket,
}

impl std::fmt::Display for ListenAt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Address(at) => write!(f, "{at}"),
            Self::Socket => f.write_str("socket"),
        }
    }
}

pub fn listen_at(text: &str) -> Result<ListenAt, String> {
    if text == "socket" {
        return if cfg!(unix) {
            Ok(ListenAt::Socket)
        } else {
            Err(
                "a socket is for Linux and macOS; on Windows, give a loopback address with a \
                 port, such as 127.0.0.1:8750"
                    .to_owned(),
            )
        };
    }
    loopback(text).map(ListenAt::Address).map_err(|refused| {
        if cfg!(unix) {
            format!("{refused}; or \"socket\", for a socket only you can reach")
        } else {
            refused
        }
    })
}

pub fn loopback(text: &str) -> Result<SocketAddr, String> {
    let refused = || {
        format!(
            "\"{text}\" is not a loopback address with a port, such as 127.0.0.1:8750 or \
             [::1]:8750; snob mcp listens on this machine only, and is reached from elsewhere \
             through a tunnel of your own (ssh -L, cloudflared, a VPN)"
        )
    };
    let address = match text.strip_prefix("localhost:") {
        Some(port) => SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            port.parse().map_err(|_| refused())?,
        ),
        None => text.parse::<SocketAddr>().map_err(|_| refused())?,
    };
    if address.ip().is_loopback() {
        Ok(address)
    } else {
        Err(refused())
    }
}

pub fn public_url(text: &str) -> Result<Url, String> {
    let url = Url::parse(text).map_err(|e| format!("\"{text}\" is not an address: {e}"))?;
    if url.scheme() != "https" {
        return Err(format!(
            "\"{text}\" is not https: the key travels in every request, and only a tunnel that \
             ends TLS keeps it from everything on the way"
        ));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(format!("\"{text}\" names no host"));
    }
    Ok(url)
}

pub fn longest_call(max_wait: Duration) -> Duration {
    let job = Duration::from_secs(MOST_WAIT_SECONDS) + crate::jobs::SUPERVISOR_WITHIN;
    let asked = ANSWER_WITHIN + max_wait.max(job);
    let rest = Duration::from_millis(crate::foundations::pace::SITTING_PAUSE_MS.1);
    let profile = max_wait + rest;
    let steps = u64::from(crate::actions::posts::MOST_COMMENT_PAGES - 1)
        + u64::try_from(crate::actions::posts::MOST_THREADS).unwrap_or(u64::MAX);
    let post = max_wait
        + rest
        + Duration::from_millis(
            crate::foundations::pace::COMMENT_STEP_MS
                .1
                .saturating_mul(steps),
        );
    asked.max(profile).max(post) + crate::jobs::GRACE + Duration::from_secs(30)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_kept_is_every_default() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert_eq!(stored(&paths).unwrap(), Stored::default());
        let resolved = resolve(&Stored::default(), &Given::default(), false);
        assert_eq!(
            resolved,
            Resolved {
                writes: Writes::default(),
                confirm_in_chat: None,
                max_writes_per_day: None,
                any_account: false,
                downloads_dir: None,
                card: true,
            }
        );
    }

    #[test]
    fn what_is_changed_is_kept_and_read_back() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let next = changed(
            &Stored::default(),
            &Change {
                allow_writes: Some(true),
                max_writes_per_day: Some(Some(5)),
                card: Some(false),
                listen: Some(Some("localhost:8750".into())),
                ..Change::default()
            },
            &Registry::default(),
        )
        .unwrap();
        keep(&paths, &next).unwrap();
        let read = stored(&paths).unwrap();
        assert_eq!(read, next);
        assert_eq!(read.listen.as_deref(), Some("127.0.0.1:8750"));
        assert_eq!(read.card, Some(false));
        assert_eq!(address(&read).as_deref(), Some("http://127.0.0.1:8750/mcp"));
        let on = changed(
            &read,
            &Change {
                card: Some(true),
                ..Change::default()
            },
            &Registry::default(),
        )
        .unwrap();
        assert_eq!(on.card, None);
    }

    #[test]
    fn a_change_is_checked_as_its_flag_is() {
        for refused in [
            Change {
                max_writes_per_day: Some(Some(0)),
                ..Change::default()
            },
            Change {
                max_writes_per_day: Some(Some(MOST_WRITES_A_DAY + 1)),
                ..Change::default()
            },
            Change {
                downloads_dir: Some(Some("/no/such/directory/here".into())),
                ..Change::default()
            },
            Change {
                listen: Some(Some("0.0.0.0:8750".into())),
                ..Change::default()
            },
            Change {
                public_url: Some(Some("http://snob.example.com/mcp".into())),
                ..Change::default()
            },
        ] {
            assert!(
                changed(&Stored::default(), &refused, &Registry::default()).is_err(),
                "{refused:?}"
            );
        }
    }

    #[test]
    fn a_flag_adds_to_what_is_kept() {
        let kept = Stored {
            allow_writes: true,
            confirm_in_chat: Some(ChatYes::None),
            max_writes_per_day: Some(3),
            any_account: true,
            ..Stored::default()
        };
        let bare = resolve(&kept, &Given::default(), false);
        assert!(bare.writes == Writes::both(true) && bare.any_account && bare.card);
        assert_eq!(bare.confirm_in_chat, Some(ChatYes::None));
        assert_eq!(bare.max_writes_per_day, Some(3));
        let given = Given {
            confirm_in_chat: Some(ChatYes::All),
            max_writes_per_day: Some(7),
            no_ui: true,
            ..Given::default()
        };
        let flagged = resolve(&kept, &given, true);
        assert_eq!(flagged.confirm_in_chat, Some(ChatYes::All));
        assert_eq!(flagged.max_writes_per_day, Some(7));
        assert!(!flagged.card);
        assert!(!flagged.any_account, "held to one account");
        assert!(
            resolve(
                &Stored::default(),
                &Given {
                    any_account: true,
                    ..Given::default()
                },
                true
            )
            .any_account
        );
    }

    #[test]
    fn follows_and_likes_are_allowed_each_on_its_own() {
        let follows = changed(
            &Stored::default(),
            &Change {
                allow_follows: Some(true),
                ..Change::default()
            },
            &Registry::default(),
        )
        .unwrap();
        assert_eq!(
            follows.writes(),
            Writes {
                follows: true,
                likes: false
            }
        );
        let doc = settings_doc(
            &follows,
            KeyState {
                held: KeyHeld::Nowhere,
                fingerprint: None,
            },
        );
        assert!(doc.allow_writes && doc.allow_follows && !doc.allow_likes);
        let both = changed(
            &follows,
            &Change {
                allow_likes: Some(true),
                ..Change::default()
            },
            &Registry::default(),
        )
        .unwrap();
        assert_eq!(
            both,
            Stored {
                allow_writes: true,
                ..Stored::default()
            }
        );
        let likes = resolve(
            &Stored::default(),
            &Given {
                allow_likes: true,
                ..Given::default()
            },
            false,
        );
        assert_eq!(
            likes.writes,
            Writes {
                follows: false,
                likes: true
            }
        );
        let old: Stored = serde_json::from_str(r#"{"allow_writes":true}"#).unwrap();
        assert_eq!(old.writes(), Writes::both(true));
    }

    #[tokio::test]
    async fn the_kept_address_is_looked_at_on_this_machine_alone() {
        assert_eq!(listening(&Stored::default()).await, None);
        let open = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let kept = Stored {
            listen: Some(open.local_addr().unwrap().to_string()),
            ..Stored::default()
        };
        assert_eq!(listening(&kept).await, Some(true));
        drop(open);
        assert_eq!(listening(&kept).await, Some(false));
    }

    #[test]
    fn a_kept_directory_that_is_gone_offers_no_download() {
        let kept = Stored {
            downloads_dir: Some("/no/such/directory/here".into()),
            ..Stored::default()
        };
        assert_eq!(resolve(&kept, &Given::default(), false).downloads_dir, None);
    }

    #[test]
    fn a_socket_has_no_address_but_its_tunnels() {
        if !cfg!(unix) {
            return;
        }
        let mut kept = Stored {
            listen: Some("socket".into()),
            ..Stored::default()
        };
        assert_eq!(address(&kept), None);
        kept.public_url = Some("https://snob.example.com/mcp".into());
        assert_eq!(
            address(&kept).as_deref(),
            Some("https://snob.example.com/mcp")
        );
    }

    #[test]
    fn an_account_is_exposed_until_it_is_hidden() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        crate::session::account::register_for_test(&paths, Pk::new(11), "ana", true).unwrap();
        crate::session::account::register_for_test(&paths, Pk::new(22), "ben", false).unwrap();
        let registry = Registry::load(&paths).unwrap();
        let hidden = changed(
            &Stored::default(),
            &Change {
                hide: vec!["@Ben".into()],
                ..Change::default()
            },
            &registry,
        )
        .unwrap();
        assert_eq!(hidden.hidden_accounts, vec![Pk::new(22)]);
        assert!(hidden.exposes(Pk::new(11)) && hidden.exposes(Pk::new(33)));
        assert!(!hidden.exposes(Pk::new(22)));
        keep(&paths, &hidden).unwrap();
        assert!(unreachable(&paths, Pk::new(22)).is_some());
        assert!(unreachable(&paths, Pk::new(11)).is_none());
        let (reached, left) = split_for_agent(&paths);
        assert_eq!((reached, left), (vec![Pk::new(11)], vec![Pk::new(22)]));
        let back = changed(
            &hidden,
            &Change {
                expose: vec!["22".into()],
                ..Change::default()
            },
            &registry,
        )
        .unwrap();
        assert_eq!(back, Stored::default());
        for refused in [
            Change {
                hide: vec!["nobody".into()],
                ..Change::default()
            },
            Change {
                hide: vec!["ana".into()],
                expose: vec!["11".into()],
                ..Change::default()
            },
        ] {
            assert!(changed(&Stored::default(), &refused, &registry).is_err());
        }
    }

    #[test]
    fn what_agents_may_do_maps_onto_the_writes_kept() {
        let state = |kept: &Stored, action| kept.state(action, kept.writes());
        let shipped = Stored::default();
        assert_eq!(state(&shipped, AgentAction::Save), Permission::Allow);
        assert_eq!(
            state(&shipped, AgentAction::IncognitoOff),
            Permission::Allow
        );
        assert_eq!(state(&shipped, AgentAction::LikePost), Permission::Ask);
        assert_eq!(
            state(&shipped, AgentAction::Follow),
            Permission::Block,
            "follows off"
        );
        assert_eq!(
            state(&shipped, AgentAction::LikeReel),
            Permission::Block,
            "likes off"
        );
        let doc = settings_doc(
            &shipped,
            KeyState {
                held: KeyHeld::Nowhere,
                fingerprint: None,
            },
        );
        assert_eq!(doc.permissions.len(), AgentAction::ALL.len());

        let registry = Registry::default();
        let change = |permissions: Vec<(AgentAction, Permission)>| Change {
            permissions,
            ..Change::default()
        };
        let allowed = changed(
            &shipped,
            &change(vec![(AgentAction::Follow, Permission::Allow)]),
            &registry,
        )
        .unwrap();
        assert!(allowed.writes().follows && !allowed.writes().likes);
        assert_eq!(state(&allowed, AgentAction::Follow), Permission::Allow);
        assert_eq!(state(&allowed, AgentAction::Unfollow), Permission::Block);
        assert_eq!(state(&allowed, AgentAction::Withdraw), Permission::Block);
        let said = loosened(
            &shipped,
            &change(vec![(AgentAction::Follow, Permission::Allow)]),
            &registry,
        )
        .unwrap();
        assert!(
            said.contains(&"follow and unfollow accounts".to_string()),
            "{said:?}"
        );
        assert!(said.contains(&"follow: allow".to_string()), "{said:?}");

        let likes = change(vec![(AgentAction::LikeReel, Permission::Allow)]);
        let liking = changed(&shipped, &likes, &registry).unwrap();
        assert!(liking.writes().likes && !liking.writes().follows);
        assert_eq!(state(&liking, AgentAction::LikeReel), Permission::Allow);
        let said = loosened(&shipped, &likes, &registry).unwrap();
        assert!(said.contains(&"like_reel: allow".to_string()), "{said:?}");

        let tightened = changed(
            &allowed,
            &change(vec![(AgentAction::Save, Permission::Block)]),
            &registry,
        )
        .unwrap();
        assert_eq!(state(&tightened, AgentAction::Save), Permission::Block);
        assert!(
            loosened(
                &allowed,
                &change(vec![(AgentAction::Save, Permission::Block)]),
                &registry
            )
            .unwrap()
            .is_empty()
        );
        let back = changed(
            &tightened,
            &change(vec![(AgentAction::Save, Permission::Allow)]),
            &registry,
        )
        .unwrap();
        assert!(
            !back.permissions.contains_key(&AgentAction::Save),
            "a default is not kept"
        );
    }

    #[test]
    fn settings_that_do_not_read_block_every_action() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert_eq!(permission(&paths, AgentAction::Save), Permission::Allow);
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(paths.config_dir().join(FILE), "not json").unwrap();
        assert_eq!(permission(&paths, AgentAction::Save), Permission::Block);
    }

    #[test]
    fn what_loosens_is_said_and_what_tightens_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        crate::session::account::register_for_test(&paths, Pk::new(22), "ben", true).unwrap();
        let registry = Registry::load(&paths).unwrap();
        let loose = Stored {
            allow_writes: true,
            confirm_in_chat: Some(ChatYes::All),
            max_writes_per_day: Some(20),
            any_account: true,
            card: Some(false),
            ..Stored::default()
        };
        let said = |stored: &Stored, change: Change| loosened(stored, &change, &registry).unwrap();
        for tighter in [
            Change {
                allow_writes: Some(false),
                ..Change::default()
            },
            Change {
                max_writes_per_day: Some(Some(3)),
                confirm_in_chat: Some(Some(ChatYes::None)),
                any_account: Some(false),
                card: Some(true),
                hide: vec!["ben".into()],
                ..Change::default()
            },
            Change::default(),
        ] {
            assert_eq!(
                said(&loose, tighter.clone()),
                Vec::<String>::new(),
                "{tighter:?}"
            );
        }
        let everything = said(
            &Stored {
                hidden_accounts: vec![Pk::new(22)],
                ..Stored::default()
            },
            Change {
                allow_follows: Some(true),
                allow_likes: Some(true),
                max_writes_per_day: Some(Some(WRITES_A_DAY + 1)),
                confirm_in_chat: Some(Some(ChatYes::All)),
                any_account: Some(true),
                card: Some(false),
                expose: vec!["22".into()],
                ..Change::default()
            },
        );
        assert_eq!(everything.len(), 7, "{everything:?}");
        assert_eq!(everything[6], "reach the account @ben");
        assert_eq!(
            said(
                &Stored {
                    confirm_in_chat: Some(ChatYes::Lists),
                    ..Stored::default()
                },
                Change {
                    confirm_in_chat: Some(None),
                    ..Change::default()
                }
            )
            .len(),
            1
        );
        assert!(
            loosened(
                &Stored::default(),
                &Change {
                    max_writes_per_day: Some(Some(0)),
                    ..Change::default()
                },
                &registry
            )
            .is_err(),
            "a change refused is refused before anything is asked"
        );
    }

    #[test]
    fn two_exposed_accounts_let_a_call_name_one() {
        assert!(!naming(false, false, 1));
        assert!(naming(false, false, 2));
        assert!(naming(true, false, 1));
        assert!(!naming(true, true, 3));
    }
}
