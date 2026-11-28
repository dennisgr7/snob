//! What snob does, without its command line: walks, the browser every
//! request leaves from, the monitor, automations, jobs, downloads and updates.
//!
//! **One engine for every front**: the command line, the MCP server and the
//! desktop app all stand on this crate. **It asks nobody anything and draws
//! nothing itself**: whoever runs it hands it a front ([`runtime::host`]), the
//! command line its bars and prompts, an app its own views.
//!
//! **The door is [`Engine`] and [`api`]**: a host opens the engine once
//! ([`Engine::open`]) and calls each action as a use case
//! (`engine.run::<api::<area>::<Type>>(call, request)`), answered with a
//! document of `snob_core::doc` or an [`api::Failure`].
//!
//! Organized into six blocks plus the isolated Reels section and test sandbox:
//!
//! - [`platform`]: operating system plumbing, files, ffmpeg, logging, updates;
//! - `store` (private): SQLite databases, platform directories, filesystem
//!   security, credentials, registry, cache, disk sizing and layout migration;
//! - [`browser`]: installed Chromium detection, CDP, headless tabs and owner;
//! - [`runtime`]: `App`, host traits, account/session/cache/storage/status/purge
//!   facades, and safe value/config/path/secret/TLS/pacing re-exports;
//! - [`actions`]: lists, profiles, posts, stories, highlights, media, fetch,
//!   history, import, and follow/unfollow/like writes;
//! - [`reels`]: the desktop app's isolated Reels feed, play reports and saves;
//! - [`automation`]: the monitor (`watch`), canvas automations, and jobs;
//! - `sandbox` (`testing` feature): test isolation under one root directory;
//! - `fixtures` (`fixtures` feature): what other crates' tests seed and read
//!   the databases with.

pub mod actions;
pub mod api;
pub mod automation;
pub mod browser;
mod engine;
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub mod fixtures;
pub mod platform;
pub mod reels;
pub mod runtime;
#[cfg(feature = "testing")]
pub mod sandbox;
pub(crate) mod store;

pub use engine::{Account, Engine, EngineConfig, Helper, Layout, Opened, Transport};
