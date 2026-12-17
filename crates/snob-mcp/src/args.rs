//! `snob mcp`'s arguments, which the command line embeds as its `mcp`
//! command.

use clap::{Args, Subcommand, ValueEnum};
use snob_core::doc::mcp::{AgentAction, ChatYes, Permission};
use snob_engine::agents::mcp_server::Change;

/// `snob mcp`: serve, or print what a client needs to start it.
#[derive(Args, Debug)]
#[command(
    args_conflicts_with_subcommands = true,
    group(clap::ArgGroup::new("writes").multiple(true).args(["allow_writes", "allow_follows", "allow_likes"]))
)]
pub struct McpArgs {
    #[command(subcommand)]
    pub command: Option<McpCommand>,

    /// Offer follow, unfollow and a reel's like as well, each only after a yes
    /// for that call, asked in the client or by the agent in the chat
    #[arg(long)]
    pub allow_writes: bool,

    /// Offer follow and unfollow alone, each only after a yes for that call
    #[arg(long)]
    pub allow_follows: bool,

    /// Offer a reel's like and taking it back alone, each only after a yes
    /// for that call
    #[arg(long)]
    pub allow_likes: bool,

    /// What a yes the agent relays from the chat may confirm, for a client
    /// that cannot show a form: none, reading other accounts' lists, or that
    #[cfg_attr(
        feature = "http",
        doc = " and the writes too [default: all; lists with --listen]"
    )]
    #[cfg_attr(not(feature = "http"), doc = " and the writes too [default: all]")]
    //
    // An `Option` rather than a default value, so that whoever reads it can
    // tell "not given" from "all": over HTTP the default is narrower
    // (`http::serve`), and one value for both would hide that the
    // choice was never made.
    #[arg(long, value_enum, value_name = "WHAT")]
    pub confirm_in_chat: Option<ConfirmInChat>,

    /// Serve over HTTP on this address of this machine's loopback, such as
    /// 127.0.0.1:8750, or on Linux and macOS on "socket", a socket in snob's
    /// data directory only you can reach, for a tunnel of your own; clients
    /// present the key "snob mcp key new" makes. Given alone, the address
    /// "snob mcp settings --listen" kept
    #[cfg(feature = "http")]
    #[arg(
        long,
        value_name = "ADDRESS",
        num_args = 0..=1,
        value_parser = crate::http::listen_at
    )]
    pub listen: Option<Option<crate::http::ListenAt>>,

    /// With --listen, the https address the tunnel serves this at, so that
    /// requests addressed to it are taken
    #[cfg(feature = "http")]
    #[arg(
        long,
        requires = "listen",
        value_name = "URL",
        value_parser = crate::http::public_url
    )]
    pub public_url: Option<url::Url>,

    /// With --listen and a public address, let a client connect with no key
    /// to copy: given the address alone, it opens a page that shows a code,
    /// and you allow it on this computer with "snob mcp grants approve"
    #[cfg(feature = "http")]
    #[arg(long, requires = "listen")]
    pub oauth: bool,

    /// The writes (follows, unfollows and likes) agents may make in any 24
    /// hours on the account, with --allow-writes, --allow-follows or --allow-likes
    /// [default: 10; at most 99, what the write budget allows in a day anyway]
    #[arg(
        long,
        requires = "writes",
        value_name = "N",
        value_parser = clap::value_parser!(u32)
            .range(1..=i64::from(snob_engine::agents::mcp_acts::MOST_WRITES_A_DAY))
    )]
    pub max_writes_per_day: Option<u32>,

    /// Let the agent save posts' photos and videos into this directory,
    /// which has to exist. The agent never chooses where a file goes or
    /// what it is called, and nothing already there is written over
    #[arg(long, value_name = "DIR", value_parser = downloads_dir)]
    pub downloads_dir: Option<String>,

    /// Let the agent see which accounts are signed in here and say, call by
    /// call, which one it acts as. Without it the server acts as the active
    /// account, or the one --account names, and no other
    // Not with `--account`, which holds the server to one
    // (`Cli::refuse_a_named_account`).
    #[arg(long)]
    pub any_account: bool,

    /// Show no card for a yes to a client that draws MCP Apps, whatever
    /// "snob mcp settings" keeps; the question is asked as it would be
    /// without one
    #[arg(long)]
    pub no_ui: bool,
}

