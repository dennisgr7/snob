use super::*;

fn planned_case(
    name: &str,
    args: Value,
    offer: Offer<'_>,
) -> Result<(&'static str, String, Plan), Unplannable> {
    let prepared = prepare(name, args.as_object().unwrap(), offer)?;
    match prepared.action {
        ToolAction::Case(case) => Ok((
            case.spec().name,
            case.binding(name, Some(snob_core::Pk::new(42))),
            prepared.plan,
        )),
        other => panic!("{name} is not planned as its use case: {other:?}"),
    }
}

#[test]
fn signing_out_names_one_account_and_is_its_use_case() {
    let any = Offer {
        accounts: true,
        ..READS
    };
    let pinned = Offer {
        pinned: Some("other"),
        ..READS
    };
    let other = json!({"account": "@other"});

    let (case, unsaid_bound, unsaid) = planned_case("snob_logout", other.clone(), READS).unwrap();
    assert_eq!(case, "logout");
    assert!(unsaid.acting_as.is_none());
    assert_eq!(unsaid.spends, Spends::Nothing);
    assert_eq!(unsaid.run, Run::Inline);
    let (_, bound, chosen) = planned_case("snob_logout", other.clone(), any).unwrap();
    assert_eq!(chosen.acting_as.as_deref(), Some("other"));
    assert_eq!(bound, unsaid_bound, "the account is bound by its pk");
    let (_, another, _) = planned_case("snob_logout", json!({"account": "me"}), any).unwrap();
    assert_ne!(bound, another);

    let (_, _, own) = planned_case("snob_logout", other, pinned).unwrap();
    assert!(own.acting_as.is_none());
    assert!(matches!(
        plan(
            "snob_logout",
            json!({"account": "me"}).as_object().unwrap(),
            pinned
        ),
        Err(Unplannable::Invalid(_))
    ));

    for wrong in [
        json!({}),
        json!({"account": "--all"}),
        json!({"account": "me", "all": true}),
        json!({"account": 42}),
    ] {
        assert!(
            plan("snob_logout", wrong.as_object().unwrap(), READS).is_err(),
            "{wrong}"
        );
    }
}

#[test]
fn every_account_out_and_a_purge_are_their_use_cases() {
    let accounts = Offer {
        accounts: true,
        ..READS
    };
    for name in ["snob_logout_all", "snob_purge"] {
        assert!(matches!(
            plan(name, &Map::new(), READS),
            Err(Unplannable::NoSuchTool(_))
        ));
    }

    let (case, _, all) = planned_case("snob_logout_all", json!({}), accounts).unwrap();
    assert_eq!(case, "logout");
    assert!(all.acting_as.is_none());
    assert!(
        plan(
            "snob_logout_all",
            json!({"account": "me"}).as_object().unwrap(),
            accounts
        )
        .is_err()
    );

    let (case, everything_bound, everything) =
        planned_case("snob_purge", json!({}), accounts).unwrap();
    assert_eq!(case, "purge");
    assert!(everything.acting_as.is_none());
    assert_eq!(everything.spends, Spends::Nothing);
    let (_, one_bound, one) =
        planned_case("snob_purge", json!({"account": "other"}), accounts).unwrap();
    assert_eq!(one.acting_as.as_deref(), Some("other"));
    assert_ne!(one_bound, everything_bound);
    for wrong in [
        json!({"account": "other", AS_ACCOUNT: "me"}),
        json!({"account": "--all"}),
        json!({"dry_run": true}),
    ] {
        assert!(
            plan("snob_purge", wrong.as_object().unwrap(), accounts).is_err(),
            "{wrong}"
        );
    }
}
