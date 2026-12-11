//! `status`: what this computer keeps of an account and where it stands with
//! Instagram, read from files, sending nothing. The `--json` object of `snob
//! status` and what an agent is handed for `snob_status`. **Only the
//! sections asked for are keys**; with no session to report on, each of them
//! is `null` beside the `error`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::mcp::AgentKind;
use super::schema::{
    self, Described, array, boolean, integer, nullable, object, object_with, string, tokens,
};
use super::{Document, ViewerRef, json};
use crate::budget::Via;
use crate::outcome::Outcome;
use crate::session::SessionOrigin;
use crate::{Epoch, EpochMs, Pk};

/// What is kept of the account, section by section, the account this run
/// acts as, and the updater's state when it was asked for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    #[serde(flatten)]
    pub found: Found,
    /// Why nothing could be reported on.
    // contract: only when no session is stored here for the account, or it
    // was signed out here; every section asked for is then `null`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<NoSession>,
    /// The account this run acts as, whether or not it has a session.
    pub viewer: Option<ViewerRef>,
    /// The updater's state (`snob update --status --json`).
    // contract: only when it was asked for, which the command line does when
    // no section is named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<Value>,
}

/// The sections. Each is `None` when it was not asked for, and `Some(None)`
/// when it was and there is no session to read it of.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Found {
    // contract: a section not asked for is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<Option<Kept>>,
    // contract: a section not asked for is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<Option<Budget>>,
    // contract: a section not asked for is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<Option<Answers>>,
    // contract: a section not asked for is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooldown: Option<Option<Cooldown>>,
    /// The account's own lists, by kind (`followers`, `following`).
    // contract: a section not asked for is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lists: Option<Option<BTreeMap<String, List>>>,
    // contract: a section not asked for is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch: Option<Option<Monitor>>,
    // contract: a section not asked for is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<Option<Agents>>,
    // contract: a section not asked for is left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jobs: Option<Option<Jobs>>,
}

/// No session to report on: none stored, or one signed out here.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NoSession {
    #[serde(serialize_with = "super::outcome_token")]
    pub code: Outcome,
    /// A sentence for a person, which nothing may branch on.
    pub message: String,
}

/// The session stored for the account.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Kept {
    pub pk: Pk,
    pub username: Option<String>,
    pub origin: SessionOrigin,
    /// Where it is kept: `keyring` or `file`.
    pub storage: String,
    pub created_at: Epoch,
    /// When Instagram last took it.
    pub validated_at: Option<Epoch>,
}

/// What the account may send now, and when more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Budget {
    /// Requests that go now without a wait.
    pub requests_now: u32,
    pub next_request_at: Epoch,
    /// The bucket every request pays, in a row.
    pub pace: Bucket,
    /// The bucket every request pays, in a day.
    pub day: Bucket,
    /// The bucket a follow or an unfollow pays on top.
    pub writes: Bucket,
    pub next_write_at: Epoch,
    /// Accounts read off lists in the last 24 hours, and the ceiling on them.
    pub accounts_read: u64,
    pub accounts_ceiling: u64,
    pub accounts_left: u64,
}

/// One bucket of the budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Bucket {
    pub left: u32,
    pub most: u32,
    /// When the next request goes without a wait.
    pub free_at: Epoch,
}

/// How Instagram's answers went in the last 24 hours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answers {
    pub count: u32,
    /// Those that were not a 2xx.
    pub refused: u32,
    pub median_ms: Option<u64>,
    pub p95_ms: Option<u64>,
    pub slowest_ms: Option<u64>,
    /// How the last answer left: `browser` or `direct`.
    #[serde(serialize_with = "via_token")]
    pub via: Option<Via>,
    /// The last load Instagram declared, and when.
    pub load: Option<Load>,
    /// How long a step lasts at least because the latest answers were slow.
    pub slowing_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Load {
    pub value: String,
    pub at: Epoch,
}

