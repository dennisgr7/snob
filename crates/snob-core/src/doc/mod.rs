pub mod accounts;
pub mod app;
pub mod automations;
pub mod confirm;
pub mod error;
pub mod estimate;
pub mod flags;
pub mod history;
pub mod home;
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
pub mod watch_unit;
pub mod whoami;
pub mod writes;

use serde::Serialize;

use crate::Pk;
use crate::outcome::Outcome;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ViewerRef {
    pub pk: Pk,
    pub username: Option<String>,
}

pub trait Document: std::fmt::Debug + Send + 'static {
    const NAME: &'static str;
    const AGENT_DROPS: &'static [&'static str] = &[];
    const CARRY: Carry = Carry::Beside;
    fn outcome(&self) -> Outcome {
        Outcome::Ok
    }
    fn reason(&self) -> Option<error::Reason> {
        None
    }
    fn said(&self) -> Option<String> {
        None
    }
    fn to_json(&self) -> serde_json::Value;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carry {
    Beside,
    Partial,
}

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

pub type Sample = (&'static str, serde_json::Value);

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
        watch_unit::samples(),
        whoami::samples(),
        writes::samples(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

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
