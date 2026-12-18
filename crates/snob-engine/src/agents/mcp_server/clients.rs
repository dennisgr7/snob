//! What to add to a client's configuration so it starts `snob mcp`, or
//! reaches one already serving over HTTP (`snob mcp config <client>`, and
//! the app's MCP settings): printed or copied, never written.
//!
//! **The path printed outlives an upgrade** wherever the installer keeps one
//! that does (`exe::to_print`): a package manager runs the binary from a
//! directory named after its version, and a configuration pointing there stops
//! working the day that directory is cleaned up.
//!
//! **A remote server is pointed at, never started** (`--remote <URL>`): the
//! snippet names the address a tunnel serves `snob mcp --listen` at, and how
//! the client sends the key, with no command, and so none of the server's
//! flags. **The key is never in it**, and never read to print it: the client
//! takes it from [`TOKEN`] in its own environment, and a client with no
//! variables is told to paste it where it keeps its connectors.

use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use snob_core::doc::mcp::{ChatYes, McpClient, McpClientConfig};
use url::{Host, Url};

use super::{HTTP_PATH, key};

/// The flags a server started from the snippet is given, after `mcp`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ServerFlags {
    pub allow_writes: bool,
    /// `--allow-follows`: follow and unfollow alone.
    pub allow_follows: bool,
    /// `--allow-likes`: a reel's like and its undo alone.
    pub allow_likes: bool,
    pub confirm_in_chat: Option<ChatYes>,
    pub max_writes_per_day: Option<u32>,
    pub any_account: bool,
    pub downloads_dir: Option<String>,
    /// `--no-ui`: no card for a client that draws MCP Apps.
    pub no_ui: bool,
}

impl ServerFlags {
    /// As they follow `mcp` on its command line.
    pub fn args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if self.allow_writes {
            args.push("--allow-writes".into());
        }
        if self.allow_follows && !self.allow_writes {
            args.push("--allow-follows".into());
        }
        if self.allow_likes && !self.allow_writes {
            args.push("--allow-likes".into());
        }
        if let Some(what) = self.confirm_in_chat {
            args.push("--confirm-in-chat".into());
            args.push(what.as_str().into());
        }
        if let Some(writes) = self.max_writes_per_day {
            args.push("--max-writes-per-day".into());
            args.push(writes.to_string());
        }
        if self.any_account {
            args.push("--any-account".into());
        }
        if let Some(directory) = &self.downloads_dir {
            args.push("--downloads-dir".into());
            args.push(directory.clone());
        }
        if self.no_ui {
            args.push("--no-ui".into());
        }
        args
    }
}

/// Why a remote configuration for `client` cannot be held safely, if it
/// cannot.
pub fn remote_unsupported(client: McpClient) -> Option<&'static str> {
    (client == McpClient::Agy).then_some(AGY_IS_LOCAL)
}

/// The configuration of `client` for a server started as `exe`, after
/// `globals` (the command line's global flags) and `flags`, its calls taking
/// at most `within`.
pub fn local(
    client: McpClient,
    exe: &str,
    globals: &[String],
    flags: &ServerFlags,
    within: Duration,
) -> McpClientConfig {
    let mut server_args: Vec<String> = globals.to_vec();
    server_args.push("mcp".into());
    server_args.extend(flags.args());
    let (snippet, whereto) = render(client, exe, &server_args, within);
    let mut advice = Vec::new();
    if flags.allow_writes || flags.allow_follows || flags.allow_likes {
        // The real gate on a write: the yes snob is handed may have been
        // typed by the agent itself, and the client's own prompt before a
        // tool runs is the one an agent cannot answer.
        advice.push(
            "Keep snob_follow, snob_unfollow, snob_like and snob_unlike on \"ask\" in the \
             client's tool permissions: snob cannot tell whether the yes it is handed came from you or from the agent."
                .to_string(),
        );
    }
    McpClientConfig {
        client,
        remote: None,
        snippet,
        whereto: whereto.to_string(),
        warnings: Vec::new(),
        advice,
        command: (client == McpClient::ClaudeCode)
            .then(|| claude_add(exe, &server_args))
            .flatten(),
    }
}

