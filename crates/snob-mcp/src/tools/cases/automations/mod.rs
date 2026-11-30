//! The automations here, listed and started: the tools of this area that run as use cases.

pub mod list;
pub mod start;

use serde_json::{Map, Value};

use crate::tools::cases::Found;
use crate::tools::{Offer, Spec, Unplannable, confirmation};

/// How the automation tools are told to a client.
pub fn specs() -> [Spec; 2] {
    let empty_input = Value::Object(Map::from_iter([
        ("type".into(), Value::String("object".into())),
        ("properties".into(), Value::Object(Map::new())),
        ("additionalProperties".into(), Value::Bool(false)),
    ]));
    let id_property = Value::Object(Map::from_iter([
        ("type".into(), Value::String("string".into())),
        (
            "description".into(),
            Value::String("The automation's id, as snob_automations lists it.".into()),
        ),
    ]));
    let run_input = Value::Object(Map::from_iter([
        ("type".into(), Value::String("object".into())),
        (
            "properties".into(),
            Value::Object(Map::from_iter([
                ("id".into(), id_property),
                ("confirmation".into(), confirmation()),
            ])),
        ),
        (
            "required".into(),
            Value::Array(vec![Value::String("id".into())]),
        ),
        ("additionalProperties".into(), Value::Bool(false)),
    ]));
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
            input: empty_input,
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
            input: run_input,
            read_only: false,
            destructive: false,
            idempotent: false,
            open_world: true,
        },
    ]
}

/// The first of this area's files that takes the call.
pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    list::parse(name, args, offer).or_else(|| start::parse(name, args, offer))
}
