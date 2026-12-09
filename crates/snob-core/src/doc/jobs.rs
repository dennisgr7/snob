//! A job, the jobs of an account, and a job asked to stop: the `--json` of
//! `snob jobs show`, `snob jobs list` and `snob jobs cancel`, and the job
//! `snob_job`, `snob_jobs` and `snob_job_cancel` are answered from. **What
//! the walk was asked, estimated, said and answered is its own JSON as it
//! kept it** (`arguments`, `estimate`, `progress`, `finished.output`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::estimate::Range;
use super::schema::{Described, array, boolean, integer, nullable, object, string, tokens};
use super::{Document, json};
use crate::Epoch;
use crate::outcome::Outcome;

/// How a job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Queued,
    Running,
    /// Not finished, and nobody running it.
    Lost,
    Succeeded,
    Failed,
    Canceled,
    /// It stopped as for Ctrl+C without being asked to.
    Stopped,
}

impl Status {
    pub const ALL: [Status; 7] = [
        Self::Queued,
        Self::Running,
        Self::Lost,
        Self::Succeeded,
        Self::Failed,
        Self::Canceled,
        Self::Stopped,
    ];

    /// Whether the job is over and will not change again.
    pub const fn is_over(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

/// Whether a job left whatever started it, and so outlives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Detached {
    LeftJob,
    InClientJob,
}

/// A job as it is listed: everything [`Job`] has but the estimate it was
/// started with and what its walk answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub job_id: String,
    pub status: Status,
    /// The command its walk runs, as the help names it; `null` for a walk
    /// this build does not read.
    pub command: Option<String>,
    /// Whose lists it walks, as typed; `null` for the viewer's own.
    pub account: Option<String>,
    /// The tool call it was started for, and its arguments.
    pub tool: Option<String>,
    pub arguments: Value,
    pub created_at: Epoch,
    pub started_at: Option<Epoch>,
    pub updated_at: Option<Epoch>,
    pub finished_at: Option<Epoch>,
    pub exit_number: Option<i32>,
    /// Why it ended without running, as a token.
    pub failure: Option<String>,
    pub stop_asked: bool,
    /// The newest progress line its walk wrote.
    pub progress: Option<Value>,
    pub eta_seconds: Option<Range>,
    pub detached: Option<Detached>,
    pub started_by: Option<String>,
    /// Until when a lost job may still hold the list it walked.
    pub claim_frees_at: Option<Epoch>,
}

/// What a job's walk answered, once it ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finished {
    /// Its exit, as a token.
    pub exit: String,
    pub exit_number: Option<i32>,
    /// What it printed; `null` once it is past its keeping.
    pub output: Option<Value>,
    /// The JSON error line it ended with.
    pub error: Option<Value>,
    /// The sentences it said, at most the last few thousand bytes.
    pub said: String,
    /// Where each list it answered with came from.
    pub served: Vec<Value>,
}

/// One job, whole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    #[serde(flatten)]
    pub row: Row,
    /// The dry run the walk was started with.
    pub estimate: Option<Value>,
    /// `null` until the walk has ended.
    pub finished: Option<Finished>,
}

impl Document for Job {
    const NAME: &'static str = "job";
    fn to_json(&self) -> Value {
        json(self)
    }
}

/// The jobs of an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Jobs {
    pub jobs: Vec<Row>,
}

impl Document for Jobs {
    const NAME: &'static str = "jobs";
    fn to_json(&self) -> Value {
        json(self)
    }
}

/// A background job started, or an identical walk already running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Started {
    pub job_id: String,
    pub reused: bool,
    pub detached: Option<Detached>,
}

impl Document for Started {
    const NAME: &'static str = "job_started";
    fn to_json(&self) -> Value {
        json(self)
    }
}

/// [`Job`], and what a person is told of it beside the contract.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub job: Job,
    /// One line about it.
    pub line: String,
    /// How it ended, once it has.
    pub ended: Option<String>,
    /// Whether this call asked it to stop.
    pub asked: bool,
    /// Every `served` progress line written so far, while running or ended.
    pub served: Vec<Value>,
}

impl Document for Shown {
    const NAME: &'static str = "job";
    fn to_json(&self) -> Value {
        self.job.to_json()
    }
}