/// Claude Code's own command that adds a server it starts, for every
/// project (`claude mcp add --transport stdio --scope user <name> --
/// <command> <args>`, code.claude.com/docs/en/mcp, read 2026-12-04). The
/// program is quoted, and so is an argument with a space; **none when a word
/// holds what a shell would read**, a backslash before the closing quote
/// included, since PowerShell, cmd and a Unix shell each read it their own
/// way.
fn claude_add(exe: &str, args: &[String]) -> Option<String> {
    let word = |text: &str, always: bool| {
        let read_by_a_shell = text.is_empty()
            || text.contains(r"\\")
            || text.ends_with('\\')
            || text
                .chars()
                .any(|c| c.is_control() || matches!(c, '"' | '$' | '`' | '%' | '!'));
        if read_by_a_shell {
            None
        } else if always
            || text
                .chars()
                .any(|c| !(c.is_ascii_alphanumeric() || "-_.:/=".contains(c)))
        {
            Some(format!("\"{text}\""))
        } else {
            Some(text.to_string())
        }
    };
    let mut line = vec![
        "claude mcp add --transport stdio --scope user snob --".to_string(),
        word(exe, true)?,
    ];
    for arg in args {
        line.push(word(arg, false)?);
    }
    Some(line.join(" "))
}

/// The configuration of `client` to reach the server at `url`, already
/// checked by [`remote_url`]; `globals` are the command line's global flags,
/// warned about when they describe a server this does not start.
pub fn remote(
    client: McpClient,
    url: &Url,
    globals: &[String],
    within: Duration,
) -> McpClientConfig {
    let mut warnings = Vec::new();
    let ignored: Vec<&str> = SERVERS_GLOBALS
        .iter()
        .copied()
        .filter(|flag| globals.iter().any(|given| given == *flag))
        .collect();
    if !ignored.is_empty() {
        warnings.push(format!(
            "{} {} the server, not this configuration: give {} to the \"snob mcp --listen\" \
             the address leads to",
            ignored.join(", "),
            if ignored.len() == 1 {
                "describes"
            } else {
                "describe"
            },
            if ignored.len() == 1 { "it" } else { "them" },
        ));
    }
    if let Some(warning) = unreachable_by(client, url) {
        warnings.push(warning.to_string());
    }
    if !url.path().ends_with(HTTP_PATH) {
        warnings.push(format!(
            "the server answers at {HTTP_PATH} only; this address is right only if the tunnel maps \
             it there"
        ));
    }
    let (snippet, whereto) = render_remote(client, url.as_str(), within);
    let token = if client == McpClient::ClaudeDesktop {
        "In the form, under Request headers, the header is Authorization and its value is \
         \"Bearer \" followed by the key, which \"snob mcp key show --reveal\" prints on the \
         machine the server runs on."
    } else {
        // `TOKEN` and `key::ENV`, spelled out so that the sentence is one
        // constant.
        "Set SNOB_MCP_TOKEN to the key (\"snob mcp key show --reveal\" prints it on the \
         machine the server runs on) in the environment the client starts in, and only there: \
         it is the client's name for the key, and SNOB_MCP_KEY, the server's, would replace \
         the key of any snob started where it is set."
    };
    McpClientConfig {
        client,
        remote: Some(url.to_string()),
        snippet,
        whereto: whereto.to_string(),
        command: None,
        warnings,
        // The writes are the server's to offer (`--allow-writes` on its own
        // command line), so the advice is given whether or not it does.
        advice: vec![
            token.to_string(),
            "If the server offers writes, keep snob_follow, snob_unfollow, \
             snob_like and snob_unlike on \"ask\" in the client's tool permissions: snob cannot tell whether the yes it is \
             handed came from you or from the agent."
                .to_string(),
        ],
    }
}

/// The variable a client reads the key from, for a remote server.
pub const TOKEN: &str = "SNOB_MCP_TOKEN";

/// Codex's approval for this server's tools: it asks before each one not
/// marked read-only (learn.chatgpt.com/docs/extend/mcp, read 2026-11-29),
/// which are the ones that change something, here or on Instagram.
const CODEX_APPROVAL: &str = "# Codex asks before each tool that changes something.\n\
                              default_tools_approval_mode = \"writes\"";

