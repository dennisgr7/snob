//! `snob_whoami` on its use case.

use super::*;

use snob_core::doc::Document;
use snob_core::doc::whoami::{Checked, alive, no_session};

use crate::answer::document::{Addresses, Shape, document};

/// The session check is an answer whatever the session is, runs inline as
/// its use case, spends a request only when it asks Instagram, and asks
/// nothing.
#[test]
fn the_session_check_is_an_answer_and_spends_only_when_it_asks() {
    let live = call("snob_whoami", json!({})).unwrap();
    assert_eq!(live.spends, Spends::Reads);
    assert!(live.ask.is_none());
    assert_eq!(live.run, Run::Inline);
    match prepare("snob_whoami", &Map::new(), EVERYTHING)
        .unwrap()
        .action
    {
        ToolAction::Case(case) => {
            assert_eq!(case.spec().name, "whoami");
            assert_eq!(case.spec().held, snob_engine::api::WhenHeld::Answer);
        }
        other => panic!("snob_whoami is not planned as its use case: {other:?}"),
    }

    let stored = call("snob_whoami", json!({"offline": true})).unwrap();
    assert_eq!(stored.spends, Spends::Nothing);
    assert_eq!(
        call("snob_whoami", json!({"offline": false})).unwrap(),
        live
    );

    for wrong in [
        json!({"offline": "yes"}),
        json!({"json": true}),
        json!({"account": "someone"}),
    ] {
        assert!(
            matches!(
                call("snob_whoami", wrong.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{wrong}"
        );
    }
}

/// An agent is never told where the session file is; a session that works
/// is the document alone, and none stored is told with its exit and the
/// sign-in that is the person's.
#[test]
fn an_agent_is_handed_the_document_less_its_path_with_the_exit_beside_it() {
    let told = |checked: Checked| document(&checked, &Shape::Whole, Addresses::OwnLinkOnly).body;
    let working = told(Checked {
        doc: alive(),
        held: None,
        said: None,
    });
    let mut expected = alive().to_json();
    expected.as_object_mut().unwrap().remove("storage_path");
    assert_eq!(working, expected);

    let none = told(Checked {
        doc: no_session(),
        held: None,
        said: None,
    });
    assert!(none.get("storage_path").is_none(), "{none}");
    assert_eq!(none["exit"], "no_session", "{none}");
    assert_eq!(none["error"]["url"], Value::Null, "{none}");
    assert_eq!(none["error"]["hint"], crate::answer::SIGN_IN, "{none}");
    let mut expected = no_session().to_json();
    expected.as_object_mut().unwrap().remove("storage_path");
    expected["exit"] = json!("no_session");
    expected["error"]["hint"] = json!(crate::answer::SIGN_IN);
    assert_eq!(none, expected);
}
