use snob_core::doc::error::Reason;
use snob_core::{Epoch, Pk};
use snob_engine::api::app::settings::Change;
use snob_engine::api::automations::inspect::Request as Inspect;
use snob_engine::api::{self, Call, Who};
use snob_engine::automation::automations::inspect::Inspected;
use snob_engine::platform::log;

use super::EngineBackend;
use crate::backend::{
    Answer, Automation, AutomationsBackend, Library, Next, NotKept, Problem, Run, RunGoing,
    RunRefused, TypedWebhookSecrets, WebhookSecrets,
};
use crate::state::prefs::Prefs;

impl AutomationsBackend for EngineBackend {
    fn automations(&self) -> Answer<Option<Vec<Automation>>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match engine
                .run::<api::automations::AutomationsList>(
                    Call::quiet(Who::Nobody),
                    api::automations::list::Request {},
                )
                .await
            {
                Ok(listed) => {
                    for sentence in &listed.document.unreadable {
                        tracing::warn!(why = %sentence, "an automation could not be read");
                    }
                    Some(listed.kept)
                }
                Err(refused) => {
                    tracing::warn!(
                        why = %refused.doc.message,
                        "automations could not be listed"
                    );
                    None
                }
            }
        })
    }

    fn automation_problems(&self, automation: Automation) -> Answer<Vec<Problem>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match inspected(
                &engine,
                Inspect::Problems {
                    automation: automation.into(),
                },
            )
            .await
            {
                Some(Inspected::Problems(problems)) => problems,
                _ => Vec::new(),
            }
        })
    }

    fn save_automation(&self, automation: Automation) -> Answer<Result<(), NotKept>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            engine
                .run::<api::automations::AutomationEdit>(
                    Call::quiet(Who::Nobody),
                    api::automations::edit::Request::Save {
                        automation: automation.into(),
                    },
                )
                .await
                .map(drop)
                .map_err(|refused| {
                    log::failed(
                        &refused
                            .into_error()
                            .context("an automation could not be kept"),
                    );
                    NotKept
                })
        })
    }

    fn remove_automation(&self, id: String) -> Answer<bool> {
        let engine = self.engine.clone();
        let gone = id.clone();
        self.remember(move |prefs| {
            crate::state::notices::quieted(&mut prefs.quiet_automations, &gone, false)
        });
        self.runtime.run(move || async move {
            match engine
                .run::<api::automations::AutomationEdit>(
                    Call::quiet(Who::Nobody),
                    api::automations::edit::Request::Remove { id },
                )
                .await
            {
                Ok(snob_core::doc::automations::AutomationEdited::Removed { removed, .. }) => {
                    removed
                }
                Ok(_) => false,
                Err(refused) => {
                    log::failed(
                        &refused
                            .into_error()
                            .context("an automation could not be removed"),
                    );
                    false
                }
            }
        })
    }

    fn notifications_available(&self) -> bool {
        snob_engine::automation::automations::notify::available()
    }

    fn webhook_secrets(&self, id: String, node: u32) -> Answer<WebhookSecrets> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match inspected(&engine, Inspect::WebhookKept { id, node }).await {
                Some(Inspected::WebhookSecrets {
                    token, signing_key, ..
                }) => WebhookSecrets { token, signing_key },
                _ => WebhookSecrets::default(),
            }
        })
    }

    fn keep_webhook_secrets(
        &self,
        id: String,
        node: u32,
        typed: TypedWebhookSecrets,
    ) -> Answer<Result<(), NotKept>> {
        let secrets = self.secrets.clone();
        self.runtime.run(move || async move {
            snob_engine::automation::automations::keep_webhook_secrets(
                &secrets,
                &id,
                node,
                typed.token.as_ref(),
                typed.signing_key.as_ref(),
                typed.forget,
            )
            .map_err(|e| {
                log::failed(&e.context("a webhook's secret could not be kept"));
                NotKept
            })
        })
    }

    fn new_automation_id(&self) -> Answer<String> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match engine
                .run::<api::automations::AutomationEdit>(
                    Call::quiet(Who::Nobody),
                    api::automations::edit::Request::NewId,
                )
                .await
            {
                Ok(snob_core::doc::automations::AutomationEdited::Id { id }) => id,
                Ok(_) => String::new(),
                Err(refused) => {
                    log::failed(
                        &refused
                            .into_error()
                            .context("a new automation id could not be made"),
                    );
                    String::new()
                }
            }
        })
    }

    fn automation_runs(&self, id: String) -> Answer<Vec<Run>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match inspected(&engine, Inspect::Runs { id, limit: 50 }).await {
                Some(Inspected::Runs { runs, .. }) => runs,
                _ => Vec::new(),
            }
        })
    }

    fn runs_looked_at(&self) -> Answer<Vec<(Automation, Option<Run>)>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            let call = || Call::quiet(Who::Nobody);
            let listed = match engine
                .look::<api::automations::AutomationsList>(
                    call(),
                    api::automations::list::Request {},
                )
                .await
            {
                Ok(listed) => listed.kept,
                Err(refused) => {
                    tracing::debug!(why = %refused.doc.message, "the runs were not looked at");
                    return Vec::new();
                }
            };
            let mut newest = Vec::with_capacity(listed.len());
            for automation in listed {
                let id = automation.id.clone();
                let runs = engine
                    .look::<api::automations::AutomationInspect>(
                        call(),
                        Inspect::Runs { id, limit: 1 },
                    )
                    .await;
                let run = match runs {
                    Ok(Inspected::Runs { runs, .. }) => runs.into_iter().next(),
                    _ => None,
                };
                newest.push((automation, run));
            }
            newest
        })
    }

    fn automation_library(&self, id: String) -> Answer<Option<Library>> {
        let (engine, paths) = (self.engine.clone(), self.paths.clone());
        self.runtime.run(move || async move {
            let call = Call::quiet(super::in_use(&paths).map_or(Who::Active, Who::Pk));
            engine
                .run::<api::automations::AutomationLibrary>(
                    call,
                    api::automations::library::Request { id },
                )
                .await
                .inspect_err(|refused| {
                    tracing::warn!(why = %refused.doc.message, "a library could not be read");
                })
                .ok()
        })
    }

    fn next_automation_run(&self, automation: Automation) -> Answer<Next> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match inspected(
                &engine,
                Inspect::NextRun {
                    automation: automation.into(),
                },
            )
            .await
            {
                Some(Inspected::NextRun(next)) => next,
                _ => Next::Never,
            }
        })
    }

    fn run_automation(&self, id: String) -> Answer<Result<(), RunRefused>> {
        let (engine, paths) = (self.engine.clone(), self.paths.clone());
        self.runtime.run(move || async move {
            let call = Call::quiet(super::in_use(&paths).map_or(Who::Active, Who::Pk));
            let request = api::automations::start::Request {
                id,
                flags: Vec::new(),
            };
            let no_snob = |refused: &api::Failure| refused.reason() == Some(Reason::NoHelper);
            if let Err(refused) = engine.ahead::<api::automations::AutomationStart>(&call, &request)
            {
                let why = if no_snob(&refused) {
                    RunRefused::NoSnob
                } else {
                    RunRefused::CannotRun
                };
                tracing::info!(why = %refused.doc.message, "an automation was not started");
                return Err(why);
            }
            if cfg!(feature = "testing") {
                return Err(RunRefused::TestBuild);
            }
            engine
                .run::<api::automations::AutomationStart>(call, request)
                .await
                .map(drop)
                .map_err(|refused| {
                    let why = if no_snob(&refused) {
                        RunRefused::NoSnob
                    } else {
                        RunRefused::Failed
                    };
                    log::failed(
                        &refused
                            .into_error()
                            .context("an automation could not be started"),
                    );
                    why
                })
        })
    }

    fn run_due_automations(&self) {
        let engine = self.engine.clone();
        drop(self.runtime.run(move || async move {
            if cfg!(feature = "testing") {
                return;
            }
            if let Err(refused) = engine
                .run::<api::automations::AutomationsDue>(
                    Call::quiet(Who::Nobody),
                    api::automations::due::Request {},
                )
                .await
            {
                tracing::info!(why = %refused.doc.message, "the schedules were not run");
            }
        }));
    }

    fn starts_with_system(&self) -> Answer<bool> {
        self.app_setting(|told| told.start_with_system, false)
    }

    fn start_with_system(&self, on: bool) -> Answer<bool> {
        self.change_app(Change {
            start_with_system: Some(on),
            ..Change::default()
        })
    }

    fn keeps_in_tray(&self) -> Answer<bool> {
        self.app_setting(|told| told.keep_in_tray, crate::background::KEEPS_IN_TRAY)
    }

    fn remember_keeps_in_tray(&self, on: bool) {
        drop(self.change_app(Change {
            keep_in_tray: Some(on),
            ..Change::default()
        }));
    }

    fn incognito(&self) -> Answer<bool> {
        self.app_setting(|told| told.incognito, true)
    }

    fn remember_incognito(&self, on: bool) {
        drop(self.change_app(Change {
            incognito: Some(on),
            ..Change::default()
        }));
    }

    fn offered_start_with_system(&self) -> Answer<bool> {
        let paths = self.paths.clone();
        self.runtime
            .run(move || async move { Prefs::load(&paths).offered_start_with_system })
    }

    fn remember_offered_start_with_system(&self) {
        self.remember(|prefs| prefs.offered_start_with_system = true);
    }

    fn scheduler_alive(&self) -> Answer<bool> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            matches!(
                inspected(&engine, Inspect::SchedulerAlive).await,
                Some(Inspected::SchedulerAlive(true))
            )
        })
    }

    fn run_going(&self, run: i64) -> Answer<Option<RunGoing>> {
        let engine = self.engine.clone();
        self.runtime.run(move || async move {
            match inspected(&engine, Inspect::Going { run }).await {
                Some(Inspected::Going { going, .. }) => going,
                _ => None,
            }
        })
    }

    fn quiet_automations(&self) -> Answer<Vec<String>> {
        let paths = self.paths.clone();
        self.runtime
            .run(move || async move { Prefs::load(&paths).quiet_automations })
    }

    fn remember_quiet_automation(&self, id: String, quiet: bool) {
        tracing::info!(quiet, "whether an automation's runs are told changed");
        self.remember(move |prefs| {
            crate::state::notices::quieted(&mut prefs.quiet_automations, &id, quiet);
        });
    }

    fn tell_of_runs(&self, open: bool) -> Answer<Option<Epoch>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            if cfg!(feature = "testing") {
                return None;
            }
            snob_engine::automation::automations::notify::app_tells(
                &paths,
                snob_core::clock::now(),
                open,
            )
        })
    }

    fn remember_introduced(&self, pk: Pk) {
        self.remember(move |prefs| {
            if !prefs.introduced.contains(&pk) {
                prefs.introduced.push(pk);
            }
        });
    }
}

async fn inspected(engine: &snob_engine::Engine, request: Inspect) -> Option<Inspected> {
    engine
        .run::<api::automations::AutomationInspect>(Call::quiet(Who::Nobody), request)
        .await
        .inspect_err(|refused| {
            tracing::warn!(why = %refused.doc.message, "an automation could not be inspected");
        })
        .ok()
}