/// Whether the account may send nothing now, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cooldown {
    pub active: bool,
    pub until: Option<Epoch>,
    /// The last cooldown written down, ended or not.
    pub last: Option<LastCooldown>,
    /// The brake on every account, if one stands.
    pub brake: Option<Brake>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastCooldown {
    pub until: Epoch,
    pub set_at: Epoch,
    /// What Instagram said, as the cooldown was started with it.
    pub reason: String,
    /// How many push-backs in a row.
    pub strikes: u32,
    /// Until when another push-back would make it longer.
    pub escalates_until: Epoch,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Brake {
    pub until: Epoch,
    /// The accounts whose push-backs braked every account.
    pub accounts: Vec<Pk>,
}

/// One of the account's own lists, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct List {
    /// When the latest complete one was taken.
    pub taken_at: Option<Epoch>,
    pub members: Option<u64>,
    /// How many the counter said when it was taken.
    pub declared: Option<u64>,
    /// Whether a walk is left to resume.
    pub resumable: bool,
    /// The counter, as last polled, and when.
    pub counter: Option<u64>,
    pub polled_at: Option<Epoch>,
}

/// The monitor's latest runs from this account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Monitor {
    pub last_runs: Vec<MonitorRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MonitorRun {
    /// The account it watched.
    pub pk: Pk,
    pub username: Option<String>,
    pub at: Epoch,
    /// How it ended (`snob_core::watch`'s tokens); `null` while unfinished.
    pub outcome: Option<String>,
    pub requests: u32,
    pub changes: u32,
}

/// What agents were told yes to through `snob mcp` in the last 24 hours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Agents {
    /// How many of the acts were writes: what the cap counts.
    pub writes: usize,
    pub acts: Vec<Act>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Act {
    pub at: Epoch,
    pub action: String,
    pub write: bool,
    /// The account it was about; a like names a reel instead.
    pub target: Target,
    pub reel: Option<Reel>,
    /// How the yes was given.
    pub via: String,
    /// The client's name and version as it declared them: not checked.
    pub client: Option<String>,
    /// Which agent, as the OAuth grant the call came in under says; `null`
    /// over standard input and output or with the key, which name none.
    pub agent: Option<AgentKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Target {
    pub pk: Option<Pk>,
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reel {
    pub code: String,
}

/// The walks left running as jobs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Jobs {
    pub running: Vec<RunningJob>,
}

/// A job as `snob jobs --json` says it, narrowed to what a status is asked
/// for: what, since when, how far, and for whom.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunningJob {
    pub job_id: String,
    pub status: String,
    /// The command it runs.
    pub command: Option<String>,
    /// Whose lists it walks; `null` for the viewer's own.
    pub account: Option<String>,
    pub created_at: Epoch,
    pub started_by: Option<String>,
    /// The walk's latest progress line, as it wrote it.
    pub progress: Option<Value>,
    /// How many seconds it has left, at least and at most.
    pub eta_seconds: Option<Eta>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Eta {
    pub least: u64,
    pub most: u64,
}

fn via_token<S: serde::Serializer>(via: &Option<Via>, serializer: S) -> Result<S::Ok, S::Error> {
    match via {
        Some(via) => serializer.serialize_str(via.as_str()),
        None => serializer.serialize_none(),
    }
}

impl Status {
    /// Nothing to report on: every section asked for (`asked`) `null`.
    pub fn no_session(
        asked: &Found,
        message: String,
        viewer: Option<ViewerRef>,
        update: Option<Value>,
    ) -> Self {
        Self {
            found: Found {
                session: asked.session.as_ref().map(|_| None),
                budget: asked.budget.as_ref().map(|_| None),
                answers: asked.answers.as_ref().map(|_| None),
                cooldown: asked.cooldown.as_ref().map(|_| None),
                lists: asked.lists.as_ref().map(|_| None),
                watch: asked.watch.as_ref().map(|_| None),
                agents: asked.agents.as_ref().map(|_| None),
                jobs: asked.jobs.as_ref().map(|_| None),
            },
            error: Some(NoSession {
                code: Outcome::NoSession,
                message,
            }),
            viewer,
            update,
        }
    }
}

impl Document for Status {
    const NAME: &'static str = "status";

    /// No session, else a cooldown when its section says one stands.
    fn outcome(&self) -> Outcome {
        if self.error.is_some() {
            return Outcome::NoSession;
        }
        match &self.found.cooldown {
            Some(Some(cooldown)) if cooldown.active => Outcome::RateLimited,
            _ => Outcome::Ok,
        }
    }

    fn to_json(&self) -> Value {
        json(self)
    }
}

/// A [`Status`], with what a person is told beside it and the contract does
/// not carry: when it was read, the cooldown as a sentence and the jobs as
/// lines. **Its outcome is the account's whatever was asked**: a cooldown is
/// `rate_limited` with its section left out too, so a script asks "may I
/// send" with any section.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub doc: Status,
    pub now: EpochMs,
    /// The cooldown the account is in, as a sentence (`the account is in
    /// cooldown until ...`).
    pub held: Option<String>,
    /// Each running job, as `snob jobs` says it in a line.
    pub jobs: Vec<String>,
}