/// `--downloads-dir`'s value, checked by the engine
/// (`mcp_server::downloads_dir`): a directory that is there, as its absolute
/// path, refused by clap (exit 2) otherwise.
fn downloads_dir(value: &str) -> Result<String, String> {
    snob_engine::agents::mcp_server::downloads_dir(value)
}

/// What `snob mcp` takes a yes in the chat for (`Server::consent`).
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmInChat {
    /// Nothing: a call that needs a yes needs a client that can show a form.
    None,
    /// Walking another account's lists, and not the writes.
    Lists,
    /// The walks and the writes.
    All,
}

impl From<ConfirmInChat> for ChatYes {
    fn from(what: ConfirmInChat) -> Self {
        match what {
            ConfirmInChat::None => Self::None,
            ConfirmInChat::Lists => Self::Lists,
            ConfirmInChat::All => Self::All,
        }
    }
}

impl From<ChatYes> for ConfirmInChat {
    fn from(what: ChatYes) -> Self {
        match what {
            ChatYes::None => Self::None,
            ChatYes::Lists => Self::Lists,
            ChatYes::All => Self::All,
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum McpCommand {
    /// Print what to add to a client's configuration to start this server,
    /// or to reach one already serving over HTTP
    #[command(
        after_help = "Printed, never written: the snippet goes to standard output, and \
                      where it goes to standard error.\n\n\
                      --remote <URL> configures the client to reach a \"snob mcp --listen\" \
                      already running, at the https address your tunnel serves it at (or \
                      http on this machine's loopback, for ssh -L), instead of starting one. \
                      The snippet holds no key and starts nothing: the client sends the key \
                      from SNOB_MCP_TOKEN in its own environment, which you set to what \
                      \"snob mcp key show --reveal\" prints on the server's machine. Never \
                      set SNOB_MCP_KEY for a client: that is the server's, and it replaces \
                      the key of any snob started where it is set. The server's flags \
                      (--allow-writes, --confirm-in-chat, --max-writes-per-day) go on its own \
                      command line, and are refused here with --remote. Claude Desktop and \
                      claude.ai take a remote server as a custom connector in their \
                      settings, so for them only the address is printed."
    )]
    Config(McpConfigArgs),

    /// Show or change the settings every "snob mcp" started on this computer
    /// takes, which the app's settings show and change too
    #[command(
        after_help = "A server reads them when it starts, and keeps what it read until its \
                      client starts it again. A flag on the server's own command line adds to \
                      them: --allow-writes turns the writes on whatever is kept \
                      (--allow-follows and --allow-likes one kind of them), and only \
                      --no-ui turns off what is kept. \"none\" and \"default\" put a value \
                      back to none kept."
    )]
    Settings(McpSettingsArgs),

    /// Keep the key a client presents to reach this server over the
    /// network, in the system keyring
    #[command(
        subcommand,
        after_help = "One key, kept in the system keyring under its own entry, whatever \
                      --no-keyring says: there is no file form. On a machine with no keyring \
                      (a server, a container), set SNOB_MCP_KEY in the server's environment \
                      instead, to a key \"snob mcp key new\" printed; it wins over the \
                      keyring wherever it is set, so set it only where the server runs. \
                      Only a key in snob's own form is taken: snob_mcp_ and 43 characters, \
                      256 random bits.\n\n\
                      The key is printed only to a terminal, unless --print says otherwise, \
                      so that a program running this does not keep it in what it reads. \
                      \"snob mcp key new --force\" replaces it, and every client given the \
                      old one stops working; \"snob mcp key revoke\" removes it. A server \
                      already running keeps the key it started with until it is restarted. \
                      \"snob purge\" removes it too."
    )]
    #[cfg(feature = "http")]
    Key(McpKeyCommand),

    /// List the clients allowed to connect with a token of their own, allow
    /// one that is asking, or end what one was given
    #[command(
        after_help = "With \"snob mcp --listen --oauth\", a client given the server's public \
                      address and no key opens a page in your browser that shows a code. \
                      Nobody can allow the client from that page, which anybody on the \
                      internet can reach: you allow it here, on the computer snob runs on, \
                      with \"snob mcp grants approve <CODE>\" in a terminal, or in snob's \
                      app (Settings, Agents, Allowed clients), after reading \
                      who is asking and where its authorization code would be sent.\n\n\
                      Allow a code only when you opened its page yourself, just now, by \
                      adding snob to your agent: a code somebody else sends you is for their \
                      client, and allowing it hands them what the server offers of your \
                      account. No list shows the codes, for that reason.\n\n\
                      A client allowed keeps a token that lasts an hour and renews it by \
                      itself; left unused for sixty days it asks again. \"snob mcp grants \
                      revoke <ID>\" ends one at once, --all every one. snob keeps no token, \
                      only what tells one apart, in its data directory; \"snob purge\" \
                      removes that too."
    )]
    #[cfg(feature = "http")]
    Grants(McpGrantsArgs),
}

