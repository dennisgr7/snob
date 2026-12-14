//! Rich inspection answers for `api::automations::AutomationInspect`: what
//! the app draws for an automation's problems, runs, next run, scheduler
//! state and webhook keyring entries, serialized to
//! [`snob_core::doc::automations::AutomationInspected`].

use serde_json::Value;
use snob_core::automation::Problem;
use snob_core::doc::Document;
use snob_core::doc::automations as doc;
use snob_core::model::printable;

use super::Next;
use super::library::{doc_next, doc_run};
use crate::store::db::shared::AutomationRun;

/// What `AutomationInspect` answers: the typed engine values beside their
/// document shape.
#[derive(Debug)]
pub enum Inspected {
    Problems(Vec<Problem>),
    Runs {
        id: String,
        runs: Vec<AutomationRun>,
    },
    NextRun(Next),
    SchedulerAlive(bool),
    WebhookSecrets {
        id: String,
        node: u32,
        token: bool,
        signing_key: bool,
    },
    Going {
        run: i64,
        going: Option<super::going::Going>,
    },
}

impl Inspected {
    /// This inspection as its contract document.
    pub fn document(&self) -> doc::AutomationInspected {
        match self {
            Self::Problems(problems) => doc::AutomationInspected::Problems {
                problems: problems
                    .iter()
                    .map(|problem| printable(&problem.to_string()))
                    .collect(),
            },
            Self::Runs { id, runs } => doc::AutomationInspected::Runs {
                id: printable(id),
                runs: runs.iter().map(doc_run).collect(),
            },
            Self::NextRun(next) => doc::AutomationInspected::NextRun {
                next: doc_next(*next),
            },
            Self::SchedulerAlive(alive) => {
                doc::AutomationInspected::SchedulerAlive { alive: *alive }
            }
            Self::WebhookSecrets {
                id,
                node,
                token,
                signing_key,
            } => doc::AutomationInspected::WebhookSecrets {
                id: printable(id),
                node: *node,
                token: *token,
                signing_key: *signing_key,
            },
            Self::Going { run, going } => doc::AutomationInspected::Going {
                run: *run,
                going: going.as_ref().map(|going| doc::Going {
                    subject: going.subject.as_deref().map(printable),
                    ..going.clone()
                }),
            },
        }
    }
}

impl Document for Inspected {
    const NAME: &'static str = "automation_inspected";

    fn to_json(&self) -> Value {
        self.document().to_json()
    }
}

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    let inspected = Inspected::Problems(vec![Problem::NoAction]);
    vec![(Inspected::NAME, inspected.to_json())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inspected_answer_serializes_to_the_contract_shape() {
        let inspected = Inspected::Problems(vec![Problem::NoAction]);
        assert_eq!(samples().len(), 1);
        assert_eq!(inspected.to_json(), doc::inspected_problems().to_json());
        insta::assert_snapshot!(
            Inspected::NAME,
            serde_json::to_string_pretty(&inspected.to_json()).unwrap()
        );
    }
}