impl Document for Report {
    const NAME: &'static str = "status";

    fn outcome(&self) -> Outcome {
        if self.doc.error.is_some() {
            Outcome::NoSession
        } else if self.held.is_some() {
            Outcome::RateLimited
        } else {
            Outcome::Ok
        }
    }

    fn to_json(&self) -> Value {
        self.doc.to_json()
    }
}

/// The updater's state, as `platform::update::report` writes it.
fn update() -> Value {
    let moment = |more: &[(&str, Value)]| {
        let mut keys = vec![("at", integer()), ("at_iso", nullable(string()))];
        keys.extend(more.iter().cloned());
        nullable(object(&keys))
    };
    object(&[
        ("current", nullable(string())),
        ("method", string()),
        ("edition", string()),
        ("enabled", boolean()),
        ("auto", string()),
        ("last_check", moment(&[])),
        ("latest", nullable(string())),
        ("available", nullable(string())),
        ("staged", moment(&[("version", string())])),
        ("applies", string()),
        ("by_hand", nullable(string())),
        ("applied", moment(&[("from", string()), ("to", string())])),
        ("error", moment(&[("message", string())])),
    ])
}

impl Described for Status {
    fn schema() -> Value {
        // Every field named: one added does not compile until it is
        // declared below.
        let _: fn(&Status) = |Status {
                                  found:
                                      Found {
                                          session: _,
                                          budget: _,
                                          answers: _,
                                          cooldown: _,
                                          lists: _,
                                          watch: _,
                                          agents: _,
                                          jobs: _,
                                      },
                                  error: _,
                                  viewer: _,
                                  update: _,
                              }| {};
        let _: fn(&Kept) = |Kept {
                                pk: _,
                                username: _,
                                origin: _,
                                storage: _,
                                created_at: _,
                                validated_at: _,
                            }| {};
        let _: fn(&Budget) = |Budget {
                                  requests_now: _,
                                  next_request_at: _,
                                  pace: _,
                                  day: _,
                                  writes: _,
                                  next_write_at: _,
                                  accounts_read: _,
                                  accounts_ceiling: _,
                                  accounts_left: _,
                              }| {};
        let _: fn(&Bucket) = |Bucket {
                                  left: _,
                                  most: _,
                                  free_at: _,
                              }| {};
        let _: fn(&Answers) = |Answers {
                                   count: _,
                                   refused: _,
                                   median_ms: _,
                                   p95_ms: _,
                                   slowest_ms: _,
                                   via: _,
                                   load: _,
                                   slowing_ms: _,
                               }| {};
        let _: fn(&Load) = |Load { value: _, at: _ }| {};
        let _: fn(&Cooldown) = |Cooldown {
                                    active: _,
                                    until: _,
                                    last: _,
                                    brake: _,
                                }| {};
        let _: fn(&LastCooldown) = |LastCooldown {
                                        until: _,
                                        set_at: _,
                                        reason: _,
                                        strikes: _,
                                        escalates_until: _,
                                    }| {};
        let _: fn(&Brake) = |Brake {
                                 until: _,
                                 accounts: _,
                             }| {};
        let _: fn(&List) = |List {
                                taken_at: _,
                                members: _,
                                declared: _,
                                resumable: _,
                                counter: _,
                                polled_at: _,
                            }| {};
        let _: fn(&Monitor) = |Monitor { last_runs: _ }| {};
        let _: fn(&MonitorRun) = |MonitorRun {
                                      pk: _,
                                      username: _,
                                      at: _,
                                      outcome: _,
                                      requests: _,
                                      changes: _,
                                  }| {};
        let _: fn(&Agents) = |Agents { writes: _, acts: _ }| {};
        let _: fn(&Act) = |Act {
                               at: _,
                               action: _,
                               write: _,
                               target: Target { pk: _, username: _ },
                               reel: _,
                               via: _,
                               client: _,
                               agent: _,
                           }| {};
        let _: fn(&Reel) = |Reel { code: _ }| {};
        let _: fn(&Jobs) = |Jobs { running: _ }| {};
        let _: fn(&RunningJob) = |RunningJob {
                                      job_id: _,
                                      status: _,
                                      command: _,
                                      account: _,
                                      created_at: _,
                                      started_by: _,
                                      progress: _,
                                      eta_seconds: _,
                                  }| {};
        let _: fn(&Eta) = |Eta { least: _, most: _ }| {};
        let _: fn(SessionOrigin) = |origin| match origin {
            SessionOrigin::Browser | SessionOrigin::Paste => {}
        };
        let _: fn(Via) = |via| match via {
            Via::Browser | Via::Direct => {}
        };
        let moment = integer;
        let bucket = || {
            object(&[
                ("left", integer()),
                ("most", integer()),
                ("free_at", moment()),
            ])
        };
        let section = nullable;
        object_with(
            &[("viewer", nullable(schema::viewer()))],
            &[
                (
                    "session",
                    section(object(&[
                        ("pk", integer()),
                        ("username", nullable(string())),
                        (
                            "origin",
                            tokens(&[SessionOrigin::Browser, SessionOrigin::Paste]),
                        ),
                        ("storage", string()),
                        ("created_at", moment()),
                        ("validated_at", nullable(moment())),
                    ])),
                ),
                (
                    "budget",
                    section(object(&[
                        ("requests_now", integer()),
                        ("next_request_at", moment()),
                        ("pace", bucket()),
                        ("day", bucket()),
                        ("writes", bucket()),
                        ("next_write_at", moment()),
                        ("accounts_read", integer()),
                        ("accounts_ceiling", integer()),
                        ("accounts_left", integer()),
                    ])),
                ),
                (
                    "answers",
                    section(object(&[
                        ("count", integer()),
                        ("refused", integer()),
                        ("median_ms", nullable(integer())),
                        ("p95_ms", nullable(integer())),
                        ("slowest_ms", nullable(integer())),
                        (
                            "via",
                            nullable(tokens(&[Via::Browser, Via::Direct].map(Via::as_str))),
                        ),
                        (
                            "load",
                            nullable(object(&[("value", string()), ("at", moment())])),
                        ),
                        ("slowing_ms", nullable(integer())),
                    ])),
                ),
                (
                    "cooldown",
                    section(object(&[
                        ("active", boolean()),
                        ("until", nullable(moment())),
                        (
                            "last",
                            nullable(object(&[
                                ("until", moment()),
                                ("set_at", moment()),
                                ("reason", string()),
                                ("strikes", integer()),
                                ("escalates_until", moment()),
                            ])),
                        ),
                        (
                            "brake",
                            nullable(object(&[
                                ("until", moment()),
                                ("accounts", array(integer())),
                            ])),
                        ),
                    ])),
                ),
                (
                    "lists",
                    section(serde_json::json!({
                        "type": "object",
                        "additionalProperties": object(&[
                            ("taken_at", nullable(moment())),
                            ("members", nullable(integer())),
                            ("declared", nullable(integer())),
                            ("resumable", boolean()),
                            ("counter", nullable(integer())),
                            ("polled_at", nullable(moment())),
                        ]),
                    })),
                ),
                (
                    "watch",
                    section(object(&[(
                        "last_runs",
                        array(object(&[
                            ("pk", integer()),
                            ("username", nullable(string())),
                            ("at", moment()),
                            ("outcome", nullable(string())),
                            ("requests", integer()),
                            ("changes", integer()),
                        ])),
                    )])),
                ),
                (
                    "agents",
                    section(object(&[
                        ("writes", integer()),
                        (
                            "acts",
                            array(object(&[
                                ("at", moment()),
                                ("action", string()),
                                ("write", boolean()),
                                (
                                    "target",
                                    object(&[
                                        ("pk", nullable(integer())),
                                        ("username", nullable(string())),
                                    ]),
                                ),
                                ("reel", nullable(object(&[("code", string())]))),
                                ("via", string()),
                                ("client", nullable(string())),
                                ("agent", nullable(tokens(&AgentKind::ALL))),
                            ])),
                        ),
                    ])),
                ),
                (
                    "jobs",
                    section(object(&[(
                        "running",
                        array(object(&[
                            ("job_id", string()),
                            ("status", string()),
                            ("command", nullable(string())),
                            ("account", nullable(string())),
                            ("created_at", moment()),
                            ("started_by", nullable(string())),
                            ("progress", serde_json::json!({})),
                            (
                                "eta_seconds",
                                nullable(object(&[("least", integer()), ("most", integer())])),
                            ),
                        ])),
                    )])),
                ),
                (
                    "error",
                    object(&[
                        ("code", tokens(&[Outcome::NoSession.as_str()])),
                        ("message", string()),
                    ]),
                ),
                ("update", update()),
            ],
        )
    }
}

