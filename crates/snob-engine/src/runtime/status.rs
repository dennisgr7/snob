//! What `status` reports of an account: everything stored for it (session,
//! budget, cooldown, lists, monitor runs, answers, agent acts, active jobs,
//! and the updater's state), read without sending anything to Instagram, and
//! **its document, built once here** for every front (`report`).

use std::time::Duration;

use crate::runtime::app::Viewer;
use crate::store::db::answers::{self, AnswersDay};
use crate::store::db::rate_budget::{BucketState, BudgetState};
use crate::store::db::{accounts, mcp_acts, snapshots, users, watch as watch_store};
use crate::store::paths::{AccountPaths, AppPaths};
use crate::store::secrets::SecretStore;
use anyhow::Result;
use snob_core::doc::ViewerRef;
use snob_core::doc::status as doc;
use snob_core::model::{ListKind, printable};
use snob_core::{Epoch, EpochMs};

/// Which sections of `snob status` a caller asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Sections {
    pub session: bool,
    pub budget: bool,
    pub answers: bool,
    pub cooldown: bool,
    pub lists: bool,
    pub watch: bool,
    pub agents: bool,
    pub jobs: bool,
}

impl Sections {
    /// Every section included.
    pub const fn all() -> Self {
        Self {
            session: true,
            budget: true,
            answers: true,
            cooldown: true,
            lists: true,
            watch: true,
            agents: true,
            jobs: true,
        }
    }

    /// No section, for a caller to name the ones it wants.
    pub const fn none() -> Self {
        Self {
            session: false,
            budget: false,
            answers: false,
            cooldown: false,
            lists: false,
            watch: false,
            agents: false,
            jobs: false,
        }
    }

    /// Whether at least one section is selected.
    pub const fn any(&self) -> bool {
        self.session
            || self.budget
            || self.answers
            || self.cooldown
            || self.lists
            || self.watch
            || self.agents
            || self.jobs
    }

    /// The JSON keys of the sections selected, in the order they appear.
    pub fn names(&self) -> Vec<&'static str> {
        [
            (self.session, "session"),
            (self.budget, "budget"),
            (self.answers, "answers"),
            (self.cooldown, "cooldown"),
            (self.lists, "lists"),
            (self.watch, "watch"),
            (self.agents, "agents"),
            (self.jobs, "jobs"),
        ]
        .into_iter()
        .filter_map(|(shown, name)| shown.then_some(name))
        .collect()
    }
}

/// The answers of the day, and how much longer than its shortest the next
/// step would be for them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Answered {
    day: AnswersDay,
    slowing: Option<Duration>,
}

/// The floor slow answers put under a step, when it is longer than the
/// shortest step the pace draws: only then does it lengthen any.
fn slowing(floor: Option<Duration>) -> Option<Duration> {
    let shortest = Duration::from_millis(snob_ig::pace::STEP_MS.0);
    floor.filter(|floor| *floor > shortest)
}

/// One of the account's own lists, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredList {
    kind: ListKind,
    latest: Option<snapshots::Snapshot>,
    resumable: bool,
    counter: Option<u64>,
    polled_at: Option<Epoch>,
}

/// Everything read for the account's status, ready for [`reported`].
#[derive(Debug)]
struct Snapshot {
    sections: Sections,
    session: snob_core::session::Session,
    storage: &'static str,
    budget: BudgetState,
    answered: Answered,
    held: Option<EpochMs>,
    braked: Vec<String>,
    lists: Vec<StoredList>,
    runs: Vec<(watch_store::Run, Option<String>)>,
    acts: Vec<mcp_acts::Act>,
    jobs: Vec<crate::automation::jobs::Seen>,
    now: EpochMs,
    update: Option<serde_json::Value>,
}

impl Snapshot {
    /// How many of the acts were writes (follows, unfollows and likes): what
    /// the cap counts.
    fn agent_writes(&self) -> usize {
        self.acts.iter().filter(|act| act.is_write()).count()
    }
}

/// What reading an account's status produced.
#[derive(Debug)]
enum Status {
    /// No usable session is stored here (either missing or signed out on this computer).
    NoSession {
        why: &'static str,
        update: Option<serde_json::Value>,
    },
    /// A usable session and the requested sections.
    Ready(Box<Snapshot>),
}

