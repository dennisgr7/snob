//! What an agent is offered stays inside what an agent may have
//! (docs/mcp.md, "Tools"): over every tool the server
//! registers, in every combination of its flags, no argument is a path, a file
//! or a folder; no tool imports, updates or sets up an automation; the one
//! tool that starts a sign-in takes an account's name and nothing to sign in
//! with, since the person signs in and never the agent; a write takes one
//! target, never a list; and nothing names what was recorded of a person's
//! use (its export or forgetting), which is the person's to hand over and
//! never an agent's.
//!
//! A new tool that breaks one of these is a change of what agents may do: say so
//! in the commit and change this file, never loosen a pattern below.

use std::collections::BTreeSet;

use serde_json::Value;

use super::super::{Offer, Spec, specs, writes};

/// Every combination of the flags a server can start with.
fn every_offer() -> Vec<Offer<'static>> {
    use snob_engine::agents::mcp_server::Writes;
    let mut offers = Vec::new();
    for follows in [false, true] {
        for likes in [false, true] {
            for downloads in [None, Some("/srv/snob downloads")] {
                for (accounts, naming) in [(false, false), (false, true), (true, true)] {
                    for pinned in [None, Some("someone")] {
                        offers.push(Offer {
                            writes: Writes { follows, likes },
                            downloads,
                            accounts,
                            naming,
                            pinned,
                        });
                    }
                }
            }
        }
    }
    offers
}

/// Every property name in `schema`, at any depth.
fn property_names(schema: &Value, into: &mut Vec<String>) {
    match schema {
        Value::Object(fields) => {
            if let Some(Value::Object(properties)) = fields.get("properties") {
                into.extend(properties.keys().cloned());
            }
            fields
                .values()
                .for_each(|inner| property_names(inner, into));
        }
        Value::Array(items) => items.iter().for_each(|inner| property_names(inner, into)),
        _ => {}
    }
}

/// Every string in `value`: keys and values, at any depth.
fn strings(value: &Value, into: &mut Vec<String>) {
    match value {
        Value::String(text) => into.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|inner| strings(inner, into)),
        Value::Object(fields) => {
            for (key, inner) in fields {
                into.push(key.clone());
                strings(inner, into);
            }
        }
        _ => {}
    }
}

/// The words of a snake_case name.
fn words(name: &str) -> Vec<&str> {
    name.split('_').collect()
}

/// Words that make an argument a place on this computer.
const PLACES: [&str; 11] = [
    "path",
    "paths",
    "file",
    "files",
    "filename",
    "dir",
    "directory",
    "folder",
    "out",
    "output",
    "into",
];

/// Words that make a tool a login, an import, an update or an automation's
/// set-up. **A login but for [`SIGN_IN`]**, held to [`SIGN_IN_TAKES`].
const NEVER_A_TOOL: [&str; 12] = [
    "login", "signin", "import", "update", "upgrade", "install", "library", "watch", "webhook",
    "schedule", "monitor", "setup",
];

/// The one tool with a word of [`NEVER_A_TOOL`] in its name: it starts a
/// sign-in the person does, in snob's own browser (docs/mcp.md, "Signing
/// in").
const SIGN_IN: &str = "snob_login";

/// Everything a call of [`SIGN_IN`] may say: which account, how long the
/// call waits, and the token of a yes. **Never a password, a code, a
/// session id or a cookie**, under any name.
const SIGN_IN_TAKES: [&str; 3] = ["account", "confirmation", "wait_seconds"];

/// The only tools that name an automation: listing them and running one the
/// person set up.
const AUTOMATION_TOOLS: [&str; 2] = ["snob_automations", "snob_automation_run"];

/// What may not be named anywhere an agent reads.
const NEVER_NAMED: [&str; 3] = ["telemetry", "forget", "export"];

fn listed_everywhere() -> Vec<(Offer<'static>, Spec)> {
    let all: Vec<_> = every_offer()
        .into_iter()
        .flat_map(|offer| specs(offer).into_iter().map(move |spec| (offer, spec)))
        .collect();
    let offers = every_offer().len();
    assert!(
        all.len() > offers * 15,
        "{} tools over {offers} offers",
        all.len()
    );
    all
}

