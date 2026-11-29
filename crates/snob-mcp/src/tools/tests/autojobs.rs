//! `snob_automations`, `snob_automation_run` and the jobs' tools on their use cases.

use snob_engine::api::Who;

use super::*;

/// The use case a call is planned as.
fn case_of(name: &str, args: Value) -> Box<dyn crate::tools::case::Case> {
    match prepare(name, args.as_object().unwrap(), EVERYTHING)
        .unwrap()
        .action
    {
        ToolAction::Case(case) => case,
        other => panic!("{name} is not planned as a use case: {other:?}"),
    }
}

/// The listing takes nothing, sends nothing and needs no account; a run is
/// planned for an id as the listing gives one, asks nothing until its use
/// case says so, and may act as another account, which its run reads as.
#[test]
fn an_automation_is_listed_for_nothing_and_run_only_as_its_use_case() {
    let listed = call("snob_automations", json!({})).unwrap();
    assert!(listed.ask.is_none());
    assert_eq!(listed.spends, Spends::Nothing);
    let case = case_of("snob_automations", json!({}));
    assert_eq!(case.spec().name, "automations");
    assert_eq!(case.who(Who::Active), Who::ActiveIfChosen);
    assert!(call("snob_automations", json!({"id": "watch"})).is_err());
    let anyone = Offer {
        accounts: true,
        ..READS
    };
    assert!(
        plan(
            "snob_automations",
            json!({AS_ACCOUNT: "me"}).as_object().unwrap(),
            anyone
        )
        .is_err()
    );

    for id in ["watch", "morning-check", "a1"] {
        let run = call("snob_automation_run", json!({"id": id})).unwrap();
        assert!(run.ask.is_none(), "asked by its use case, ahead");
        assert_eq!(run.spends, Spends::Nothing);
        assert_eq!(run.run, Run::Inline);
        assert!(!run.records);
        let case = case_of("snob_automation_run", json!({"id": id}));
        assert_eq!(case.spec().name, "automation_start");
        assert_eq!(
            case.who(Who::Active),
            Who::Active,
            "its run is refused unchosen"
        );
        assert!(case.binding("snob_automation_run", None).contains(id));
    }
    assert_ne!(
        case_of("snob_automation_run", json!({"id": "a1"})).binding("snob_automation_run", None),
        case_of("snob_automation_run", json!({"id": "a2"})).binding("snob_automation_run", None),
    );
    for wrong in [
        json!({}),
        json!({"id": ""}),
        json!({"id": "--automation=x"}),
        json!({"id": "Upper"}),
        json!({"id": "a".repeat(41)}),
        json!({"id": 3}),
        json!({"id": "watch", "now": true}),
    ] {
        assert!(
            call("snob_automation_run", wrong.clone()).is_err(),
            "{wrong}"
        );
    }
    let as_other = plan(
        "snob_automation_run",
        json!({"id": "watch", AS_ACCOUNT: "other"})
            .as_object()
            .unwrap(),
        anyone,
    )
    .unwrap();
    assert_eq!(as_other.acting_as.as_deref(), Some("other"));
}

/// The jobs are listed as their use case, the ended ones with `all`, and
/// sending nothing.
#[test]
fn the_jobs_are_listed_as_their_use_case() {
    for args in [json!({}), json!({"all": true})] {
        let listed = call("snob_jobs", args.clone()).unwrap();
        assert_eq!(listed.run, Run::Inline);
        assert_eq!(listed.spends, Spends::Nothing);
        let case = case_of("snob_jobs", args.clone());
        assert_eq!(case.spec().name, "job_list");
        assert_eq!(case.who(Who::Active), Who::Active);
        assert!(
            case.binding("snob_jobs", None)
                .contains(&format!("\"all\":{}", args["all"] == true)),
            "{args}"
        );
    }
    assert!(call("snob_jobs", json!({"all": 1})).is_err());
}