/// [`Jobs`], and a line about each for a person.
#[derive(Debug, Clone, PartialEq)]
pub struct Listing {
    pub jobs: Jobs,
    pub lines: Vec<String>,
    /// Resolved target pk for each running job row, parallel to `jobs.jobs`.
    pub target_pks: Vec<Option<crate::Pk>>,
}

impl Document for Listing {
    const NAME: &'static str = "jobs";
    fn to_json(&self) -> Value {
        self.jobs.to_json()
    }
}

fn status() -> Value {
    let _: fn(Status) = |status| match status {
        Status::Queued
        | Status::Running
        | Status::Lost
        | Status::Succeeded
        | Status::Failed
        | Status::Canceled
        | Status::Stopped => {}
    };
    tokens(&Status::ALL)
}

/// Any JSON a walk kept.
fn kept() -> Value {
    serde_json::json!({})
}

/// An object a walk kept, whatever its keys.
fn any_object() -> Value {
    serde_json::json!({ "type": "object" })
}

fn row_keys() -> Vec<(&'static str, Value)> {
    // Every field named: one added does not compile until it is declared.
    let _: fn(&Row) = |Row {
                           job_id: _,
                           status: _,
                           command: _,
                           account: _,
                           tool: _,
                           arguments: _,
                           created_at: _,
                           started_at: _,
                           updated_at: _,
                           finished_at: _,
                           exit_number: _,
                           failure: _,
                           stop_asked: _,
                           progress: _,
                           eta_seconds: _,
                           detached: _,
                           started_by: _,
                           claim_frees_at: _,
                       }| {};
    let _: fn(Detached) = |detached| match detached {
        Detached::LeftJob | Detached::InClientJob => {}
    };
    vec![
        ("job_id", string()),
        ("status", status()),
        ("command", nullable(string())),
        ("account", nullable(string())),
        ("tool", nullable(string())),
        ("arguments", kept()),
        ("created_at", integer()),
        ("started_at", nullable(integer())),
        ("updated_at", nullable(integer())),
        ("finished_at", nullable(integer())),
        ("exit_number", nullable(integer())),
        ("failure", nullable(string())),
        ("stop_asked", boolean()),
        ("progress", nullable(any_object())),
        (
            "eta_seconds",
            nullable(object(&[("least", integer()), ("most", integer())])),
        ),
        (
            "detached",
            nullable(tokens(&[Detached::LeftJob, Detached::InClientJob])),
        ),
        ("started_by", nullable(string())),
        ("claim_frees_at", nullable(integer())),
    ]
}

impl Described for Job {
    fn schema() -> Value {
        let _: fn(&Job) = |Job {
                               row: _,
                               estimate: _,
                               finished: _,
                           }| {};
        let _: fn(&Finished) = |Finished {
                                    exit: _,
                                    exit_number: _,
                                    output: _,
                                    error: _,
                                    said: _,
                                    served: _,
                                }| {};
        let exits: Vec<&str> = Outcome::ALL.iter().map(|exit| exit.as_str()).collect();
        let finished = object(&[
            ("exit", tokens(&exits)),
            ("exit_number", nullable(integer())),
            ("output", kept()),
            ("error", nullable(any_object())),
            ("said", string()),
            ("served", array(kept())),
        ]);
        let mut keys = row_keys();
        keys.push(("estimate", nullable(any_object())));
        keys.push(("finished", nullable(finished)));
        object(&keys)
    }
}

impl Described for Jobs {
    fn schema() -> Value {
        let _: fn(&Jobs) = |Jobs { jobs: _ }| {};
        object(&[("jobs", array(object(&row_keys())))])
    }
}

impl Described for Started {
    fn schema() -> Value {
        let _: fn(&Started) = |Started {
                                   job_id: _,
                                   reused: _,
                                   detached: _,
                               }| {};
        object(&[
            ("job_id", string()),
            ("reused", boolean()),
            (
                "detached",
                nullable(tokens(&[Detached::LeftJob, Detached::InClientJob])),
            ),
        ])
    }
}

