//! Client for the web API that instagram.com itself uses.
//!
//! **Almost all of it reads. Five writes exist: follow, unfollow, a like of
//! a reel or of a post of the home feed, a post's save, and a post's repost
//! to the person's followers, a like, a save and a repost each of which can
//! be taken back.** Ten [`graphql::Mutation`] variants carry them, and an
//! eleventh does not compile: `client/write.rs` is the only
//! file that writes, and every write takes a [`graphql::Mutation`], never a
//! path. No block, no remove-follower, no comment, no comment's like, no
//! message, no share. **One report exists, the play
//! start of a reel the app's Reels viewer shows ([`graphql::Report::Play`]),
//! and nothing marks a story as seen**, which would put the user in somebody
//! else's viewer list.
//!
//! [`graphql::Mutation::ALL`] and [`graphql::Report::ALL`] make those counts
//! values tests read, and their matches have no wildcard arm.
//! `crates/snob-core/tests/no_seen.rs` is the backstop for calls that must
//! never appear, and [`allowlist`] refuses, before it leaves, every call from
//! the page that it does not name. The regime the five writes come with is in
//! docs/instagram.md, "The write regime".

pub mod allowlist;
pub mod awake;
pub mod client;
pub mod client_hints;
pub mod error;
pub mod graphql;
pub mod http;
pub mod login;
pub mod model;
pub mod observe;
pub mod pace;
pub mod page_values;
pub mod pager;
pub mod shortcode;
pub mod web;

/// Identifies the request as Instagram's web app; several endpoints answer
/// 401 or 403 without it.
pub const IG_APP_ID: &str = "936619743392459";

pub const BASE_URL: &str = "https://www.instagram.com";
