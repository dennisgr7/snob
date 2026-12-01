//! What snob recorded of its own use, for the person who recorded it
//! (docs/engine.md, "Telemetry"): seen and switched ([`Settings`]), its
//! newest events ([`Recorded`]), written to a file the person chooses
//! ([`Export`]). **No agent is offered any of it**, and the
//! app's page for it is not built yet.

pub mod export;
pub mod recorded;
pub mod settings;

pub use export::Export;
pub use recorded::Recorded;
pub use settings::Settings;

/// Why the MCP server offers none of these.
const NOT_AN_AGENTS: &str = "what snob recorded of a person's use is theirs alone to read and \
                             hand over, and an agent never names a file on this computer";

/// Why the app offers none of these yet.
const NOT_IN_THE_APP_YET: &str = "the app's page for it comes with its settings section";
