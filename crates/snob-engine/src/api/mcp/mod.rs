//! The MCP server's settings, a client's configuration and the key, for a
//! person: **no agent is offered any of them**, since they say what an agent
//! may do and hold paths on this computer (`agents::mcp_server`).

pub mod client_config;
pub mod key;
pub mod key_change;
pub mod settings;

pub use client_config::ClientConfig;
pub use key::Key;
pub use key_change::KeyChange;
pub use settings::Settings;

/// Why the MCP server offers none of these.
const NOT_AN_AGENTS: &str = "an agent never reads or changes what its own server lets it do, \
                             and these hold paths on this computer";
