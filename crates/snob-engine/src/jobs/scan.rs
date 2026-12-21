use std::io::Read;
use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::store::paths::{AccountPaths, JobId};
use anyhow::Result;
use serde_json::Value;
use snob_core::model::ListKind;
use snob_core::{Epoch, EpochMs, Pk};

use super::{Status, show};
use crate::actions::lists::ListQuery;
use crate::foundations::exit::ExitError;
use snob_core::outcome::Outcome;

const ANSWER_WITHIN: Duration = Duration::from_secs(30);

const STOPPED_WITHIN: Duration = Duration::from_secs(15);

const MOST_READ: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanJob {
    pub target: Option<String>,
}

impl ScanJob {
    pub fn command(&self) -> Vec<String> {
        let mut command = vec!["scan".to_string()];
        if let Some(name) = &self.target {
            command.push(name.clone());
            command.push("-y".into());
        }
        command.extend(["--format", "json"].map(String::from));
        command
    }

    pub fn query(&self) -> ListQuery {
        ListQuery {
            target: self.target.clone(),
            yes: self.target.is_some(),
            refresh: false,
            cache: false,
            max_age: crate::actions::lists::DEFAULT_MAX_AGE,
            no_resume: false,
            max_pages: None,
            over_budget: None,
            walk_at_most_every: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub id: JobId,
    pub reused: bool,
    pub ends_with_the_client: bool,
}

#[derive(Debug)]
pub enum NotStarted {
    NoSnob,
    Refused(Box<ExitError>),
}

pub fn start(
    account: &AccountPaths,
    scan: &ScanJob,
    started_by: &str,
) -> Result<Started, NotStarted> {
    if !crate::platform::system::exe::has_snob() {
        return Err(NotStarted::NoSnob);
    }
    let failed =
        |message: String| NotStarted::Refused(Box::new(ExitError::new(Outcome::Error, message)));
    let program = crate::platform::system::exe::program()
        .map_err(|e| failed(format!("could not find snob to start the scan: {e}")))?;
    let command = scan.command();
    let args = crate::platform::system::exe::Work::JobStart {
        account: account.pk(),
        started_by,
        command: &command,
    }
    .argv(crate::platform::system::exe::globals());
    crate::platform::system::exe::told_of_start(&program, &args);

    let mut command = std::process::Command::new(&program);
    command
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in super::NEVER_INHERITED {
        command.env_remove(name);
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut command,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    let mut child = command
        .spawn()
        .map_err(|e| failed(format!("the scan could not be started: {e}")))?;
    let mut stdin = child.stdin.take();
    let out = read_up_to(child.stdout.take());
    let err = read_up_to(child.stderr.take());
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {}
            Err(_) => break None,
        }
        if began.elapsed() > ANSWER_WITHIN {
            drop(stdin.take());
        }
        if began.elapsed() > ANSWER_WITHIN + STOPPED_WITHIN {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    drop(stdin);
    let said = out.join().unwrap_or_default();
    let told = err.join().unwrap_or_default();
    match status {
        Some(status) if status.success() => started(account, &said)
            .ok_or_else(|| failed("the scan's start answered with no job".into())),
        Some(_) => Err(NotStarted::Refused(Box::new(
            refusal(&told)
                .unwrap_or_else(|| ExitError::new(Outcome::Error, "the scan could not be started")),
        ))),
        None => Err(NotStarted::Refused(Box::new(ExitError::new(
            Outcome::Interrupted,
            "the scan's start did not answer in time; nothing was started",
        )))),
    }
}

fn read_up_to(from: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let Some(mut from) = from else {
            return String::new();
        };
        let mut kept = Vec::new();
        let _ = (&mut from).take(MOST_READ).read_to_end(&mut kept);
        let _ = std::io::copy(&mut from, &mut std::io::sink());
        String::from_utf8_lossy(&kept).into_owned()
    })
}

fn started(account: &AccountPaths, said: &str) -> Option<Started> {
    let document = said
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .find(|value| value.get("job_id").is_some())?;
    let id = JobId::parse(document["job_id"].as_str()?)?;
    let detached = match document["detached"].as_str() {
        Some(detached) => Some(detached == super::Detached::InClientJob.as_str()),
        None => super::look(account, &id, now())
            .ok()
            .flatten()
            .and_then(|seen| seen.job?.detached)
            .map(|detached| detached == super::Detached::InClientJob),
    };
    Some(Started {
        id,
        reused: document["reused"].as_bool().unwrap_or(false),
        ends_with_the_client: detached.unwrap_or(false),
    })
}

fn refusal(told: &str) -> Option<ExitError> {
    let error = told
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .find_map(|value| value.get("error").filter(|e| e.is_object()).cloned())?;
    let code = error["exit"]
        .as_i64()
        .and_then(|number| i32::try_from(number).ok())
        .and_then(|number| crate::foundations::exit::outcome_told(number, error["reason"].as_str()))
        .unwrap_or(Outcome::Error);
    let message = error["message"]
        .as_str()
        .map(snob_core::model::printable)
        .unwrap_or_else(|| "the scan could not be started".into());
    let mut refused = ExitError::new(code, message);
    if let Some(reason) = error["reason"].as_str().and_then(known_reason) {
        refused = refused.with_reason(reason);
    }
    if let Some(hint) = error["hint"].as_str() {
        refused = refused.with_hint(snob_core::model::printable(hint));
    }
    let moment = |key: &str| {
        error[key]
            .as_i64()
            .map(|seconds| EpochMs::new(seconds.saturating_mul(1000)))
    };
    if let Some(until) = moment("cooldown_until") {
        refused = refused.with_cooldown_until(until);
    }
    if let Some(at) = moment("retry_at") {
        refused = refused.with_retry_at(at);
    }
    Some(refused)
}

fn known_reason(reason: &str) -> Option<&'static str> {
    snob_core::doc::error::Reason::parse(reason).map(snob_core::doc::error::Reason::as_str)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Going {
    Scan {
        id: JobId,
        target: Option<String>,
        target_pk: Option<Pk>,
    },
    Walk {
        id: JobId,
        command: &'static str,
        target: Option<String>,
        target_pk: Option<Pk>,
        kinds: &'static [ListKind],
    },
}

pub(crate) fn target_pk_of(account: &AccountPaths, target: Option<&str>) -> Result<Option<Pk>> {
    match target {
        None => Ok(Some(account.pk())),
        Some(name) => match crate::store::db::Store::read_existing(account)? {
            Some(store) => {
                match crate::store::db::accounts::find_pk_by_username(store.conn(), name)? {
                    Some(pk) => Ok(Some(pk)),
                    None => Ok(crate::store::db::users::pk_named(store.conn(), name)?),
                }
            }
            None => Ok(None),
        },
    }
}

pub fn command_kinds(command: &str) -> &'static [ListKind] {
    match command {
        "followers" => &[ListKind::Followers],
        "following" => &[ListKind::Following],
        "scan" | "unfollowers" | "fans" | "friends" => &[ListKind::Followers, ListKind::Following],
        _ => &[],
    }
}

