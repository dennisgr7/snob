//! `snob_list` as its use cases: a walk that runs as a job, a stored list
//! and a later page read from storage, and a dry run.

use serde_json::{Value, json};

use super::{EVERYTHING, call};
use crate::tools::case::Case;
use crate::tools::{Plan, Run, Spends, ToolAction, Unplannable, WAIT_SECONDS, prepare};

/// A `snob_list` call as the case it runs as, and its plan.
fn case(args: Value) -> (Box<dyn Case>, Plan) {
    let prepared = prepare("snob_list", args.as_object().unwrap(), EVERYTHING).unwrap();
    match prepared.action {
        ToolAction::Case(case) => (case, prepared.plan),
        other => panic!("snob_list is no use case: {other:?}"),
    }
}

/// The use case a call runs as.
fn runs_as(args: Value) -> &'static str {
    case(args).0.spec().name
}

/// What a yes to the call is bound to: its request, as JSON.
fn request(args: Value) -> Value {
    let bound: Value = serde_json::from_str(&case(args).0.binding("snob_list", None)).unwrap();
    bound[2].clone()
}

/// What the list the call answers is held under.
fn held_under(args: Value) -> String {
    case(args).0.page_key("snob_list", None)
}

fn refused(args: Value) -> bool {
    matches!(call("snob_list", args), Err(Unplannable::Invalid(_)))
}

/// A list that may be walked is its use case, run as a job: the command of
/// the same list, answered as JSON with nothing drawn and nobody asked.
/// **The plan carries no question**: whether the walk needs a yes is the
/// use case's to say, and the yes it is given goes on the line as `-y`.
#[test]
fn a_walk_is_its_use_case_run_as_a_job_of_the_same_list() {
    let (own, plan) = case(json!({"list": "followers"}));
    assert_eq!(own.spec().name, "list");
    assert_eq!(
        plan.args,
        [
            "followers",
            "--format",
            "json",
            "--no-interactive",
            "--no-progress"
        ]
    );
    assert_eq!(plan.run, Run::Job { wait: WAIT_SECONDS });
    assert_eq!(plan.spends, Spends::Reads);
    assert!(plan.ask.is_none());
    assert!(plan.records);

    let (_, mut other) = case(json!({
        "list": "fans", "account": "@someone", "mode": "refresh", "same_day": true,
        "max_pages": 3, "wait_seconds": 5, "limit": 50,
        "hide": ["verified", "no_pfp", "verified"], "only": ["private"],
    }));
    assert_eq!(
        other.args,
        [
            "fans",
            "someone",
            "--hide=verified,no-pfp",
            "--only=private",
            "--format",
            "json",
            "--no-interactive",
            "--no-progress",
            "--refresh",
            "--same-day",
            "--max-pages",
            "3",
        ],
        "the limit is the server's, so it can say the whole list's total"
    );
    assert_eq!(other.run, Run::Job { wait: 5 });
    assert!(other.ask.is_none());
    other.asking(&snob_engine::api::Question {
        text: "Read it?".into(),
        warning: None,
        about: snob_engine::api::About::Walk,
    });
    assert_eq!(other.args.last().map(String::as_str), Some("-y"));
    assert_eq!(other.ask.map(|ask| ask.text), Some("Read it?".to_string()));

    let aged = case(json!({"list": "fans", "max_age": "6h"})).1;
    let at = |flag: &str| aged.args.iter().position(|arg| arg == flag).unwrap();
    assert!(
        at("--max-age=6h") > at("--format"),
        "after the delivery flags"
    );
}

