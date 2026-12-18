//! Scripted automations, schedules, problems, history and on-demand runs.

use snob_core::{Epoch, Pk};
use snob_engine::automation::automations::library::refusal;
use snob_engine::automation::automations::problems_among;

use super::{Asked, Script, Scripted};
use crate::backend::RunGoing;
use crate::backend::{
    Answer, Automation, AutomationsBackend, Next, NotKept, Problem, Run, RunRefused,
    TypedWebhookSecrets, WebhookSecrets, answered,
};

impl Scripted {
    /// The automations kept now.
    pub fn automations(&self) -> Vec<Automation> {
        self.state().automations.clone()
    }
}

impl Script<'_> {
    /// An account remembered as past the automations' introduction.
    pub fn introduced(&mut self, pk: u64) -> &mut Self {
        self.0.introduced.push(pk.into());
        self
    }

    /// An automation already kept.
    pub fn automation(&mut self, automation: Automation) -> &mut Self {
        self.0.automations.push(automation);
        self
    }

    /// A run in the history of an automation, wherever it is put.
    pub fn run(&mut self, run: Run) -> &mut Self {
        self.0.runs.push(run);
        self
    }

    /// A run that "Run now" starts, there in the history once it is pressed.
    pub fn starts_run(&mut self, run: Run) -> &mut Self {
        self.0.started_runs.push(run);
        self
    }

    /// The run `id` ends with `outcome` and `found`, as the engine writes
    /// one down: no longer going.
    pub fn finish_run(&mut self, id: i64, outcome: &str, found: Option<&str>) -> &mut Self {
        for run in self.0.runs.iter_mut().filter(|run| run.id == id) {
            run.ended_at = Some(Epoch::new(run.started_at.get() + 60));
            run.outcome = Some(outcome.to_string());
            run.running = false;
            run.found = found.map(str::to_string);
        }
        self
    }

    /// What an automation kept of its runs.
    pub fn library(&mut self, library: crate::backend::Library) -> &mut Self {
        self.0.libraries.insert(library.automation.clone(), library);
        self
    }

    /// What the run `id` says it reads now.
    pub fn run_goes(&mut self, id: i64, going: RunGoing) -> &mut Self {
        self.0.runs_going.insert(id, going);
        self
    }

    /// When the app is said to have been open last.
    pub fn last_open(&mut self, at: Epoch) -> &mut Self {
        self.0.last_open = Some(at);
        self
    }

    /// An automation whose runs no notification tells of.
    pub fn quiet_automation(&mut self, id: &str) -> &mut Self {
        self.0.quiet_automations.push(id.to_string());
        self
    }

    /// When the next run of any automation is said to be.
    pub fn next_run(&mut self, next: Next) -> &mut Self {
        self.0.next_run = next;
        self
    }

    /// A scheduler said to run the automations.
    pub fn scheduler_alive(&mut self) -> &mut Self {
        self.0.scheduler_alive = true;
        self
    }

    /// From now on no automation can be kept.
    pub fn save_fails(&mut self) -> &mut Self {
        self.0.save_fails = true;
        self
    }
}

impl AutomationsBackend for Scripted {
    fn automations(&self) -> Answer<Vec<Automation>> {
        self.answer(Asked::Automations, |state| state.automations.clone())
    }

    fn runs_looked_at(&self) -> Answer<Vec<(Automation, Option<Run>)>> {
        self.answer(Asked::RunsLookedAt, |state| {
            state
                .automations
                .iter()
                .map(|automation| {
                    let newest = state
                        .runs
                        .iter()
                        .find(|run| run.automation == automation.id);
                    (automation.clone(), newest.cloned())
                })
                .collect()
        })
    }

    fn automation_problems(&self, automation: Automation) -> Answer<Vec<Problem>> {
        let kept = self.state().automations.clone();
        answered(problems_among(&automation, &kept))
    }

    fn save_automation(&self, automation: Automation) -> Answer<Result<(), NotKept>> {
        self.answer(Asked::SaveAutomation(automation.clone()), move |state| {
            if state.save_fails {
                return Err(NotKept);
            }
            match state
                .automations
                .iter_mut()
                .find(|kept| kept.id == automation.id)
            {
                Some(kept) => *kept = automation,
                None => state.automations.push(automation),
            }
            Ok(())
        })
    }

    fn remove_automation(&self, id: String) -> Answer<bool> {
        self.answer(Asked::RemoveAutomation(id.clone()), move |state| {
            let before = state.automations.len();
            state.automations.retain(|kept| kept.id != id);
            before != state.automations.len()
        })
    }

    fn notifications_available(&self) -> bool {
        true
    }

