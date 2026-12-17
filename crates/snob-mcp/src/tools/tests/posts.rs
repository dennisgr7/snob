//! `snob_posts` and `snob_post` on their use cases.

use serde_json::{Value, json};

use super::{EVERYTHING, call};
use crate::tools::case::Case;
use crate::tools::content::MOST_UNTIL;
use crate::tools::{Plan, Run, Spends, ToolAction, Unplannable, prepare};

/// A call as the case it runs as, and its plan.
fn case(tool: &str, args: Value) -> (Box<dyn Case>, Plan) {
    let prepared = prepare(tool, args.as_object().unwrap(), EVERYTHING).unwrap();
    match prepared.action {
        ToolAction::Case(case) => (case, prepared.plan),
        other => panic!("{tool} is no use case: {other:?}"),
    }
}

/// What the use case is asked with: its request, as JSON.
fn request(tool: &str, args: Value) -> Value {
    let bound: Value = serde_json::from_str(&case(tool, args).0.binding(tool, None)).unwrap();
    bound[2].clone()
}

fn refusal(tool: &str, args: Value) -> String {
    match call(tool, args.clone()) {
        Err(Unplannable::Invalid(why)) => why,
        other => panic!("{tool} {args} was not refused: {other:?}"),
    }
}

/// The grid is its use case, read in the call, up to three pages, and a
/// later page of its posts is held under the call without the offset,
/// never read again. `brief` shapes the answer and is no part of the read;
/// a read with its pictures is held apart from one without.
#[test]
fn a_grid_is_its_use_case_and_its_later_pages_are_only_held() {
    let (grid, plan) = case("snob_posts", json!({"account": "@someone", "pages": 2}));
    assert_eq!(grid.spec().name, "posts");
    assert!(plan.ask.is_none() && plan.args.is_empty());
    assert_eq!(plan.spends, Spends::Reads);
    assert_eq!(plan.run, Run::Inline);
    let page = plan.page.expect("paged");
    assert!(page.held_only);
    assert_eq!(page.rows, Some("posts"));
    assert_eq!(
        request("snob_posts", json!({"account": "@someone", "pages": 2})),
        json!({
            "target": "someone", "tab": null, "pages": 2, "until": [], "pictures": false,
        })
    );
    // How many pages a read takes when the call does not say is the
    // engine's to decide.
    assert_eq!(request("snob_posts", json!({}))["pages"], Value::Null);

    let key = |args: Value| case("snob_posts", args).0.page_key("snob_posts", None);
    let first = key(json!({"account": "someone", "pages": 2}));
    let (_, later) = case(
        "snob_posts",
        json!({"account": "someone", "pages": 2, "offset": 12}),
    );
    assert_eq!(later.page.unwrap().offset, 12);
    assert_eq!(
        key(json!({"account": "someone", "pages": 2, "offset": 12})),
        first
    );
    let (_, brief) = case(
        "snob_posts",
        json!({"account": "someone", "pages": 2, "brief": true}),
    );
    assert!(brief.page.unwrap().brief);
    assert_eq!(
        key(json!({"account": "someone", "pages": 2, "brief": true})),
        first
    );
    assert_ne!(
        key(json!({"account": "someone", "pages": 2, "pictures": true})),
        first
    );

    for wrong in [
        json!({"pages": 4}),
        json!({"pages": 0}),
        json!({"brief": "yes"}),
        json!({"pictures": "yes"}),
    ] {
        refusal("snob_posts", wrong);
    }
}

/// A profile's tab is part of the read, the grid the default, and
/// anything else is refused.
#[test]
fn a_tab_is_part_of_the_read() {
    for (tab, asked) in [
        ("reels", json!("reels")),
        ("tagged", json!("tagged")),
        ("reposts", json!("reposts")),
        ("posts", Value::Null),
    ] {
        assert_eq!(request("snob_posts", json!({"tab": tab}))["tab"], asked);
    }
    for wrong in [
        json!({"tab": "saved"}),
        json!({"tab": "--help"}),
        json!({"tab": 1}),
        json!({"tab": "reels", "pages": 4}),
    ] {
        refusal("snob_posts", wrong);
    }
}

