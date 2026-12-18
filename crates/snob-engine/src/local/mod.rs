//! What snob keeps on this computer, apart from any call: the directories
//! (`paths`), the secrets (`secrets`), private files and locks
//! (`fs_security`), the disk (`disk`), the old layout's move (`layout`),
//! `watch.toml` (`watch_config`), the development flags (`flags`), the
//! desktop app's settings and whether it is installed (`app_settings`), and
//! how much room it all takes (`storage`).
//!
//! **What belongs here** is the safe face of the private store a front may
//! name, read from files with no account in use and nothing sent.

pub mod app_settings;
pub mod disk;
pub mod flags;
pub mod fs_security;
pub mod layout;
pub mod paths;
pub mod secrets;
pub mod storage;
pub mod watch_config;
