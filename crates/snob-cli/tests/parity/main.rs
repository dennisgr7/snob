//! The command line and the MCP server, held to one document per action: a
//! command's `--json` and its tool's `structuredContent` agree after the
//! documented transforms alone (`client::agree`), but at the rows each file
//! names in `DIFFERS` (on purpose) and `KNOWN_DIVERGENCE` (to fix).
#![cfg(all(feature = "mcp", feature = "testing"))]

mod client;

mod autojobs;
mod config;
mod failures;
mod flags;
mod home;
mod likers;
mod lists;
mod login;
mod media;
mod posts;
mod privacy;
mod profile;
mod scan;
mod sign_out;
mod status;
mod whoami;
mod writes;
