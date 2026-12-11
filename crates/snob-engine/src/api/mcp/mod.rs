//! The MCP server's settings (`agents::mcp_server`), on every front, an
//! agent's change that loosens them asked first ([`Settings`]); a client's
//! configuration, the key and the grants, for a person: **no agent is offered
//! any of those**.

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

/// Why the MCP server offers neither a client's configuration, the key nor
/// the grants.
const NOT_AN_AGENTS: &str = "they hold paths on this computer, the key, which an agent is never \
                             shown, or the clients the person allowed, which an agent never \
                             reads or changes";

/// Why the app offers neither the grants nor the answer to a client asking.
const NOT_IN_THE_APP: &str = "a client is allowed in a terminal on the computer its server was \
                              started on, which is where `snob mcp --listen --oauth` runs; the \
                              app's MCP settings listing the grants is LATER";
