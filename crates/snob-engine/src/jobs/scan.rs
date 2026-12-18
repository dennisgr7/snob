//! A scan of an account's two lists as a job, for a front that runs no job
//! of its own (the app): started through the command line beside it
//! (`__job start`), so it goes on when the front's page or window is left,
//! one walk at a time per account, and stopping is saving.
//!
//! **What a front reads of it is the job's files** ([`look`], [`going`]),
//! through the clap-free reader of a stored line (`jobs::line`), and the
//! progress lines the walk writes (`--progress-json`), which never make it
//! panic: a line that does not read is no progress.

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

/// How long a start is given to answer before it is asked to stop.
const ANSWER_WITHIN: Duration = Duration::from_secs(30);

/// How long a start asked to stop is given to stop its job before it is
/// killed: past `__job start`'s own wait for that (10 s).
const STOPPED_WITHIN: Duration = Duration::from_secs(15);

/// The most of each of a start's outputs read.
const MOST_READ: u64 = 64 * 1024;

/// A scan to start: of the viewer's own lists, or another account's by
/// name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanJob {
    /// `None` is the viewer's own.
    pub target: Option<String>,
}

impl ScanJob {
    /// The command the job runs: another account's carries the yes the
    /// front's own question was answered with.
    pub fn command(&self) -> Vec<String> {
        let mut command = vec!["scan".to_string()];
        if let Some(name) = &self.target {
            command.push(name.clone());
            command.push("-y".into());
        }
        command.extend(["--format", "json"].map(String::from));
        command
    }

    /// What the engine is asked with when that command runs.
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

/// A scan's job, started or found running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub id: JobId,
    /// It was the job already running the same scan.
    pub reused: bool,
    /// It ends when the program that started it closes (`Detached::InClientJob`).
    pub ends_with_the_client: bool,
}

/// Why no scan was started.
#[derive(Debug)]
pub enum NotStarted {
    /// There is no `snob` beside this program to run it.
    NoSnob,
    /// The start refused it, or could not be run, as its JSON error line said.
    Refused(ExitError),
}

/// Starts `scan` as a job of `account`'s: `<program> <globals> --account <pk>
/// --stop-when-stdin-closes __job start --started-by <started_by> --
/// <command>`, **blocking**, so a front calls it off its own thread. Refused
/// before anything runs, as `automations::run_now` is, when no binary was
/// named and this one is not `snob`.
///
/// Its output is read up to 64 KiB each; a start that has not answered within
/// 30 s has its input closed, which makes it ask a job it made and has not
/// handed over to stop, and is killed after 15 s more. **A start that is
/// killed or whose caller goes leaves no job running**: `__job start` watches
/// its parent and its input.
pub fn start(
    account: &AccountPaths,
    scan: &ScanJob,
    started_by: &str,
) -> Result<Started, NotStarted> {
    if !crate::platform::system::exe::has_snob() {
        return Err(NotStarted::NoSnob);
    }
    let failed = |message: String| NotStarted::Refused(ExitError::new(Outcome::Error, message));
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
        Some(_) => Err(NotStarted::Refused(refusal(&told).unwrap_or_else(|| {
            ExitError::new(Outcome::Error, "the scan could not be started")
        }))),
        None => Err(NotStarted::Refused(ExitError::new(
            Outcome::Interrupted,
            "the scan's start did not answer in time; nothing was started",
        ))),
    }
}

/// Reads all of `from` on a thread of its own, keeping the first
/// [`MOST_READ`] bytes, so a full pipe never holds its writer.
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

/// The job a start's one JSON document names, and whether it ends with the
/// program that started it, from the document or the job's record.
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

/// The refusal a command's JSON error line says (`report::error_json_for`),
/// from the last such line of what it wrote to standard error.
fn refusal(told: &str) -> Option<ExitError> {
    let error = told
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .find_map(|value| value.get("error").filter(|e| e.is_object()).cloned())?;
    let code = error["exit"]
        .as_i64()
        .and_then(|number| i32::try_from(number).ok())
        .and_then(crate::foundations::exit::outcome_of)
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

/// A refusal's `reason` as the token this build knows it by
/// (`snob_core::doc::error::Reason`); one it does not know is none.
fn known_reason(reason: &str) -> Option<&'static str> {
    snob_core::doc::error::Reason::parse(reason).map(snob_core::doc::error::Reason::as_str)
}

/// The account's job running now, as a front finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Going {
    /// A scan: both lists of `target`'s.
    Scan {
        id: JobId,
        /// As named, less a leading `@`; `None` is the viewer's own.
        target: Option<String>,
        /// Its pk, the viewer's for its own, or as the store knows the name.
        target_pk: Option<Pk>,
    },
    /// Another walk, and the lists it claims.
    Walk {
        id: JobId,
        command: &'static str,
        target: Option<String>,
        target_pk: Option<Pk>,
        kinds: &'static [ListKind],
    },
}

