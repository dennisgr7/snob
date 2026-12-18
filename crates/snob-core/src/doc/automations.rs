//! The automations kept here, their runs, and a run started now: the
//! `--json` of `snob watch automations` and `snob watch start`, and what an
//! agent is handed for `snob_automations` and `snob_automation_run`.
//! **What a run found is its data as it kept it** (`found`), read by a front
//! in its own words. An automation's library (`snob watch library`) names
//! files on this computer, so it is a person's alone.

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
    /// Whether anything runs it on its schedules now: a timer, `snob watch`
    /// or the app asked within the last 30 minutes. Without one, a run due
    /// waits until snob is running.
    pub scheduler_alive: bool,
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

/// The schedules' runs started: what is due is theirs to decide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DueRuns {
    pub started: bool,
}

impl Document for DueRuns {
    const NAME: &'static str = "automations_due";
    fn to_json(&self) -> Value {
        json(self)
    }
}

/// What an automation kept of its runs: its library, the newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Library {
    pub automation: String,
    pub results: Vec<Kept>,
    /// What the library's own files weigh, and the most they may.
    pub bytes: u64,
    pub most_bytes: u64,
}

/// One result of a library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Kept {
    pub id: i64,
    /// The step that kept it.
    pub node: u32,
    pub kind: KeptKind,
    /// The account it is about, `null` for the viewer's own.
    pub account: Option<String>,
    pub at: Epoch,
    pub path: String,
    /// Whether the file is the library's own; one in a folder of the
    /// person's is never removed by it.
    pub owned: bool,
    pub bytes: u64,
    /// How many accounts a result of accounts holds.
    pub count: Option<u64>,
    /// Whether the file is still there.
    pub available: bool,
}

/// A profile picture, a post's photo or video, or the accounts a step found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeptKind {
    Picture,
    Media,
    Accounts,
}

impl Document for Library {
    const NAME: &'static str = "automation_library";
    fn to_json(&self) -> Value {
        json(self)
    }
}

/// What creating an id for, saving, or removing an automation did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "done", rename_all = "snake_case")]
pub enum AutomationEdited {
    Id { id: String },
    Saved { id: String },
    Removed { id: String, removed: bool },
}

impl Document for AutomationEdited {
    const NAME: &'static str = "automation_edited";
    fn to_json(&self) -> Value {
        json(self)
    }
}

/// What inspecting an automation, its runs, its schedule or its webhook's
/// keyring entries answered.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "checked", rename_all = "snake_case")]
pub enum AutomationInspected {
    Problems {
        problems: Vec<String>,
    },
    Runs {
        id: String,
        runs: Vec<Run>,
    },
    NextRun {
        next: Next,
    },
    SchedulerAlive {
        alive: bool,
    },
    WebhookSecrets {
        id: String,
        node: u32,
        token: bool,
        signing_key: bool,
    },
    /// What the run `run` reads now; `going` is `null` when it says
    /// nothing, which is every run that reads no list and every run ended.
    Going {
        run: i64,
        going: Option<Going>,
    },
}

/// What a run reads now: the list it walks, and how far it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Going {
    /// Whose list, as a person names the account ("@someone").
    pub subject: Option<String>,
    /// `followers` or `following`.
    pub list: Option<String>,
    /// How many accounts the walk has read.
    pub read: u64,
    /// How many the list is said to hold, when Instagram said.
    pub of: Option<u64>,
}

impl Document for AutomationInspected {
    const NAME: &'static str = "automation_inspected";
    fn to_json(&self) -> Value {
        json(self)
    }
}

