//! `snob mcp config <client>`'s arguments, as the engine's request
//! (`api::mcp::ClientConfig`, which renders the snippet in
//! `agents::mcp_server::clients`), and how its answer is printed: the
//! warnings, the snippet on standard output, then where it goes and the
//! advice on standard error.

use std::ffi::{OsStr, OsString};
use std::time::Duration;

use snob_core::doc::mcp::McpClientConfig;
use snob_engine::agents::mcp_server::clients::{self, ServerFlags};
use snob_engine::api::mcp::client_config::Request;
use url::Url;

use crate::args::{McpClient, McpConfigArgs};
use crate::ui;

pub use snob_engine::agents::mcp_server::clients::{TOKEN, remote_url};

/// Why `args` asks for a remote configuration this client cannot hold safely,
/// if it does. Checked by `snob-cli` before dispatch (exit 2).
pub fn remote_unsupported(args: &McpConfigArgs) -> Option<&'static str> {
    args.remote
        .as_ref()
        .and(clients::remote_unsupported(args.client.into()))
}

/// The engine's request for `args`; `globals` are this command line's global
/// flags (`main::mcp_globals`), which go in front of `mcp`, and `max_wait`
/// the limit the server will hand its children.
pub fn request(
    args: &McpConfigArgs,
    globals: Vec<OsString>,
    max_wait: Option<Duration>,
) -> Request {
    Request {
        client: args.client.into(),
        remote: args.remote.as_ref().map(Url::to_string),
        flags: ServerFlags {
            allow_writes: args.allow_writes,
            allow_follows: args.allow_follows,
            allow_likes: args.allow_likes,
            confirm_in_chat: args.confirm_in_chat.map(Into::into),
            max_writes_per_day: args.max_writes_per_day,
            any_account: args.any_account,
            downloads_dir: args.downloads_dir.clone(),
            no_ui: args.no_ui,
        },
        globals: globals
            .into_iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect(),
        max_wait_seconds: max_wait.map(|wait| wait.as_secs()),
    }
}

/// Prints `told` as `snob mcp config` always has.
pub fn print(told: &McpClientConfig) {
    for warning in &told.warnings {
        ui::warn(warning);
    }
    ui::say!("{}", told.snippet);
    ui::info(&told.whereto);
    for advice in &told.advice {
        ui::info(advice);
    }
}

impl From<McpClient> for snob_core::doc::mcp::McpClient {
    fn from(client: McpClient) -> Self {
        match client {
            McpClient::ClaudeCode => Self::ClaudeCode,
            McpClient::ClaudeDesktop => Self::ClaudeDesktop,
            McpClient::Codex => Self::Codex,
            McpClient::Cursor => Self::Cursor,
            McpClient::Vscode => Self::Vscode,
            McpClient::Agy => Self::Agy,
        }
    }
}

/// [`remote_url`] for clap.
#[derive(Clone, Copy, Debug)]
pub struct RemoteUrl;

impl clap::builder::TypedValueParser for RemoteUrl {
    type Value = Url;

    fn parse_ref(
        &self,
        cmd: &clap::Command,
        _arg: Option<&clap::Arg>,
        value: &OsStr,
    ) -> Result<Url, clap::Error> {
        let refused = |kind, why: &str| clap::Error::raw(kind, format!("--remote: {why}\n"));
        let text = value.to_str().ok_or_else(|| {
            refused(
                clap::error::ErrorKind::InvalidUtf8,
                "the address is not UTF-8",
            )
            .with_cmd(cmd)
        })?;
        remote_url(text)
            .map_err(|why| refused(clap::error::ErrorKind::ValueValidation, &why).with_cmd(cmd))
    }
}

#[cfg(test)]
mod tests {
    /// Two homes would drift: the key's and the server's modules are behind
    /// `mcp-http`, and what this refuses and points at is not.
    #[cfg(feature = "http")]
    #[test]
    fn the_key_prefix_and_the_path_are_the_servers() {
        assert_eq!(super::super::KEY_PREFIX, super::super::key::PREFIX);
        assert_eq!(super::super::HTTP_PATH, super::super::http::PATH);
    }
}