/// Why `agy` takes no `--remote`: Antigravity documents no variable in a
/// header (antigravity.google/docs/mcp, read 2026-11-29), and snob never
/// has a key written into a file.
const AGY_IS_LOCAL: &str = "Antigravity would read a remote server's key only from its own \
                            file, and snob never has the key written into one: use \"snob mcp \
                            config agy\" for a server it starts on this machine.";

/// The global flags that describe the server a client starts, and so mean
/// nothing to one that reaches a server already running.
const SERVERS_GLOBALS: &[&str] = &["--account", "--no-keyring", "--strict-roots"];

/// `--remote`'s value: where the client reaches the server. **`https`**, the
/// tunnel's address, or `http` on this machine's loopback only (the near end of
/// `ssh -L`), since anywhere else the key would cross a network in plain text.
pub fn remote_url(text: &str) -> Result<Url, String> {
    // Before anything that would repeat the address: a key in it is said
    // to be one, and not printed back.
    if text.contains(key::PREFIX) {
        return Err(format!(
            "the address holds a key; the key goes in {TOKEN} in the client's environment, \
             never in an address, which clients keep and show in plain text"
        ));
    }
    // Nor is an address that does not parse, or that carries a password
    // or a token, said back: it is checked for those first, and the
    // sentences after them may repeat it.
    let mut url = Url::parse(text).map_err(|e| format!("the address does not read as one: {e}"))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(format!(
            "the address carries a user or password; the server takes nothing but the key, \
             sent from {TOKEN} as a header"
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(
            "the address has a query or a fragment; the server is reached at a plain address, \
             with the key sent as a header"
                .to_string(),
        );
    }
    if url.host().is_none() {
        return Err(format!("\"{text}\" names no host"));
    }
    match url.scheme() {
        "https" => {}
        "http" if on_loopback(&url) => {}
        "http" => {
            return Err(format!(
                "\"{text}\" is http on another machine: the key travels in every request, so \
                 the address is the tunnel's https one, or http on this machine's loopback for \
                 a tunnel such as ssh -L"
            ));
        }
        _ => return Err(format!("\"{text}\" is neither https nor http")),
    }
    if url.path() == "/" {
        url.set_path(HTTP_PATH);
    }
    Ok(url)
}

/// Whether `url` is this machine's own: `localhost`, or a loopback address.
fn on_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// The warning for an address `client` cannot reach, when it is one: a
/// custom connector of Claude Desktop's is reached from Anthropic's side,
/// never from the person's machine, so an address on this machine's
/// loopback (where `ssh -L` puts a tunnel's near end) leads it nowhere.
fn unreachable_by(client: McpClient, url: &Url) -> Option<&'static str> {
    (client == McpClient::ClaudeDesktop && on_loopback(url)).then_some(
        "a custom connector is reached from Anthropic's side, never from this machine, so \
         this address leads it nowhere: give it the https address a tunnel serves the \
         server at (\"snob mcp --listen --public-url\")",
    )
}

