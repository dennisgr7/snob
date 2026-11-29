//! The automations kept here, their runs, and a run started now: the
//! `--json` of `snob watch automations` and `snob watch start`, and what an
//! agent is handed for `snob_automations` and `snob_automation_run`.
//! **What a run found is its data as it kept it** (`found`), read by a front
//! in its own words.

use serde::Serialize;
use serde_json::Value;

use super::schema::{
    Described, array, boolean, integer, nullable, object, object_with, string, tokens,
};
use super::{Document, json};
use crate::Epoch;
use crate::watch::schedule::Spec;

/// Every automation kept here, and a sentence for each that could not be
/// read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Automations {
    pub automations: Vec<Listed>,
    pub unreadable: Vec<String>,
}

/// One automation as it is listed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    /// Its enabled triggers' schedules, as `watch.toml` writes one.
    pub schedules: Vec<Spec>,
    /// What keeps it from running; empty when it can run.
    pub problems: Vec<String>,
    pub next: Next,
    /// Its newest runs, the newest first.
    pub runs: Vec<Run>,
}

/// When it runs next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Next {
    pub when: When,
    /// The moment, with [`When::At`] alone.
    pub at: Option<Epoch>,
}

/// Due now, at a moment, only when somebody starts it, or never.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    Now,
    At,
    ByHand,
    Never,
}

/// One run, as it stood when it was read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Run {
    pub started_at: Epoch,
    /// `null` while it runs, or when it was killed.
    pub ended_at: Option<Epoch>,
    /// Its exit token; `null` while it runs, or when it was killed.
    pub outcome: Option<String>,
    pub requests: u32,
    /// What it found, in sentences, one a line.
    pub summary: String,
    pub running: bool,
    /// What it found, as data; `null` before it ended, for a run kept before
    /// it was kept, and for a kind this build does not read.
    pub found: Option<Value>,
}

impl Document for Automations {
    const NAME: &'static str = "automations";
    fn to_json(&self) -> Value {
        json(self)
    }
}

/// A run started now, by the automation's id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Started {
    pub started: String,
}

impl Document for Started {
    const NAME: &'static str = "automation_started";
    fn to_json(&self) -> Value {
        json(self)
    }
}

/// A schedule as `watch.toml` writes it: each key only when it says
/// something.
fn schedule() -> Value {
    // Every field named: one added does not compile until it is declared.
    let _: fn(&Spec) = |Spec {
                            every: _,
                            on: _,
                            at: _,
                            months: _,
                            days: _,
                            cron: _,
                            jitter: _,
                        }| {};
    object_with(
        &[],
        &[
            ("every", string()),
            ("on", array(string())),
            ("at", array(string())),
            ("months", array(string())),
            ("days", array(string())),
            ("cron", string()),
            ("jitter", string()),
        ],
    )
}

impl Described for Automations {
    fn schema() -> Value {
        // Every field and variant named, as in `schedule`.
        let _: fn(&Automations) = |Automations {
                                       automations: _,
                                       unreadable: _,
                                   }| {};
        let _: fn(&Listed) = |Listed {
                                  id: _,
                                  name: _,
                                  schedules: _,
                                  problems: _,
                                  next: Next { when: _, at: _ },
                                  runs: _,
                              }| {};
        let _: fn(&Run) = |Run {
                               started_at: _,
                               ended_at: _,
                               outcome: _,
                               requests: _,
                               summary: _,
                               running: _,
                               found: _,
                           }| {};
        let _: fn(When) = |when| match when {
            When::Now | When::At | When::ByHand | When::Never => {}
        };
        let run = object(&[
            ("started_at", integer()),
            ("ended_at", nullable(integer())),
            ("outcome", nullable(string())),
            ("requests", integer()),
            ("summary", string()),
            ("running", boolean()),
            (
                "found",
                nullable(array(serde_json::json!({ "type": "object" }))),
            ),
        ]);
        let listed = object(&[
            ("id", string()),
            ("name", string()),
            ("schedules", array(schedule())),
            ("problems", array(string())),
            (
                "next",
                object(&[
                    (
                        "when",
                        tokens(&[When::Now, When::At, When::ByHand, When::Never]),
                    ),
                    ("at", nullable(integer())),
                ]),
            ),
            ("runs", array(run)),
        ]);
        object(&[
            ("automations", array(listed)),
            ("unreadable", array(string())),
        ])
    }
}

impl Described for Started {
    fn schema() -> Value {
        let _: fn(&Started) = |Started { started: _ }| {};
        object(&[("started", string())])
    }
}

/// `watch.toml`'s, due at a moment and run once, and one made in the app
/// that cannot run yet.
#[cfg(any(test, feature = "samples"))]
pub fn listed() -> Automations {
    Automations {
        automations: vec![
            Listed {
                id: "watch".into(),
                name: String::new(),
                schedules: vec![Spec {
                    every: Some(std::time::Duration::from_secs(6 * 3600)),
                    on: vec!["mon".into()],
                    at: vec!["09:00".into()],
                    months: vec!["jan".into()],
                    days: vec!["first mon".into()],
                    cron: None,
                    jitter: Some(std::time::Duration::from_secs(600)),
                }],
                problems: Vec::new(),
                next: Next {
                    when: When::At,
                    at: Some(Epoch::new(1_773_590_400)),
                },
                runs: vec![Run {
                    started_at: Epoch::new(1_773_568_800),
                    ended_at: Some(Epoch::new(1_773_568_860)),
                    outcome: Some("ok".into()),
                    requests: 3,
                    summary: "@someone: 2 new followers.".into(),
                    running: false,
                    found: Some(serde_json::json!([{ "kind": "cannot_run" }])),
                }],
            },
            Listed {
                id: "abcd0000".into(),
                name: "Nothing to do".into(),
                schedules: Vec::new(),
                problems: vec!["it reads nothing".into()],
                next: Next {
                    when: When::Never,
                    at: None,
                },
                runs: vec![Run {
                    started_at: Epoch::new(1_773_500_000),
                    ended_at: None,
                    outcome: None,
                    requests: 0,
                    summary: String::new(),
                    running: true,
                    found: None,
                }],
            },
        ],
        unreadable: vec!["automations/bad.json: expected value at line 1 column 1".into()],
    }
}

/// A run of an automation, started.
#[cfg(any(test, feature = "samples"))]
pub fn started() -> Started {
    Started {
        started: "abcd5678".into(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Automations::NAME, json(&listed())),
        (Started::NAME, json(&started())),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::schema;
    use super::*;

    #[test]
    fn the_automations_serialize_to_the_contract_shape() {
        insta::assert_snapshot!(
            Automations::NAME,
            serde_json::to_string_pretty(&listed().to_json()).unwrap()
        );
    }

    #[test]
    fn a_start_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Started::NAME,
            serde_json::to_string_pretty(&started().to_json()).unwrap()
        );
    }

    #[test]
    fn their_schemas_take_every_sample() {
        for (name, sample) in samples() {
            let schema = if name == Started::NAME {
                Started::schema()
            } else {
                Automations::schema()
            };
            assert_eq!(
                schema::accepts(&schema, &sample),
                Ok(()),
                "{name}: {sample}"
            );
        }
    }

    #[test]
    fn when_is_written_as_its_token() {
        for (when, token) in [
            (When::Now, "now"),
            (When::At, "at"),
            (When::ByHand, "by_hand"),
            (When::Never, "never"),
        ] {
            assert_eq!(json(&when), serde_json::json!(token));
        }
    }
}