/// Every section, as `snob status` asked for none.
#[cfg(any(test, feature = "samples"))]
pub fn populated_sections() -> Found {
    let acts = vec![Act {
        at: Epoch::new(1_773_575_700),
        action: "unfollow".into(),
        write: true,
        target: Target {
            pk: Some(Pk::new(7)),
            username: Some("someone".into()),
        },
        reel: None,
        via: "form".into(),
        client: Some("claude".into()),
        agent: Some(AgentKind::Claude),
    }];
    let running = vec![RunningJob {
        job_id: "j0123456789ABCDEFGHJKMNPQRS".into(),
        status: "running".into(),
        command: Some("followers".into()),
        account: Some("someone".into()),
        created_at: Epoch::new(1_773_575_940),
        started_by: Some("claude".into()),
        progress: Some(serde_json::json!({
            "event": "page",
            "list": "followers",
            "page": 3,
            "accounts": 36,
            "of": 120,
            "sitting": 3,
            "at": 1_773_575_990_000_i64,
        })),
        eta_seconds: Some(Eta { least: 7, most: 22 }),
    }];
    Found {
        session: Some(Some(Kept {
            pk: Pk::new(42),
            username: Some("me".into()),
            origin: SessionOrigin::Paste,
            storage: "keyring".into(),
            created_at: Epoch::new(1_773_489_600),
            validated_at: Some(Epoch::new(1_773_570_000)),
        })),
        budget: Some(Some(Budget {
            requests_now: 19,
            next_request_at: Epoch::new(1_773_576_045),
            pace: Bucket {
                left: 19,
                most: 20,
                free_at: Epoch::new(1_773_576_004),
            },
            day: Bucket {
                left: 1_980,
                most: 2_000,
                free_at: Epoch::new(1_773_576_045),
            },
            writes: Bucket {
                left: 2,
                most: 3,
                free_at: Epoch::new(1_773_576_900),
            },
            next_write_at: Epoch::new(1_773_576_900),
            accounts_read: 120,
            accounts_ceiling: 1_000,
            accounts_left: 880,
        })),
        answers: Some(Some(Answers {
            count: 15,
            refused: 1,
            median_ms: Some(250),
            p95_ms: Some(900),
            slowest_ms: Some(1_400),
            via: Some(Via::Browser),
            load: Some(Load {
                value: "1/1".into(),
                at: Epoch::new(1_773_575_940),
            }),
            slowing_ms: Some(500),
        })),
        cooldown: Some(Some(Cooldown {
            active: true,
            until: Some(Epoch::new(1_773_579_600)),
            last: Some(LastCooldown {
                until: Epoch::new(1_773_579_600),
                set_at: Epoch::new(1_773_572_400),
                reason: "rate_limit".into(),
                strikes: 1,
                escalates_until: Epoch::new(1_773_658_800),
            }),
            brake: Some(Brake {
                until: Epoch::new(1_773_579_600),
                accounts: vec![Pk::new(42), Pk::new(99)],
            }),
        })),
        lists: Some(Some(BTreeMap::from([(
            "followers".to_string(),
            List {
                taken_at: Some(Epoch::new(1_773_570_120)),
                members: Some(244),
                declared: Some(245),
                resumable: true,
                counter: Some(245),
                polled_at: Some(Epoch::new(1_773_575_000)),
            },
        )]))),
        watch: Some(Some(Monitor {
            last_runs: vec![MonitorRun {
                pk: Pk::new(7),
                username: Some("someone".into()),
                at: Epoch::new(1_773_572_000),
                outcome: Some("ok".into()),
                requests: 4,
                changes: 2,
            }],
        })),
        agents: Some(Some(Agents { writes: 1, acts })),
        jobs: Some(Some(Jobs { running })),
    }
}

