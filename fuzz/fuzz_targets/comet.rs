//! Fuzz target for the play report's readers in `snob_ig`.
//!
//! Feeds arbitrary UTF-8 into the reader of a Comet answer, the one a play
//! report is answered with, and into the allowlist's check of a report's
//! `d`, so neither panics.

#![no_main]

use std::hint::black_box;

use libfuzzer_sys::fuzz_target;
use snob_ig::allowlist::play_holds;
use snob_ig::model::comet::{Answer, echoes, read};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };

    if let Some(Answer::Payload(payload)) = black_box(read(text)) {
        let _ = black_box(echoes(&payload, "1", "f0123456789abcdef"));
    }
    let _ = black_box(play_holds(text));
});