#[test]
fn no_argument_of_any_tool_is_a_path_a_file_or_a_folder() {
    let mut found = BTreeSet::new();
    for (_, spec) in listed_everywhere() {
        let mut names = Vec::new();
        property_names(&spec.input, &mut names);
        for name in names {
            if words(&name).iter().any(|word| PLACES.contains(word)) {
                found.insert(format!("{}: {name}", spec.name));
            }
        }
    }
    assert!(
        found.is_empty(),
        "an agent is offered a place on this computer to name:\n{}\n\nA path comes only from the \
         person who started the server (`--downloads-dir`), never from a call.",
        found.into_iter().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn no_tool_imports_updates_or_sets_up_an_automation_and_one_starts_a_sign_in() {
    let mut found = BTreeSet::new();
    for (_, spec) in listed_everywhere() {
        let named = words(spec.name);
        if spec.name != SIGN_IN && named.iter().any(|word| NEVER_A_TOOL.contains(word)) {
            found.insert(spec.name);
        }
        if spec.name.contains("automation") && !AUTOMATION_TOOLS.contains(&spec.name) {
            found.insert(spec.name);
        }
    }
    assert!(
        found.is_empty(),
        "a tool an agent must never have: {found:?}\n\nImporting, updating and setting up an \
         automation are the person's, on the command line or in the app; so is signing in, \
         which {SIGN_IN} alone starts for them."
    );
}

#[test]
fn the_sign_in_tool_takes_nothing_to_sign_in_with() {
    let mut seen = 0;
    for (offer, spec) in listed_everywhere() {
        if spec.name != SIGN_IN {
            continue;
        }
        seen += 1;
        let mut names = Vec::new();
        property_names(&spec.input, &mut names);
        names.sort();
        assert_eq!(names, SIGN_IN_TAKES, "{offer:?}");
        assert_eq!(spec.input["additionalProperties"], false, "{offer:?}");
    }
    assert_eq!(seen, every_offer().len(), "every server offers it");
    // A call that brings anything else is refused, whatever it is called.
    for extra in ["password", "sessionid", "code", "cookie"] {
        let mut args = serde_json::Map::new();
        args.insert(extra.into(), "x".into());
        let refused = super::super::prepare(SIGN_IN, &args, Offer::default());
        assert!(
            matches!(refused, Err(super::super::Unplannable::Invalid(_))),
            "{extra}: {refused:?}"
        );
    }
}

#[test]
fn a_write_takes_one_target_and_never_a_list() {
    for spec in writes::specs() {
        let Value::Object(schema) = &spec.input else {
            panic!("{}: no schema", spec.name);
        };
        let properties = schema["properties"].as_object().expect("properties");
        let targets: Vec<_> = properties
            .iter()
            .filter(|(name, _)| !["confirmation", "as_account"].contains(&name.as_str()))
            .collect();
        assert_eq!(targets.len(), 1, "{}: {targets:?}", spec.name);
        assert_eq!(targets[0].1["type"], "string", "{}", spec.name);
        let required: Vec<&str> = schema["required"]
            .as_array()
            .expect("required")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(required, [targets[0].0.as_str()], "{}", spec.name);
        assert_eq!(schema["additionalProperties"], false, "{}", spec.name);
    }
}

#[test]
fn nothing_an_agent_reads_names_what_was_recorded_of_a_persons_use() {
    let mut found = BTreeSet::new();
    let mut check = |where_: &str, text: &str| {
        let lower = text.to_lowercase();
        for never in NEVER_NAMED {
            if lower.contains(never) {
                found.insert(format!("{where_} names {never:?}"));
            }
        }
    };
    for (_, spec) in listed_everywhere() {
        let mut said = vec![
            spec.name.to_string(),
            spec.title.into(),
            spec.description.into(),
        ];
        strings(&spec.input, &mut said);
        for text in said {
            check(spec.name, &text);
        }
    }
    for writes in [false, true] {
        for any_account in [false, true] {
            for downloads in [false, true] {
                check(
                    "the instructions",
                    &crate::instructions(writes, any_account, downloads),
                );
            }
        }
    }
    assert!(
        found.is_empty(),
        "{}\n\nWhat was recorded of a person's use is theirs to read and hand over; no agent \
         surface names it.",
        found.into_iter().collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn a_planted_place_a_tool_and_a_word_are_caught() {
    let schema = serde_json::json!({
        "type": "object",
        "properties": {
            "account": { "type": "string" },
            "save_to_dir": { "type": "string" },
            "options": { "type": "object", "properties": { "out": { "type": "string" } } }
        }
    });
    let mut names = Vec::new();
    property_names(&schema, &mut names);
    let places: Vec<_> = names
        .iter()
        .filter(|name| words(name).iter().any(|word| PLACES.contains(word)))
        .collect();
    assert_eq!(places, ["save_to_dir", "out"]);
    assert!(
        !words("snob_profile")
            .iter()
            .any(|word| PLACES.contains(word))
    );
    assert!(
        words("snob_signin")
            .iter()
            .any(|word| NEVER_A_TOOL.contains(word))
    );
    assert!(
        words("snob_login_all")
            .iter()
            .any(|word| NEVER_A_TOOL.contains(word)),
        "a login under another name is no exception"
    );
    assert!(
        !words("snob_logout")
            .iter()
            .any(|word| NEVER_A_TOOL.contains(word))
    );
    let mut said = Vec::new();
    strings(
        &serde_json::json!({"a": ["Export your Telemetry"]}),
        &mut said,
    );
    assert!(
        said.iter()
            .any(|text| text.to_lowercase().contains("telemetry"))
    );
}
