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
    let _ = black_box(preloaded(text, Operation::ClipsSeedMedia));
    let _ = black_box(manifest(text));
    let _ = black_box(CommentsHeader::read(text));
    let _ = black_box(CommentsPage::read_comments(text));
});
