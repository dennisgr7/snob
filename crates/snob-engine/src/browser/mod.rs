//! The browser every request leaves from (docs/instagram.md,
//! "Transport"), from the binary installed on the machine up to the process
//! that runs one for every command. Each part stands on the one before it:
//!
//! - the browser installed, and the User-Agent it sends ([`detect`],
//!   [`refresh_user_agent`]);
//! - one started on a pipe (`system::pipe`) and driven over the DevTools
//!   protocol ([`cdp`]);
//! - the one without a window an account's requests are sent from: its
//!   profile, its tab, the guard on what leaves it and the listener for
//!   push-back ([`headless`]);
//! - the process that runs those for every command of this user's
//!   ([`owner`]).
//!
//! **Nothing here knows a list, a post or the monitor.** Of the rest of the
//! engine it names `system`, and `host` and `sentences` for what it says
//! (`crates/snob-core/tests/layers.rs` reads the sources).

// The browser's protocol is the engine's own: a front drives no browser by
// hand (`crates/snob-core/tests/fronts.rs`). Other crates' tests probe a
// browser with it.
#[cfg(feature = "fixtures")]
#[doc(hidden)]
pub mod cdp;
#[cfg(not(feature = "fixtures"))]
pub(crate) mod cdp;
pub mod headless;
mod installed;
pub mod owner;

pub use headless::{IDLE, IDLE_UNATTENDED};
pub use installed::{Browser, detect, detect_all, detect_named, refresh_user_agent};
