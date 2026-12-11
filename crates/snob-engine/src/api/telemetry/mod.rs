//! What snob recorded of its own use, for the person who recorded it
//! (docs/engine.md, "Telemetry"): seen and switched ([`Settings`]), its
//! newest events ([`Recorded`]), written to a file the person chooses
//! ([`Export`]). **No agent reads, exports or forgets what was recorded**:
//! an agent sees whether snob records and turns it on or off ([`Settings`]),
//! each after the person's yes; the command line and the app's settings
//! offer all three.

pub mod export;
pub mod recorded;
pub mod settings;

pub use export::Export;
pub use recorded::Recorded;
pub use settings::Settings;

/// Why the MCP server offers neither the newest events nor the export.
const NOT_AN_AGENTS: &str = "what snob recorded of a person's use is theirs alone to read and \
                             hand over, and an agent never names a file on this computer";