/// `snob mcp grants` (`snob-cli`'s `commands/mcp_grants.rs`).
#[cfg(feature = "http")]
#[derive(Args, Debug)]
pub struct McpGrantsArgs {
    #[command(subcommand)]
    pub command: Option<McpGrantsCommand>,

    /// Print the list as JSON
    #[arg(long)]
    pub json: bool,
}

#[cfg(feature = "http")]
#[derive(Subcommand, Debug)]
pub enum McpGrantsCommand {
    /// Allow the client whose page shows this code, after a question, in a
    /// terminal
    Approve {
        /// The code on the page your own client opened
        #[arg(value_name = "CODE")]
        code: String,
    },
    /// Refuse the client whose page shows this code
    Deny {
        #[arg(value_name = "CODE")]
        code: String,
    },
    /// End a grant: its client stops being let in at once
    Revoke {
        /// The grant, as "snob mcp grants" names it
        #[arg(value_name = "ID", required_unless_present = "all")]
        id: Option<String>,

        /// Every grant
        #[arg(long, conflicts_with = "id")]
        all: bool,
    },
}

/// `snob mcp key` (`snob-cli`'s `commands/mcp_key.rs`).
#[cfg(feature = "http")]
#[derive(Subcommand, Debug)]
pub enum McpKeyCommand {
    /// Make a key, keep it in the system keyring, and print it this once
    New(McpKeyNewArgs),
    /// Say where the key is read from, and its fingerprint
    Show(McpKeyShowArgs),
    /// Remove the key from the system keyring
    Revoke,
}

#[cfg(feature = "http")]
#[derive(Args, Debug)]
pub struct McpKeyNewArgs {
    /// Replace the key there is; every client given it stops working
    #[arg(long)]
    pub force: bool,

    /// Print the key even when standard output is not a terminal
    #[arg(long)]
    pub print: bool,

    /// Make a key for SNOB_MCP_KEY: printed, kept nowhere, and the system
    /// keyring left as it is
    #[arg(long, conflicts_with = "force")]
    pub env: bool,
}

#[cfg(feature = "http")]
#[derive(Args, Debug)]
pub struct McpKeyShowArgs {
    /// Print the key itself, on a terminal
    #[arg(long)]
    pub reveal: bool,

    /// With --reveal, print it even when standard output is not a terminal
    #[arg(long, requires = "reveal")]
    pub print: bool,
}

#[derive(Args, Debug)]
#[command(group(clap::ArgGroup::new("writes").multiple(true).args(["allow_writes", "allow_follows", "allow_likes"])))]
pub struct McpConfigArgs {
    /// The client that will start it
    #[arg(value_enum)]
    pub client: McpClient,

    /// Start it with --allow-writes
    #[arg(long)]
    pub allow_writes: bool,

    /// Start it with --allow-follows
    #[arg(long)]
    pub allow_follows: bool,

    /// Start it with --allow-likes
    #[arg(long)]
    pub allow_likes: bool,

    /// Start it with --confirm-in-chat
    #[arg(long, value_enum, value_name = "WHAT")]
    pub confirm_in_chat: Option<ConfirmInChat>,

