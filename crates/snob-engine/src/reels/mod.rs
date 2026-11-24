//! The Reels section's engine half, for the desktop app's viewer: the feed it
//! moves through ([`Feed`]), each reel as it was served ([`Reel`]), the token
//! of a reel the viewer made current ([`ShownReel`]), each reel's files,
//! fetched whole from the CDN ([`fetch`]), the report of each play start
//! ([`played`]), a reel's comments as its panel reads them ([`comments`]),
//! and a reel saved into the folder the front names ([`save`]).
//!
//! **The feed goes out as instagram.com's does** (the spec's C.2): entered
//! from home, paged as the person nears its end, each page naming the reels
//! made current since the one before. Every ask is the reels tab's
//! (`snob_ig::client::page::Tab::Reels`), paid as the person's pace in
//! `IgClient::ask_page`, and each file of a reel is preceded by the same
//! pace (`fetch`): a cooldown or a cancel stops them, nothing else waits.
//!
//! **Named by no other part of the engine and by no front but the app**
//! (`crates/snob-core/tests/layers.rs`): the command line and MCP have no
//! viewer, so nothing of theirs can name a reel as shown. Nothing of the
//! feed is stored; the views' cache is unchanged.

pub mod comments;
mod feed;
pub mod fetch;
pub mod played;
mod reel;
pub mod save;
mod shown;

pub use feed::{Entry, Feed, NextPage, Want};
pub use played::PlayStarted;
pub use reel::Reel;
pub use shown::ShownReel;
pub use snob_ig::web::PlayStart;
