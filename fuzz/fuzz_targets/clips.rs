//! Fuzz target for the reels feed's readers in `snob_ig::model`.
//!
//! Feeds arbitrary UTF-8 into the clips connection's reader, the Relay
//! preloader reader a cold reels document is read with, the manifest reader
//! the player's tracks are chosen from, and a reel's comments' readers (the
//! popover's count, a page of comments, a thread), so none panics.

#![no_main]

use std::hint::black_box;

use libfuzzer_sys::fuzz_target;
use snob_ig::allowlist::Operation;
use snob_ig::model::clips::{Connection, preloaded};
use snob_ig::model::comments::{CommentsHeader, CommentsPage};
use snob_ig::model::dash::manifest;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    let _ = black_box(Connection::read(text));
    let _ = black_box(Connection::preloaded_in(text));
    let _ = black_box(preloaded(text, Operation::ClipsSeedMedia));
    let _ = black_box(manifest(text));
    let _ = black_box(CommentsHeader::read(text));
    let _ = black_box(CommentsPage::read_comments(text));
    let _ = black_box(CommentsPage::read_replies(text));
});