/// The snippet for `client`, and a sentence saying where it goes.
fn render(
    client: McpClient,
    exe: &str,
    args: &[String],
    within: Duration,
) -> (String, &'static str) {
    let stdio = || json!({ "command": exe, "args": args });
    let servers = |key: &str, server: Value| {
        serde_json::to_string_pretty(&json!({ key: { "snob": server } })).expect("plain JSON")
    };
    match client {
        McpClient::ClaudeCode => (
            servers("mcpServers", stdio()),
            "Add it to .mcp.json in a project, or under \"mcpServers\" in ~/.claude.json for \
             every project: \"claude mcp add-json --scope user snob '<the inner object>'\" \
             does the second, and \"--scope project\" the first.",
        ),
        McpClient::ClaudeDesktop => (
            servers("mcpServers", stdio()),
            "Merge it into claude_desktop_config.json (Settings, Developer, Edit Config) and \
             restart Claude Desktop.",
        ),
        // Cursor's table of fields has `type` for a server it starts, though
        // its own example leaves it out.
        McpClient::Cursor => {
            let mut server = stdio();
            server["type"] = json!("stdio");
            (
                servers("mcpServers", server),
                "Merge it into ~/.cursor/mcp.json, or .cursor/mcp.json in a project.",
            )
        }
        // Copilot's own files (code.visualstudio.com/docs/agents/reference/
        // mcp-configuration, read 2026-11-29), not `.vscode/mcp.json`, whose
        // Local harness is removed in February 2027.
        McpClient::Vscode => {
            let mut server = stdio();
            server["type"] = json!("stdio");
            server["tools"] = json!(["*"]);
            (
                servers("mcpServers", server),
                "Merge it into .mcp.json at the root of a workspace, or \
                 ~/.copilot/mcp-config.json for every workspace.",
            )
        }
        McpClient::Agy => (
            servers("mcpServers", stdio()),
            "Merge it into ~/.gemini/config/mcp_config.json, or .agents/mcp_config.json in a \
             workspace, then reload it from /mcp.",
        ),
        // Codex gives up on a tool call after 60 seconds unless told otherwise
        // (`tool_timeout_sec`), which is less than the person may take to
        // answer a question alone.
        McpClient::Codex => (
            format!(
                "[mcp_servers.snob]\ncommand = {}\nargs = [{}]\n{CODEX_APPROVAL}\n\
                 # A call may wait for your answer, or for the request budget and\n\
                 # a rest; a list that takes longer goes on as a job.\n\
                 tool_timeout_sec = {}",
                toml_string(exe),
                args.iter()
                    .map(|arg| toml_string(arg))
                    .collect::<Vec<_>>()
                    .join(", "),
                within.as_secs()
            ),
            "Add it to ~/.codex/config.toml.",
        ),
    }
}

/// The snippet for `client` to reach the server at `url`, and a sentence saying
/// where it goes. No command, and **no key**: each client is told to read it
/// from [`TOKEN`] in the way it reads a variable, and Claude Desktop, which
/// reads no file for a remote server, is given the address alone.
fn render_remote(client: McpClient, url: &str, within: Duration) -> (String, &'static str) {
    let header = |variable: String| json!({ "Authorization": format!("Bearer {variable}") });
    let servers = |key: &str, server: Value| {
        serde_json::to_string_pretty(&json!({ key: { "snob": server } })).expect("plain JSON")
    };
    match client {
        McpClient::ClaudeCode => (
            servers(
                "mcpServers",
                json!({ "type": "http", "url": url, "headers": header(format!("${{{TOKEN}}}")) }),
            ),
            "Add it to .mcp.json in a project, or under \"mcpServers\" in ~/.claude.json for \
             every project: \"claude mcp add-json --scope user snob '<the inner object>'\" \
             does the second, and \"--scope project\" the first. Claude Code fills in \
             ${SNOB_MCP_TOKEN} from its environment when it connects.",
        ),
        // Claude Desktop and claude.ai reach a remote server as a custom
        // connector, added in their settings, not in a file, and reached
        // from Anthropic's side (claude.com/docs/connectors/custom/
        // add-unlisted, read 2026-10-30: the menu, the https address, and
        // request headers in beta for some organizations, with
        // Authentication set to "No sign-in").
        McpClient::ClaudeDesktop => (
            url.to_string(),
            "Claude Desktop reads no file for a remote server: add this address as a custom \
             connector under Customize > Connectors, as on claude.ai (on a Team or Enterprise \
             plan, an Owner adds it under Organization settings > Connectors). A connector is \
             reached from Anthropic's side, so the address is the https one a tunnel serves. \
             The server takes nothing but the key, as an Authorization header: choose \
             Authentication \"No sign-in\" and give the key under Request headers, which are \
             in beta and offered to some organizations only; snob offers no sign-in of its \
             own (OAuth). A remote connector cannot be edited in place: to change its address \
             or key, remove it and add it again.",
        ),
        McpClient::Cursor => (
            servers(
                "mcpServers",
                json!({ "url": url, "headers": header(format!("${{env:{TOKEN}}}")) }),
            ),
            "Merge it into ~/.cursor/mcp.json, or .cursor/mcp.json in a project. Cursor fills \
             in ${env:SNOB_MCP_TOKEN} from its environment; if the server answers 401, check \
             how its documentation spells a variable in a header.",
        ),
        McpClient::Vscode => (
            servers(
                "mcpServers",
                json!({
                    "type": "http",
                    "url": url,
                    "headers": header(format!("${{{TOKEN}}}")),
                    "tools": ["*"],
                }),
            ),
            "Merge it into .mcp.json at the root of a workspace, or ~/.copilot/mcp-config.json \
             for every workspace. Copilot fills in ${SNOB_MCP_TOKEN} from its environment.",
        ),
        // Refused in `run`, before anything is printed.
        McpClient::Agy => (String::new(), AGY_IS_LOCAL),
        // As for a server Codex starts (`render`): the longest call is the
        // one this command line's `--max-wait` describes, which is the
        // server's own only when the same one was given to both.
        McpClient::Codex => (
            format!(
                "[mcp_servers.snob]\nurl = {}\nbearer_token_env_var = {}\n{CODEX_APPROVAL}\n\
                 # A call may wait for your answer, or for the request budget and\n\
                 # a rest; a list that takes longer goes on as a job.\n\
                 tool_timeout_sec = {}",
                toml_string(url),
                toml_string(TOKEN),
                within.as_secs()
            ),
            "Add it to ~/.codex/config.toml. Codex sends the key from SNOB_MCP_TOKEN as \
             Authorization: Bearer. tool_timeout_sec is counted from the --max-wait given \
             here, so give the one the server was started with.",
        ),
    }
}

