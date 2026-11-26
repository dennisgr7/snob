//! Automation tools: `snob_automations`, `snob_automation_run`.

use anyhow::Result;
use serde_json::{Map, Value, json};
use snob_engine::automation::automations::kept::{Listed, list, start_automation};

use crate::answer::{self, Answer};
use crate::front::ServerEnv;

use super::{About, Offer, Plan, Question, Run, Spec, Spends, echoed, no_more};

#[derive(Debug, Clone)]
pub enum AutomationCall {
    List,
    Run { id: String },
}

pub fn specs() -> [Spec; 2] {
    [
        Spec {
            name: "snob_automations",
            title: "The automations and how they went",
            description: "Every automation the person set up: the monitor's watch.toml (id \
                          \"watch\") and each one made in the app. For each: its id and name, \
                          its schedules (each as watch.toml writes it: every, on, at, months, \
                          days, cron, jitter), what keeps it from running (problems; empty \
                          when it can run), when \
                          it runs next (next.when: now, at the epoch seconds in next.at, \
                          by_hand, or never), and its newest runs: whether each is still \
                          running (running), their outcome (none while running or when \
                          killed), the requests they spent, and what they found, in sentences \
                          (summary) and as data (found). Sends nothing. Setting one up or \
                          changing it is the person's, in the app or in watch.toml.",
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            read_only: true,
            destructive: false,
            idempotent: true,
            open_world: false,
        },
        Spec {
            name: "snob_automation_run",
            title: "Run an automation now",
            description: "Starts a run of one automation now, in the background, as the person \
                          would by hand: it reads from Instagram what the automation's steps \
                          lead to, with the consent the person gave in them, and sends its \
                          report to its own webhook. Only after a yes from the person for \
                          that one call: the client asks, or the call comes back with status \
                          confirmation_required and a question to put to them, word for word. \
                          An automation that cannot run is refused with nothing started. The \
                          call answers once the run has started; snob_automations shows how \
                          it went once it ends.",
            input: json!({
                "type": "object",
                "properties": {
                    "id": {
                        "type": "string",
                        "description": "The automation's id, as snob_automations lists it."
                    },
                    "confirmation": super::confirmation()
                },
                "required": ["id"],
                "additionalProperties": false
            }),
            read_only: false,
            destructive: false,
            idempotent: false,
            open_world: true,
        },
    ]
}

fn is_automation_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 40
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    _offer: Offer<'_>,
) -> Result<Option<(AutomationCall, Plan)>, super::Unplannable> {
    match name {
        "snob_automations" => {
            no_more(args, &[])?;
            Ok(Some((
                AutomationCall::List,
                Plan {
                    args: vec!["watch".into(), "automations".into(), "--json".into()],
                    ask: None,
                    answers: &[snob_engine::runtime::exit::ExitCode::Ok],
                    spends: Spends::Nothing,
                    page: None,
                    run: Run::Inline,
                    acting_as: None,
                    records: false,
                },
            )))
        }
        "snob_automation_run" => {
            no_more(args, &["id"])?;
            let id = match args.get("id") {
                None | Some(Value::Null) => return Err("\"id\" is required".to_string().into()),
                Some(Value::String(id)) if is_automation_id(id) => id.clone(),
                Some(Value::String(_)) => {
                    return Err("id is an automation's id, as snob_automations lists it"
                        .to_string()
                        .into());
                }
                Some(other) => {
                    return Err(format!("id {} is not an automation's id", echoed(other)).into());
                }
            };
            Ok(Some((
                AutomationCall::Run { id: id.clone() },
                Plan {
                    args: vec!["watch".into(), "start".into(), id.clone(), "--json".into()],
                    ask: Some(Question {
                        text: format!(
                            "Run the automation \"{id}\" now? It reads from Instagram with the \
                             consent you gave in it and sends its report to its webhook."
                        ),
                        about: About::Automation,
                    }),
                    answers: &[snob_engine::runtime::exit::ExitCode::Ok],
                    spends: Spends::Nothing,
                    page: None,
                    run: Run::Inline,
                    acting_as: None,
                    records: false,
                },
            )))
        }
        _ => Ok(None),
    }
}

pub async fn execute(
    call: AutomationCall,
    env: &ServerEnv,
    acting_account: Option<&str>,
) -> Result<Answer> {
    match call {
        AutomationCall::List => {
            let snap = list(&env.paths, snob_core::clock::now())?;
            Ok(answer::json_object(json!({
                "automations": snap.automations.iter().map(Listed::json).collect::<Vec<_>>(),
                "unreadable": snap.unreadable,
            })))
        }
        AutomationCall::Run { id } => {
            env.ensure_ready().await?;
            let account = match acting_account {
                Some(_) => Some(env.resolve_account(acting_account)?),
                None => env.resolve_optional_account(None).ok().flatten(),
            };
            let mut globals = Vec::new();
            if let Some(account) = account {
                globals.push("--account".into());
                globals.push(account.pk().to_string().into());
            }
            let started = start_automation(&env.paths, &id, &globals)?;
            Ok(answer::json_object(json!({ "started": started })))
        }
    }
}