/// What the use case is asked with is the call's arguments, typed: the
/// list, whose, how it is walked and what is kept of it. A yes is bound to
/// it, however the call spelled the account.
#[test]
fn a_walks_request_is_what_the_call_asked_for() {
    let asked = request(json!({
        "list": "unfollowers", "account": "@someone", "max_age": "6h", "same_day": true,
        "max_pages": 3, "hide": ["verified"], "only": ["private", "no_pfp"],
    }));
    assert_eq!(asked["ask"], "unfollowers");
    assert_eq!(asked["walk"]["target"], "someone");
    assert_eq!(asked["walk"]["refresh"], false);
    assert_eq!(asked["walk"]["max_age"]["secs"], 6 * 3600);
    assert_eq!(asked["walk"]["same_day"], true);
    assert_eq!(asked["walk"]["max_pages"], 3);
    assert_eq!(asked["filter"]["hide"], json!(["verified"]));
    assert_eq!(asked["filter"]["only"], json!(["private", "no_pfp"]));
    assert_eq!(
        asked,
        request(json!({
            "list": "unfollowers", "account": "someone", "max_age": "6h", "same_day": true,
            "max_pages": 3, "hide": ["verified"], "only": ["private", "no_pfp"],
            "wait_seconds": 3, "limit": 9,
        })),
        "how the call is answered is no part of what a yes is for"
    );
    let own = request(json!({"list": "followers"}));
    assert_eq!(own["walk"]["target"], Value::Null);
    assert_eq!(own["walk"]["max_age"]["secs"], 24 * 3600);
    assert_ne!(
        request(json!({"list": "followers", "mode": "refresh"})),
        own,
        "a yes to a walk is no yes to a refresh"
    );
}

/// What is stored is read by its own use case, in the call, sending
/// nothing: `mode: "stored"`, and every page past the first whatever the
/// mode, which walks nothing and asks nothing.
#[test]
fn a_stored_list_and_a_later_page_are_read_from_storage() {
    for args in [
        json!({"list": "following", "account": "x", "mode": "stored"}),
        json!({"list": "fans", "offset": 5}),
        json!({"list": "fans", "mode": "stored", "offset": 5}),
        json!({"list": "fans", "mode": "refresh", "offset": 5}),
        json!({"list": "fans", "same_day": true, "max_pages": 2, "offset": 5}),
    ] {
        let (stored, plan) = case(args.clone());
        assert_eq!(stored.spec().name, "stored_list", "{args}");
        assert_eq!(plan.run, Run::Inline, "{args}");
        assert_eq!(plan.spends, Spends::Nothing, "{args}");
        assert!(plan.ask.is_none() && plan.args.is_empty(), "{args}");
    }
    let asked = request(json!({
        "list": "friends", "account": "@x", "mode": "stored", "only": ["verified"],
    }));
    assert_eq!(asked["ask"], "friends");
    assert_eq!(asked["target"], "x");
    assert_eq!(asked["filter"]["only"], json!(["verified"]));

    let later = case(json!({
        "list": "followers", "account": "@x", "limit": 900, "offset": 200,
    }))
    .1;
    let page = later.page.unwrap();
    assert_eq!((page.offset, page.limit), (200, Some(900)));
    assert!(!page.held_only);
    // An offset of 0 is the first page, spelled out.
    assert_eq!(
        runs_as(json!({"list": "fans", "mode": "refresh", "offset": 0})),
        "list"
    );
}

/// A page past the first is handed back from what the call for its first
/// page read: it is held under that call, whatever the mode either was
/// made in, and a refresh is held where the same walk without it is. A
/// filtered list, or one of another age, is another list.
#[test]
fn a_list_is_held_where_its_later_pages_look() {
    for max_pages in [None, Some(2)] {
        let with = |mut args: Value| {
            if let Some(pages) = max_pages {
                args["max_pages"] = json!(pages);
            }
            args
        };
        let walked = held_under(with(json!({"list": "followers", "account": "x"})));
        assert!(!walked.contains("offset") && !walked.contains("200"));
        assert_eq!(
            held_under(with(
                json!({"list": "followers", "account": "x", "mode": "refresh"})
            )),
            walked
        );
        for mode in [json!("refresh"), json!("auto"), Value::Null] {
            let mut args = with(json!({"list": "followers", "account": "@x", "offset": 200}));
            if !mode.is_null() {
                args["mode"] = mode.clone();
            }
            assert_eq!(held_under(args.clone()), walked, "{mode}");
            // A walk given `max_pages` may have stopped short, which is not
            // stored as a whole list: its pages are only the held ones.
            assert_eq!(
                case(args).1.page.unwrap().held_only,
                max_pages.is_some(),
                "{mode}"
            );
        }
    }
    let stored = held_under(json!({"list": "fans", "mode": "stored"}));
    assert_eq!(
        held_under(json!({"list": "fans", "mode": "stored", "offset": 5})),
        stored
    );
    let plain = held_under(json!({"list": "fans"}));
    assert_ne!(stored, plain);
    assert_ne!(
        held_under(json!({"list": "fans", "hide": ["private"]})),
        plain
    );
    assert_ne!(held_under(json!({"list": "fans", "max_age": "6h"})), plain);
    assert_ne!(held_under(json!({"list": "fans", "account": "x"})), plain);
}

