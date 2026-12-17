//! `snob mcp config` and `snob mcp settings`: the engine's use cases
//! (`api::mcp::ClientConfig`, `api::mcp::Settings`); this file prints what
//! came back. The key is `mcp_key.rs`; `snob mcp` itself is `snob_mcp`'s.

use std::ffi::OsString;
use std::time::Duration;

use anyhow::Result;
use snob_core::doc::mcp::{ChatYes, KeyHeld, McpSettings};
use snob_core::outcome::Outcome;
use snob_engine::api;

use crate::cli::{McpArgs, McpCommand};

/// Answers `snob mcp config` and `snob mcp settings`; `globals` are this
/// command line's global flags, which a client's server is started with.
pub async fn run(
    args: &McpArgs,
    globals: Vec<OsString>,
    max_wait: Option<Duration>,
) -> Result<Outcome> {
    match &args.command {
        Some(McpCommand::Config(config)) => {
            let told = crate::case::run::<api::mcp::ClientConfig>(
                snob_mcp::config::request(config, globals, max_wait),
                None,
            )
            .await?;
            snob_mcp::config::print(&told);
        }
        Some(McpCommand::Settings(settings)) => {
            let change = settings.change();
            let request = if change.is_empty() {
                api::mcp::settings::Request::Show
            } else {
                api::mcp::settings::Request::Change(change)
            };
            let changed = matches!(request, api::mcp::settings::Request::Change(_));
            let told = crate::case::run::<api::mcp::Settings>(request, None).await?;
            if settings.json {
                crate::case::print_json(&told)?;
            } else {
                crate::ui::say!("{}", describe(&told));
            }
            if changed {
                crate::ui::info(
                    "A server reads these when it starts: restart the client of one already \
                     running for it to take them.",
                );
            }
        }
        #[cfg(feature = "mcp-http")]
        Some(McpCommand::Key(key)) => return super::mcp_key::run(key).await,
        #[cfg(feature = "mcp-http")]
        Some(McpCommand::Grants(grants)) => return super::mcp_grants::run(grants).await,
        // Answered before the engine opens.
        _ => {}
    }
    Ok(Outcome::Ok)
}

/// The accounts agents can reach, by name, and those they cannot.
fn reachable(told: &McpSettings) -> String {
    let names = |exposed: bool| {
        told.accounts
            .iter()
            .filter(|account| account.exposed == exposed)
            .map(|account| format!("@{}", account.username))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if told.accounts.is_empty() {
        return "none signed in".into();
    }
    match (names(true), names(false)) {
        (reached, hidden) if hidden.is_empty() => format!("{reached} (all)"),
        (reached, hidden) if reached.is_empty() => format!("none (hidden: {hidden})"),
        (reached, hidden) => format!("{reached} (hidden: {hidden})"),
    }
}

/// The settings, a line each.
fn describe(told: &McpSettings) -> String {
    let on = |yes: bool| if yes { "on" } else { "off" };
    let chat = match told.confirm_in_chat {
        None => "each transport's own (all on standard input and output, lists over HTTP)",
        Some(ChatYes::None) => "none",
        Some(ChatYes::Lists) => "lists",
        Some(ChatYes::All) => "all",
    };
    let writes = match told.max_writes_per_day {
        Some(writes) => format!("{writes} (at most {})", told.writes_a_day_most),
        None => format!(
            "{} (the default; at most {})",
            told.writes_a_day, told.writes_a_day_most
        ),
    };
    let key = match (told.key.held, &told.key.fingerprint) {
        (KeyHeld::Keyring, Some(print)) => format!("in the system keyring, fingerprint {print}"),
        (KeyHeld::Environment, Some(print)) => format!("in SNOB_MCP_KEY, fingerprint {print}"),
        (KeyHeld::Unreadable, _) => "unreadable here (\"snob mcp key show\" says why)".into(),
        _ => "none (\"snob mcp key new\" makes one)".into(),
    };
    let or_none = |value: &Option<String>| value.clone().unwrap_or_else(|| "none".into());
    [
        ("Follow and unfollow:", on(told.allow_follows).to_string()),
        ("Like a reel:", on(told.allow_likes).to_string()),
        ("What agents may do:", permissions(told)),
        ("A yes in the chat confirms:", chat.to_string()),
        ("Writes a day:", writes),
        ("Any account:", on(told.any_account).to_string()),
        ("Accounts agents can reach:", reachable(told)),
        ("Downloads into:", or_none(&told.downloads_dir)),
        ("Card for clients with MCP Apps:", on(told.card).to_string()),
        ("Listens at (--listen):", or_none(&told.listen)),
        ("Public address:", or_none(&told.public_url)),
        ("Clients reach it at:", or_none(&told.address)),
        (
            "Something answers there now:",
            match told.listening {
                Some(true) => "yes",
                Some(false) => "no",
                None => "-",
            }
            .to_string(),
        ),
        ("Key:", key),
        ("MCP revisions answered:", told.revisions.join(", ")),
    ]
    .iter()
    .map(|(label, value)| format!("{label:<34}{value}"))
    .collect::<Vec<_>>()
    .join("\n")
}

/// Each action and its state, the ones no tool asks for yet said so.
fn permissions(told: &McpSettings) -> String {
    told.permissions
        .iter()
        .map(|kept| {
            let later = if kept.offered { "" } else { " (no tool yet)" };
            format!("{} {}{later}", kept.action.as_str(), kept.state.as_str())
        })
        .collect::<Vec<_>>()
        .join(", ")
}
