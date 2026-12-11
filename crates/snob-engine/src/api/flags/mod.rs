//! The development flags (docs/engine.md, "Flags"): listed ([`Flags`]) and
//! changed ([`FlagChange`]), for the person building snob. **The command
//! line and an agent change them**, an agent only after the person's yes for
//! each change; the app reads them ([`Flags`]) to follow them, with no page
//! of them.

pub mod change;
pub mod list;

pub use change::FlagChange;
pub use list::Flags;

/// Why the app does not change them.
const THE_APP_FOLLOWS_THEM: &str = "the app follows the flags (`Engine::flags`) and offers no \
                                    page of them: they are seen and changed on the command line";