#[cfg(any(test, feature = "samples"))]
fn viewer() -> ViewerRef {
    ViewerRef {
        pk: Pk::new(42),
        username: Some("me".into()),
    }
}

/// The updater's state, as a machine that installed with a script and has
/// not checked yet says it.
#[cfg(any(test, feature = "samples"))]
pub fn an_update() -> Value {
    serde_json::json!({
        "current": "0.9.0",
        "method": "script",
        "edition": "cli",
        "enabled": true,
        "auto": "apply",
        "last_check": { "at": 1_773_570_000, "at_iso": "2026-03-15T10:20:00Z" },
        "latest": "0.9.1",
        "available": "0.9.1",
        "staged": null,
        "applies": "next_cold_start",
        "by_hand": "snob update",
        "applied": null,
        "error": null,
    })
}

/// Every section of an account in a cooldown, as the command line and an
/// agent are handed it.
#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Status {
    Status {
        found: populated_sections(),
        error: None,
        viewer: Some(viewer()),
        update: Some(an_update()),
    }
}

/// Nobody signed in here: every section `null`, beside why.
#[cfg(any(test, feature = "samples"))]
pub fn nobody() -> Status {
    Status::no_session(
        &populated_sections(),
        "no session is stored on this computer".into(),
        None,
        Some(an_update()),
    )
}

