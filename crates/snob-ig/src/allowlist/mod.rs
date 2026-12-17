//! The calls snob may send from the page, and the check that refuses the rest
//! before they leave. See docs/instagram.md, "Allowlist".
//!
//! **An allowlist, because the app's own writes cannot be listed**: its seen
//! signals, view counts and search history go out under names and numbers
//! that change. The registry is [`Operation`], [`Rest`], the route
//! definitions, [`crate::web::NAVIGATION`] and [`crate::web::SHOW_MANY`]; call
//! sites pass these values, never a path or a name.
//!
//! - [`refused`] reads a request itself: a registry POST on its own endpoint
//!   under its own `doc_id` (a write by name and endpoint alone, since its
//!   number rotates); a GET of a [`Rest`] read; a navigation to the home page
//!   or a profile, never to one of the app's screens.
//! - [`refused_direct`] holds a read of the client that sends without a
//!   browser to the registry's reads, a few of its own, and a profile's or the
//!   home page's document.
//! - [`refused_ask`] holds an intent ([`crate::web::Ask`]) to the same
//!   registry before it is handed over and again where it is built.
//! - **A read's `doc_id` is pinned and follows the app when it moves**:
//!   [`vouched`] checks the app's own call and [`Rediscovered`] holds its
//!   number, which [`refused_with`] then lets out.
//! - [`refused_app`] is for the app's own traffic in the tab: the reads of
//!   `APP_READS` beyond the registry's, and **never a write (a follow, an
//!   unfollow, a like, a save or their undoing), nor a call of the reels feed, under any
//!   number** ([`Operation::armed_only`]).
//! - **A reel's like is the reels tab's alone**, in its recorded form
//!   ([`like_variables_hold`]), under the reels feed's route, from a reel's
//!   address; the tab may load a reel's document (`/reels/<code>/`) for it
//!   ([`document_of`]).
//! - **A post's like, its save, its repost and their undoing are the home
//!   tab's alone**,
//!   in their recorded forms ([`post_variables_hold`]), under the home
//!   feed's route, under their recorded numbers alone.
//! - **A story's like and its undo are the home tab's alone**, in their
//!   recorded form ([`story_variables_hold`]), under the story viewer's
//!   route, from the story's own address ([`story_address`]), under their
//!   recorded numbers alone.
//! - **A story's seen and a story video's play report are the home tab's
//!   alone**, snob's own only, from the story's own address, the seen in its
//!   recorded form rebuilt whole ([`seen_story`]) under the story viewer's
//!   route, the report as a reel's but under that route.
//! - **The reels feed is the reels tab's alone** ([`Tab::Reels`]): its
//!   container, its pages, the navigation to `/reels/` and the play report
//!   are refused from the account's tab ([`refused_from`]), and go out only
//!   as snob's own. The report goes only in its recorded form
//!   ([`play_holds`]), under the reels feed's route.

mod ops;
mod validate;

#[cfg(doc)]
use crate::client::page::Tab;

#[cfg(test)]
pub(crate) use ops::ON_QUERY;
pub use ops::{
    CLIPS_FLAGS, CLIPS_MODULE, COMMENTS_FLAGS, COMMENTS_HEADER_FLAGS, Family, MOST_SHOWN,
    MOST_STATUSES, Operation, PROFILE_TABS, REELS, REPLIES_FLAGS, Rediscovered, Rest, vouched,
};
pub use validate::{
    clips_variables_hold, document, document_of, held_in_a_get, like_variables_hold, list_route,
    play_holds, post_variables_hold, profile_name, refused, refused_app, refused_app_from,
    refused_ask, refused_asset, refused_direct, refused_from, refused_with, seen_story,
    story_address, story_variables_hold,
};