impl Described for Library {
    fn schema() -> Value {
        let _: fn(&Library) = |Library {
                                   automation: _,
                                   results: _,
                                   bytes: _,
                                   most_bytes: _,
                               }| {};
        let _: fn(&Kept) = |Kept {
                                id: _,
                                node: _,
                                kind: _,
                                account: _,
                                at: _,
                                path: _,
                                owned: _,
                                bytes: _,
                                count: _,
                                available: _,
                            }| {};
        let _: fn(KeptKind) = |kind| match kind {
            KeptKind::Picture | KeptKind::Media | KeptKind::Accounts => {}
        };
        let kept = object(&[
            ("id", integer()),
            ("node", integer()),
            (
                "kind",
                tokens(&[KeptKind::Picture, KeptKind::Media, KeptKind::Accounts]),
            ),
            ("account", nullable(string())),
            ("at", integer()),
            ("path", string()),
            ("owned", boolean()),
            ("bytes", integer()),
            ("count", nullable(integer())),
            ("available", boolean()),
        ]);
        object(&[
            ("automation", string()),
            ("results", array(kept)),
            ("bytes", integer()),
            ("most_bytes", integer()),
        ])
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
                                  scheduler_alive: _,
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
            ("scheduler_alive", boolean()),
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
                scheduler_alive: true,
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
                scheduler_alive: false,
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

/// A library with a picture, a result of accounts and a post's video gone
/// from the person's folder.
#[cfg(any(test, feature = "samples"))]
pub fn library() -> Library {
    Library {
        automation: "abcd0000".into(),
        results: vec![
            Kept {
                id: 3,
                node: 2,
                kind: KeptKind::Picture,
                account: Some("someone".into()),
                at: Epoch::new(1_773_590_400),
                path: "/home/me/.local/share/snob-ig/automations/abcd0000/library/pictures/someone-0a1b2c3d4e5f.jpg".into(),
                owned: true,
                bytes: 48_213,
                count: None,
                available: true,
            },
            Kept {
                id: 2,
                node: 3,
                kind: KeptKind::Accounts,
                account: None,
                at: Epoch::new(1_773_590_400),
                path: "/home/me/.local/share/snob-ig/automations/abcd0000/library/results/3-1773590400.json".into(),
                owned: true,
                bytes: 912,
                count: Some(4),
                available: true,
            },
            Kept {
                id: 1,
                node: 4,
                kind: KeptKind::Media,
                account: Some("someone".into()),
                at: Epoch::new(1_773_500_000),
                path: "/home/me/Videos/someone-C1a2B3-1.mp4".into(),
                owned: false,
                bytes: 2_097_152,
                count: None,
                available: false,
            },
        ],
        bytes: 49_125,
        most_bytes: 524_288_000,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn edited_id() -> AutomationEdited {
    AutomationEdited::Id {
        id: "abcd5678".into(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn edited_saved() -> AutomationEdited {
    AutomationEdited::Saved {
        id: "abcd5678".into(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn edited_removed() -> AutomationEdited {
    AutomationEdited::Removed {
        id: "abcd5678".into(),
        removed: true,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn inspected_problems() -> AutomationInspected {
    AutomationInspected::Problems {
        problems: vec![crate::automation::Problem::NoAction.to_string()],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn inspected_runs() -> AutomationInspected {
    AutomationInspected::Runs {
        id: "abcd0000".into(),
        runs: vec![Run {
            started_at: Epoch::new(1_773_568_800),
            ended_at: Some(Epoch::new(1_773_568_860)),
            outcome: Some("ok".into()),
            requests: 3,
            summary: "@someone: 2 new followers.".into(),
            running: false,
            found: Some(serde_json::json!([{ "kind": "cannot_run" }])),
        }],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn inspected_next() -> AutomationInspected {
    AutomationInspected::NextRun {
        next: Next {
            when: When::At,
            at: Some(Epoch::new(1_773_590_400)),
        },
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn inspected_scheduler() -> AutomationInspected {
    AutomationInspected::SchedulerAlive { alive: true }
}

#[cfg(any(test, feature = "samples"))]
pub fn inspected_webhook_secrets() -> AutomationInspected {
    AutomationInspected::WebhookSecrets {
        id: "abcd0000".into(),
        node: 4,
        token: true,
        signing_key: false,
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn inspected_going() -> AutomationInspected {
    AutomationInspected::Going {
        run: 7,
        going: Some(Going {
            subject: Some("@someone".into()),
            list: Some("followers".into()),
            read: 1200,
            of: Some(5400),
        }),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Automations::NAME, json(&listed())),
        (Started::NAME, json(&started())),
        (Library::NAME, json(&library())),
        (AutomationEdited::NAME, json(&edited_saved())),
        ("automation_edited_id", json(&edited_id())),
        ("automation_edited_removed", json(&edited_removed())),
        (AutomationInspected::NAME, json(&inspected_problems())),
        (DueRuns::NAME, json(&DueRuns { started: true })),
        ("automation_inspected_runs", json(&inspected_runs())),
        ("automation_inspected_next", json(&inspected_next())),
        (
            "automation_inspected_scheduler",
            json(&inspected_scheduler()),
        ),
        (
            "automation_inspected_webhook_secrets",
            json(&inspected_webhook_secrets()),
        ),
        ("automation_inspected_going", json(&inspected_going())),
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
    fn a_library_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Library::NAME,
            serde_json::to_string_pretty(&library().to_json()).unwrap()
        );
    }

    #[test]
    fn an_edit_serializes_to_the_contract_shape() {
        for (name, edited) in [
            (AutomationEdited::NAME, edited_saved()),
            ("automation_edited_id", edited_id()),
            ("automation_edited_removed", edited_removed()),
        ] {
            insta::assert_snapshot!(
                name,
                serde_json::to_string_pretty(&edited.to_json()).unwrap()
            );
        }
    }

    #[test]
    fn the_schedules_started_serialize_to_the_contract_shape() {
        insta::assert_snapshot!(
            DueRuns::NAME,
            serde_json::to_string_pretty(&DueRuns { started: true }.to_json()).unwrap()
        );
    }

    #[test]
    fn an_inspection_serializes_to_the_contract_shape() {
        for (name, inspected) in [
            (AutomationInspected::NAME, inspected_problems()),
            ("automation_inspected_runs", inspected_runs()),
            ("automation_inspected_next", inspected_next()),
            ("automation_inspected_scheduler", inspected_scheduler()),
            (
                "automation_inspected_webhook_secrets",
                inspected_webhook_secrets(),
            ),
            ("automation_inspected_going", inspected_going()),
        ] {
            insta::assert_snapshot!(
                name,
                serde_json::to_string_pretty(&inspected.to_json()).unwrap()
            );
        }
    }

    #[test]
    fn their_schemas_take_every_sample() {
        for (name, sample) in [
            (Automations::NAME, json(&listed())),
            (Started::NAME, json(&started())),
            (Library::NAME, json(&library())),
        ] {
            let schema = if name == Started::NAME {
                Started::schema()
            } else if name == Library::NAME {
                Library::schema()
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
