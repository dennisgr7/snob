//! The MCP server's settings, a client's configuration and the key, for a
//! person: **no agent is offered any of them**, since they say what an agent
//! may do and hold paths on this computer (`runtime::mcp_server`).

pub mod client_config;
pub mod key;
pub mod settings;

pub use client_config::ClientConfig;
pub use key::Key;
pub use settings::Settings;

/// Why the MCP server offers none of these.
const NOT_AN_AGENTS: &str = "an agent never reads or changes what its own server lets it do, \
                             and these hold paths on this computer";

/// Why the app offers none of these yet.
const NOT_IN_THE_APP_YET: &str = "the app's settings have no MCP section yet";