/// Reads the status snapshot for `account` at `now`.
fn read_at(
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
    sections: Sections,
    include_update: bool,
    sandboxed: bool,
    now: EpochMs,
) -> Result<Status> {
    let update = include_update.then(|| crate::platform::update::report(paths, sandboxed));
    // Where the session was found, not where this run would put a new one:
    // on a machine with no keyring, `login` fell back to the file, and every
    // later run reads it from there.
    let located = match account {
        Some(account) => secrets.session_of(account).load_located()?,
        None => None,
    };
    let (Some((session, storage)), Some(account)) = (located, account) else {
        return Ok(Status::NoSession {
            why: "no session is stored on this computer",
            update,
        });
    };
    // A session this computer no longer sends as is no session to report on
    // either, and is said as what it is: every command refuses it at its
    // start (`App::open`), with the same code.
    if crate::browser::owner::signed_out(paths, &session) {
        return Ok(Status::NoSession {
            why: crate::runtime::sentences::SIGNED_OUT_HERE,
            update,
        });
    }

    // An account that has never sent anything has no database, and its
    // budget is at rest: read over an empty one rather than making its file.
    let (store, budget) = crate::runtime::app::standing(account, now)?;
    // Named as every run names the cooldown it is held by (`App::held`).
    let (held, braked) = match crate::runtime::app::held_in(&budget, account, now) {
        Some(held) => (Some(held.until_ms), held.braked),
        None => (None, Vec::new()),
    };

    let pk = account.pk();
    let mut lists = Vec::new();
    if sections.lists {
        let counters = accounts::find(store.conn(), pk)?;
        for kind in [ListKind::Followers, ListKind::Following] {
            lists.push(StoredList {
                kind,
                latest: snapshots::latest_complete(store.conn(), pk, kind)?,
                resumable: snapshots::is_resumable(store.conn(), pk, kind)?,
                counter: counters.as_ref().and_then(|c| c.counter(kind)),
                polled_at: counters.as_ref().and_then(|c| c.polled_at),
            });
        }
    }
    let mut runs = Vec::new();
    if sections.watch {
        for run in watch_store::last_runs(store.conn())? {
            let name = users::name(store.conn(), run.account_pk)?;
            runs.push((run, name));
        }
    }

    // How long Instagram's answers took, and the floor the pace would put
    // under the next step from the latest of them (`Pacer::slowed`).
    let answered = if sections.answers {
        let rule = snob_ig::pace::Pace::default().slow;
        let recent = answers::recent_waits(store.conn(), rule.since(now), rule.samples)?;
        Answered {
            day: answers::last_day(store.conn(), now)?,
            slowing: slowing(rule.floor(&recent)),
        }
    } else {
        Answered::default()
    };

    // What agents were told yes to, through `snob mcp`: the day the cap on
    // their writes counts.
    let acts = if sections.agents {
        mcp_acts::last_day(store.conn(), now)?
    } else {
        Vec::new()
    };
    // The walks agents left running, read from their files and their locks,
    // which asking does not write (`crate::automation::jobs::look`).
    let jobs = if sections.jobs {
        crate::automation::jobs::all(account, now.get())?
            .into_iter()
            .filter(|seen| !seen.status.finished())
            .collect()
    } else {
        Vec::new()
    };

    Ok(Status::Ready(Box::new(Snapshot {
        sections,
        session,
        storage: storage.as_str(),
        budget,
        answered,
        held,
        braked,
        lists,
        runs,
        acts,
        jobs,
        now,
        update,
    })))
}

/// **The status every front reports**: reads `account`, the account
/// `viewer` resolved to, as its document, with the updater's state when
/// `include_update` and every section of `sections`. A sandbox's run
/// (`AppPaths::is_a_sandbox`) is told it never updates itself.
pub fn report(
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
    viewer: Option<&Viewer>,
    sections: Sections,
    include_update: bool,
) -> Result<doc::Report> {
    let now = snob_core::clock::now_ms();
    let read = read_at(
        secrets,
        paths,
        account,
        sections,
        include_update,
        paths.is_a_sandbox(),
        now,
    )?;
    Ok(match read {
        Status::NoSession { why, update } => doc::Report {
            doc: doc::Status::no_session(
                &asked(sections),
                why.to_string(),
                reference(viewer),
                update,
            ),
            now,
            held: None,
            jobs: Vec::new(),
        },
        Status::Ready(snapshot) => reported(&snapshot, viewer),
    })
}

