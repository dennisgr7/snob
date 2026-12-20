use serde_json::{Value, json};

use super::{EVERYTHING, READS, call, plan};
use crate::tools::case::Case;
use crate::tools::{Offer, Plan, Run, Spends, ToolAction, Unplannable, prepare, specs};

fn case(tool: &str, args: Value, offer: Offer<'_>) -> (Box<dyn Case>, Plan) {
    let prepared = prepare(tool, args.as_object().unwrap(), offer).unwrap();
    match prepared.action {
        ToolAction::Case(case) => (case, prepared.plan),
        other => panic!("{tool} is no use case: {other:?}"),
    }
}

fn request(tool: &str, args: Value) -> Value {
    let (case, _) = case(tool, args, EVERYTHING);
    let bound: Value = serde_json::from_str(&case.binding(tool, None)).unwrap();
    bound[2].clone()
}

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

fn held_to() -> Value {
    json!({"bytes": 1_073_741_824_u64, "within": {"secs": 120, "nanos": 0}})
}

#[test]
fn a_download_goes_where_the_server_was_told_and_nowhere_else() {
    let names = |offer| specs(offer).iter().map(|s| s.name).collect::<Vec<_>>();
    assert!(!names(READS).contains(&"snob_post_download"));
    assert!(names(EVERYTHING).contains(&"snob_post_download"));
    let args = json!({"link": "DTYHCKvDNxy"});
    assert_eq!(
        plan("snob_post_download", args.as_object().unwrap(), READS),
        Err(Unplannable::NoSuchTool("snob_post_download".into()))
    );

    let (all, plan) = case("snob_post_download", args.clone(), EVERYTHING);
    assert_eq!(all.spec().name, "download_post");
    assert!(plan.ask.is_none() && plan.args.is_empty() && plan.page.is_none());
    assert_eq!(plan.spends, Spends::Reads);
    assert_eq!(plan.run, Run::Inline);
    assert_eq!(
        request("snob_post_download", args),
        json!({
            "link": "https://www.instagram.com/p/DTYHCKvDNxy/",
            "items": "all",
            "videos": {"quality": "compat", "ffmpeg": null},
            "into": super::DOWNLOADS,
            "bounds": held_to(),
            "mode": "directory",
        })
    );
    let some = request(
        "snob_post_download",
        json!({"link": "DTYHCKvDNxy", "items": [3, 1, 3], "quality": "best"}),
    );
    assert_eq!(some["items"], json!({"these": [3, 1]}));
    assert_eq!(some["videos"], json!({"quality": "best", "ffmpeg": null}));

    for wrong in [
        json!({"link": "DTYHCKvDNxy", "output": "/etc"}),
        json!({"link": "DTYHCKvDNxy", "directory": "/etc"}),
        json!({"link": "DTYHCKvDNxy", "items": ["all"]}),
        json!({"link": "DTYHCKvDNxy", "items": [0]}),
        json!({"link": "DTYHCKvDNxy", "items": []}),
        json!({"link": "DTYHCKvDNxy", "items": [21]}),
        json!({"link": "DTYHCKvDNxy", "items": "1-3"}),
        json!({"link": "DTYHCKvDNxy", "quality": "--ffmpeg=/tmp/x"}),
        json!({"link": "DTYHCKvDNxy", "ffmpeg": "/tmp/x"}),
        json!({"link": "../../etc/passwd"}),
        json!({"link": 3}),
        json!({}),
    ] {
        assert!(
            matches!(
                call("snob_post_download", wrong.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{wrong}"
        );
    }
}

#[test]
fn a_trays_items_are_saved_where_the_server_was_told_and_nowhere_else() {
    let names = |offer| specs(offer).iter().map(|s| s.name).collect::<Vec<_>>();
    for (tool, args) in [
        ("snob_stories_download", json!({})),
        (
            "snob_highlights_download",
            json!({"account": "me", "highlight": 1}),
        ),
    ] {
        assert!(!names(READS).contains(&tool), "{tool}");
        assert!(names(EVERYTHING).contains(&tool), "{tool}");
        let (_, plan) = case(tool, args, EVERYTHING);
        assert!(plan.ask.is_none() && plan.args.is_empty());
        assert_eq!(plan.spends, Spends::Reads);
        assert_eq!(plan.run, Run::Inline);
    }
    assert_eq!(
        plan("snob_stories_download", &serde_json::Map::new(), READS),
        Err(Unplannable::NoSuchTool("snob_stories_download".into()))
    );

    assert_eq!(
        request("snob_stories_download", json!({"account": "@someone"})),
        json!({
            "target": "someone",
            "items": "all",
            "videos": {"quality": "compat", "ffmpeg": null},
            "into": super::DOWNLOADS,
            "bounds": held_to(),
            "mode": "directory",
        })
    );
    let own = request(
        "snob_stories_download",
        json!({"items": [2, 1, 2], "quality": "best"}),
    );
    assert_eq!(own["target"], Value::Null);
    assert_eq!(own["items"], json!({"these": [2, 1]}));
    assert_eq!(own["videos"]["quality"], "best");
    assert_eq!(
        request(
            "snob_highlights_download",
            json!({"account": "me", "highlight": 3, "items": [1]})
        ),
        json!({
            "target": "me",
            "highlight": 3,
            "items": {"these": [1]},
            "into": super::DOWNLOADS,
            "bounds": held_to(),
            "mode": "directory",
        })
    );

    for (tool, wrong) in [
        ("snob_stories_download", json!({"output": "/tmp"})),
        ("snob_stories_download", json!({"highlight": 1})),
        ("snob_stories_download", json!({"items": [0]})),
        ("snob_stories_download", json!({"items": [101]})),
        ("snob_stories_download", json!({"items": []})),
        ("snob_stories_download", json!({"items": "all"})),
        ("snob_stories_download", json!({"account": "--output=/tmp"})),
        (
            "snob_stories_download",
            json!({"quality": "--ffmpeg=/tmp/x"}),
        ),
        ("snob_stories_download", json!({"quality": "high"})),
        (
            "snob_highlights_download",
            json!({"account": "me", "highlight": 1, "quality": "best"}),
        ),
        ("snob_highlights_download", json!({"highlight": 1})),
        ("snob_highlights_download", json!({"account": "me"})),
        (
            "snob_highlights_download",
            json!({"account": "me", "highlight": 0}),
        ),
        (
            "snob_highlights_download",
            json!({"account": "me", "highlight": "2"}),
        ),
    ] {
        assert!(
            matches!(call(tool, wrong.clone()), Err(Unplannable::Invalid(_))),
            "{tool} {wrong}"
        );
    }
}
