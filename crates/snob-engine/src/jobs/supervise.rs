use std::process::Stdio;
use std::time::{Duration, Instant};

use crate::store::fs_security::{rename_patiently, try_lock_file};
use crate::store::paths::{AccountPaths, JobId};
use anyhow::Result;

use super::{GRACE, HEARTBEAT, Job, SCHEMA, State, Status, file, read, show, write};
use snob_core::outcome::Outcome;
use snob_core::telemetry::{Event, JobEvent};

const POLL: Duration = Duration::from_secs(1);

const LOCK_WITHIN: Duration = Duration::from_secs(5);

#[cfg(windows)]
const NO_WINDOW: u32 = windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

pub async fn run(
    account: &AccountPaths,
    id: &str,
    globals: &[std::ffi::OsString],
    max_wait: Option<Duration>,
) -> Result<Outcome> {
    let Some(id) = JobId::parse(id) else {
        return Err(show::no_such_job(id));
    };
    let dir = account.job_dir(&id);
    if !dir.is_dir() {
        return Err(show::no_such_job(id.as_str()));
    }
    let Some(_lock) = take_lock(&file(&dir, "lock")).await? else {
        tracing::warn!(job = %id, "another supervisor holds this job");
        return Ok(Outcome::Error);
    };
    let before = read::<State>(&dir, "state.json");
    if before.as_ref().is_some_and(|state| state.status.is_over()) {
        return Ok(Outcome::Ok);
    }

    let now = now();
    let mut state = State {
        status: Status::Running,
        started_at: now,
        updated_at: now,
        finished_at: None,
        exit_number: None,
        cancel: false,
        failure: None,
        supervisor_pid: Some(std::process::id()),
        child_pid: None,
    };
    let job: Option<Job> = read(&dir, "job.json");
    let checked = match &job {
        Some(job)
            if job.schema == SCHEMA && job.id == id.as_str() && job.viewer_pk == account.pk() =>
        {
            super::line::read(&job.argv)
        }
        _ => Err("the job's record is not one this build runs".to_string()),
    };
    let checked = match checked {
        Ok(checked) => checked,
        Err(why) => {
            tracing::warn!(job = %id, %why, "the job's command line was refused");
            return end(&dir, state, Status::Failed, None, Some("refused_argv"));
        }
    };
    let created_at = job.as_ref().map_or(now, |job| job.created_at);
    if gone_already(before.as_ref(), created_at, now) {
        tracing::warn!(job = %id, "the job was already read as lost; not running it");
        let alive = before.as_ref().map_or(created_at, |s| s.updated_at);
        state.status = Status::Lost;
        state.started_at = before.as_ref().map_or(alive, |s| s.started_at);
        state.updated_at = alive;
        state.finished_at = Some(now);
        state.failure = Some("started_late".into());
        state.child_pid = before.as_ref().and_then(|s| s.child_pid);
        write(&dir, "state.json", &state)?;
        return Ok(Outcome::Ok);
    }
    if file(&dir, "stop").exists() {
        state.cancel = true;
        return end(&dir, state, Status::Canceled, None, None);
    }
    write(&dir, "state.json", &state)?;

    let mut command = std::process::Command::new(crate::platform::system::exe::program()?);
    command
        .args(
            crate::platform::system::exe::Work::Walk {
                max_wait,
                command: &checked.args,
            }
            .argv(globals.iter().cloned()),
        )
        .stdin(Stdio::piped())
        .stdout(private(&file(&dir, "out.json.partial"), false)?)
        .stderr(private(&file(&dir, "err.log"), true)?);
    for name in super::NEVER_INHERITED {
        command.env_remove(name);
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, NO_WINDOW);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            tracing::warn!(job = %id, error = %e, "the walk could not be started");
            return end(&dir, state, Status::Failed, None, Some("not_started"));
        }
    };
    drop(command);
    told(JobEvent::Started, None);
    state.child_pid = Some(child.id());
    write(&dir, "state.json", &state)?;

    let token = crate::platform::system::interrupt::root();
    let mut stdin = child.stdin.take();
    let mut asked: Option<Instant> = None;
    let mut killed = false;
    let mut beat = Instant::now();
    let exited = loop {
        if let Some(status) = child.try_wait()? {
            break status.code();
        }
        let stop_file = file(&dir, "stop").exists();
        if asked.is_none() && (stop_file || token.is_canceled()) {
            state.cancel = stop_file;
            drop(stdin.take());
            asked = Some(Instant::now());
        }
        if asked.is_some_and(|at| at.elapsed() > GRACE) {
            killed = child.kill().is_ok();
            if killed {
                told(JobEvent::Killed, Some(Outcome::Interrupted));
            }
            break child.wait()?.code();
        }
        if beat.elapsed() >= HEARTBEAT {
            state.updated_at = self::now();
            let _ = write(&dir, "state.json", &state);
            beat = Instant::now();
        }
        tokio::time::sleep(POLL).await;
    };
    state.cancel = state.cancel || file(&dir, "stop").exists();

    let partial = file(&dir, "out.json.partial");
    if partial.exists() {
        rename_patiently(&partial, &file(&dir, "out.json"))?;
    }
    let reason = show::told_reason(&dir);
    let status = status_for(exited, reason.as_deref(), killed, state.cancel);
    end(&dir, state, status, exited, None)
}

