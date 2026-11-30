//! The jobs an account runs in the background: shown, listed and stopped.
//! **Only the account the call acts as**, from its files alone: a job of
//! another account is no job here (`automation::jobs::show`).

pub mod cancel;
pub mod list;
pub mod show;

pub use cancel::JobCancel;
pub use list::JobList;
pub use show::JobShow;

use serde::de::DeserializeOwned;
use serde_json::Value;
use snob_core::doc::jobs::{Job, Shown};

use crate::api::{Cx, Failure, Offer};
use crate::automation::jobs::show as record;
use crate::automation::jobs::{Seen, line, sweep_if_free};
use crate::engine::Engine;
use crate::platform::system::interrupt;
use crate::runtime::account::Registry;
use crate::store::paths::AccountPaths;
use crate::store::paths::JobId;
use snob_core::Pk;
use snob_ig::pace::CancelToken;

/// Why the app offers none of them: its scans are its jobs, and it reads
/// them as the scans they are (`jobs::scan`).
const NOT_IN_THE_APP: Offer =
    Offer::No("the app shows a scan's job as the scan it runs (`jobs::scan`), never as a job");

/// The account signed in here whose jobs hold `id`, from files alone: how a
/// front that may act as any of them (`snob mcp --any-account`) reads a
/// task's id, which names no account. `None` when no account here holds it,
/// or `id` cannot be a job's.
pub fn owner(engine: &Engine, id: &str) -> Result<Option<Pk>, Failure> {
    let Some(id) = JobId::parse(id) else {
        return Ok(None);
    };
    let registry = Registry::load(engine.paths()).map_err(anyhow::Error::from)?;
    Ok(registry
        .accounts
        .iter()
        .map(|account| account.pk)
        .find(|pk| engine.paths().account(*pk).job_dir(&id).is_dir()))
}

/// The files of the account the call acts as: what each of these reads.
fn account(cx: &Cx) -> Result<AccountPaths, Failure> {
    Ok(cx
        .account_paths()
        .ok_or_else(crate::runtime::sentences::no_session)?)
}

/// What is past its keeping swept from `account` when nobody holds it:
/// the first thing each of these does once it runs.
fn swept(account: Result<AccountPaths, Failure>) -> Result<AccountPaths, Failure> {
    let account = account?;
    sweep_if_free(&account, now());
    Ok(account)
}

/// What stops a wait for a job: the front's stop, else the engine's.
fn stop(cx: &Cx) -> CancelToken {
    cx.front()
        .cancel
        .clone()
        .unwrap_or_else(|| interrupt::run_stop_under(cx.engine().stop()))
}

fn now() -> i64 {
    snob_core::clock::now_ms().get()
}

/// `seen` as its document and a person's words for it.
fn shown(seen: &Seen, asked: bool) -> Result<Shown, Failure> {
    let now = now();
    let whole = record::whole(seen, now, line::read);
    let ended =
        (!whole["finished"].is_null()).then(|| record::ended(&whole["finished"], seen.id.as_str()));
    Ok(Shown {
        job: read_back::<Job>(whole)?,
        line: record::line(seen, now, line::read),
        ended,
        asked,
    })
}

