#[cfg(feature = "fixtures")]
#[doc(hidden)]
pub mod cdp;
#[cfg(not(feature = "fixtures"))]
pub(crate) mod cdp;
pub mod headless;
mod installed;
pub mod owner;

pub use headless::IDLE;
pub use installed::{Browser, detect, detect_all, detect_named, refresh_user_agent};
