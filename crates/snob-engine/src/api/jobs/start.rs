//! A scan of an account's two lists started as a job of the `snob` beside
//! the front (`jobs::scan::start`), for a front that runs no job of its own:
//! it goes on when the front's page or window is left, and is read and
//! stopped as any job is ([`super::JobShow`], [`super::JobCancel`]).
//! **Another account's lists need a yes, asked before the account is
//! resolved**, as a scan's own (`lists::ahead`); its job's command then
//! carries the `-y` that yes is. With no binary to start it is refused
//! before anybody is asked (`no_helper`). It sends nothing itself: the job
//! reads, held to the account's pace and cooldown as any walk is.

use serde::Serialize;
use snob_core::doc::jobs::{Detached, Started};

use crate::api::lists::Walk;
use crate::api::{Ahead, Before, Cx, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};
use crate::jobs::scan::{self, NotStarted, ScanJob};

pub struct JobStart;

/// Whose lists, and who starts the job.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The account, as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// The front starting it, as `snob jobs` shows it.
    pub started_by: String,
}

/// What a start is called where it is refused.
const DOING: &str = "a scan as a job";

impl UseCase for JobStart {
    const SPEC: Spec = Spec {
        name: "job_start",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No(
                "the command line makes a walk's job in its own process (`--background`, \
                 `__job start`), which is what this starts",
            ),
            mcp: Offer::No(
                "an agent's long walk is a task of `snob_list` or `snob_scan`, whose job the \
                 server makes",
            ),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = Started;

    fn ahead(before: &Before<'_>, request: &Request) -> Result<Ahead<Started>, Failure> {
        before.engine().helper_needed(DOING)?;
        crate::api::lists::ahead(
            before,
            crate::api::lists::scan::BOTH,
            &Walk::of(request.target.clone()),
            None,
        )
    }

    fn run(cx: Cx, request: Request) -> Run<Started> {
        let engine = cx.engine().clone();
        let account = cx
            .account_paths()
            .ok_or_else(crate::foundations::sentences::no_session);
        Box::pin(async move {
            let account = account?;
            let job = ScanJob {
                target: request.target,
            };
            let started_by = request.started_by;
            // Blocking: it waits for `__job start` to answer.
            let started =
                tokio::task::spawn_blocking(move || scan::start(&account, &job, &started_by))
                    .await
                    .map_err(anyhow::Error::from)?;
            match started {
                Ok(started) => Ok(Started {
                    job_id: started.id.to_string(),
                    reused: started.reused,
                    detached: Some(if started.ends_with_the_client {
                        Detached::InClientJob
                    } else {
                        Detached::LeftJob
                    }),
                }),
                Err(NotStarted::NoSnob) => {
                    Err(engine.helper_needed(DOING).err().unwrap_or_else(|| {
                        Failure::of(anyhow::anyhow!("{DOING} found no snob to start"))
                    }))
                }
                Err(NotStarted::Refused(refused)) => Err(Failure::of(refused.into())),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::doc::error::Reason;
    use snob_core::outcome::Outcome;
    use snob_core::{Epoch, Pk};

    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Helper, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::registry::Registry;
    use crate::store::secrets::SecretStore;

    const ME: Pk = Pk::new(42);

    /// An engine of its own directory, with a binary to start jobs with or
    /// none, `ME` listed or nobody, that starts nothing whatever it is asked.
    async fn sandbox(name: &str, helper: bool, listed: bool) -> (tempfile::TempDir, Engine) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-job-start-{name}-{}",
            std::process::id()
        ));
        if listed {
            Registry::update(&paths, |registry| {
                registry.upsert(ME, "me", Epoch::new(1));
                registry.active = Some(ME);
            })
            .unwrap();
        }
        let engine = Engine::open(EngineConfig {
            helper: helper.then(|| Helper {
                program: tmp.path().join("no-such-snob"),
                globals: Vec::new(),
                owner_globals: Vec::new(),
            }),
            transport: Transport::Nothing,
            ..EngineConfig::new(paths, secrets)
        })
        .await
        .unwrap()
        .engine;
        (tmp, engine)
    }

    fn scan(target: Option<&str>) -> Request {
        Request {
            target: target.map(str::to_string),
            started_by: "test".into(),
        }
    }

    /// No binary to start is refused first, nobody signed in is no session,
    /// and another account's lists need a yes before anything starts.
    #[tokio::test]
    async fn a_start_is_refused_ahead_without_a_helper_a_session_or_a_yes() {
        let (_tmp, alone) = sandbox("no-helper", false, true).await;
        let refused = alone
            .run::<JobStart>(Call::quiet(Who::Active), scan(None))
            .await
            .unwrap_err();
        assert_eq!(refused.reason(), Some(Reason::NoHelper));

        let (_tmp, nobody) = sandbox("no-session", true, false).await;
        let refused = nobody
            .run::<JobStart>(Call::quiet(Who::Active), scan(None))
            .await
            .unwrap_err();
        assert_eq!(refused.kind(), Outcome::NoSession);

        let (tmp, listed) = sandbox("consent", true, true).await;
        let account = AppPaths::rooted_at(tmp.path()).account(ME);
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        account.admit_session(session.created_at).unwrap();
        listed
            .secrets()
            .session_of(&account)
            .save(&session)
            .unwrap();
        let refused = listed
            .run::<JobStart>(Call::quiet(Who::Active), scan(Some("someone")))
            .await
            .unwrap_err();
        assert_eq!(refused.reason(), Some(Reason::ConsentRequired));
        assert!(!account.jobs_dir().exists(), "no job was made");
        listed.secrets().session_of(&account).delete().unwrap();
    }
}