/// The posts a read stops at are named by their pk, a link and its code
/// as one, and nothing else of a link reaches the request; what is not a
/// post, too many of them, or not text is refused and never repeated.
#[test]
fn a_grid_read_stops_at_the_posts_it_was_told_of() {
    let code = "DTYHCKvDNxy";
    let asked = request(
        "snob_posts",
        json!({
            "account": "someone",
            "until": [
                format!("https://www.instagram.com/reel/{code}/?igsh=secret"),
                code,
                "BTYHCKvDNxy",
            ],
        }),
    );
    assert_eq!(asked["until"].as_array().map(Vec::len), Some(2), "{asked}");
    assert!(asked["until"][0].is_u64(), "{asked}");
    assert!(!asked.to_string().contains("secret"), "{asked}");
    let one = request("snob_posts", json!({"until": code, "pages": 1}));
    assert_eq!(one["until"], json!([asked["until"][0]]));
    assert_eq!(one["pages"], 1);

    for wrong in [
        json!({"until": ["https://example.com/?igsh=secret"]}),
        json!({"until": [7]}),
        json!({"until": ["-TYHCKvDNxy"]}),
        json!({"until": 7}),
        json!({"until": vec!["DTYHCKvDNxy"; MOST_UNTIL + 1]}),
    ] {
        let why = refusal("snob_posts", wrong);
        assert!(!why.contains("secret"), "{why}");
    }
}

/// A pasted link reaches the use case as the post's own address and
/// nothing of the link's: not where it was shared from, not the share
/// token. A reel stays a reel, as the page it opens on.
#[test]
fn a_post_is_its_use_case_asked_with_the_posts_own_address() {
    let pasted = json!({
        "link": "https://www.instagram.com/reel/DTYHCKvDNxy/?utm_source=ig_web_copy_link&igsh=secret",
    });
    let (post, plan) = case("snob_post", pasted.clone());
    assert_eq!(post.spec().name, "post");
    assert!(plan.ask.is_none() && plan.args.is_empty() && plan.page.is_none());
    assert_eq!(plan.spends, Spends::Reads);
    assert_eq!(plan.run, Run::Inline);
    assert_eq!(
        request("snob_post", pasted),
        json!({
            "link": "https://www.instagram.com/reel/DTYHCKvDNxy/",
            "query": {"comments": 1, "replies": 0, "replies_of": []},
            "pictures": false,
        })
    );
    assert_eq!(
        request(
            "snob_post",
            json!({"link": "DTYHCKvDNxy", "pictures": true})
        ),
        json!({
            "link": "https://www.instagram.com/p/DTYHCKvDNxy/",
            "query": {"comments": 1, "replies": 0, "replies_of": []},
            "pictures": true,
        })
    );
    for wrong in [
        json!({}),
        json!({"link": 3}),
        json!({"link": "https://example.com/p/DTYHCKvDNxy/?igsh=secret"}),
        json!({"link": "--help"}),
        json!({"link": "DTYHCKvDNxy", "account": "x"}),
    ] {
        let why = call("snob_post", wrong.clone()).unwrap_err();
        assert!(!format!("{why:?}").contains("secret"), "{wrong} {why:?}");
    }
}

