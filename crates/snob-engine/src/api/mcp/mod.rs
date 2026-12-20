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

const NOT_AN_AGENTS: &str = "they hold paths on this computer, the key, which an agent is never \
                             shown, or the clients the person allowed, which an agent never \
                             reads or changes";
