//! `snob_stories`, `snob_highlights`, `snob_pfp` and `snob_fetch` on their
//! use cases.

use serde_json::{Value, json};

use super::{EVERYTHING, READS, call, plan};
use crate::tools::case::Case;
use crate::tools::{Offer, Plan, Run, Spends, ToolAction, Unplannable, prepare, specs};

/// A call as the case it runs as, and its plan.
fn case(tool: &str, args: Value, offer: Offer<'_>) -> (Box<dyn Case>, Plan) {
    let prepared = prepare(tool, args.as_object().unwrap(), offer).unwrap();
    match prepared.action {
        ToolAction::Case(case) => (case, prepared.plan),
        other => panic!("{tool} is no use case: {other:?}"),
    }
}

/// What the use case is asked with: its request, as JSON.
fn request(tool: &str, args: Value) -> Value {
    let (case, _) = case(tool, args, EVERYTHING);
    let bound: Value = serde_json::from_str(&case.binding(tool, None)).unwrap();
    bound[2].clone()
}

/// Stories and highlights are their use cases, which ask nothing and mark
/// nothing; the pictures are asked of the use case, and a highlight's
/// number never stands where an account's name would.
#[test]
fn stories_and_highlights_are_their_use_cases_and_take_their_pictures() {
    let (stories, plan) = case(
        "snob_stories",
        json!({"account": "@someone", "pictures": true}),
        READS,
    );
    assert_eq!(stories.spec().name, "stories");
    assert!(plan.ask.is_none() && plan.args.is_empty() && plan.page.is_none());
    assert_eq!(plan.spends, Spends::Reads);
    assert_eq!(plan.run, Run::Inline);
    assert_eq!(
        request(
            "snob_stories",
            json!({"account": "@someone", "pictures": true})
        ),
        json!({"target": "someone", "pictures": true})
    );
    assert_eq!(
        request("snob_stories", json!({})),
        json!({"target": null, "pictures": false})
    );

    let (tray, plan) = case("snob_highlights", json!({"account": "someone"}), READS);
    assert_eq!(tray.spec().name, "highlights");
    assert!(plan.ask.is_none() && plan.args.is_empty());
    assert_eq!(plan.spends, Spends::Reads);
    assert_eq!(
        request("snob_highlights", json!({"account": "someone"})),
        json!({"target": "someone", "highlight": null, "pictures": false})
    );
    assert_eq!(
        request(
            "snob_highlights",
            json!({"account": "someone", "highlight": 2, "pictures": true})
        ),
        json!({"target": "someone", "highlight": 2, "pictures": true})
    );
    assert!(matches!(
        call("snob_highlights", json!({"highlight": 2})),
        Err(Unplannable::Invalid(_))
    ));
    assert!(call("snob_highlights", json!({"account": "x", "highlight": 0})).is_err());
    assert!(call("snob_stories", json!({"pictures": "yes"})).is_err());
    assert!(call("snob_stories", json!({"download": "all"})).is_err());
}

/// A fetch is offered only by a server given a directory, goes into it,
/// and takes no address that is not a file on the CDN.
#[test]
fn a_fetch_saves_only_a_cdn_file_and_only_where_the_server_was_told() {
    let names = |offer| specs(offer).iter().map(|s| s.name).collect::<Vec<_>>();
    assert!(!names(READS).contains(&"snob_fetch"));
    assert!(names(EVERYTHING).contains(&"snob_fetch"));
    let good = json!({"address": "https://scontent.cdninstagram.com/v/t51/1_n.jpg?oe=2"});
    assert_eq!(
        plan("snob_fetch", good.as_object().unwrap(), READS),
        Err(Unplannable::NoSuchTool("snob_fetch".into()))
    );
    let (fetch, planned) = case("snob_fetch", good.clone(), EVERYTHING);
    assert_eq!(fetch.spec().name, "fetch");
    assert!(planned.ask.is_none() && planned.args.is_empty());
    assert_eq!(planned.spends, Spends::Reads);
    assert_eq!(
        request("snob_fetch", good),
        json!({
            "url": "https://scontent.cdninstagram.com/v/t51/1_n.jpg?oe=2",
            "to": {"dir": "/srv/snob downloads"},
            "user_agent": null,
        })
    );
    for wrong in [
        json!({}),
        json!({"address": 1}),
        json!({"address": "--into=elsewhere"}),
        json!({"address": "https://example.com/a.jpg"}),
        json!({"address": "http://scontent.cdninstagram.com/a.jpg"}),
        json!({"address": "https://www.instagram.com/api/v1/users/"}),
        json!({"address": "https://scontent.cdninstagram.com/a.jpg", "into": "x"}),
    ] {
        assert!(call("snob_fetch", wrong.clone()).is_err(), "{wrong}");
    }
}

/// The profile picture is its use case on every server, and saved only by
/// one given a directory, into it and no other.
#[test]
fn a_profile_picture_is_its_use_case_and_saved_only_where_the_server_was_told() {
    let names = |offer| specs(offer).iter().map(|s| s.name).collect::<Vec<_>>();
    assert!(names(READS).contains(&"snob_pfp"));
    let saves = |offer| {
        specs(offer)
            .into_iter()
            .find(|spec| spec.name == "snob_pfp")
            .map(|spec| {
                (
                    spec.input["properties"].get("save").is_some(),
                    spec.read_only,
                )
            })
    };
    assert_eq!(saves(READS), Some((false, true)));
    assert_eq!(saves(EVERYTHING), Some((true, false)));

    let reads = |args: Value| plan("snob_pfp", args.as_object().unwrap(), READS);
    let (pfp, viewed) = case("snob_pfp", json!({"account": "@someone"}), READS);
    assert_eq!(pfp.spec().name, "pfp");
    assert!(viewed.ask.is_none() && viewed.args.is_empty());
    assert_eq!(viewed.spends, Spends::Reads);
    assert_eq!(viewed.run, Run::Inline);
    let asked = |case: Box<dyn Case>| -> Value {
        serde_json::from_str::<Value>(&case.binding("snob_pfp", None)).unwrap()[2].clone()
    };
    assert_eq!(asked(pfp), json!({"target": "someone", "into": null}));
    // A server with no directory takes no `save`, true or false.
    for save in [true, false] {
        assert!(
            matches!(
                reads(json!({"account": "someone", "save": save})),
                Err(Unplannable::Invalid(_))
            ),
            "{save}"
        );
    }

    assert_eq!(
        request("snob_pfp", json!({"account": "someone", "save": true})),
        json!({"target": "someone", "into": "/srv/snob downloads"})
    );
    assert_eq!(
        request("snob_pfp", json!({"account": "someone", "save": false})),
        json!({"target": "someone", "into": null})
    );

    for wrong in [
        json!({}),
        json!({"account": "--output=/tmp"}),
        json!({"account": "someone", "output": "/tmp"}),
        json!({"account": "someone", "save": "yes"}),
    ] {
        assert!(
            matches!(
                call("snob_pfp", wrong.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{wrong}"
        );
    }
}
