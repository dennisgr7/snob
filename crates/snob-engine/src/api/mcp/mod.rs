//! The MCP server's settings, a client's configuration, the key and the
//! grants, for a person: **no agent is offered any of them**, since they say
//! what an agent may do and hold paths on this computer
//! (`agents::mcp_server`).

pub mod client_config;
pub mod grant_change;
pub mod grants;
pub mod key;
pub mod key_change;
pub mod settings;

pub use client_config::ClientConfig;
pub use grant_change::GrantChange;
pub use grants::Grants;
pub use key::Key;
pub use key_change::KeyChange;
pub use settings::Settings;

/// Why the MCP server offers none of these.
const NOT_AN_AGENTS: &str = "an agent never reads or changes what its own server lets it do, \
                             and these hold paths on this computer";

/// Why the app offers neither the grants nor the answer to a client asking.
const NOT_IN_THE_APP: &str = "a client is allowed in a terminal on the computer its server was \
                              started on, which is where `snob mcp --listen --oauth` runs; the \
                              app's MCP settings listing the grants is LATER";
