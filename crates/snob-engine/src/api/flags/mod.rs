//! The development flags (docs/engine.md, "Flags"): listed ([`Flags`]) and
//! changed ([`FlagChange`]), for the person building snob. **Only the
//! command line changes them**: an agent never changes what the person is
//! offered, and the app reads them ([`Flags`]) to follow them, with no page
//! of them.

pub mod change;
pub mod list;

pub use change::FlagChange;
pub use list::Flags;

/// Why the MCP server offers neither.
const NOT_AN_AGENTS: &str = "what a build offers the person is theirs to see and change, and an \
                             agent never changes what the person is offered";

/// Why the app does not change them.
const THE_APP_FOLLOWS_THEM: &str = "the app follows the flags (`Engine::flags`) and offers no \
                                    page of them: they are seen and changed on the command line";
