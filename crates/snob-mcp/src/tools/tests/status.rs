use super::*;

use snob_core::doc::Document;
use snob_core::doc::status::{nobody, reported};
use snob_engine::api::{Sends, WhenHeld, Who};

use crate::answer::document::{Addresses, Shape, document};

fn case_of(name: &str, args: Value) -> Box<dyn crate::tools::case::Case> {
    match prepare(name, args.as_object().unwrap(), EVERYTHING)
        .unwrap()
        .action
    {
        ToolAction::Case(case) => case,
        other => panic!("{name} is not planned as a use case: {other:?}"),
    }
}

#[test]
fn the_status_is_its_use_case_and_spends_nothing() {
    let status = call("snob_status", json!({})).unwrap();
    assert_eq!(status.spends, Spends::Nothing);
    assert!(status.ask.is_none());
    assert_eq!(status.run, Run::Inline);
    let case = case_of("snob_status", json!({}));
    assert_eq!(case.spec().name, "status");
    assert_eq!(case.spec().sends, Sends::Nothing);
    assert_eq!(case.spec().held, WhenHeld::Answer);
    assert_eq!(case.who(Who::Active), Who::Active);
    let named = prepare(
        "snob_status",
        json!({ AS_ACCOUNT: "other" }).as_object().unwrap(),
        EVERYTHING,
    )
    .unwrap();
    assert_eq!(named.plan.acting_as.as_deref(), Some("other"));
    for wrong in [json!({"json": true}), json!({"account": "someone"})] {
        assert!(
            matches!(
                call("snob_status", wrong.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{wrong}"
        );
    }
}

#[test]
fn the_status_takes_the_sections_the_command_line_names() {
    use snob_engine::accounts::status::Sections;
    assert_eq!(
        Sections::all().names(),
        crate::tools::accounts::STATUS_SECTIONS
    );
    let binding = |args: Value| case_of("snob_status", args).binding("snob_status", None);
    let everything = binding(json!({}));
    assert!(everything.contains(r#""update":true"#), "{everything}");
    let some = binding(json!({ "sections": ["cooldown", "budget"] }));
    assert!(some.contains(r#""update":false"#), "{some}");
    assert!(some.contains(r#""budget":true"#) && some.contains(r#""cooldown":true"#));
    assert!(some.contains(r#""lists":false"#), "{some}");
    for wrong in [
        json!({ "sections": [] }),
        json!({ "sections": ["budget", "config"] }),
        json!({ "sections": "budget" }),
        json!({ "sections": [1] }),
    ] {
        assert!(
            matches!(
                call("snob_status", wrong.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{wrong}"
        );
    }
}

#[test]
fn a_status_that_is_not_ok_says_its_exit_beside_it() {
    let held = document(&reported(), &Shape::Whole, Addresses::Chosen).body;
    assert_eq!(held["exit"], "rate_limited", "{held}");
    assert_eq!(held["cooldown"]["active"], true);
    assert_eq!(held["update"], reported().to_json()["update"]);
    let none = document(&nobody(), &Shape::Whole, Addresses::Chosen).body;
    assert_eq!(none["exit"], "no_session", "{none}");
    assert_eq!(none["error"]["hint"], crate::answer::SIGN_IN, "{none}");
    assert_eq!(none["session"], Value::Null);
}

#[test]
fn the_accounts_are_listed_with_any_account_alone() {
    assert_eq!(
        plan("snob_accounts", &Map::new(), READS),
        Err(Unplannable::NoSuchTool("snob_accounts".into()))
    );
    let listed = call("snob_accounts", json!({})).unwrap();
    assert_eq!(listed.spends, Spends::Nothing);
    assert!(listed.ask.is_none());
    let case = case_of("snob_accounts", json!({}));
    assert_eq!(case.spec().name, "accounts");
    assert_eq!(case.who(Who::Active), Who::ActiveIfChosen);
    assert_eq!(case.who(Who::Named("me".into())), Who::Named("me".into()));
    assert!(matches!(
        call("snob_accounts", json!({"account": "me"})),
        Err(Unplannable::Invalid(_))
    ));
}

#[test]
fn making_an_account_active_acts_as_that_account() {
    assert_eq!(
        plan(
            "snob_account_use",
            json!({"account": "other"}).as_object().unwrap(),
            READS
        ),
        Err(Unplannable::NoSuchTool("snob_account_use".into()))
    );
    let using = call("snob_account_use", json!({"account": "@other"})).unwrap();
    assert_eq!(using.spends, Spends::Nothing);
    assert!(using.ask.is_none(), "asked by its use case");
    assert!(using.acting_as.is_none());
    let case = case_of("snob_account_use", json!({"account": "@other"}));
    assert_eq!(case.spec().name, "use_account");
    assert_eq!(case.who(Who::Active), Who::Named("other".into()));
    assert_eq!(
        case.binding("snob_account_use", None),
        case_of("snob_account_use", json!({"account": "other"})).binding("snob_account_use", None)
    );
    assert_ne!(
        case.binding("snob_account_use", None),
        case_of("snob_account_use", json!({"account": "me"})).binding("snob_account_use", None)
    );
    for wrong in [
        json!({}),
        json!({"account": null}),
        json!({"account": "--all"}),
        json!({"account": 3}),
        json!({"account": "other", "as_account": "me"}),
    ] {
        assert!(
            matches!(
                call("snob_account_use", wrong.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{wrong}"
        );
    }
}