/// The document of what was read, as `viewer`.
fn reported(snapshot: &Snapshot, viewer: Option<&Viewer>) -> doc::Report {
    let held = snapshot.held.map(|until_ms| {
        crate::runtime::sentences::held_until(&crate::runtime::app::Held {
            until_ms,
            braked: snapshot.braked.clone(),
        })
    });
    let jobs = snapshot
        .jobs
        .iter()
        .map(|seen| crate::automation::jobs::show::line(seen, snapshot.now.get(), JOB_READER))
        .collect();
    doc::Report {
        doc: doc::Status {
            found: found(snapshot),
            error: None,
            viewer: reference(viewer),
            update: snapshot.update.clone(),
        },
        now: snapshot.now,
        held,
        jobs,
    }
}

/// What an agent is told of the updater (rule 9): `by_hand` never names a
/// path on this computer, so a `.deb` staged here is named by the command
/// that installs it (`snob update`) and not by its file, and `error.message`
/// never carries a path from a failed check or install.
pub fn for_an_agent(report: &mut doc::Report) {
    let Some(update) = report.doc.update.as_mut() else {
        return;
    };
    if update
        .get("by_hand")
        .is_some_and(serde_json::Value::is_string)
    {
        update["by_hand"] = crate::platform::update::how::this_binary()
            .by_hand(None)
            .into();
    }
    if let Some(error) = update
        .get_mut("error")
        .and_then(serde_json::Value::as_object_mut)
        && error
            .get("message")
            .is_some_and(serde_json::Value::is_string)
    {
        error.insert(
            "message".into(),
            "the last update failed; run \"snob update --status\" in a terminal for details".into(),
        );
    }
}

/// **The one reader of a job's stored line** for a status, on every front:
/// the engine's own, which needs no command line's grammar.
const JOB_READER: crate::automation::jobs::Check = crate::automation::jobs::line::read;

fn reference(viewer: Option<&Viewer>) -> Option<ViewerRef> {
    viewer.map(|viewer| ViewerRef {
        pk: viewer.pk,
        username: viewer.safe_username(),
    })
}

/// The sections asked for, each with nothing in it: the keys a status
/// without a session answers (`doc::Status::no_session`).
fn asked(sections: Sections) -> doc::Found {
    doc::Found {
        session: sections.session.then_some(None),
        budget: sections.budget.then_some(None),
        answers: sections.answers.then_some(None),
        cooldown: sections.cooldown.then_some(None),
        lists: sections.lists.then_some(None),
        watch: sections.watch.then_some(None),
        agents: sections.agents.then_some(None),
        jobs: sections.jobs.then_some(None),
    }
}

/// Each section asked for, as the document says it: every value a stable
/// token or a number, moments in seconds, as `whoami` gives them, and a
/// moment that means "not before" rounded up.
fn found(snapshot: &Snapshot) -> doc::Found {
    let asked = snapshot.sections;
    doc::Found {
        session: asked.session.then(|| Some(kept(snapshot))),
        budget: asked.budget.then(|| Some(budget(&snapshot.budget))),
        answers: asked.answers.then(|| Some(answers(&snapshot.answered))),
        cooldown: asked.cooldown.then(|| Some(cooldown(snapshot))),
        lists: asked.lists.then(|| {
            Some(
                snapshot
                    .lists
                    .iter()
                    .map(|list| (list.kind.as_str().to_string(), stored(list)))
                    .collect(),
            )
        }),
        watch: asked.watch.then(|| {
            Some(doc::Monitor {
                last_runs: snapshot.runs.iter().map(monitored).collect(),
            })
        }),
        agents: asked.agents.then(|| {
            Some(doc::Agents {
                writes: snapshot.agent_writes(),
                acts: snapshot.acts.iter().map(told_yes).collect(),
            })
        }),
        jobs: asked.jobs.then(|| {
            Some(doc::Jobs {
                running: snapshot
                    .jobs
                    .iter()
                    .map(|seen| running(seen, snapshot.now))
                    .collect(),
            })
        }),
    }
}

