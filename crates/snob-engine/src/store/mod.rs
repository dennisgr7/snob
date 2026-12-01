//! Internal storage layer: SQLite databases and
//! migrations, platform directories, filesystem security, credential storage,
//! account registry, view cache, disk measurement, layout migration,
//! `watch.toml` / automation file I/O, and the telemetry file.
//!
//! **Private to `snob-engine`.** Fronts reach storage only through the safe
//! facades in [`crate::runtime`], [`crate::actions`], and [`crate::automation`].

pub(crate) mod automations;
pub(crate) mod cache;
pub(crate) mod config;
pub(crate) mod db;
pub(crate) mod disk;
pub(crate) mod fs_security;
pub(crate) mod layout;
pub(crate) mod paths;
pub(crate) mod registry;
pub(crate) mod secrets;
pub(crate) mod telemetry;
pub(crate) mod viewer;
#[cfg(windows)]
pub(crate) mod windows_user;