fn status_for(exited: Option<i32>, reason: Option<&str>, killed: bool, cancel: bool) -> Status {
    let interrupted = exited.is_some_and(|number| {
        crate::foundations::exit::outcome_told(number, reason) == Some(Outcome::Interrupted)
    });
    match exited {
        Some(0) => Status::Succeeded,
        _ if killed && cancel => Status::Canceled,
        _ if killed => Status::Stopped,
        None if cancel => Status::Canceled,
        _ if interrupted && cancel => Status::Canceled,
        _ if interrupted => Status::Stopped,
        _ => Status::Failed,
    }
}

fn end(
    dir: &std::path::Path,
    mut state: State,
    status: Status,
    exit_number: Option<i32>,
    failure: Option<&str>,
) -> Result<Outcome> {
    match status {
        Status::Succeeded => told(JobEvent::Finished, Some(Outcome::Ok)),
        Status::Failed => told(JobEvent::Finished, Some(Outcome::Error)),
        Status::Stopped => told(JobEvent::Finished, Some(Outcome::Interrupted)),
        Status::Canceled => told(JobEvent::Canceled, Some(Outcome::Interrupted)),
        Status::Queued | Status::Running | Status::Lost => {}
    }
    let now = now();
    state.status = status;
    state.updated_at = now;
    state.finished_at = Some(now);
    state.exit_number = exit_number;
    state.failure = failure.map(String::from);
    write(dir, "state.json", &state)?;
    Ok(Outcome::Ok)
}

fn now() -> i64 {
    snob_core::clock::now_ms().get()
}

fn told(what: JobEvent, outcome: Option<Outcome>) {
    crate::telemetry::record(Event::Job { what, outcome });
}

fn gone_already(before: Option<&State>, created_at: i64, now: i64) -> bool {
    super::derive(before, false, created_at, now) == Status::Lost
}

async fn take_lock(path: &std::path::Path) -> Result<Option<std::fs::File>> {
    let deadline = Instant::now() + LOCK_WITHIN;
    loop {
        if let Some(lock) = try_lock_file(path)? {
            return Ok(Some(lock));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn private(path: &std::path::Path, append: bool) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).write(true);
    if append {
        options.append(true);
    } else {
        options.truncate(true);
    }
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_killed_past_its_grace_ended_as_it_was_asked_to() {
        for left_with in [Some(1), None, Some(137)] {
            assert_eq!(status_for(left_with, None, true, true), Status::Canceled);
            assert_eq!(status_for(left_with, None, true, false), Status::Stopped);
        }
        assert_eq!(status_for(Some(0), None, true, true), Status::Succeeded);
        assert_eq!(status_for(Some(0), None, false, false), Status::Succeeded);
        assert_eq!(status_for(Some(130), None, false, true), Status::Canceled);
        assert_eq!(status_for(None, None, false, true), Status::Canceled);
        assert_eq!(status_for(Some(130), None, false, false), Status::Stopped);
        assert_eq!(status_for(Some(1), None, false, true), Status::Failed);
        assert_eq!(status_for(None, None, false, false), Status::Failed);
    }

    #[test]
    fn a_walk_that_wanted_a_yes_or_patience_stopped_as_an_interrupted_one_did() {
        assert_eq!(status_for(Some(6), None, false, false), Status::Stopped);
        assert_eq!(
            status_for(Some(6), Some("consent_required"), false, false),
            Status::Stopped
        );
        assert_eq!(
            status_for(Some(5), Some("budget_wait"), false, false),
            Status::Stopped
        );
        assert_eq!(
            status_for(Some(5), Some("budget_wait"), false, true),
            Status::Canceled
        );
        assert_eq!(status_for(Some(5), None, false, false), Status::Failed);
        assert_eq!(
            status_for(Some(2), Some("usage"), false, false),
            Status::Failed
        );
    }

    #[test]
    fn a_job_read_as_lost_is_not_run_again() {
        let made = 1_000_000;
        let lost_after = super::super::LOST_AFTER.as_millis() as i64;
        assert!(!gone_already(None, made, made + 10));
        assert!(!gone_already(None, made, made + lost_after));
        assert!(gone_already(None, made, made + lost_after + 1));
        let running = State {
            status: Status::Running,
            started_at: made,
            updated_at: made,
            finished_at: None,
            exit_number: None,
            cancel: false,
            failure: None,
            supervisor_pid: None,
            child_pid: None,
        };
        assert!(gone_already(Some(&running), made, made + 10));
    }
}