/// Resolves `target`'s pk for `account` from stored data alone: the account's
/// own pk for `None`, or the stored account/user matching `name`.
pub(crate) fn target_pk_of(account: &AccountPaths, target: Option<&str>) -> Result<Option<Pk>> {
    match target {
        None => Ok(Some(account.pk())),
        // An account resolved before, else one seen on a list's row, as
        // the profile a front started the walk from was.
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

/// The lists a walk command claims.
pub fn command_kinds(command: &str) -> &'static [ListKind] {
    match command {
        "followers" => &[ListKind::Followers],
        "following" => &[ListKind::Following],
        "scan" | "unfollowers" | "fans" | "friends" => &[ListKind::Followers, ListKind::Following],
        _ => &[],
    }
}

/// The job of `account`'s that is not over, if there is one (one runs at a
/// time), read through `jobs::line`, its target's pk from the store
/// (`Store::read_existing`). **Reads files only.**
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

/// What a wait of the walk is for, as its progress line names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    /// The request budget's pace.
    Budget,
    /// A sitting's rest.
    Sitting,
    /// The day's accounts.
    Day,
    /// The network, after the machine slept.
    Reconnect,
    /// A retry's backoff.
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

/// Where a walk is, as its newest progress line says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The list being walked.
    pub list: Option<ListKind>,
    /// The accounts read of it so far.
    pub accounts: u64,
    /// How many it holds, as its counter said.
    pub of: Option<u64>,
    /// When the rest the account's sitting owes ends.
    pub rest_until: Option<Epoch>,
    /// A wait it is in, and how many seconds it lasts from `at`.
    pub waiting: Option<(Wait, u64)>,
    /// When the line was written.
    pub at: EpochMs,
}

impl Line {
    /// A line of the walk's log, `{"progress": {...}}`; `None` for one that
    /// is not a progress line, or a `served` one.
    pub fn parse(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text.trim()).ok()?;
        Self::of(value.get("progress")?)
    }

    /// The object under `progress`, as `jobs::show::newest_progress` hands it.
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

/// Where a list a walk answered with came from, as its `served` line says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedLine {
    pub list: ListKind,
    /// Its provenance, as `Provenance::as_str` spells it.
    pub from: String,
    pub taken_at: Option<Epoch>,
    /// How its walk ended (`StopReason::as_str`).
    pub reason: Option<String>,
    /// Instagram said it shows only part of the list.
    pub limited: bool,
}

impl ServedLine {
    /// A line of the walk's log; `None` for one that is not a `served` line.
    pub fn parse(text: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(text.trim()).ok()?;
        Self::of(value.get("progress")?)
    }

    /// The object under `progress`.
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

/// How a scan's walk ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    pub exit: Outcome,
    /// The finer token of its failure (`ExitError::reason`).
    pub reason: Option<String>,
    pub cooldown_until: Option<Epoch>,
    pub retry_at: Option<Epoch>,
    pub served: Vec<ServedLine>,
}

impl Ended {
    /// `jobs::show::finished`'s document as a typed [`snob_core::doc::jobs::Finished`].
    fn of_finished(finished: &snob_core::doc::jobs::Finished) -> Self {
        let error = finished.error.as_ref().and_then(|e| e.get("error"));
        let exit = finished
            .exit_number
            .and_then(crate::foundations::exit::outcome_of)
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

    /// `jobs::show::finished`'s document.
    fn of(finished: &Value) -> Self {
        let error = &finished["error"]["error"];
        let exit = finished["exit_number"]
            .as_i64()
            .and_then(|number| i32::try_from(number).ok())
            .and_then(crate::foundations::exit::outcome_of)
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

/// How a scan ended, as a front tells it ([`Look::end`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Whole,
    /// Whole, and no list was read: each one's counter had not moved, so what
    /// was stored is what the scan crossed.
    Unchanged,
    /// Stopped by its `stop` file or an interruption: what was read is kept.
    Stopped,
    /// A list ended short, and why: the scan is not crossed.
    Short {
        list: ListKind,
        why: Why,
    },
    /// Its lists were read at different moments: not crossed.
    Apart,
    /// It failed otherwise.
    Failed(Outcome),
}

/// Why a list of a scan ended short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Instagram said it shows only part of the list.
    Limited,
    /// Short of its declared size past what one walk reads.
    Truncated,
    /// Instagram pushed back, its cooldown until then.
    PushBack {
        until: Option<Epoch>,
    },
    Network,
    /// The session died or was signed out.
    Session,
    /// Canceled, or at a page limit.
    Stopped,
    /// Another walk holds it, taken over after `until` when one is said.
    Elsewhere {
        until: Option<Epoch>,
    },
}

impl Why {
    /// A list's walk that ended as `reason` (`StopReason::as_str`), `limited`
    /// when Instagram said so, its push-back's cooldown until `until`; none
    /// for one that ended whole or is still open.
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
    /// Reads a scan's view directly from an `api::jobs::JobShow` answer.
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

    /// How it ended, `reading` the list its walk was on; `None` while it
    /// goes. **Every end is told by what the job said**: a list served short
    /// by how its walk stopped, else the refusal's reason or exit, never
    /// guessed from what was served.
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
    /// Both lists were answered from the store after a counter said they had
    /// not moved.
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
        // The list it did not get to: the one being read, else the first not served.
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

/// A scan's job as a front shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub status: Status,
    /// Where its walk is.
    pub progress: Option<Line>,
    /// The lists it is done with.
    pub served: Vec<ServedLine>,
    /// About how long it has left, the fewest and the most seconds
    /// (`jobs::show::eta`).
    pub left: Option<(u64, u64)>,
    /// How it ended, once it has.
    pub ended: Option<Ended>,
}

/// The job `id` of `account`'s, read from its files; `None` when there is
/// none. **Reads files only.**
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

/// Asks the job `id` of `account`'s to stop, by its `stop` file; `false`
/// when it was over already, or is not there.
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

        /// Whatever a log line holds, it reads as progress or as none.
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