/// A TOML basic string: quoted, with the backslashes of a Windows path and any
/// quote escaped.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\snob\snob.exe";

    fn args() -> Vec<String> {
        vec!["mcp".into()]
    }

    fn within() -> Duration {
        super::super::longest_call(super::super::MAX_WAIT)
    }

    #[test]
    fn the_json_clients_get_the_path_escaped_as_json() {
        let (snippet, _) = render(McpClient::ClaudeCode, EXE, &args(), within());
        let parsed: Value = serde_json::from_str(&snippet).unwrap();
        assert_eq!(parsed["mcpServers"]["snob"]["command"], EXE);
        assert_eq!(parsed["mcpServers"]["snob"]["args"][0], "mcp");
    }

    /// Claude Code gets the one command that adds it for every project, the
    /// program quoted; the other clients have none, and nor has a program a
    /// shell would read.
    #[test]
    fn claude_code_is_given_the_command_that_adds_it() {
        let told = local(
            McpClient::ClaudeCode,
            EXE,
            &[],
            &ServerFlags::default(),
            within(),
        );
        assert_eq!(
            told.command.as_deref(),
            Some(
                r#"claude mcp add --transport stdio --scope user snob -- "C:\Program Files\snob\snob.exe" mcp"#
            )
        );
        let flagged = local(
            McpClient::ClaudeCode,
            "/usr/bin/snob",
            &[],
            &ServerFlags {
                downloads_dir: Some("/home/me/My Downloads".into()),
                ..ServerFlags::default()
            },
            within(),
        );
        assert_eq!(
            flagged.command.as_deref(),
            Some(
                r#"claude mcp add --transport stdio --scope user snob -- "/usr/bin/snob" mcp --downloads-dir "/home/me/My Downloads""#
            )
        );
        for client in every_client().filter(|client| *client != McpClient::ClaudeCode) {
            let told = local(client, EXE, &[], &ServerFlags::default(), within());
            assert_eq!(told.command, None, "{client:?}");
        }
        for read in [
            r"C:\100%\snob.exe",
            "/opt/$HOME/snob",
            r"\\server\share\snob.exe",
        ] {
            let told = local(
                McpClient::ClaudeCode,
                read,
                &[],
                &ServerFlags::default(),
                within(),
            );
            assert_eq!(told.command, None, "{read}");
        }
        let ends_in_a_backslash = local(
            McpClient::ClaudeCode,
            EXE,
            &[],
            &ServerFlags {
                downloads_dir: Some(r"D:\".into()),
                ..ServerFlags::default()
            },
            within(),
        );
        assert_eq!(ends_in_a_backslash.command, None);
    }

    #[test]
    fn claude_code_is_told_the_scope_to_add_it_with() {
        let (_, whereto) = render(McpClient::ClaudeCode, EXE, &args(), within());
        assert!(
            whereto.contains("claude mcp add-json --scope user snob"),
            "{whereto}"
        );
    }

    /// Copilot's own format, in its own files: `mcpServers`, a `type` and
    /// every tool, never `.vscode/mcp.json` and its `servers`.
    #[test]
    fn vs_code_is_given_copilots_own_format() {
        let (snippet, whereto) = render(McpClient::Vscode, EXE, &args(), within());
        let parsed: Value = serde_json::from_str(&snippet).unwrap();
        assert!(parsed.get("servers").is_none(), "{snippet}");
        let server = &parsed["mcpServers"]["snob"];
        assert_eq!(server["type"], "stdio");
        assert_eq!(server["command"], EXE);
        assert_eq!(server["tools"], json!(["*"]));
        assert!(whereto.contains(".mcp.json"), "{whereto}");
        assert!(whereto.contains("~/.copilot/mcp-config.json"), "{whereto}");
        assert!(!whereto.contains(".vscode"), "{whereto}");
    }

    #[test]
    fn cursor_is_told_the_server_is_one_it_starts() {
        let (snippet, _) = render(McpClient::Cursor, EXE, &args(), within());
        let parsed: Value = serde_json::from_str(&snippet).unwrap();
        assert_eq!(parsed["mcpServers"]["snob"]["type"], "stdio");
        assert_eq!(parsed["mcpServers"]["snob"]["command"], EXE);
    }

    #[test]
    fn antigravity_is_given_a_server_it_starts() {
        let (snippet, whereto) = render(McpClient::Agy, EXE, &args(), within());
        let parsed: Value = serde_json::from_str(&snippet).unwrap();
        assert_eq!(
            parsed,
            json!({ "mcpServers": { "snob": { "command": EXE, "args": ["mcp"] } } })
        );
        assert!(
            whereto.contains("~/.gemini/config/mcp_config.json"),
            "{whereto}"
        );
    }

    #[test]
    fn codex_gets_toml_with_the_backslashes_escaped() {
        let (snippet, _) = render(McpClient::Codex, EXE, &args(), within());
        assert!(snippet.contains(r#"command = "C:\\Program Files\\snob\\snob.exe""#));
        assert!(snippet.contains("\nargs = [\"mcp\"]\n"), "{snippet}");
    }

    /// Codex asks before every tool not marked read-only, here and remote.
    #[test]
    fn codex_asks_before_the_tools_that_change_something() {
        for (snippet, _) in [
            render(McpClient::Codex, EXE, &args(), within()),
            render_remote(McpClient::Codex, REMOTE, within()),
        ] {
            assert!(
                snippet.contains("\ndefault_tools_approval_mode = \"writes\"\n"),
                "{snippet}"
            );
        }
    }

    /// Five minutes for the budget by default, a rest of up to fifteen
    /// (longer than the ten for the person's answer) and the comment steps
    /// of a post read as far as it goes, the child's grace and a margin:
    /// some twenty-three minutes and a half.
    #[test]
    fn codex_is_given_a_tool_timeout_past_the_longest_call() {
        let (snippet, _) = render(McpClient::Codex, EXE, &args(), within());
        assert!(snippet.ends_with("\ntool_timeout_sec = 1405"), "{snippet}");
        let longer = super::super::longest_call(Duration::from_secs(3600));
        let (snippet, _) = render(McpClient::Codex, EXE, &args(), longer);
        assert!(snippet.ends_with("\ntool_timeout_sec = 4705"), "{snippet}");
        // Every other line is a table, a key or a comment.
        assert!(
            snippet
                .lines()
                .all(|line| line.starts_with('[') || line.starts_with('#') || line.contains(" = "))
        );
    }

    const REMOTE: &str = "https://snob.example.com/mcp";

    fn every_client() -> impl Iterator<Item = McpClient> {
        McpClient::ALL.into_iter()
    }

    #[test]
    fn a_remote_codex_config_reads_the_token_from_the_environment() {
        let (snippet, whereto) = render_remote(McpClient::Codex, REMOTE, within());
        assert!(snippet.starts_with("[mcp_servers.snob]\n"), "{snippet}");
        assert!(
            snippet.contains("\nurl = \"https://snob.example.com/mcp\"\n"),
            "{snippet}"
        );
        assert!(
            snippet.contains("\nbearer_token_env_var = \"SNOB_MCP_TOKEN\"\n"),
            "{snippet}"
        );
        assert!(snippet.ends_with("\ntool_timeout_sec = 1405"), "{snippet}");
        assert!(!snippet.contains("command"), "{snippet}");
        assert!(!snippet.contains("args"), "{snippet}");
        assert!(
            snippet
                .lines()
                .all(|line| line.starts_with('[') || line.starts_with('#') || line.contains(" = "))
        );
        assert!(whereto.contains("SNOB_MCP_TOKEN"), "{whereto}");
    }

    #[test]
    fn a_remote_claude_code_config_sends_the_token_as_a_header() {
        let (snippet, whereto) = render_remote(McpClient::ClaudeCode, REMOTE, within());
        let parsed: Value = serde_json::from_str(&snippet).unwrap();
        let server = &parsed["mcpServers"]["snob"];
        assert_eq!(server["type"], "http");
        assert_eq!(server["url"], REMOTE);
        assert_eq!(
            server["headers"]["Authorization"],
            "Bearer ${SNOB_MCP_TOKEN}"
        );
        assert_eq!(
            server.as_object().map(|server| server.len()),
            Some(3),
            "nothing to start: {snippet}"
        );
        assert!(whereto.contains("--scope user"), "{whereto}");
    }

    #[test]
    fn cursor_and_vs_code_read_the_token_as_they_spell_a_variable() {
        let (snippet, _) = render_remote(McpClient::Cursor, REMOTE, within());
        let parsed: Value = serde_json::from_str(&snippet).unwrap();
        let server = &parsed["mcpServers"]["snob"];
        assert_eq!(server["url"], REMOTE);
        assert_eq!(
            server["headers"]["Authorization"],
            "Bearer ${env:SNOB_MCP_TOKEN}"
        );
        assert!(server.get("command").is_none(), "{snippet}");

        // Copilot's own format spells a variable without `env:`.
        let (snippet, _) = render_remote(McpClient::Vscode, REMOTE, within());
        let parsed: Value = serde_json::from_str(&snippet).unwrap();
        assert!(parsed.get("servers").is_none(), "{snippet}");
        let server = &parsed["mcpServers"]["snob"];
        assert_eq!(server["type"], "http");
        assert_eq!(server["url"], REMOTE);
        assert_eq!(
            server["headers"]["Authorization"],
            "Bearer ${SNOB_MCP_TOKEN}"
        );
        assert_eq!(server["tools"], json!(["*"]));
        assert!(server.get("command").is_none(), "{snippet}");
    }

    #[test]
    fn claude_desktop_is_given_the_address_for_a_connector() {
        let (snippet, whereto) = render_remote(McpClient::ClaudeDesktop, REMOTE, within());
        assert_eq!(snippet, REMOTE);
        assert!(whereto.contains("custom connector"), "{whereto}");
        assert!(whereto.contains("Customize > Connectors"), "{whereto}");
        assert!(whereto.contains("\"No sign-in\""), "{whereto}");
        assert!(whereto.contains("in beta"), "{whereto}");
    }

    /// A connector is reached from Anthropic's side: an address on this
    /// machine is one it cannot reach, and is warned about; the other
    /// clients run where the tunnel's near end is.
    #[test]
    fn a_loopback_address_for_claude_desktop_is_warned_about() {
        for address in [
            "http://127.0.0.1:8750/mcp",
            "http://localhost:8750/mcp",
            "http://[::1]:8750/mcp",
            "https://localhost/mcp",
        ] {
            let url = remote_url(address).expect(address);
            assert!(
                unreachable_by(McpClient::ClaudeDesktop, &url).is_some(),
                "{address}"
            );
            assert!(unreachable_by(McpClient::ClaudeCode, &url).is_none());
        }
        let public = remote_url(REMOTE).unwrap();
        assert!(unreachable_by(McpClient::ClaudeDesktop, &public).is_none());
    }

    /// Nothing printed for a remote server holds a key: it is never read,
    /// and an address that holds one is refused without being repeated.
    #[test]
    fn a_remote_config_never_contains_a_key() {
        for client in every_client() {
            let (snippet, whereto) = render_remote(client, REMOTE, within());
            for said in [&snippet[..], whereto] {
                assert!(!said.contains(key::PREFIX), "{client:?}: {said}");
            }
        }
        let key = "snob_mcp_N2u3l9q0aYyK0w7mQxk1vR4cT8bZp5sJdE6fGhIoUjA";
        for address in [
            format!("https://snob.example.com/{key}/mcp"),
            format!("https://snob.example.com/mcp?key={key}"),
            format!("https://{key}:x@snob.example.com/mcp"),
        ] {
            let refused = remote_url(&address).expect_err(&address);
            assert!(!refused.contains(key), "the key was repeated: {refused}");
        }
    }

    /// The server's variable wins over the keyring wherever it is set, so
    /// no snippet has it set where a client runs.
    #[test]
    fn a_remote_config_never_names_the_servers_variable() {
        for client in every_client() {
            let (snippet, _) = render_remote(client, REMOTE, within());
            assert!(!snippet.contains("SNOB_MCP_KEY"), "{client:?}: {snippet}");
        }
    }

    #[test]
    fn a_remote_server_is_reached_over_https_or_on_loopback() {
        for taken in [
            "https://snob.example.com/mcp",
            "https://snob.example.com:8443/tunnel/mcp",
            "http://127.0.0.1:8750/mcp",
            "http://localhost:8750/mcp",
            "http://[::1]:8750/mcp",
        ] {
            assert_eq!(remote_url(taken).map(String::from), Ok(taken.to_string()));
        }
        // An address with no path is given the server's.
        assert_eq!(
            remote_url("https://snob.example.com").map(String::from),
            Ok("https://snob.example.com/mcp".to_string())
        );
        assert_eq!(
            remote_url("http://127.0.0.1:8750/").map(String::from),
            Ok("http://127.0.0.1:8750/mcp".to_string())
        );
        for refused in [
            "http://snob.example.com/mcp",
            "http://192.168.1.20:8750/mcp",
            "ftp://snob.example.com/mcp",
            "https://user:secret@snob.example.com/mcp",
            "https://snob.example.com/mcp?token=1",
            "https://snob.example.com/mcp#here",
            "snob.example.com/mcp",
        ] {
            assert!(remote_url(refused).is_err(), "{refused}");
        }
        // What may be a secret is not said back, whatever else is wrong.
        for (address, secret) in [
            ("https://user:secret@snob.example.com/mcp", "secret"),
            ("ftp://user:secret@snob.example.com/mcp", "secret"),
            ("http://user:secret@192.168.1.20/mcp", "secret"),
            ("https://snob.example.com/mcp?token=hush", "hush"),
            ("http://192.168.1.20/mcp?token=hush", "hush"),
            ("secret", "secret"),
        ] {
            let refused = remote_url(address).expect_err(address);
            assert!(!refused.contains(secret), "{refused}");
        }
    }

    #[test]
    fn claude_desktop_remote_instructions_say_to_remove_and_add_again() {
        let (_, whereto) = render_remote(McpClient::ClaudeDesktop, REMOTE, within());
        assert!(
            whereto.contains("cannot be edited in place")
                && whereto.contains("remove it and add it again"),
            "{whereto}"
        );
    }

    #[test]
    fn agy_takes_no_remote_server() {
        assert_eq!(remote_unsupported(McpClient::Agy), Some(AGY_IS_LOCAL));
        for client in every_client().filter(|client| *client != McpClient::Agy) {
            assert_eq!(remote_unsupported(client), None);
        }
    }

    /// The flags follow `mcp` in the order the command line has always
    /// printed them, `--no-ui` last.
    #[test]
    fn a_servers_flags_follow_mcp_in_their_order() {
        let flags = ServerFlags {
            allow_writes: true,
            allow_follows: false,
            allow_likes: false,
            confirm_in_chat: Some(ChatYes::Lists),
            max_writes_per_day: Some(5),
            any_account: true,
            downloads_dir: Some("/d".into()),
            no_ui: true,
        };
        assert_eq!(
            flags.args(),
            [
                "--allow-writes",
                "--confirm-in-chat",
                "lists",
                "--max-writes-per-day",
                "5",
                "--any-account",
                "--downloads-dir",
                "/d",
                "--no-ui"
            ]
        );
        assert!(ServerFlags::default().args().is_empty());
    }
}
