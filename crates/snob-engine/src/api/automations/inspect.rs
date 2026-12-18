//! Read-only inspection of an automation's problems, runs, what a run going
//! reads, next run, scheduler activity and webhook keyring entries. Offered by the app alone:
//! the command line and MCP read the summary listing (`AutomationsList`), and
//! an agent never inspects drafts or keyring entries.

use serde::Serialize;

use crate::api::automations::Draft;
use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::automation::automations::{self, Next, inspect::Inspected};

pub struct AutomationInspect;

/// What the app asks about an automation or the scheduler.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "check", rename_all = "snake_case")]
pub enum Request {
    /// What keeps `automation` from running among the others kept here.
    Problems { automation: Draft },
    /// The newest `limit` runs of the automation `id`, newest first.
    Runs { id: String, limit: usize },
    /// When `automation` is next due, from its schedules and last run.
    NextRun { automation: Draft },
    /// Whether any scheduler asked within the last 30 minutes.
    SchedulerAlive,
    /// Whether the keyring holds a token and signing key for webhook `node`
    /// of automation `id`. Never returns the secrets themselves.
    WebhookKept { id: String, node: u32 },
    /// What the run `run` reads now, when it goes and says.
    Going { run: i64 },
}

impl UseCase for AutomationInspect {
    const SPEC: Spec = Spec {
        name: "automation_inspect",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::No(
                "the command line lists every automation's problems, runs and schedule at once \
                 with \"snob watch automations\"",
            ),
            mcp: Offer::No(
                "an agent inspects automations through snob_automations and never inspects drafts \
                 or keyring entries",
            ),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = Inspected;

    /// Nobody needs to be chosen: automations and `shared.db` are per user.
    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Active => Who::ActiveIfChosen,
            named => named,
        }
    }

    fn run(cx: Cx, request: Request) -> Run<Inspected> {
        let engine = cx.engine().clone();
        Box::pin(async move {
            let paths = engine.paths();
            let now = snob_core::clock::now();
            match request {
                Request::Problems { automation } => Ok(Inspected::Problems(automations::problems(
                    paths,
                    &automation,
                ))),
                Request::Runs { id, limit } => {
                    let runs = automations::runs(paths, &id, limit, now)?;
                    Ok(Inspected::Runs { id, runs })
                }
                Request::NextRun { automation } => {
                    let next = automations::next_run(paths, &automation, now)
                        .map_or(Next::Never, |(next, _)| next);
                    Ok(Inspected::NextRun(next))
                }
                Request::SchedulerAlive => Ok(Inspected::SchedulerAlive(
                    automations::scheduler_alive(paths, now),
                )),
                Request::WebhookKept { id, node } => {
                    let (token, signing_key) =
                        automations::webhook_secrets(engine.secrets(), &id, node);
                    Ok(Inspected::WebhookSecrets {
                        id,
                        node,
                        token,
                        signing_key,
                    })
                }
                Request::Going { run } => Ok(Inspected::Going {
                    run,
                    going: automations::going::of(paths, run)?,
                }),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use snob_core::Epoch;
    use snob_core::automation::{Account, Automation, Problem, Read, Step};

    use super::*;
    use crate::api::{Call, Engine, Who};
    use crate::engine::{EngineConfig, Transport};
    use crate::store::paths::AppPaths;
    use crate::store::secrets::SecretStore;

    /// Every inspection variant goes through the door without creating files
    /// or returning secret values.
    #[tokio::test]
    async fn problems_runs_next_scheduler_and_webhook_presence_are_inspected() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        paths.ensure_dirs().unwrap();
        let secrets = SecretStore::new(paths.clone(), true).with_service(&format!(
            "snob-ig-test-automation-inspect-{}",
            std::process::id()
        ));
        let engine: Engine = Engine::open(EngineConfig {
            transport: Transport::Nothing,
            ..EngineConfig::new(paths.clone(), secrets)
        })
        .await
        .unwrap()
        .engine;

        let empty = Automation::new("abcd0000", "Empty");
        let Inspected::Problems(problems) = engine
            .run::<AutomationInspect>(
                Call::quiet(Who::Nobody),
                Request::Problems {
                    automation: empty.clone().into(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("expected problems");
        };
        assert!(problems.contains(&Problem::NoTrigger));

        let mut manual = Automation::new("abcd0001", "Manual");
        let trigger = manual.insert(Step::Manual {}, (0, 0));
        let read = manual.insert(
            Step::Read {
                account: Some(Account::own(None)),
                what: Read::Fans,
                changes: None,
            },
            (200, 0),
        );
        manual.connect(trigger, read).unwrap();
        let Inspected::NextRun(next) = engine
            .run::<AutomationInspect>(
                Call::quiet(Who::Nobody),
                Request::NextRun {
                    automation: manual.into(),
                },
            )
            .await
            .unwrap()
        else {
            panic!("expected next run");
        };
        assert_eq!(next, Next::ByHand);

        let Inspected::Runs { runs, .. } = engine
            .run::<AutomationInspect>(
                Call::quiet(Who::Nobody),
                Request::Runs {
                    id: "abcd0001".into(),
                    limit: 50,
                },
            )
            .await
            .unwrap()
        else {
            panic!("expected runs");
        };
        assert!(runs.is_empty());

        let Inspected::SchedulerAlive(alive) = engine
            .run::<AutomationInspect>(Call::quiet(Who::Nobody), Request::SchedulerAlive)
            .await
            .unwrap()
        else {
            panic!("expected scheduler alive");
        };
        assert!(!alive);
        automations::scheduler_asked(&paths, snob_core::clock::now());
        let Inspected::SchedulerAlive(alive) = engine
            .run::<AutomationInspect>(Call::quiet(Who::Nobody), Request::SchedulerAlive)
            .await
            .unwrap()
        else {
            panic!("expected scheduler alive");
        };
        assert!(alive);

        let Inspected::WebhookSecrets {
            token, signing_key, ..
        } = engine
            .run::<AutomationInspect>(
                Call::quiet(Who::Nobody),
                Request::WebhookKept {
                    id: "abcd0001".into(),
                    node: 2,
                },
            )
            .await
            .unwrap()
        else {
            panic!("expected webhook secrets");
        };
        assert!(!token && !signing_key);

        let row = automations::record_automation_run_for_test(&paths, "abcd0001", Epoch::new(100))
            .unwrap();
        automations::finish_automation_run_for_test(
            &paths,
            row,
            Epoch::new(160),
            "ok",
            2,
            "done",
            None,
        )
        .unwrap();
        let Inspected::Runs { runs, .. } = engine
            .run::<AutomationInspect>(
                Call::quiet(Who::Nobody),
                Request::Runs {
                    id: "abcd0001".into(),
                    limit: 50,
                },
            )
            .await
            .unwrap()
        else {
            panic!("expected runs");
        };
        assert_eq!(runs.len(), 1);
    }
}
