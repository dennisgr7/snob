//! What snob recorded of its own use, for the person who recorded it
//! (docs/engine.md, "Telemetry"): seen and switched ([`Settings`]), its
//! newest events ([`Recorded`]), written to a file the person chooses
//! ([`Export`]). **No agent is offered any of it**; the command line and
//! the app's settings offer all three.

pub mod export;
pub mod recorded;
pub mod settings;

pub use export::Export;
pub use recorded::Recorded;
pub use settings::Settings;

/// Why the MCP server offers none of these.
const NOT_AN_AGENTS: &str = "what snob recorded of a person's use is theirs alone to read and \
                             hand over, and an agent never names a file on this computer";
