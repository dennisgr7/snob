//! The commands, one module each: they take an `Acting` and orchestrate, and
//! the wording and exit codes of what the engine returns live here and in
//! `report`. `snob mcp` (but its `config`, `settings` and `key`) is `snob_mcp`'s, and `snob jobs` is `crate::jobs`'.

pub mod account;
pub mod app;
pub mod background;
pub mod changes;
pub mod common;
pub mod dry_run;
pub mod fetch;
pub mod flags;
pub mod follow;
pub mod highlights;
pub mod home;
pub mod import;
pub mod like;
pub mod likers;
pub mod lists;
pub mod login;
pub mod logout;
#[cfg(feature = "mcp")]
pub mod mcp;
#[cfg(feature = "mcp-http")]
pub mod mcp_grants;
#[cfg(feature = "mcp-http")]
pub mod mcp_key;
pub mod pfp;
pub mod post;
pub mod posts;
pub mod profile;
pub mod purge;
pub mod scan;
pub mod scans;
pub mod sets;
pub mod snapshots;
pub mod start;
pub mod status;
pub mod stories;
pub mod telemetry;
pub mod update;
pub mod watch;
pub mod whoami;
