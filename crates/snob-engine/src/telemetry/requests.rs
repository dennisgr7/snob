//! What the engine is told of each request to Instagram
//! (`snob_ig::observe`), and records: the call by its name, how it left, its
//! status, how long it took, its size, the page of a walk, the class of a
//! refusal, and **the structure of its answer, never its values**
//! (`Skeleton::of`, keys only from snob's dictionary). Handed to the one
//! place a pacer is assembled (`session::app`) and to the CDN clients built
//! by hand (`reels::fetch`, `actions::fetch`).
//!
//! **It only watches**: it records and returns, on the request's own task.
//! Files off the CDN, by the tab or by the CDN client, are summed per
//! purpose and written as one `Fetches` a write, never one event a file.

use std::sync::Arc;
use std::time::Duration;

use snob_core::telemetry::{BodyKind, Event, FetchPurpose, Op, Reaction, Skeleton, Via, WaitWhy};
use snob_ig::error::IgError;
use snob_ig::observe::{Asked, Fetched, Observer};

use super::{RECORDER, millis};

/// The largest body read for its structure: the largest answers snob reads
/// are pages of a list of some 200 KB, ten times under it. A larger one is
/// recorded as `too_large`, with no structure.
pub const SKELETON_AT_MOST: usize = 2 * 1024 * 1024;

/// What a client's pacer tells (`session::app`): files it fetches are summed
/// under no purpose of their own.
pub(crate) fn observer() -> Arc<dyn Observer> {
    fetching(FetchPurpose::Other)
}

/// What a CDN client fetching files for `purpose` tells.
pub(crate) fn fetching(purpose: FetchPurpose) -> Arc<dyn Observer> {
    Arc::new(Requests { purpose })
}

struct Requests {
    purpose: FetchPurpose,
}

impl Observer for Requests {
    fn asked(&self, asked: &Asked<'_>) {
        let Some(recorder) = RECORDER.get().filter(|recorder| recorder.enabled()) else {
            return;
        };
        if asked.op == Op::Asset {
            let ok = asked.error.is_none() && (200..300).contains(&asked.status);
            recorder.fetched(
                self.purpose,
                asked.bytes,
                asked.waited.map_or(0, millis),
                ok,
            );
            return;
        }
        let (body, skeleton) = read(asked.body, asked.error);
        recorder.record_shaped(
            Event::Request {
                op: asked.op,
                via: via(asked.via),
                status: asked.status,
                ms: asked.waited.map(millis),
                bytes: u32::try_from(asked.bytes).unwrap_or(u32::MAX),
                page: asked.page,
                error: asked.error.map(IgError::class),
                reaction: asked.error.map(|error| reaction(error.reaction())),
                pushed_back: asked
                    .error
                    .is_some_and(|error| snob_ig::error::cooldown_for(error).is_some()),
                body,
                shape: skeleton.as_ref().map(Skeleton::id),
            },
            skeleton.map(|skeleton| (asked.op, skeleton)),
        );
    }

    fn undecoded(&self, op: Op, body: &str) {
        let Some(recorder) = RECORDER.get().filter(|recorder| recorder.enabled()) else {
            return;
        };
        let (_, skeleton) = read(Some(body), None);
        recorder.record_shaped(
            Event::Undecoded {
                op,
                shape: skeleton.as_ref().map(Skeleton::id),
            },
            skeleton.map(|skeleton| (op, skeleton)),
        );
    }

    fn cooled(&self, cause: &IgError, for_how_long: Duration) {
        super::record(Event::Cooldown {
            cause: cause.class(),
            hours: hours(for_how_long),
        });
    }

    fn waited(&self, owed: Duration) {
        super::record(Event::Waited {
            why: WaitWhy::Budget,
            ms: millis(owed),
        });
    }

    fn fetched(&self, fetched: &Fetched) {
        if let Some(recorder) = RECORDER.get() {
            recorder.fetched(
                self.purpose,
                fetched.bytes,
                millis(fetched.took),
                fetched.ok,
            );
        }
    }
}

/// What a body was, and its structure when it is JSON small enough to read.
fn read(body: Option<&str>, error: Option<&IgError>) -> (BodyKind, Option<Skeleton>) {
    if matches!(error, Some(IgError::TooLarge { .. })) {
        return (BodyKind::TooLarge, None);
    }
    let Some(body) = body else {
        return (BodyKind::Empty, None);
    };
    let text = body.trim_start();
    let text = text.strip_prefix("for (;;);").unwrap_or(text).trim_start();
    match text.as_bytes().first() {
        None => (BodyKind::Empty, None),
        Some(b'{' | b'[') if body.len() > SKELETON_AT_MOST => (BodyKind::TooLarge, None),
        Some(b'{' | b'[') => (BodyKind::Json, Skeleton::of(body)),
        Some(b'<') => (BodyKind::Html, None),
        Some(_) => (BodyKind::NotText, None),
    }
}

/// A cooldown's length in whole hours, rounded up: half an hour is one.
fn hours(length: Duration) -> u16 {
    u16::try_from(length.as_secs().div_ceil(3_600)).unwrap_or(u16::MAX)
}

fn via(via: snob_core::budget::Via) -> Via {
    match via {
        snob_core::budget::Via::Browser => Via::Browser,
        snob_core::budget::Via::Direct => Via::Direct,
    }
}

fn reaction(reaction: snob_ig::error::Reaction) -> Reaction {
    match reaction {
        snob_ig::error::Reaction::Retry => Reaction::Retry,
        snob_ig::error::Reaction::Cooldown => Reaction::Cooldown,
        snob_ig::error::Reaction::Abort => Reaction::Abort,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_is_read_for_its_kind_and_a_json_one_for_its_structure() {
        let (kind, skeleton) = read(Some(r#"{"user":{"username":"someone"}}"#), None);
        assert_eq!(kind, BodyKind::Json);
        let json = serde_json::to_string(&skeleton.unwrap()).unwrap();
        assert!(
            json.contains("username") && !json.contains("someone"),
            "{json}"
        );
        assert_eq!(read(Some("for (;;);{}"), None).0, BodyKind::Json);
        assert_eq!(read(Some("<html></html>"), None), (BodyKind::Html, None));
        assert_eq!(read(Some("   "), None), (BodyKind::Empty, None));
        assert_eq!(read(None, None), (BodyKind::Empty, None));
        assert_eq!(read(Some("RIFF"), None), (BodyKind::NotText, None));
        let large = format!("[{}0]", "0,".repeat(SKELETON_AT_MOST / 2));
        assert_eq!(read(Some(&large), None), (BodyKind::TooLarge, None));
        let too_large = IgError::TooLarge { limit: 1 };
        assert_eq!(read(None, Some(&too_large)), (BodyKind::TooLarge, None));
    }

    #[test]
    fn a_cooldown_is_counted_in_whole_hours_rounded_up() {
        assert_eq!(hours(Duration::from_secs(30 * 60)), 1);
        assert_eq!(hours(snob_core::budget::RATE_LIMIT_COOLDOWN), 2);
        assert_eq!(hours(snob_core::budget::ACTION_BLOCK_COOLDOWN), 12);
    }
}