/// A dry run is the estimate's use case, in the call, sending nothing,
/// asking nothing and paged by nothing; it prices the walk the call
/// describes.
#[test]
fn a_dry_run_is_the_estimates_use_case() {
    let (dry, plan) = case(json!({"list": "fans", "dry_run": true}));
    assert_eq!(dry.spec().name, "dry_run");
    assert_eq!(plan.run, Run::Inline);
    assert_eq!(plan.spends, Spends::Nothing);
    assert!(plan.ask.is_none() && plan.page.is_none() && plan.args.is_empty());

    let asked = request(json!({
        "list": "fans", "account": "x", "dry_run": true, "max_age": "2d",
        "same_day": true, "max_pages": 4,
    }));
    assert_eq!(asked["walks"], json!({"list": "fans"}));
    assert_eq!(asked["walk"]["target"], "x");
    assert_eq!(asked["walk"]["max_age"]["secs"], 2 * 24 * 3600);
    assert_eq!(asked["walk"]["same_day"], true);
    assert_eq!(asked["walk"]["refresh"], false);
    assert_eq!(asked["walk"]["max_pages"], 4);
    let refreshed = request(json!({"list": "fans", "dry_run": true, "mode": "refresh"}));
    assert_eq!(refreshed["walk"]["refresh"], true);

    // A scan's is the same use case, of both lists.
    let scan = prepare(
        "snob_scan",
        json!({"account": "x", "dry_run": true})
            .as_object()
            .unwrap(),
        EVERYTHING,
    )
    .unwrap();
    let ToolAction::Case(scan) = scan.action else {
        panic!("a scan's dry run is no use case");
    };
    assert_eq!(scan.spec().name, "dry_run");
    let bound: Value = serde_json::from_str(&scan.binding("snob_scan", None)).unwrap();
    assert_eq!(bound[2]["walks"], "scan");

    // Only a later page is refused with a dry run, not the first.
    assert_eq!(
        runs_as(json!({"list": "fans", "dry_run": true, "offset": 0})),
        "dry_run"
    );
    for wrong in [
        json!({"list": "fans", "dry_run": true, "limit": 3}),
        json!({"list": "fans", "dry_run": true, "offset": 1}),
        json!({"list": "fans", "dry_run": true, "mode": "stored"}),
        json!({"list": "fans", "dry_run": true, "hide": ["private"]}),
    ] {
        assert!(refused(wrong.clone()), "{wrong}");
    }
    for wrong in [
        json!({"dry_run": true, "mode": "stored"}),
        json!({"dry_run": true, "only": ["private"]}),
        json!({"dry_run": true, "limit": 3}),
    ] {
        assert!(
            matches!(
                call("snob_scan", wrong.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{wrong}"
        );
    }
}

/// What shapes a walk is refused where nothing is walked, and what no
/// list takes is refused everywhere.
#[test]
fn a_lists_arguments_are_held_to_what_they_mean() {
    for wrong in [
        json!({"list": "fans", "max_age": "6"}),
        json!({"list": "fans", "max_age": "--refresh"}),
        json!({"list": "fans", "max_age": "6 h"}),
        json!({"list": "fans", "max_age": "0s"}),
        json!({"list": "fans", "max_age": "30s"}),
        json!({"list": "fans", "max_age": "2y"}),
        json!({"list": "fans", "max_age": "400d"}),
        json!({"list": "fans", "max_age": 6}),
        json!({"list": "fans", "max_age": "6h", "mode": "stored"}),
        json!({"list": "fans", "max_age": "6h", "mode": "refresh"}),
        json!({"list": "followers", "same_day": true, "mode": "stored"}),
        json!({"list": "followers", "same_day": "yes"}),
        json!({"list": "fans", "mode": "stored", "max_pages": 2}),
        json!({"list": "fans", "hide": "verified"}),
        json!({"list": "fans", "hide": []}),
        json!({"list": "fans", "hide": ["bot"]}),
        json!({"list": "fans", "hide": ["no-pfp"]}),
        json!({"list": "fans", "only": ["--refresh"]}),
        json!({"list": "fans", "only": [1]}),
        json!({"list": "mutuals"}),
        json!({"list": 3}),
        json!({}),
    ] {
        assert!(refused(wrong.clone()), "{wrong}");
    }
}