    /// Reach a server already serving over HTTP at this address rather
    /// than start one; the client sends the key from SNOB_MCP_TOKEN
    //
    // The server's flags describe a process this does not start, so they
    // are refused rather than printed somewhere they do nothing.
    #[arg(
        long,
        value_name = "URL",
        value_parser = crate::config::RemoteUrl,
        conflicts_with_all = [
            "allow_writes",
            "allow_follows",
            "allow_likes",
            "confirm_in_chat",
            "max_writes_per_day",
            "downloads_dir"
        ]
    )]
    pub remote: Option<url::Url>,

    /// Start it with --downloads-dir
    #[arg(long, value_name = "DIR", value_parser = downloads_dir)]
    pub downloads_dir: Option<String>,

    /// Start it with --any-account
    #[arg(long, conflicts_with = "remote")]
    pub any_account: bool,

    /// Start it with --no-ui
    #[arg(long, conflicts_with = "remote")]
    pub no_ui: bool,

    /// Start it with --max-writes-per-day
    #[arg(
        long,
        requires = "writes",
        value_name = "N",
        value_parser = clap::value_parser!(u32)
            .range(1..=i64::from(snob_engine::agents::mcp_acts::MOST_WRITES_A_DAY))
    )]
    pub max_writes_per_day: Option<u32>,
}

#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpClient {
    /// Claude Code: .mcp.json, or ~/.claude.json for every project
    ClaudeCode,
    /// Claude Desktop: claude_desktop_config.json, or a custom connector
    /// for --remote
    ClaudeDesktop,
    /// Codex: ~/.codex/config.toml
    Codex,
    /// Cursor: ~/.cursor/mcp.json, or .cursor/mcp.json in a project
    Cursor,
    /// VS Code with Copilot: .mcp.json in a workspace, or
    /// ~/.copilot/mcp-config.json
    Vscode,
    /// Antigravity CLI: ~/.gemini/config/mcp_config.json, or
    /// .agents/mcp_config.json in a workspace; not with --remote
    Agy,
}

/// How the server obtained a yes, as the child is told it
/// (`--confirmed-via`).
pub use snob_engine::agents::mcp_acts::Via as ConfirmedVia;

/// A value, or `none`/`default` for none kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrNone<T>(pub Option<T>);

/// On or off.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
}

impl Switch {
    fn on(self) -> bool {
        self == Self::On
    }
}

/// `snob mcp settings --confirm-in-chat`'s value.
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatChoice {
    None,
    Lists,
    All,
    /// Each transport's own: all on standard input and output, lists over
    /// HTTP.
    Default,
}

/// `snob mcp settings`: each flag given changes that setting.
#[derive(Args, Debug)]
pub struct McpSettingsArgs {
    /// Offer follow, unfollow and a reel's like, each after a yes
    #[arg(long, value_enum, value_name = "ON|OFF")]
    pub allow_writes: Option<Switch>,

    /// Offer follow and unfollow, each after a yes, whatever --allow-writes
    /// says of them
    #[arg(long, value_enum, value_name = "ON|OFF")]
    pub allow_follows: Option<Switch>,

    /// Offer a reel's like and taking it back, each after a yes, whatever
    /// --allow-writes says of them
    #[arg(long, value_enum, value_name = "ON|OFF")]
    pub allow_likes: Option<Switch>,

    /// What a yes relayed from the chat may confirm
    #[arg(long, value_enum, value_name = "WHAT")]
    pub confirm_in_chat: Option<ChatChoice>,

    /// The writes agents may make in any 24 hours, or "default"
    #[arg(long, value_name = "N|default", value_parser = writes_or_default)]
    pub max_writes_per_day: Option<OrNone<u32>>,

    /// Let a call say which account signed in here it acts as
    #[arg(long, value_enum, value_name = "ON|OFF")]
    pub any_account: Option<Switch>,

    /// Where an agent's downloads go, a directory that exists, or "none"
    #[arg(long, value_name = "DIR|none", value_parser = dir_or_none)]
    pub downloads_dir: Option<OrNone<String>>,

    /// Show the card a yes is asked with to a client that draws MCP Apps
    #[arg(long, value_enum, value_name = "ON|OFF")]
    pub card: Option<Switch>,

