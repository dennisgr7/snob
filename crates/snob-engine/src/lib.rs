//! What snob does, without its command line: walks, the browser every
//! request leaves from, the monitor, automations, jobs, downloads and updates.
//!
//! **One engine for every front**: the command line, the MCP server and the
//! desktop app all stand on this crate. **It asks nobody anything and draws
//! nothing itself**: whoever runs it hands it a front ([`foundations::host`]), the
//! command line its bars and prompts, an app its own views.
//!
//! **The door is [`Engine`] and [`api`]**: a host opens the engine once
//! ([`Engine::open`]) and calls each action as a use case
//! (`engine.run::<api::<area>::<Type>>(call, request)`), answered with a
//! document of `snob_core::doc` or an [`api::Failure`].
//!
//! # The map
//!
//! From the bottom up; which part may name which is `ENGINE_MAY_NAME` in
//! `crates/snob-core/tests/layers.rs`, which reads the sources:
//!
//! | Part | What it holds |
//! |---|---|
//! | `store` (private) | SQLite databases and their migrations, the directories, file permissions, sessions in the keyring or a file, `accounts.toml`, `watch.toml`, the automations' files, the views' cache, disk sizes, the old layout's move |
//! | [`platform`] | the operating system: processes and their lines (`system::exe::Work`), pipes, sockets, locks, power; files; ffmpeg; the log ([`platform::log`]); updates |
//! | [`telemetry`] | what snob records of its own use, on this computer only: one recorder a process, and its file |
//! | [`browser`] | the browser installed, the DevTools protocol, the headless tab and its guard, the owner process that runs them for every command |
//! | [`foundations`] | what every part stands on, naming nothing above it: the host's front ([`foundations::host`]), exit codes and failures, a run's facts, the engine's sentences, and the values of Instagram's protocol a front may name |
//! | [`session`] | one account in use ([`session::app::Acting`]): which account a call acts as, its budget and cooldown, the views' cache |
//! | [`accounts`] | the accounts of this computer coming and going: logins (and from another machine), whose session is stored, an account's card, `status`, sign-outs and purges |
//! | [`local`] | what is kept on this computer apart from any call: directories, secrets, private files and locks, the disk, the old layout, `watch.toml`, storage |
//! | [`agents`] | the MCP server's settings, its key and a client's configuration, and the acts agents asked for |
//! | [`actions`] | what is asked of Instagram or read back from history: lists and their crossings, profiles, posts, stories, highlights, downloads, fetches, history, imports, and the writes |
//! | [`reels`] | the app's Reels section, alone: the feed, play reports, a reel's files, comments and saves |
//! | [`automation`] | the monitor ([`automation::monitor`]) and the automations |
//! | [`jobs`] | the walks that outlive the call that started them: a job's three processes, its files, its stored line |
//! | [`api`] | every action as a [`api::UseCase`], listed by `api::entries()`, run by [`Engine::run`] |
//! | `engine` | [`Engine`], the door: [`Engine::open`] is the only code that sets process-wide state |
//! | `sandbox` (`testing`) | a test build's isolation under one directory |
//! | `fixtures` (`fixtures`) | what other crates' tests seed the databases with and read them by |
//!
//! Where a rule lives is docs/engine.md ("Workspace map"); a log line's target
//! is its module path, so a moved module gets a row in
//! `platform::log::MOVED_IN_THE_ENGINE`.

pub mod accounts;
pub mod actions;
pub mod agents;
pub mod api;
pub mod automation;
pub mod browser;
mod engine;
#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub mod fixtures;
pub mod foundations;
pub mod jobs;
pub mod local;
pub mod looked;
pub mod platform;
pub mod reels;
#[cfg(feature = "testing")]
pub mod sandbox;
pub mod session;
pub(crate) mod store;
pub mod telemetry;

pub use engine::{
    Account, Engine, EngineConfig, FindHelper, Helper, HostKind, Layout, Opened, Transport,
};