/// [`populated`], with what a person is told beside it.
#[cfg(any(test, feature = "samples"))]
pub fn reported() -> Report {
    Report {
        doc: populated(),
        now: EpochMs::new(1_773_576_000_000),
        held: Some("the account is in cooldown until 2026-03-15 13:00".into()),
        jobs: vec!["j0123456789ABCDEFGHJKMNPQRS running: followers of @someone".into()],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Status::NAME, json(&populated())),
        ("status_no_session", json(&nobody())),
        ("status_reported", Report::to_json(&reported())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sections of `snob status --json` with none named, **byte for
    /// byte as the command line printed them** before the document was
    /// the engine's (the snapshot moved here unchanged).
    #[test]
    fn a_populated_status_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            serde_json::to_string_pretty(&json(&populated_sections())).unwrap()
        );
    }

    #[test]
    fn no_session_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            "status_no_session",
            serde_json::to_string_pretty(&nobody().to_json()).unwrap()
        );
    }

    #[test]
    fn its_schema_takes_every_sample() {
        for (_, sample) in samples() {
            assert_eq!(
                schema::accepts(&Status::schema(), &sample),
                Ok(()),
                "{sample}"
            );
        }
    }

    /// Only the sections asked for are keys, and with no session each of
    /// them is null beside the error.
    #[test]
    fn only_the_sections_asked_for_are_keys() {
        let asked = Found {
            budget: Some(None),
            jobs: Some(None),
            ..Found::default()
        };
        let none = Status::no_session(&asked, "signed out".into(), None, None).to_json();
        assert_eq!(
            none,
            serde_json::json!({
                "budget": null,
                "jobs": null,
                "error": { "code": "no_session", "message": "signed out" },
                "viewer": null,
            })
        );
        let mut some = populated();
        some.found = Found {
            budget: populated_sections().budget,
            ..Found::default()
        };
        some.update = None;
        let keys: Vec<String> = some
            .to_json()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(keys, ["budget", "viewer"]);
    }

    /// A cooldown is the outcome whatever was asked, as the report knows it.
    #[test]
    fn a_cooldown_is_the_outcome_whatever_was_asked() {
        assert_eq!(populated().outcome(), Outcome::RateLimited);
        assert_eq!(nobody().outcome(), Outcome::NoSession);
        let mut budget_only = reported();
        budget_only.doc.found.cooldown = None;
        assert_eq!(budget_only.doc.outcome(), Outcome::Ok);
        assert_eq!(budget_only.outcome(), Outcome::RateLimited);
        budget_only.held = None;
        assert_eq!(budget_only.outcome(), Outcome::Ok);
        assert_eq!(reported().to_json(), populated().to_json());
    }
}
