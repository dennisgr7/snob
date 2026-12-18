//! `snob_config` and `snob_config_change`: what snob is set to do, read and
//! changed through the use cases that keep it (`api::mcp::Settings`,
//! `api::flags::{Flags, FlagChange}`, `api::telemetry::Settings`,
//! `api::app::Settings`), as an agent may see it.
//!
//! - **Never shown**: the key, any place on this computer (where downloads
//!   go), what was recorded of the person's use: only whether snob records.
//!   The accounts signed in here only where the server lets a call name one,
//!   and the desktop app's settings only where the app is installed.
//! - **A change runs as the account the server resolves** ([`Changing`]),
//!   with nobody chosen being nobody: the yes a change that loosens needs is
//!   bound to it, and its act recorded in its database (`Cx::record_act`).

pub mod change;
pub mod show;

use serde_json::{Map, Value};

use super::Found;
use crate::tools::{Offer, Unplannable};

/// The call as its use case, when it is one of this area's tools.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    match name {
        "snob_config" => Some(show::planned(args, offer)),
        "snob_config_change" => Some(change::planned(args, offer)),
        _ => None,
    }
}

/// The MCP server's settings as an agent sees them: the document with what
/// it never sees left out (`McpSettings::AGENT_DROPS`), and the accounts
/// signed in here only where a call may name one.
pub(crate) fn mcp_view(body: Value, accounts: bool) -> Value {
    let mut body = body;
    if !accounts && let Some(fields) = body.as_object_mut() {
        fields.remove("accounts");
        fields.remove("hidden_accounts");
    }
    body
}

/// Whether snob records its own use, and why not: nothing of what was
/// recorded.
pub(crate) fn recording_view(body: &Value) -> Value {
    let mut view = Map::new();
    for key in ["enabled", "off_by", "off_source"] {
        view.insert(key.into(), body.get(key).cloned().unwrap_or(Value::Null));
    }
    Value::Object(view)
}