/// A scan walking, part way.
#[cfg(any(test, feature = "samples"))]
pub fn running() -> Row {
    Row {
        job_id: "j01M8J0AZBDAVSGDT3M3VEFJXA3".into(),
        status: Status::Running,
        command: Some("scan".into()),
        account: Some("someone".into()),
        tool: Some("snob_scan".into()),
        arguments: serde_json::json!({ "account": "someone", "mode": "refresh" }),
        created_at: Epoch::new(1_773_568_800),
        started_at: Some(Epoch::new(1_773_568_801)),
        updated_at: Some(Epoch::new(1_773_568_860)),
        finished_at: None,
        exit_number: None,
        failure: None,
        stop_asked: false,
        progress: Some(serde_json::json!({
            "progress": "page", "list": "followers", "page": 2, "accounts": 96, "of": 240,
        })),
        eta_seconds: Some(Range {
            least: 120,
            most: 300,
        }),
        detached: Some(Detached::LeftJob),
        started_by: Some("claude-code 2.1".into()),
        claim_frees_at: None,
    }
}

/// A list walked to its end, whole.
#[cfg(any(test, feature = "samples"))]
pub fn ended() -> Job {
    Job {
        row: Row {
            job_id: "j01M8J0B0C1D2E3F4G5H6J7K8M9".into(),
            status: Status::Succeeded,
            command: Some("fans".into()),
            account: None,
            tool: Some("snob_list".into()),
            arguments: serde_json::json!({ "list": "fans", "mode": "refresh" }),
            finished_at: Some(Epoch::new(1_773_569_400)),
            exit_number: Some(0),
            progress: None,
            eta_seconds: None,
            started_by: None,
            ..running()
        },
        estimate: Some(serde_json::json!({ "seconds": { "least": 60, "most": 600 } })),
        finished: Some(Finished {
            exit: "ok".into(),
            exit_number: Some(0),
            output: Some(serde_json::json!([{ "pk": 1000, "username": "user0" }])),
            error: None,
            said: "fans of the account: 1".into(),
            served: vec![serde_json::json!({ "list": "followers", "from": "walk" })],
        }),
    }
}

/// [`ended`], told to a person.
#[cfg(any(test, feature = "samples"))]
pub fn shown() -> Shown {
    Shown {
        job: ended(),
        line: "j01M8J0B0C1D2E3F4G5H6J7K8M9  succeeded  your fans, since 2026-03-15 10:00".into(),
        ended: Some("It exited ok, with 1 account.".into()),
        asked: false,
        served: Vec::new(),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn listed() -> Jobs {
    Jobs {
        jobs: vec![running(), ended().row],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn started() -> Started {
    Started {
        job_id: "j01M8J0AZBDAVSGDT3M3VEFJXA3".into(),
        reused: false,
        detached: Some(Detached::LeftJob),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    let listing = Listing {
        jobs: listed(),
        lines: Vec::new(),
        target_pks: Vec::new(),
    };
    vec![
        (Job::NAME, json(&ended())),
        ("job_shown", Shown::to_json(&shown())),
        (Jobs::NAME, json(&listed())),
        ("jobs_listing", Listing::to_json(&listing)),
        (Started::NAME, json(&started())),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::schema;
    use super::*;

    #[test]
    fn a_job_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Job::NAME,
            serde_json::to_string_pretty(&ended().to_json()).unwrap()
        );
    }

    #[test]
    fn the_jobs_serialize_to_the_contract_shape() {
        insta::assert_snapshot!(
            Jobs::NAME,
            serde_json::to_string_pretty(&listed().to_json()).unwrap()
        );
    }

    #[test]
    fn a_started_job_serializes_to_the_contract_shape() {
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
            } else if name.starts_with(Jobs::NAME) {
                Jobs::schema()
            } else {
                Job::schema()
            };
            assert_eq!(
                schema::accepts(&schema, &sample),
                Ok(()),
                "{name}: {sample}"
            );
        }
    }

    /// What a job's files are read back as is the document, key for key.
    #[test]
    fn a_job_reads_back_as_it_was_written() {
        let written = ended().to_json();
        let read: Job = serde_json::from_value(written.clone()).unwrap();
        assert_eq!(read.to_json(), written);
        assert!(written.get("estimate").is_some());
        let row = listed().to_json();
        assert!(row["jobs"][0].get("estimate").is_none());
        assert!(row["jobs"][0].get("finished").is_none());
        assert_eq!(shown().to_json(), written);
    }

    #[test]
    fn a_status_is_written_as_its_token() {
        for (status, token) in Status::ALL.iter().zip([
            "queued",
            "running",
            "lost",
            "succeeded",
            "failed",
            "canceled",
            "stopped",
        ]) {
            assert_eq!(json(status), serde_json::json!(token));
        }
    }
}