/// A job's record (`show::whole`, `show::row`) as its document.
fn read_back<T: DeserializeOwned>(record: Value) -> Result<T, Failure> {
    serde_json::from_value(record)
        .map_err(|e| anyhow::anyhow!("a job's record did not read as its document: {e}").into())
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use snob_core::doc::jobs::Row;
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::automation::jobs::{Detached, Job as Kept, SCHEMA, State, Status};
    use crate::store::paths::JobId;

    /// A finished walk of the fans, every file of it there.
    fn ended(dir: &std::path::Path) -> Seen {
        let now = now();
        std::fs::write(dir.join("out.json"), r#"[{"pk":1000,"username":"user0"}]"#).unwrap();
        std::fs::write(
            dir.join("err.log"),
            "{\"progress\":{\"event\":\"served\",\"list\":\"followers\",\"from\":\"walked\"}}\n\
             fans of the account: 1\n",
        )
        .unwrap();
        Seen {
            id: JobId::parse("j01M661CR224ZNFPRANE9AWWZDM").unwrap(),
            dir: dir.to_path_buf(),
            job: Some(Kept {
                schema: SCHEMA,
                id: "j01M661CR224ZNFPRANE9AWWZDM".into(),
                created_at: now - 60_000,
                viewer_pk: Pk::new(42),
                tool: Some("snob_list".into()),
                arguments: json!({ "list": "fans", "mode": "refresh" }),
                argv: ["fans", "--refresh", "--no-interactive"]
                    .map(String::from)
                    .to_vec(),
                globals: vec![],
                estimate: Some(json!({ "seconds": { "least": 1, "most": 2 } })),
                detached: Some(Detached::LeftJob),
                started_by: Some("claude-code 2.1".into()),
                max_wait_seconds: None,
            }),
            state: Some(State {
                status: Status::Succeeded,
                started_at: now - 59_000,
                updated_at: now - 1_000,
                finished_at: Some(now - 1_000),
                exit_number: Some(0),
                cancel: false,
                failure: None,
                supervisor_pid: None,
                child_pid: Some(7),
            }),
            held: false,
            stop_asked: false,
            status: Status::Succeeded,
        }
    }

    /// A job's id is found among the accounts signed in here, under the one
    /// whose jobs hold it, and under nobody's when none does.
    #[tokio::test]
    async fn a_jobs_owner_is_the_account_whose_jobs_hold_it() {
        use crate::engine::{EngineConfig, Transport};
        use crate::store::paths::AppPaths;
        use crate::store::registry::Registry as Kept;
        use crate::store::secrets::SecretStore;

        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let (me, other) = (Pk::new(42), Pk::new(43));
        Kept::update(&paths, |registry| {
            registry.upsert(me, "me", Epoch::new(1));
            registry.upsert(other, "other", Epoch::new(1));
            registry.active = Some(me);
        })
        .unwrap();
        let id = "j01M661CR224ZNFPRANE9AWWZDM";
        std::fs::create_dir_all(paths.account(other).job_dir(&JobId::parse(id).unwrap())).unwrap();
        let secrets = SecretStore::new(paths.clone(), true)
            .with_service(&format!("snob-ig-test-job-owner-{}", std::process::id()));
        let engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;

        assert_eq!(
            owner(&engine, id).unwrap(),
            Some(other),
            "not the active one"
        );
        assert_eq!(owner(&engine, "j00000000000000000000000000").unwrap(), None);
        assert_eq!(owner(&engine, "../other").unwrap(), None, "no job's id");
    }

    /// **Every key of a job's record is a key of its document**, and reads
    /// back as it was written: a key the record gains fails here, not in a
    /// front that would lose it.
    #[test]
    fn a_jobs_record_is_its_document_key_for_key() {
        let tmp = tempfile::tempdir().unwrap();
        let seen = ended(tmp.path());
        let now = now();
        let whole = record::whole(&seen, now, line::read);
        let job: Job = read_back(whole.clone()).unwrap();
        assert_eq!(snob_core::doc::Document::to_json(&job), whole);
        assert!(job.finished.is_some());
        let row = record::row(&seen, now, line::read);
        let read: Row = read_back(row.clone()).unwrap();
        assert_eq!(snob_core::doc::json(&read), row);
        assert_eq!(read.created_at, Epoch::new((now - 60_000) / 1000));
        let shown = shown(&seen, false).unwrap();
        assert!(shown.ended.is_some_and(|ended| ended.contains("1 account")));
        assert!(shown.line.contains("succeeded"), "{}", shown.line);
    }

    /// Every way a job stands is a token its document reads.
    #[test]
    fn every_status_is_one_the_document_reads() {
        let _: fn(Status) = |status| match status {
            Status::Queued
            | Status::Running
            | Status::Lost
            | Status::Succeeded
            | Status::Failed
            | Status::Canceled
            | Status::Stopped => {}
        };
        for status in [
            Status::Queued,
            Status::Running,
            Status::Lost,
            Status::Succeeded,
            Status::Failed,
            Status::Canceled,
            Status::Stopped,
        ] {
            let read: snob_core::doc::jobs::Status =
                serde_json::from_value(json!(status.as_str())).unwrap();
            assert_eq!(snob_core::doc::json(&read), json!(status.as_str()));
        }
        for detached in [Detached::LeftJob, Detached::InClientJob] {
            let read: snob_core::doc::jobs::Detached =
                serde_json::from_value(json!(detached.as_str())).unwrap();
            assert_eq!(snob_core::doc::json(&read), json!(detached.as_str()));
        }
    }
}