    /// Where "snob mcp --listen" serves when given no address, or "none"
    #[arg(long, value_name = "ADDRESS|none", value_parser = listen_or_none)]
    pub listen: Option<OrNone<String>>,

    /// The https address a tunnel serves it at, or "none"
    #[arg(long, value_name = "URL|none", value_parser = url_or_none)]
    pub public_url: Option<OrNone<String>>,

    /// Let agents reach an account signed in here, by username or pk
    /// (repeat for several); every account is exposed until hidden
    #[arg(long, value_name = "ACCOUNT")]
    pub expose_account: Vec<String>,

    /// Keep agents from reaching an account signed in here, by username or
    /// pk (repeat for several)
    #[arg(long, value_name = "ACCOUNT")]
    pub hide_account: Vec<String>,

    /// What agents may do, one action at a time (repeat for several): an
    /// action (like_post, like_story, like_reel, save, repost, undo_repost,
    /// follow, unfollow, withdraw, incognito_off) and ask, allow or block.
    /// Only agents are held to it; a like is never allowed with no yes
    #[arg(long, value_name = "ACTION=STATE", value_parser = permission)]
    pub permission: Vec<(AgentAction, Permission)>,

    /// Print the settings as JSON
    #[arg(long)]
    pub json: bool,
}

impl McpSettingsArgs {
    /// What the flags change.
    pub fn change(&self) -> Change {
        Change {
            allow_writes: self.allow_writes.map(Switch::on),
            allow_follows: self.allow_follows.map(Switch::on),
            allow_likes: self.allow_likes.map(Switch::on),
            confirm_in_chat: self.confirm_in_chat.map(|what| match what {
                ChatChoice::None => Some(ChatYes::None),
                ChatChoice::Lists => Some(ChatYes::Lists),
                ChatChoice::All => Some(ChatYes::All),
                ChatChoice::Default => None,
            }),
            max_writes_per_day: self.max_writes_per_day.clone().map(|set| set.0),
            any_account: self.any_account.map(Switch::on),
            downloads_dir: self.downloads_dir.clone().map(|set| set.0),
            card: self.card.map(Switch::on),
            listen: self.listen.clone().map(|set| set.0),
            public_url: self.public_url.clone().map(|set| set.0),
            expose: self.expose_account.clone(),
            hide: self.hide_account.clone(),
            permissions: self.permission.clone(),
        }
    }
}

fn permission(value: &str) -> Result<(AgentAction, Permission), String> {
    let (action, state) = value
        .split_once('=')
        .ok_or_else(|| "ACTION=STATE, as follow=allow".to_string())?;
    let action = AgentAction::parse(action).ok_or_else(|| {
        let all: Vec<&str> = AgentAction::ALL.iter().map(|a| a.as_str()).collect();
        format!("{action:?} is no action; one of {}", all.join(", "))
    })?;
    let state = Permission::parse(state)
        .ok_or_else(|| format!("{state:?} is no state; one of ask, allow, block"))?;
    if !action.states().contains(&state) {
        return Err(format!("{} cannot be {}", action.as_str(), state.as_str()));
    }
    Ok((action, state))
}

fn writes_or_default(value: &str) -> Result<OrNone<u32>, String> {
    if value == "default" {
        return Ok(OrNone(None));
    }
    let writes: u32 = value
        .parse()
        .map_err(|_| "a number of writes, or \"default\"".to_string())?;
    snob_engine::agents::mcp_server::writes_a_day(writes).map(|writes| OrNone(Some(writes)))
}

fn dir_or_none(value: &str) -> Result<OrNone<String>, String> {
    if value == "none" {
        return Ok(OrNone(None));
    }
    downloads_dir(value).map(|dir| OrNone(Some(dir)))
}

fn listen_or_none(value: &str) -> Result<OrNone<String>, String> {
    if value == "none" {
        return Ok(OrNone(None));
    }
    snob_engine::agents::mcp_server::listen_at(value).map(|at| OrNone(Some(at.to_string())))
}

fn url_or_none(value: &str) -> Result<OrNone<String>, String> {
    if value == "none" {
        return Ok(OrNone(None));
    }
    snob_engine::agents::mcp_server::public_url(value).map(|url| OrNone(Some(url.to_string())))
}
