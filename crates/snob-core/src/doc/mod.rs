//! What every front prints, answers or draws: one document per action, its
//! contract as JSON (the CLI's `--json`, MCP's structured answer), and one
//! populated sample of each for the tests that hold the fronts to it.
//!
//! **The one serialization is [`json`]**: a document is never serialized
//! another way, so its keys come out sorted whatever map a build compiles.

pub mod accounts;
pub mod app;
pub mod automations;
pub mod confirm;
pub mod error;
pub mod estimate;
pub mod flags;
pub mod history;
pub mod home;
pub mod import;
pub mod jobs;
pub mod likers;
pub mod lists;
pub mod mcp;
pub mod media;
pub mod posts;
pub mod profile;
pub mod purge;
pub mod saved;
pub mod scan;
pub mod schema;
pub mod sign_out;
pub mod status;
pub mod storage;
pub mod telemetry;
pub mod whoami;
pub mod writes;

use serde::Serialize;

use crate::Pk;
use crate::outcome::Outcome;

/// The account a document was made as: the viewer, by its pk and the
/// username it is known by here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ViewerRef {
    pub pk: Pk,
    pub username: Option<String>,
}

/// A value a use case answers with, and how it reaches each front.
pub trait Document: std::fmt::Debug + Send + 'static {
    /// The name the document is known by: its snapshot, its log line.
    const NAME: &'static str;
    /// Keys an agent is never handed (a path on this computer), each a key
    /// of the document or, dotted, one under it, through any array on the
    /// way (`reels.picture`).
    const AGENT_DROPS: &'static [&'static str] = &[];
    /// How MCP carries a document whose outcome is not Ok.
    const CARRY: Carry = Carry::Beside;
    /// How the action ended, for a document that is kept whatever the end.
    fn outcome(&self) -> Outcome {
        Outcome::Ok
    }
    /// The finer token beside a not-Ok outcome.
    fn reason(&self) -> Option<error::Reason> {
        None
    }
    /// The sentence a not-Ok outcome is told with, where the document says
    /// its own; `None` leaves it to the front.
    fn said(&self) -> Option<String> {
        None
    }
    /// The contract, as JSON: [`json`] of the document.
    fn to_json(&self) -> serde_json::Value;
}

/// How MCP carries a document whose outcome is not Ok: beside it, with
/// `exit` and `hint` (whoami, status, a dry run in a cooldown), or as the
/// error's `partial` (a download with files missing, a list cut short).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carry {
    Beside,
    Partial,
}

/// `value` as JSON, every object rebuilt with its keys sorted, so a build
/// whose `serde_json` keeps insertion order prints the same bytes. A value
/// serde cannot write (a map with keys that are not strings or numbers) is a
/// bug of the document's: it fails its test in a debug build, and is `null`
/// in a release one, which never panics on a document.
pub fn json<T: serde::Serialize + ?Sized>(value: &T) -> serde_json::Value {
    match serde_json::to_value(value) {
        Ok(value) => sorted(value),
        Err(error) => {
            debug_assert!(false, "a document does not serialize: {error}");
            serde_json::Value::Null
        }
    }
}

fn sorted(value: serde_json::Value) -> serde_json::Value {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, sorted(value)))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.into_iter().map(sorted).collect()),
        other => other,
    }
}

/// One document by its name, fully populated, as JSON.
pub type Sample = (&'static str, serde_json::Value);

/// One fully populated value of every document: for the snapshots, MCP's
/// media test, the parity harness and the app's scripted backend.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<Sample> {
    [
        accounts::samples(),
        app::samples(),
        automations::samples(),
        confirm::samples(),
        error::samples(),
        estimate::samples(),
        flags::samples(),
        history::samples(),
        home::samples(),
        import::samples(),
        jobs::samples(),
        likers::samples(),
        lists::samples(),
        mcp::samples(),
        media::samples(),
        posts::samples(),
        profile::samples(),
        purge::samples(),
        saved::samples(),
        scan::samples(),
        sign_out::samples(),
        status::samples(),
        storage::samples(),
        telemetry::samples(),
        whoami::samples(),
        writes::samples(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Writes a [`Outcome`] as its token (`ok`, `no_session`, ...), for a
/// document field: `#[serde(serialize_with = "doc::outcome_token")]`.
pub fn outcome_token<S: serde::Serializer>(
    outcome: &Outcome,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(outcome.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, serde::Serialize)]
    struct Probe {
        zebra: u32,
        apple: Option<String>,
        middle: Inner,
    }

    #[derive(Debug, serde::Serialize)]
    struct Inner {
        second: bool,
        first: Option<u8>,
    }

    impl super::Document for Probe {
        const NAME: &'static str = "probe";
        fn to_json(&self) -> serde_json::Value {
            json(self)
        }
    }

    #[test]
    fn a_document_prints_sorted_keys_and_null_for_none() {
        let probe = Probe {
            zebra: 1,
            apple: None,
            middle: Inner {
                second: true,
                first: None,
            },
        };
        assert_eq!(
            serde_json::to_string(&probe.to_json()).unwrap(),
            r#"{"apple":null,"middle":{"first":null,"second":true},"zebra":1}"#
        );
        assert_eq!(probe.outcome(), Outcome::Ok);
        assert_eq!(probe.reason(), None);
        assert_eq!(<Probe as super::Document>::CARRY, Carry::Beside);
        assert!(<Probe as super::Document>::AGENT_DROPS.is_empty());
    }

    #[test]
    fn json_sorts_keys_built_in_any_order() {
        let mut inner = serde_json::Map::new();
        for key in ["d", "b", "c", "a"] {
            inner.insert(key.to_string(), serde_json::Value::from(key));
        }
        let mut outer = serde_json::Map::new();
        outer.insert(
            "z".to_string(),
            serde_json::Value::Array(vec![serde_json::Value::Object(inner.clone())]),
        );
        outer.insert("m".to_string(), serde_json::Value::Object(inner));
        outer.insert("a".to_string(), serde_json::Value::Null);

        let printed = serde_json::to_string(&json(&serde_json::Value::Object(outer))).unwrap();
        assert_eq!(
            printed,
            r#"{"a":null,"m":{"a":"a","b":"b","c":"c","d":"d"},"z":[{"a":"a","b":"b","c":"c","d":"d"}]}"#
        );
    }

    #[test]
    fn an_outcome_is_written_as_its_token() {
        #[derive(serde::Serialize)]
        struct Ended {
            #[serde(serialize_with = "super::outcome_token")]
            code: Outcome,
        }
        for outcome in Outcome::ALL {
            assert_eq!(
                json(&Ended { code: outcome }),
                serde_json::json!({ "code": outcome.as_str() })
            );
        }
    }

    #[test]
    fn every_sample_is_named_once() {
        let samples = samples();
        let mut names: Vec<&str> = samples.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), samples.len(), "two samples share a name");
    }
}
