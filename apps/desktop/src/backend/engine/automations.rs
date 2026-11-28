//! Automations, schedules, problems, history and on-demand runs on the engine.

use snob_core::Pk;
use snob_engine::platform::log;

use super::Engine;
use crate::backend::{Answer, Automation, AutomationsBackend, Next, Problem, Run};
use crate::state::prefs::Prefs;

impl AutomationsBackend for Engine {
    fn automations(&self) -> Answer<Vec<Automation>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            let kept = snob_engine::automation::automations::all(&paths);
            for sentence in &kept.unreadable {
                tracing::warn!(why = %sentence, "an automation could not be read");
            }
            kept.automations
        })
    }

    fn automation_problems(&self, automation: Automation) -> Answer<Vec<Problem>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            snob_engine::automation::automations::problems(&paths, &automation)
        })
    }

    fn save_automation(&self, automation: Automation) -> Answer<Result<(), String>> {
        let (paths, secrets) = (self.paths.clone(), self.secrets.clone());
        self.runtime.run(move || async move {
            snob_engine::automation::automations::save(&paths, &secrets, &automation).map_err(|e| {
                let why = e.to_string();
                log::failed(&e.context("an automation could not be kept"));
                why
            })
        })
    }

    fn remove_automation(&self, id: String) -> Answer<bool> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            snob_engine::automation::automations::remove(&paths, &id).unwrap_or_else(|e| {
                log::failed(&e.context("an automation could not be removed"));
                false
            })
        })
    }

    fn new_automation_id(&self) -> Answer<String> {
        let paths = self.paths.clone();
        self.runtime
            .run(move || async move { snob_engine::automation::automations::new_id(&paths) })
    }

    fn automation_runs(&self, id: String) -> Answer<Vec<Run>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            snob_engine::automation::automations::runs(&paths, &id, 50, snob_core::clock::now())
                .unwrap_or_default()
        })
    }

    fn next_automation_run(&self, automation: Automation) -> Answer<Next> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            snob_engine::automation::automations::next_run(
                &paths,
                &automation,
                snob_core::clock::now(),
            )
            .map_or(Next::Never, |(next, _)| next)
        })
    }

    fn run_automation(&self, id: String) -> Answer<Result<(), String>> {
        let paths = self.paths.clone();
        self.runtime.run(move || async move {
            use snob_engine::automation::automations;
            // A test build's files are a sandbox's, and the `snob` it would
            // start knows nothing of it: **nothing is started**, the door
            // below never reached. What the engine refuses without starting
            // anything, an automation not finished, it still refuses as the
            // door says it, from one read of its problems.
            if cfg!(feature = "testing") {
                let kept = automations::all(&paths).automations;
                let unfinished =
                    kept.iter()
                        .find(|automation| automation.id == id)
                        .and_then(|automation| {
                            let problem = automations::problems_among(automation, &kept)
                                .into_iter()
                                .next()?;
                            let printable = snob_core::model::printable;
                            Some(format!(
                                "\"{}\" cannot run: {}",
                                printable(&automation.id),
                                printable(&problem.to_string())
                            ))
                        });
                return Err(unfinished
                    .unwrap_or_else(|| "a test build starts no run of an automation".to_string()));
            }
            // `watch start`'s and `snob_automation_run`'s door: one that is
            // not finished is refused, and nothing is started.
            automations::kept::start_automation(&paths, &id, &[])
                .map(drop)
                .map_err(|e| {
                    let why = e.to_string();
                    log::failed(&e.context("an automation could not be started"));
                    why
                })
        })
    }

    fn remember_introduced(&self, pk: Pk) {
        let paths = self.paths.clone();
        drop(self.runtime.run(move || async move {
            Prefs::change(&paths, |prefs| {
                if !prefs.introduced.contains(&pk) {
                    prefs.introduced.push(pk);
                }
            });
        }));
    }
}