    fn webhook_secrets(&self, id: String, node: u32) -> Answer<WebhookSecrets> {
        let kept = self.state().webhook_secrets.get(&(id, node)).copied();
        answered(kept.unwrap_or_default())
    }

    fn keep_webhook_secrets(
        &self,
        id: String,
        node: u32,
        typed: TypedWebhookSecrets,
    ) -> Answer<Result<(), NotKept>> {
        let mut state = self.state();
        let kept = state.webhook_secrets.entry((id, node)).or_default();
        if typed.forget {
            *kept = WebhookSecrets::default();
        }
        kept.token |= typed.token.is_some();
        kept.signing_key |= typed.signing_key.is_some();
        answered(Ok(()))
    }

    fn new_automation_id(&self) -> Answer<String> {
        self.answer(Asked::NewAutomationId, |state| {
            state.ids_made += 1;
            format!("{:08x}", 0xa0_0000 + state.ids_made)
        })
    }

    fn automation_runs(&self, id: String) -> Answer<Vec<Run>> {
        self.answer(Asked::AutomationRuns(id.clone()), move |state| {
            state
                .runs
                .iter()
                .filter(|run| run.automation == id)
                .cloned()
                .collect()
        })
    }

    fn automation_library(&self, id: String) -> Answer<Option<crate::backend::Library>> {
        self.answer(Asked::AutomationLibrary(id.clone()), move |state| {
            Some(
                state
                    .libraries
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| crate::backend::Library {
                        automation: id,
                        results: Vec::new(),
                        bytes: 0,
                        most_bytes: 0,
                    }),
            )
        })
    }

    fn next_automation_run(&self, _: Automation) -> Answer<Next> {
        answered(self.state().next_run)
    }

    fn run_automation(&self, id: String) -> Answer<Result<(), RunRefused>> {
        self.answer(Asked::RunAutomation(id.clone()), move |state| {
            // Refused as the engine refuses it.
            if refusal(&id, &state.automations).is_some() {
                return Err(RunRefused::CannotRun);
            }
            let started = std::mem::take(&mut state.started_runs);
            state.runs.splice(0..0, started);
            Ok(())
        })
    }

    fn run_due_automations(&self) {
        self.state().asked.push(Asked::RunDueAutomations);
    }

    fn starts_with_system(&self) -> Answer<bool> {
        answered(self.state().starts_with_system)
    }

    fn start_with_system(&self, on: bool) -> Answer<bool> {
        let mut state = self.state();
        state.asked.push(Asked::StartWithSystem(on));
        state.starts_with_system = on;
        answered(true)
    }

    fn keeps_in_tray(&self) -> Answer<bool> {
        answered(self.state().keeps_in_tray)
    }

    fn remember_keeps_in_tray(&self, on: bool) {
        let mut state = self.state();
        state.asked.push(Asked::RememberKeepsInTray(on));
        state.keeps_in_tray = on;
    }

    fn incognito(&self) -> Answer<bool> {
        answered(self.state().incognito)
    }

    fn remember_incognito(&self, on: bool) {
        let mut state = self.state();
        state.asked.push(Asked::RememberIncognito(on));
        state.incognito = on;
    }

    fn offered_start_with_system(&self) -> Answer<bool> {
        answered(self.state().offered_start_with_system)
    }

    fn remember_offered_start_with_system(&self) {
        let mut state = self.state();
        state.asked.push(Asked::RememberOfferedStartWithSystem);
        state.offered_start_with_system = true;
    }

    fn scheduler_alive(&self) -> Answer<bool> {
        answered(self.state().scheduler_alive)
    }

    fn run_going(&self, run: i64) -> Answer<Option<RunGoing>> {
        answered(self.state().runs_going.get(&run).cloned())
    }

    fn quiet_automations(&self) -> Answer<Vec<String>> {
        answered(self.state().quiet_automations.clone())
    }

    fn remember_quiet_automation(&self, id: String, quiet: bool) {
        let mut state = self.state();
        state
            .asked
            .push(Asked::RememberQuietAutomation(id.clone(), quiet));
        crate::state::notices::quieted(&mut state.quiet_automations, &id, quiet);
    }

    fn tell_of_runs(&self, open: bool) -> Answer<Option<Epoch>> {
        let mut state = self.state();
        state.asked.push(Asked::TellOfRuns(open));
        answered(state.last_open)
    }

    fn remember_introduced(&self, pk: Pk) {
        let mut state = self.state();
        state.asked.push(Asked::RememberIntroduced(pk));
        if !state.introduced.contains(&pk) {
            state.introduced.push(pk);
        }
    }
}