/// A post's comments and the replies under them are part of the read,
/// each checked: pages up to twenty, threads up to ten in all with a
/// comment named twice counted once, each comment by its digits. **Asked
/// for aloud, a number is one at least and a list is not empty.**
#[test]
fn a_posts_comments_and_replies_are_held_to_what_one_read_takes() {
    let asked = request(
        "snob_post",
        json!({
            "link": "DTYHCKvDNxy",
            "comments": 3,
            "replies": 2,
            "replies_of": ["18000000000000001", "18000000000000002", "18000000000000001"],
        }),
    );
    assert_eq!(
        asked["query"],
        json!({
            "comments": 3,
            "replies": 2,
            "replies_of": [18000000000000001u64, 18000000000000002u64],
        })
    );
    let ten: Vec<String> = (1..=10)
        .map(|n| format!("1800000000000000{n:02}"))
        .collect();
    assert!(
        call(
            "snob_post",
            json!({"link": "DTYHCKvDNxy", "replies_of": ten})
        )
        .is_ok()
    );
    // Ten threads with one named twice are ten.
    let mut twice: Vec<String> = (1..=10)
        .map(|n| format!("1800000000000000{n:02}"))
        .collect();
    twice.push(twice[0].clone());
    assert!(
        call(
            "snob_post",
            json!({"link": "DTYHCKvDNxy", "replies_of": twice})
        )
        .is_ok()
    );

    for wrong in [
        json!({"link": "DTYHCKvDNxy", "comments": 21}),
        json!({"link": "DTYHCKvDNxy", "comments": 0}),
        json!({"link": "DTYHCKvDNxy", "comments": "2"}),
        json!({"link": "DTYHCKvDNxy", "replies": 11}),
        json!({"link": "DTYHCKvDNxy", "replies": 0}),
        json!({"link": "DTYHCKvDNxy", "replies": 9, "replies_of": ["1", "2"]}),
        json!({"link": "DTYHCKvDNxy", "replies_of": []}),
        json!({"link": "DTYHCKvDNxy", "replies_of": "18000000000000001"}),
        json!({"link": "DTYHCKvDNxy", "replies_of": [18000000000000001u64]}),
        json!({"link": "DTYHCKvDNxy", "replies_of": ["--help"]}),
        json!({"link": "DTYHCKvDNxy", "replies_of": ["1 2"]}),
        json!({"link": "DTYHCKvDNxy", "replies_of": ["0"]}),
        json!({"link": "DTYHCKvDNxy", "replies_of": ["123456789012345678901"]}),
        json!({"link": "DTYHCKvDNxy", "reply": 1}),
    ] {
        refusal("snob_post", wrong);
    }
    // Eleven named, without the count: the list itself is too long, said
    // in the engine's words.
    let eleven: Vec<String> = (1..=11)
        .map(|n| format!("1800000000000000{n:02}"))
        .collect();
    let why = refusal(
        "snob_post",
        json!({"link": "DTYHCKvDNxy", "replies_of": eleven}),
    );
    assert!(
        why.contains("11 threads of replies were asked for"),
        "{why}"
    );
}

/// The home feed's call is its use case, from the first page or after the
/// cursor a call before handed back, up to three pages; anything else is
/// refused before a request is made.
#[test]
fn the_home_feed_reads_on_from_a_cursor_up_to_three_pages() {
    assert_eq!(
        request("snob_home_feed", json!({})),
        json!({"after": null, "pages": null, "no_suggested": false})
    );
    assert_eq!(
        request(
            "snob_home_feed",
            json!({"after": "KCEAcursor", "pages": 3, "suggested": false, "brief": true, "offset": 2})
        ),
        json!({"after": "KCEAcursor", "pages": 3, "no_suggested": true})
    );
    for (args, says) in [
        (json!({"pages": 4}), "more than the 3"),
        (json!({"pages": 0}), "at least 1"),
        (json!({"after": 5}), "not a cursor"),
        (json!({"suggested": "no"}), "not true or false"),
        (json!({"brief": 1}), "not true or false"),
        (json!({"offset": -1}), "at least 0"),
        (json!({"account": "me"}), "no argument"),
    ] {
        let why = refusal("snob_home_feed", args.clone());
        assert!(why.contains(says), "{args}: {why}");
    }
}

/// The tray's call takes a state, a name and a limit, each refused when it
/// is not one, before a request is made.
#[test]
fn the_tray_is_kept_to_a_state_a_name_and_a_limit() {
    assert_eq!(
        request("snob_stories_tray", json!({})),
        json!({"state": null, "name": null, "limit": null})
    );
    assert_eq!(
        request(
            "snob_stories_tray",
            json!({"state": "unseen", "name": "ali", "limit": 5})
        ),
        json!({"state": "unseen", "name": "ali", "limit": 5})
    );
    for (args, says) in [
        (json!({"state": "partly"}), "not unseen or seen"),
        (json!({"state": true}), "not unseen or seen"),
        (json!({"name": 3}), "not text"),
        (json!({"limit": 0}), "at least 1"),
        (json!({"account": "me"}), "no argument"),
    ] {
        let why = refusal("snob_stories_tray", args.clone());
        assert!(why.contains(says), "{args}: {why}");
    }
}
