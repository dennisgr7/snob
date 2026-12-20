use std::collections::BTreeSet;

use serde_json::Value;

use super::super::{Offer, Spec, specs, writes};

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

fn words(name: &str) -> Vec<&str> {
    name.split('_').collect()
}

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

const NEVER_A_TOOL: [&str; 12] = [
    "login", "signin", "import", "update", "upgrade", "install", "library", "watch", "webhook",
    "schedule", "monitor", "setup",
];

const SIGN_IN: &str = "snob_login";

const SIGN_IN_TAKES: [&str; 3] = ["account", "confirmation", "wait_seconds"];

const AUTOMATION_TOOLS: [&str; 2] = ["snob_automations", "snob_automation_run"];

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
