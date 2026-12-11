//! The MCP server's settings (`agents::mcp_server`), on every front, an
//! agent's change that loosens them asked first ([`Settings`]); a client's
//! configuration and the key, for a person: **no agent is offered either**.

pub mod client_config;
pub mod key;
pub mod key_change;
pub mod settings;

pub use client_config::ClientConfig;
pub use key::Key;
pub use key_change::KeyChange;
pub use settings::Settings;

/// Why the MCP server offers neither a client's configuration nor the key.
const NOT_AN_AGENTS: &str = "they hold paths on this computer and the key, which an agent is \
                             never shown";
