//! The desktop app's own settings ([`Settings`]): **the engine is their one
//! owner**, so the app, the command line and an agent read and change the
//! same ones (`local::app_settings`), and the app follows what was changed
//! elsewhere.

pub mod settings;

pub use settings::Settings;