fn kept(snapshot: &Snapshot) -> doc::Kept {
    let session = &snapshot.session;
    doc::Kept {
        pk: session.ds_user_id,
        username: session.username.clone(),
        origin: session.origin,
        storage: snapshot.storage.to_string(),
        created_at: session.created_at,
        validated_at: session.validated_at,
    }
}

fn budget(budget: &BudgetState) -> doc::Budget {
    let bucket = |bucket: &BucketState| doc::Bucket {
        left: bucket.left,
        most: bucket.most,
        free_at: bucket.free_at.to_epoch_not_before(),
    };
    doc::Budget {
        requests_now: budget.requests_now(),
        next_request_at: budget.next_request_at().to_epoch_not_before(),
        pace: bucket(&budget.pace),
        day: bucket(&budget.daily),
        writes: bucket(&budget.writes),
        next_write_at: budget.next_write_at.to_epoch_not_before(),
        accounts_read: budget.accounts_read,
        accounts_ceiling: budget.accounts_ceiling,
        accounts_left: budget.accounts_left(),
    }
}

fn answers(answered: &Answered) -> doc::Answers {
    let day = &answered.day;
    let ms = |wait: Option<Duration>| wait.map(|wait| wait.as_millis() as u64);
    doc::Answers {
        count: day.answers,
        refused: day.refused,
        median_ms: ms(day.median),
        p95_ms: ms(day.p95),
        slowest_ms: ms(day.slowest),
        via: day.via,
        load: day.load.as_ref().map(|(value, at)| doc::Load {
            value: printable(value),
            at: at.to_epoch(),
        }),
        slowing_ms: ms(answered.slowing),
    }
}

fn cooldown(snapshot: &Snapshot) -> doc::Cooldown {
    let budget = &snapshot.budget;
    doc::Cooldown {
        active: snapshot.held.is_some(),
        until: snapshot.held.map(EpochMs::to_epoch_not_before),
        last: budget.last_cooldown.as_ref().map(|last| doc::LastCooldown {
            until: last.until.to_epoch_not_before(),
            set_at: last.set_at.to_epoch(),
            reason: last.reason.clone(),
            strikes: last.strikes,
            escalates_until: last.escalates_until().to_epoch_not_before(),
        }),
        brake: budget.brake.as_ref().map(|brake| doc::Brake {
            until: brake.until.to_epoch_not_before(),
            accounts: brake.accounts.clone(),
        }),
    }
}

fn stored(list: &StoredList) -> doc::List {
    let latest = list.latest.as_ref();
    doc::List {
        taken_at: latest.and_then(|latest| latest.taken_at),
        members: latest.map(|latest| latest.member_count),
        declared: latest.and_then(|latest| latest.declared_count),
        resumable: list.resumable,
        counter: list.counter,
        polled_at: list.polled_at,
    }
}

fn monitored((run, name): &(watch_store::Run, Option<String>)) -> doc::MonitorRun {
    doc::MonitorRun {
        pk: run.account_pk,
        // Through `printable`, as every name somebody else chose is before
        // it reaches a JSON reader.
        username: name.as_deref().map(printable),
        at: run.started_at,
        outcome: run
            .outcome
            .as_ref()
            .map(|outcome| outcome.as_str().to_string()),
        requests: run.requests,
        changes: run.changes,
    }
}

/// One act an agent was told yes to. The name is the one the agent's call
/// gave, as the server checked it, and the client is the server's reduction
/// of what the client said; both through `printable` all the same.
fn told_yes(act: &mcp_acts::Act) -> doc::Act {
    // A like names its reel by its code, never an account.
    let code = reel_of(act);
    doc::Act {
        at: act.at.to_epoch(),
        action: act.action.clone(),
        write: act.is_write(),
        target: doc::Target {
            pk: act.target_pk,
            username: match code {
                Some(_) => None,
                None => act.target_name.as_deref().map(printable),
            },
        },
        reel: code.map(|code| doc::Reel {
            code: printable(code),
        }),
        via: act.via.clone(),
        client: act.client.as_deref().map(printable),
    }
}

/// The code of the reel an act liked or unliked, which `target_name` holds
/// for those acts alone.
fn reel_of(act: &mcp_acts::Act) -> Option<&str> {
    matches!(act.action.as_str(), "like" | "unlike")
        .then_some(act.target_name.as_deref())
        .flatten()
}

