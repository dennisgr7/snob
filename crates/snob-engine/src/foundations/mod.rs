//! What every other part of the engine stands on, naming nothing above it:
//! what the host hands in (`host`), what a call answers with when it fails
//! (`exit`), what a run knows of itself as data (`facts`), the words of the
//! engine's refusals and warnings (`sentences`), and the values of
//! Instagram's protocol and transport a front may name (`ig`, `pace`,
//! `pager`, `shortcode`, `tls`), never a way to send.
//!
//! **What belongs here** stands on the store and on itself alone, so any part
//! above may name it (`crates/snob-core/tests/layers.rs`, `ENGINE_MAY_NAME`).

pub mod exit;
pub mod facts;
pub mod host;
pub mod ig;
pub mod pace;
pub mod pager;
pub mod sentences;
pub mod shortcode;
pub mod tls;