pub fn going(account: &AccountPaths) -> Result<Option<Going>> {
    let Some(seen) = super::all(account, now())?
        .into_iter()
        .find(|seen| !seen.status.is_over())
    else {
        return Ok(None);
    };
    let Some(walk) = seen.walk() else {
        return Ok(None);
    };
    let target_pk = target_pk_of(account, walk.target.as_deref())?;
    Ok(Some(if walk.command == "scan" {
        Going::Scan {
            id: seen.id,
            target: walk.target,
            target_pk,
        }
    } else {
        Going::Walk {
            id: seen.id,
            command: walk.command,
            target: walk.target,
            target_pk,
            kinds: walk.kinds,
        }
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Budget,
    Sitting,
    Day,
    Reconnect,
    Retry,
}

impl Wait {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "budget" => Self::Budget,
            "sitting" => Self::Sitting,
            "day" => Self::Day,
            "reconnect" => Self::Reconnect,
            "retry" => Self::Retry,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub list: Option<ListKind>,
    pub accounts: u64,
    pub of: Option<u64>,
    pub rest_until: Option<Epoch>,
    pub waiting: Option<(Wait, u64)>,
    pub at: EpochMs,
}

impl Line {
    pub fn parse(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text.trim()).ok()?;
        Self::of(value.get("progress")?)
    }

    pub fn of(progress: &Value) -> Option<Self> {
        let event = progress.get("event")?.as_str()?;
        if event == "served" {
            return None;
        }
        let at = EpochMs::new(progress.get("at")?.as_i64()?);
        let waiting = match event {
            "waiting" => progress["kind"]
                .as_str()
                .and_then(Wait::named)
                .map(|wait| (wait, progress["seconds"].as_u64().unwrap_or(0))),
            _ => None,
        };
        Some(Self {
            list: progress["list"].as_str().and_then(|list| list.parse().ok()),
            accounts: progress["accounts"].as_u64().unwrap_or(0),
            of: progress["of"].as_u64(),
            rest_until: progress["rest_until"]
                .as_i64()
                .map(|ms| EpochMs::new(ms).to_epoch_not_before()),
            waiting,
            at,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedLine {
    pub list: ListKind,
    pub from: String,
    pub taken_at: Option<Epoch>,
    pub reason: Option<String>,
    pub limited: bool,
}

impl ServedLine {
    pub fn parse(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text.trim()).ok()?;
        Self::of(value.get("progress")?)
    }

    pub fn of(progress: &Value) -> Option<Self> {
        if progress.get("event")?.as_str()? != "served" {
            return None;
        }
        Some(Self {
            list: progress.get("list")?.as_str()?.parse().ok()?,
            from: snob_core::model::printable(progress["from"].as_str().unwrap_or("")),
            taken_at: progress["taken_at"].as_i64().map(Epoch::new),
            reason: progress["reason"].as_str().map(snob_core::model::printable),
            limited: progress["limited"].as_bool().unwrap_or(false),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub exit: Outcome,
    pub reason: Option<String>,
    pub cooldown_until: Option<Epoch>,
    pub retry_at: Option<Epoch>,
    pub served: Vec<ServedLine>,
}

impl Ended {
    fn of_finished(finished: &snob_core::doc::jobs::Finished) -> Self {
        let error = finished.error.as_ref().and_then(|e| e.get("error"));
        let exit = finished
            .exit_number
            .and_then(|number| {
                crate::foundations::exit::outcome_told(
                    number,
                    error.and_then(|e| e["reason"].as_str()),
                )
            })
            .unwrap_or(Outcome::Error);
        Self {
            exit,
            reason: error
                .and_then(|e| e["reason"].as_str())
                .map(snob_core::model::printable),
            cooldown_until: error
                .and_then(|e| e["cooldown_until"].as_i64())
                .map(Epoch::new),
            retry_at: error.and_then(|e| e["retry_at"].as_i64()).map(Epoch::new),
            served: finished.served.iter().filter_map(ServedLine::of).collect(),
        }
    }

    fn of(finished: &Value) -> Self {
        let error = &finished["error"]["error"];
        let exit = finished["exit_number"]
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())
            .and_then(|number| {
                crate::foundations::exit::outcome_told(number, error["reason"].as_str())
            })
            .unwrap_or(Outcome::Error);
        Self {
            exit,
            reason: error["reason"].as_str().map(snob_core::model::printable),
            cooldown_until: error["cooldown_until"].as_i64().map(Epoch::new),
            retry_at: error["retry_at"].as_i64().map(Epoch::new),
            served: finished["served"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(ServedLine::of)
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Whole,
    Unchanged,
    Stopped,
    Short { list: ListKind, why: Why },
    Apart,
    Failed(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Limited,
    Truncated,
    PushBack { until: Option<Epoch> },
    Network,
    Session,
    Stopped,
    Elsewhere { until: Option<Epoch> },
}

impl Why {
    pub fn of_stop(reason: &str, limited: bool, until: Option<Epoch>) -> Option<Self> {
        use snob_core::model::StopReason;
        let stop = [
            StopReason::Truncated,
            StopReason::RateLimit,
            StopReason::Network,
            StopReason::SessionInvalid,
            StopReason::Canceled,
            StopReason::PageLimit,
        ]
        .into_iter()
        .find(|stop| stop.as_str() == reason)?;
        Some(match stop {
            StopReason::Truncated if limited => Self::Limited,
            StopReason::Truncated => Self::Truncated,
            StopReason::RateLimit => Self::PushBack { until },
            StopReason::Network => Self::Network,
            StopReason::SessionInvalid => Self::Session,
            _ => Self::Stopped,
        })
    }
}

impl Look {
    pub fn from_shown(shown: &snob_core::doc::jobs::Shown) -> Self {
        use snob_core::doc::jobs::Status as DocStatus;
        let status = match shown.job.row.status {
            DocStatus::Queued => Status::Queued,
            DocStatus::Running => Status::Running,
            DocStatus::Lost => Status::Lost,
            DocStatus::Succeeded => Status::Succeeded,
            DocStatus::Failed => Status::Failed,
            DocStatus::Canceled => Status::Canceled,
            DocStatus::Stopped => Status::Stopped,
        };
        Self {
            status,
            progress: shown.job.row.progress.as_ref().and_then(Line::of),
            served: shown.served.iter().filter_map(ServedLine::of).collect(),
            left: shown.job.row.eta_seconds.map(|eta| (eta.least, eta.most)),
            ended: shown.job.finished.as_ref().map(Ended::of_finished),
        }
    }

    pub fn end(&self, reading: Option<ListKind>) -> Option<End> {
        if !self.status.is_over() {
            return None;
        }
        if matches!(self.status, Status::Canceled | Status::Stopped) {
            return Some(End::Stopped);
        }
        let Some(ended) = &self.ended else {
            return Some(match self.status {
                Status::Succeeded => End::Whole,
                _ => End::Failed(Outcome::Error),
            });
        };
        Some(ended.end(reading))
    }
}

impl Ended {
    fn all_stored_unchanged(&self) -> bool {
        let unchanged = crate::foundations::facts::Provenance::CounterVerified.as_str();
        [ListKind::Followers, ListKind::Following]
            .into_iter()
            .all(|kind| {
                self.served
                    .iter()
                    .any(|served| served.list == kind && served.from == unchanged)
            })
    }

    fn end(&self, reading: Option<ListKind>) -> End {
        if self.exit == Outcome::Ok {
            return if self.all_stored_unchanged() {
                End::Unchanged
            } else {
                End::Whole
            };
        }
        let cooldown = self.cooldown_until;
        if let Some(short) = self.served.iter().find_map(|served| {
            let why = Why::of_stop(served.reason.as_deref()?, served.limited, cooldown)?;
            Some(End::Short {
                list: served.list,
                why,
            })
        }) {
            return short;
        }
        let unserved = reading.unwrap_or_else(|| {
            [ListKind::Followers, ListKind::Following]
                .into_iter()
                .find(|kind| !self.served.iter().any(|s| s.list == *kind))
                .unwrap_or(ListKind::Followers)
        });
        let short = |why| End::Short {
            list: unserved,
            why,
        };
        match (self.reason.as_deref(), self.exit) {
            (Some("walked_elsewhere"), _) => short(Why::Elsewhere {
                until: self.retry_at,
            }),
            (Some(crate::foundations::sentences::LIMITED_REASON), _) => short(Why::Limited),
            (
                Some(
                    crate::foundations::sentences::STORED_MOMENTS
                    | crate::foundations::sentences::DIFFERENT_MOMENTS,
                ),
                _,
            ) => End::Apart,
            (_, Outcome::RateLimited | Outcome::Challenge) => {
                short(Why::PushBack { until: cooldown })
            }
            (_, Outcome::NoSession) => short(Why::Session),
            (_, Outcome::Interrupted) => End::Stopped,
            (_, other) => End::Failed(other),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub status: Status,
    pub progress: Option<Line>,
    pub served: Vec<ServedLine>,
    pub left: Option<(u64, u64)>,
    pub ended: Option<Ended>,
}

pub fn look(account: &AccountPaths, id: &JobId) -> Result<Option<Look>> {
    let now = now();
    let Some(seen) = super::look(account, id, now)? else {
        return Ok(None);
    };
    let newest = show::newest_progress(&seen.dir);
    let served = show::served_lines(&seen.dir);
    let names: Vec<String> = served
        .iter()
        .filter_map(|line| line["list"].as_str().map(str::to_string))
        .collect();
    let left = show::eta(&seen, newest.as_ref(), &names, now);
    Ok(Some(Look {
        status: seen.status,
        progress: newest.as_ref().and_then(Line::of),
        served: served.iter().filter_map(ServedLine::of).collect(),
        left,
        ended: show::finished(&seen).as_ref().map(Ended::of),
    }))
}

pub fn stop(account: &AccountPaths, id: &JobId) -> Result<bool> {
    let Some(seen) = super::look(account, id, now())? else {
        return Ok(false);
    };
    if seen.status.is_over() {
        return Ok(false);
    }
    super::ask_to_stop(&seen)?;
    Ok(true)
}

fn now() -> i64 {
    snob_core::clock::now_ms().get()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn progress(fields: Value) -> String {
        json!({ "progress": fields }).to_string()
    }

    #[test]
    fn a_refusals_reason_is_kept_only_when_this_build_knows_it() {
        for reason in snob_core::doc::error::Reason::ALL {
            assert_eq!(known_reason(reason.as_str()), Some(reason.as_str()));
        }
        assert_eq!(known_reason("lmited"), None);
        assert_eq!(known_reason(""), None);
    }

    #[test]
    fn a_scan_job_s_progress_line_reads_as_its_list_how_far_and_its_rest() {
        let page = Line::parse(&progress(json!({
            "at": 1_800_000_000_000_i64, "event": "page", "page": 3, "accounts": 36,
            "of": 380, "list": "following", "sitting": 3, "rest_until": 1_800_000_600_500_i64,
        })))
        .unwrap();
        assert_eq!(page.list, Some(ListKind::Following));
        assert_eq!((page.accounts, page.of), (36, Some(380)));
        assert_eq!(page.rest_until, Some(Epoch::new(1_800_000_601)));
        assert_eq!(page.waiting, None);
        assert_eq!(page.at, EpochMs::new(1_800_000_000_000));

        let day = Line::parse(&progress(json!({
            "at": 5, "event": "waiting", "kind": "day", "seconds": 3_600,
            "page": 0, "accounts": 0, "of": null, "list": "followers",
        })))
        .unwrap();
        assert_eq!(day.waiting, Some((Wait::Day, 3_600)));
        assert_eq!(day.of, None);
        let rest = Line::parse(&progress(json!({
            "at": 5, "event": "waiting", "kind": "sitting", "seconds": 600,
        })))
        .unwrap();
        assert_eq!(rest.waiting, Some((Wait::Sitting, 600)));
        assert_eq!(rest.list, None);
    }

    #[test]
    fn a_progress_line_that_does_not_parse_is_no_progress() {
        for line in [
            "",
            "warning: something",
            "{}",
            r#"{"progress": 3}"#,
            r#"{"progress": {"event": "page"}}"#,
            r#"{"progress": {"at": "soon", "event": "page"}}"#,
            r#"{"progress": {"at": 1, "event": "served", "list": "followers"}}"#,
        ] {
            assert_eq!(Line::parse(line), None, "{line}");
        }
        assert_eq!(
            ServedLine::parse(r#"{"progress": {"event": "page"}}"#),
            None
        );
        assert_eq!(
            ServedLine::parse(r#"{"progress": {"event": "served", "list": "others"}}"#),
            None
        );
    }

    #[test]
    fn a_scan_job_s_end_says_which_list_ended_short_and_why() {
        let ended = Ended::of(&json!({
            "exit": "error",
            "exit_number": 1,
            "error": {"error": {"code": "error", "exit": 1, "reason": "list_limited"}},
            "served": [
                {"event": "served", "list": "followers", "from": "walked",
                 "taken_at": 100, "reason": "completed"},
                {"event": "served", "list": "following", "from": "walked",
                 "taken_at": 200, "reason": "truncated", "limited": true},
            ],
        }));
        assert_eq!(ended.exit, Outcome::Error);
        assert_eq!(ended.reason.as_deref(), Some("list_limited"));
        let short = ended.served.iter().find(|s| s.limited).unwrap();
        assert_eq!(short.list, ListKind::Following);
        assert_eq!(short.reason.as_deref(), Some("truncated"));

        let pushed = Ended::of(&json!({
            "exit_number": 5,
            "error": {"error": {"exit": 5, "cooldown_until": 1_800_007_200}},
        }));
        assert_eq!(pushed.exit, Outcome::RateLimited);
        assert_eq!(pushed.cooldown_until, Some(Epoch::new(1_800_007_200)));
        assert!(pushed.served.is_empty());
    }

    #[test]
    fn a_scan_s_end_is_what_its_job_said_and_never_guessed_from_what_was_served() {
        let both_served = json!([
            {"event": "served", "list": "followers", "from": "walked",
             "taken_at": 100, "reason": "completed"},
            {"event": "served", "list": "following", "from": "walked",
             "taken_at": 9_000, "reason": "completed"},
        ]);
        let apart = Ended::of(&json!({
            "exit_number": 1,
            "error": {"error": {"exit": 1, "reason": "different_moments"}},
            "served": both_served,
        }));
        assert_eq!(apart.end(None), End::Apart);
        let failed = Ended::of(&json!({
            "exit_number": 1,
            "error": {"error": {"exit": 1, "message": "the disk is full"}},
            "served": both_served,
        }));
        assert_eq!(
            failed.end(None),
            End::Failed(Outcome::Error),
            "both lists served is no sign of lists of different moments"
        );
        let limited = Ended::of(&json!({
            "exit_number": 1,
            "error": {"error": {"exit": 1, "reason": "list_limited"}},
            "served": [
                {"event": "served", "list": "followers", "from": "walked",
                 "taken_at": 100, "reason": "truncated", "limited": true},
            ],
        }));
        assert_eq!(
            limited.end(Some(ListKind::Following)),
            End::Short {
                list: ListKind::Followers,
                why: Why::Limited
            }
        );
        let pushed = Ended::of(&json!({
            "exit_number": 5,
            "error": {"error": {"exit": 5, "cooldown_until": 1_800_007_200}},
        }));
        assert_eq!(
            pushed.end(Some(ListKind::Following)),
            End::Short {
                list: ListKind::Following,
                why: Why::PushBack {
                    until: Some(Epoch::new(1_800_007_200))
                }
            }
        );
        let whole = Ended::of(&json!({"exit_number": 0}));
        assert_eq!(whole.end(None), End::Whole);
        let served = |list: &str, from: &str| json!({"event": "served", "list": list, "from": from, "taken_at": 100, "reason": "completed"});
        let unchanged = Ended::of(&json!({
            "exit_number": 0,
            "served": [served("followers", "stored_unchanged"), served("following", "stored_unchanged")],
        }));
        assert_eq!(unchanged.end(None), End::Unchanged);
        let one_read = Ended::of(&json!({
            "exit_number": 0,
            "served": [served("followers", "walked"), served("following", "stored_unchanged")],
        }));
        assert_eq!(
            one_read.end(None),
            End::Whole,
            "a list read is a scan that read"
        );
        let one_only = Ended::of(&json!({
            "exit_number": 0,
            "served": [served("followers", "stored_unchanged")],
        }));
        assert_eq!(one_only.end(None), End::Whole);
    }

    #[test]
    fn an_end_by_another_walk_of_its_list_is_elsewhere_with_its_retry() {
        let told = format!(
            "warning: a line for a person\n{}\n",
            json!({"viewer": null, "error": {
                "code": "error", "exit": 1, "message": "j1 stopped without letting go",
                "hint": "ask again after that", "reason": "walked_elsewhere",
                "retry_at": 1_800_000_900, "cooldown_until": null,
            }})
        );
        let refused = refusal(&told).unwrap();
        assert_eq!(refused.code, Outcome::Error);
        assert_eq!(refused.reason(), Some("walked_elsewhere"));
        assert_eq!(refused.retry_at(), Some(EpochMs::new(1_800_000_900_000)));
        assert_eq!(refused.cooldown_until(), None);
        assert_eq!(refused.hint(), Some("ask again after that"));

        let unknown = refusal(r#"{"error": {"exit": 3, "reason": "something_new"}}"#).unwrap();
        assert_eq!(unknown.code, Outcome::NoSession);
        assert_eq!(unknown.reason(), None);
        assert!(refusal("no JSON at all").is_none());
    }

    #[test]
    fn without_a_snob_named_or_running_a_scan_is_not_started() {
        let tmp = tempfile::tempdir().unwrap();
        let account = crate::store::paths::AppPaths::rooted_at(tmp.path()).account(Pk::new(7));
        let scan = ScanJob { target: None };
        assert!(matches!(
            start(&account, &scan, "test 1"),
            Err(NotStarted::NoSnob)
        ));
        assert!(!account.jobs_dir().exists(), "nothing was made");
    }

    #[test]
    fn a_scan_s_command_asks_another_account_s_with_the_yes_given() {
        let own = ScanJob { target: None };
        assert_eq!(own.command(), ["scan", "--format", "json"]);
        assert!(!own.query().yes);
        let theirs = ScanJob {
            target: Some("someone".into()),
        };
        assert_eq!(
            theirs.command(),
            ["scan", "someone", "-y", "--format", "json"]
        );
        let walk = super::super::line::read(&theirs.command()).unwrap();
        assert_eq!(walk.command, "scan");
        assert_eq!(walk.target.as_deref(), Some("someone"));
        assert!(theirs.query().yes);
        assert_eq!(theirs.query().target.as_deref(), Some("someone"));
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(512) })]

        #[test]
        fn reading_a_progress_line_never_panics(
            text in prop_oneof![
                any::<String>(),
                r#"\{"progress": \{"at": -?[0-9]{1,20}, "event": "(page|waiting|served|started)", "kind": "[a-z]{0,8}", "seconds": -?[0-9]{0,22}, "list": "[a-z]{0,10}", "rest_until": -?[0-9]{0,22}, "of": -?[0-9]{0,22}\}\}"#,
            ],
        ) {
            let _ = Line::parse(&text);
            let _ = ServedLine::parse(&text);
            let _ = refusal(&text);
        }
    }
}