/// What `snob jobs --json` says of a job (`jobs::show::record`), narrowed to
/// what a status is asked for, read with the same helpers.
fn running(seen: &crate::automation::jobs::Seen, now: EpochMs) -> doc::RunningJob {
    use crate::automation::jobs::show;
    let job = seen.job.as_ref();
    let checked = job.and_then(|job| JOB_READER(&job.argv).ok());
    let progress = show::newest_progress(&seen.dir);
    let eta = show::eta(
        seen,
        progress.as_ref(),
        &show::served_lists(&seen.dir),
        now.get(),
        JOB_READER,
    );
    doc::RunningJob {
        job_id: seen.id.as_str().to_string(),
        status: seen.status.as_str().to_string(),
        command: checked.as_ref().map(|walk| walk.command.to_string()),
        account: checked
            .as_ref()
            .and_then(|walk| walk.target.as_deref())
            .map(printable),
        created_at: EpochMs::new(seen.created_at()).to_epoch(),
        started_by: job.and_then(|job| job.started_by.as_deref()).map(printable),
        progress,
        eta_seconds: eta.map(|(least, most)| doc::Eta { least, most }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Pk;
    use snob_core::doc::schema::Described;
    use snob_core::doc::{Document, json};
    use snob_core::session::{Session, SessionOrigin};
    use snob_core::watch::RunOutcome;

    #[test]
    fn slowing_only_keeps_floors_above_the_shortest_step() {
        assert_eq!(slowing(Some(Duration::from_millis(900))), None);
        assert_eq!(
            slowing(Some(Duration::from_millis(6_400))),
            Some(Duration::from_millis(6_400))
        );
    }

    #[test]
    fn missing_and_signed_out_sessions_report_no_session() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-status-{}", std::process::id()));
        let now = snob_core::clock::now_ms();

        let status = read_at(&secrets, &paths, None, Sections::all(), true, true, now).unwrap();
        match status {
            Status::NoSession { why, update } => {
                assert_eq!(why, "no session is stored on this computer");
                assert!(update.is_some());
            }
            Status::Ready(_) => panic!("expected NoSession"),
        }

        let account = paths.account(Pk::new(42));
        let session =
            Session::from_sessionid("42%3Aabc%3A1", "Mozilla/5.0", SessionOrigin::Paste).unwrap();
        secrets.session_of(&account).save(&session).unwrap();
        // Saved without `admit_session` => signed out on this computer.
        let status = read_at(
            &secrets,
            &paths,
            Some(&account),
            Sections::all(),
            false,
            true,
            now,
        )
        .unwrap();
        match status {
            Status::NoSession { why, update } => {
                assert_eq!(why, crate::runtime::sentences::SIGNED_OUT_HERE);
                assert!(update.is_none());
            }
            Status::Ready(_) => panic!("expected NoSession for signed out session"),
        }

        account.admit_session(session.created_at).unwrap();
        let status = read_at(
            &secrets,
            &paths,
            Some(&account),
            Sections::all(),
            true,
            true,
            now,
        )
        .unwrap();
        match status {
            Status::Ready(snapshot) => {
                assert_eq!(snapshot.session.ds_user_id, Pk::new(42));
                assert_eq!(snapshot.storage, "file");
                assert_eq!(snapshot.lists.len(), 2);
                assert!(snapshot.update.is_some());
            }
            Status::NoSession { .. } => panic!("expected Ready"),
        }
        secrets.session_of(&account).delete().unwrap();
    }

    /// A `.deb` staged on this computer is named to an agent by the command,
    /// never by its file; whatever else the updater said is as it was.
    #[test]
    fn an_agent_is_told_how_to_update_by_hand_without_a_path() {
        let mut report = doc::reported();
        let update = report.doc.update.as_mut().unwrap();
        update["by_hand"] = "sudo apt install /home/someone/.cache/snob/snob.deb".into();
        let before = report.doc.update.clone().unwrap();
        for_an_agent(&mut report);
        let after = report.doc.update.clone().unwrap();
        assert_eq!(
            after["by_hand"],
            serde_json::json!(crate::platform::update::how::this_binary().by_hand(None))
        );
        assert!(!after.to_string().contains("/home/"), "{after}");
        let mut rest = after.clone();
        rest["by_hand"] = before["by_hand"].clone();
        assert_eq!(rest, before, "nothing else changes");

        let mut nothing_to_install = doc::reported();
        nothing_to_install.doc.update.as_mut().unwrap()["by_hand"] = serde_json::Value::Null;
        let unchanged = nothing_to_install.doc.update.clone();
        for_an_agent(&mut nothing_to_install);
        assert_eq!(nothing_to_install.doc.update, unchanged);

        let mut failed = doc::reported();
        failed.doc.update.as_mut().unwrap()["error"] = serde_json::json!({
            "at": 1_773_576_000,
            "at_iso": "2026-03-15T12:00:00Z",
            "message": "could not write /home/someone/.cache/snob/snob.deb: permission denied",
        });
        for_an_agent(&mut failed);
        let error = &failed.doc.update.as_ref().unwrap()["error"];
        assert_eq!(error["at"], 1_773_576_000);
        assert!(!error.to_string().contains("/home/"), "{error}");
        assert!(
            error["message"]
                .as_str()
                .unwrap()
                .contains("snob update --status"),
            "{error}"
        );
    }

    /// What every front is handed with no session: each section asked for
    /// null, why, the viewer, and the updater's state when it was asked for,
    /// which **a sandbox's run is told never applies**.
    #[test]
    fn with_no_session_the_report_says_why_and_whose() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-status-report-{}",
            std::process::id()
        ));
        let me = Viewer {
            pk: Pk::new(42),
            username: Some("me".into()),
        };
        let account = paths.account(me.pk);
        let some = Sections {
            budget: true,
            ..Sections::none()
        };
        let report = report(&secrets, &paths, Some(&account), Some(&me), some, true).unwrap();
        assert_eq!(report.outcome(), RunOutcome::NoSession);
        let json = report.to_json();
        assert_eq!(json["budget"], serde_json::Value::Null);
        assert_eq!(json["error"]["code"], "no_session");
        assert_eq!(json["viewer"]["username"], "me");
        assert_eq!(json["update"]["enabled"], false, "{json}");
        assert_eq!(json["update"]["applies"], "never", "{json}");
        let keys: Vec<&String> = json.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["budget", "error", "update", "viewer"]);
        assert_eq!(
            snob_core::doc::schema::accepts(&doc::Status::schema(), &json),
            Ok(()),
            "the updater's state is the one the document says"
        );
    }

    fn base_snapshot(sections: Sections, now: EpochMs) -> Snapshot {
        let session =
            Session::from_sessionid("42%3AAbCdEfGh%3A20", "Mozilla/5.0", SessionOrigin::Paste)
                .unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let account = AppPaths::rooted_at(tmp.path()).account(Pk::new(42));
        let budget = crate::runtime::budget::state_of(&account, now).unwrap();
        Snapshot {
            sections,
            session,
            storage: "file",
            budget,
            answered: Answered::default(),
            held: None,
            braked: Vec::new(),
            lists: Vec::new(),
            runs: Vec::new(),
            acts: Vec::new(),
            jobs: Vec::new(),
            now,
            update: None,
        }
    }

    /// The document carries only what was asked for.
    #[test]
    fn the_document_carries_the_sections_asked_for() {
        let now = snob_core::clock::now_ms();
        let budget_only = Sections {
            budget: true,
            ..Sections::none()
        };
        let out = json(&found(&base_snapshot(budget_only, now)));
        let keys: Vec<&String> = out.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["budget"]);
        assert_eq!(out["budget"]["day"]["left"], 2_001);
        assert_eq!(
            out["budget"]["requests_now"], 21,
            "the pace binds before the day does"
        );
        assert_eq!(out["budget"]["accounts_left"], 2_000);
    }

    #[test]
    fn what_an_agent_was_told_yes_to_is_in_the_document() {
        let now = snob_core::clock::now_ms();
        let act =
            |action: &str, target: Option<&str>, via: &str, client: Option<&str>| mcp_acts::Act {
                at: now,
                action: action.into(),
                target_pk: None,
                target_name: target.map(str::to_string),
                via: via.into(),
                client: client.map(str::to_string),
            };
        let agents = Sections {
            agents: true,
            ..Sections::none()
        };
        let mut snapshot = base_snapshot(agents, now);
        snapshot.acts = vec![
            act("unfollow", Some("someone"), "chat", Some("test 0")),
            act("followers", Some("other"), "form", None),
            act("fans", None, "elicitation", Some("x")),
            act("like", Some("DAbCdEfGhIj"), "form", None),
        ];
        let out = json(&found(&snapshot));
        let acts = &out["agents"]["acts"];
        assert_eq!(out["agents"]["writes"], 2);
        assert_eq!(acts[0]["action"], "unfollow");
        assert_eq!(acts[0]["write"], true);
        assert_eq!(acts[0]["target"]["username"], "someone");
        assert_eq!(acts[0]["reel"], serde_json::Value::Null);
        assert_eq!(acts[0]["via"], "chat");
        assert_eq!(acts[1]["client"], serde_json::Value::Null);
        assert_eq!(acts[3]["write"], true);
        assert_eq!(acts[3]["target"]["username"], serde_json::Value::Null);
        assert_eq!(acts[3]["reel"]["code"], "DAbCdEfGhIj");
    }

    /// The answers of the day, and the floor the latest of them put under a
    /// step.
    #[test]
    fn the_answers_of_the_day_are_in_the_document() {
        use snob_core::budget::Via;
        let now = snob_core::clock::now_ms();
        let answered = Sections {
            answers: true,
            ..Sections::none()
        };
        let mut snapshot = base_snapshot(answered, now);
        snapshot.answered = Answered {
            day: AnswersDay {
                answers: 12,
                refused: 1,
                median: Some(Duration::from_millis(420)),
                p95: Some(Duration::from_millis(3_200)),
                slowest: Some(Duration::from_millis(3_400)),
                load: Some(("x-ig-capacity-level=3".to_string(), now)),
                via: Some(Via::Browser),
            },
            slowing: slowing(Some(Duration::from_millis(6_400))),
        };
        let out = json(&found(&snapshot));
        let keys: Vec<&String> = out.as_object().unwrap().keys().collect();
        assert_eq!(keys, vec!["answers"]);
        assert_eq!(out["answers"]["count"], 12);
        assert_eq!(out["answers"]["refused"], 1);
        assert_eq!(out["answers"]["median_ms"], 420);
        assert_eq!(out["answers"]["p95_ms"], 3_200);
        assert_eq!(out["answers"]["via"], "browser");
        assert_eq!(out["answers"]["load"]["value"], "x-ig-capacity-level=3");
        assert_eq!(out["answers"]["slowing_ms"], 6_400);
        snapshot.answered = Answered::default();
        let none = json(&found(&snapshot));
        assert_eq!(none["answers"]["slowing_ms"], serde_json::Value::Null);
    }

    /// **What the engine reads is the document `snob_core` pins**: the
    /// status the command line's snapshot was taken of, read into the
    /// document here, is the populated sample there field for field, its
    /// job read by the one reader of a stored line.
    #[test]
    fn a_populated_status_is_the_document_core_pins() {
        use crate::automation::jobs::{Detached, Job, Seen, State, Status as JobStatus};
        use crate::store::db::rate_budget::CooldownRecord;
        use crate::store::paths::JobId;
        use snob_core::budget::{Brake, Via};
        use snob_core::watch::RecordedOutcome;

        let now = EpochMs::new(1_773_576_000_000);
        let mut session =
            Session::from_sessionid("42%3AAbCdEfGh%3A20", "Mozilla/5.0", SessionOrigin::Paste)
                .unwrap();
        session.username = Some("me".into());
        session.created_at = Epoch::new(1_773_489_600);
        session.validated_at = Some(Epoch::new(1_773_570_000));

        let budget = BudgetState {
            pace: BucketState {
                left: 19,
                most: 20,
                free_at: now + Duration::from_secs(4),
            },
            daily: BucketState {
                left: 1_980,
                most: 2_000,
                free_at: now + Duration::from_secs(45),
            },
            writes: BucketState {
                left: 2,
                most: 3,
                free_at: now + Duration::from_secs(900),
            },
            next_write_at: now + Duration::from_secs(900),
            accounts_read: 120,
            accounts_ceiling: 1_000,
            last_cooldown: Some(CooldownRecord {
                until: now + Duration::from_secs(3_600),
                set_at: now - Duration::from_secs(3_600),
                reason: "rate_limit".into(),
                strikes: 1,
            }),
            brake: Some(Brake {
                until: now + Duration::from_secs(3_600),
                accounts: vec![Pk::new(42), Pk::new(99)],
            }),
            sitting: None,
        };
        let answered = Answered {
            day: AnswersDay {
                answers: 15,
                refused: 1,
                median: Some(Duration::from_millis(250)),
                p95: Some(Duration::from_millis(900)),
                slowest: Some(Duration::from_millis(1_400)),
                load: Some(("1/1".into(), now - Duration::from_secs(60))),
                via: Some(Via::Browser),
            },
            slowing: Some(Duration::from_millis(500)),
        };
        let lists = vec![StoredList {
            kind: ListKind::Followers,
            latest: Some(snapshots::Snapshot {
                id: 1,
                account_pk: Pk::new(42),
                kind: ListKind::Followers,
                started_at: Epoch::new(1_773_570_000),
                taken_at: Some(Epoch::new(1_773_570_120)),
                member_count: 244,
                declared_count: Some(245),
                next_cursor: None,
            }),
            resumable: true,
            counter: Some(245),
            polled_at: Some(Epoch::new(1_773_575_000)),
        }];
        let runs = vec![(
            watch_store::Run {
                account_pk: Pk::new(7),
                started_at: Epoch::new(1_773_572_000),
                finished_at: Some(Epoch::new(1_773_572_020)),
                requests: 4,
                outcome: Some(RecordedOutcome::Known(RunOutcome::Ok)),
                changes: 2,
                posts_skipped: None,
                due_at: Some(Epoch::new(1_773_571_900)),
                began_at: Some(Epoch::new(1_773_571_960)),
            },
            Some("someone".into()),
        )];
        let acts = vec![mcp_acts::Act {
            at: now - Duration::from_secs(300),
            action: "unfollow".into(),
            target_pk: Some(Pk::new(7)),
            target_name: Some("someone".into()),
            via: "form".into(),
            client: Some("claude".into()),
        }];

        let job_dir = tempfile::tempdir().unwrap();
        std::fs::write(
            job_dir.path().join("err.log"),
            concat!(
                r#"{"progress":{"event":"page","list":"followers","page":3,"accounts":36,"of":120,"sitting":3,"at":1773575990000}}"#,
                "\n"
            ),
        )
        .unwrap();
        let jobs = vec![Seen {
            id: JobId::parse("j0123456789ABCDEFGHJKMNPQRS").unwrap(),
            dir: job_dir.path().to_path_buf(),
            job: Some(Job {
                schema: 1,
                id: "j0123456789ABCDEFGHJKMNPQRS".into(),
                created_at: now.get() - 60_000,
                viewer_pk: Pk::new(42),
                tool: Some("snob_followers".into()),
                arguments: serde_json::json!({ "account": "someone" }),
                argv: vec!["followers".into(), "someone".into()],
                globals: vec![],
                estimate: None,
                detached: Some(Detached::LeftJob),
                started_by: Some("claude".into()),
                max_wait_seconds: Some(3_600),
            }),
            state: Some(State {
                status: JobStatus::Running,
                started_at: now.get() - 55_000,
                updated_at: now.get() - 5_000,
                finished_at: None,
                exit_number: None,
                cancel: false,
                failure: None,
                supervisor_pid: Some(1234),
                child_pid: Some(5678),
            }),
            held: true,
            stop_asked: false,
            status: JobStatus::Running,
        }];

        let snapshot = Snapshot {
            sections: Sections::all(),
            session,
            storage: "keyring",
            budget,
            answered,
            held: Some(now + Duration::from_secs(3_600)),
            braked: vec!["me".into(), "other".into()],
            lists,
            runs,
            acts,
            jobs,
            now,
            update: None,
        };
        assert_eq!(found(&snapshot), doc::populated_sections());

        let me = Viewer {
            pk: Pk::new(42),
            username: Some("me".into()),
        };
        let told = reported(&snapshot, Some(&me));
        assert_eq!(told.outcome(), RunOutcome::RateLimited);
        assert_eq!(
            told.doc.viewer.as_ref().map(|viewer| viewer.pk),
            Some(me.pk)
        );
        let held = told.held.as_deref().unwrap_or_default();
        assert!(held.contains("me") && held.contains("other"), "{held}");
        assert_eq!(told.jobs.len(), 1);
        assert!(
            told.jobs[0].starts_with("j0123456789ABCDEFGHJKMNPQRS"),
            "{:?}",
            told.jobs
        );
    }
}
