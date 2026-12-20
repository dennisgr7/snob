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
