//! The tests of `validate`.

use snob_core::Pk;

use super::super::ops::{AppRead, Family, ON_QUERY, Rest, vouched};
use super::*;
use crate::shortcode::MediaPk;

const BASE: &str = "https://www.instagram.com";

fn request(
    method: Method,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&str>,
) -> PageRequest {
    PageRequest {
        method,
        url: format!("{BASE}{path}"),
        headers: headers
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect(),
        referrer: format!("{BASE}/someone/"),
        body: body.map(str::to_string),
        navigate: false,
        cap: 1 << 20,
        timeout_ms: 30_000,
    }
}

fn relay(path: &str, name: &str, doc_id: &str) -> PageRequest {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("fb_dtsg", "relay:token"),
            ("fb_api_req_friendly_name", name),
            ("variables", r#"{"id":"2345678901"}"#),
            ("doc_id", doc_id),
        ])
        .finish();
    request(
        Method::Post,
        path,
        &[("X-FB-Friendly-Name", name)],
        Some(&body),
    )
}

#[test]
fn every_operation_of_the_registry_goes_out_on_its_own_endpoint() {
    for operation in Operation::ALL {
        // Held to their tab and their variables, below.
        let held = operation
            .write()
            .is_some_and(|write| write.of_a_reel() || write.of_a_post() || write.of_a_story());
        if operation.never_the_apps() || operation.preloaded_only() || held {
            continue;
        }
        let sent = relay(
            operation.path(),
            operation.friendly_name(),
            operation.doc_id(),
        );
        assert_eq!(refused(&sent), None, "{operation:?}");
        let other = match operation.family() {
            Family::RelayQuery => "/api/graphql",
            _ => "/graphql/query",
        };
        let elsewhere = relay(other, operation.friendly_name(), operation.doc_id());
        assert!(refused(&elsewhere).is_some(), "{operation:?} on {other}");
    }
}

/// The home feed's next page goes out from the account's tab as snob's own,
/// on `/graphql/query` with exactly its variables; the app's own is refused
/// under any number and with any variables, its report of what it showed
/// or none.
#[test]
fn the_home_feeds_next_page_is_snobs_alone() {
    let operation = Operation::HomeFeedPage;
    let after = "KCEAt-IyNt-mLDgLEqB96iZBOJf8Ahx9-xA4VWuNA097QDgWiq_Xs9BoMhYCgnaokp2yDQA=";
    let device = "0A1B2C3D-0000-4000-8000-00000000000F";
    let page = |path: &str, variables: &str, doc_id: &str| {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_dtsg", "relay:token"),
                ("fb_api_req_friendly_name", operation.friendly_name()),
                ("variables", variables),
                ("doc_id", doc_id),
            ])
            .finish();
        request(
            Method::Post,
            path,
            &[("X-FB-Friendly-Name", operation.friendly_name())],
            Some(&body),
        )
    };
    let snobs = crate::web::home_page_variables(after, Some(device));
    let sent = page("/graphql/query", &snobs, operation.doc_id());
    assert_eq!(refused(&sent), None);
    assert!(refused_app(&sent, &Rediscovered::default()).is_some());
    assert!(refused(&page("/api/graphql", &snobs, operation.doc_id())).is_some());
    // The app's report of what it showed, its key built from pieces:
    // `crates/snob-core/tests/no_seen.rs` refuses it written whole.
    let reported = snobs.replace(
        r#""rti_delivery_backend":"0""#,
        &format!(
            r#""rti_delivery_backend":"0","{}":"[]""#,
            ["feed", "view", "info"].join("_")
        ),
    );
    let asked = crate::web::home_page_variables(after, None);
    for wrong in [reported.as_str(), asked.as_str(), r#"{"id":"2345678901"}"#] {
        assert!(
            refused(&page("/graphql/query", wrong, operation.doc_id())).is_some(),
            "{wrong}"
        );
    }
    // The app's own, under another number, by its name alone or by the
    // number alone.
    let found = Rediscovered::of(operation, "1000000000000009");
    for apps in [
        page("/graphql/query", &reported, "1000000000000009"),
        page("/graphql/query", &snobs, operation.doc_id()),
        relay("/api/graphql", "SomeQuery", operation.doc_id()),
    ] {
        assert!(refused_app(&apps, &found).is_some());
    }
    // Its intent is refused unless it is the asked half.
    let ask = |variables: &str| Ask::Query {
        operation,
        variables: variables.into(),
    };
    assert_eq!(refused_ask(&ask(&asked)), None);
    for wrong in [snobs.as_str(), reported.as_str(), "{}"] {
        assert!(refused_ask(&ask(wrong)).is_some(), "{wrong}");
    }
    assert!(!vouched(
        operation,
        "/graphql/query",
        "1000000000000009",
        &snobs,
        Some(operation.root_field())
    ));
}

/// An operation sent to `/graphql/query`, as the gallery's were until
/// 2026-11-21, goes out there alone, and the app's call vouches for a
/// number only when it names the operation's root field.
#[test]
fn an_operation_on_graphql_query_is_held_to_that_endpoint_and_its_root_field() {
    let operation = Operation::HighlightsPage;
    ON_QUERY.set(Some(operation));
    assert_eq!(operation.family(), Family::RelayQuery);
    assert_eq!(operation.path(), "/graphql/query");
    let there = relay(
        "/graphql/query",
        operation.friendly_name(),
        operation.doc_id(),
    );
    assert_eq!(refused(&there), None);
    let elsewhere = relay(
        "/api/graphql",
        operation.friendly_name(),
        operation.doc_id(),
    );
    assert!(refused(&elsewhere).is_some());
    let variables = r#"{"initial_reel_id":"1"}"#;
    let vouches = |path, root| vouched(operation, path, "1000000000000001", variables, root);
    assert!(vouches("/graphql/query", Some(operation.root_field())));
    assert!(!vouches("/graphql/query", None));
    assert!(!vouches("/graphql/query", Some("another_field")));
    assert!(!vouches("/api/graphql", Some(operation.root_field())));
    ON_QUERY.set(None);
    assert_eq!(operation.family(), Family::Relay);
}

/// Anything the app sends that is not in the registry, whatever it is
/// called: made-up names, as the real ones are not written here.
#[test]
fn a_relay_call_not_in_the_registry_is_refused() {
    for (name, doc_id) in [
        ("PolarisSomethingElseQuery", "1000000000000001"),
        ("usePolarisSomethingMutation", "1000000000000002"),
    ] {
        let sent = relay("/api/graphql", name, doc_id);
        assert_eq!(refused(&sent).as_deref(), Some("POST /api/graphql"));
    }
}

/// A known name with another operation's number is another operation.
#[test]
fn a_query_goes_out_only_with_its_own_doc_id() {
    let profile = Operation::ProfilePage;
    let sent = relay("/api/graphql", profile.friendly_name(), "1000000000000001");
    assert!(refused(&sent).is_some());
    let sent = relay(
        "/api/graphql",
        profile.friendly_name(),
        Operation::HoverCard.doc_id(),
    );
    assert!(refused(&sent).is_some());
}

/// A write's number rotates and is rediscovered beside its name, so the
/// name and the endpoint are what hold it.
#[test]
fn a_write_goes_out_with_a_rediscovered_doc_id() {
    let follow = Operation::Follow;
    let sent = relay("/api/graphql", follow.friendly_name(), "1000000000000003");
    assert_eq!(refused(&sent), None);
}

/// The header and the form name the same operation, or nothing goes.
#[test]
fn a_relay_call_whose_header_names_another_operation_is_refused() {
    let hover = Operation::HoverCard;
    let mut sent = relay("/api/graphql", hover.friendly_name(), hover.doc_id());
    sent.headers = vec![(
        "X-FB-Friendly-Name".into(),
        "PolarisSomethingElseQuery".into(),
    )];
    assert!(refused(&sent).is_some());
    sent.headers.clear();
    assert!(refused(&sent).is_some());
    sent.body = None;
    assert!(refused(&sent).is_some());
}

#[test]
fn no_other_post_goes_out() {
    let routes = request(
        Method::Post,
        BULK_ROUTE_DEFINITIONS,
        &[],
        Some("route_urls[0]=%2Fa%2F"),
    );
    assert_eq!(refused(&routes), None);
    for path in [
        "/api/v1/friendships/show_many/",
        "/api/v1/web/something/",
        "/ajax/navigation/",
        "/ajax/bz",
    ] {
        let sent = request(Method::Post, path, &[], Some("a=b"));
        assert_eq!(refused(&sent), Some(format!("POST {path}")));
    }
}

/// The page fetches the friendship lists and nothing else by GET: every
/// other read is a query, so the REST reads the client sends without a
/// browser are refused from it, a highlight's items among them.
#[test]
fn a_get_goes_out_only_for_a_friendship_list() {
    for path in [
        "/api/v1/friendships/2345678901/followers/?count=12&search_surface=follow_list_page",
        "/api/v1/friendships/2345678901/following/?count=12&max_id=12",
        "/api/v1/friendships/2345678901/mutual_followers/?page_size=12",
        "/api/v1/media/3807824420233075826/info/",
        "/api/v1/media/3807824420233075826/comments/?can_support_threading=true&permalink_enabled=false",
        "/api/v1/media/3807824420233075826/likers/",
        "/api/v1/media/3807824420233075826/comments/18000000000000000/child_comments/?min_id=&is_chronological=true&paging_direction=view_more",
    ] {
        assert_eq!(
            refused(&request(Method::Get, path, &[], None)),
            None,
            "{path}"
        );
    }
    for path in [
        "/api/v1/users/web_profile_info/?username=someone",
        "/api/v1/users/2345678901/info/",
        "/api/v1/feed/reels_media/?reel_ids=2345678901",
        "/api/v1/feed/reels_media/?reel_ids=highlight%3A17900000000000001",
        "/api/v1/highlights/2345678901/highlights_tray/",
        "/web/search/topsearch/?query=someone",
        "/api/v1/friendships/pending/",
        "/api/v1/friendships/show_many/",
        "/api/v1/friendships/someone/following/",
        "/api/v1/friendships/2345678901/following/extra/",
        "/api/v1/friendships//followers/",
        "/api/v1/media/3807824420233075826/permalink/",
        "/api/v1/media/3807824420233075826/likers/extra/",
        "/api/v1/media/DTYHCKvDNxy/likers/",
        "/api/v1/media/3807824420233075826/comments/abc/child_comments/",
        "/api/v1/media/3807824420233075826/comments/18000000000000000/child_comments/extra/",
        "/api/v1/media/3807824420233075826/comments/18000000000000000/",
        "/api/v1/media/3807824420233075826/comments//child_comments/",
        "/api/v1/media/DTYHCKvDNxy/comments/18000000000000000/child_comments/",
        "/api/v1/media/3807824420233075826/comments/1/2/child_comments/",
        "/api/v1/media/DTYHCKvDNxy/info/",
        "/api/v1/media//info/",
        "/api/graphql",
        "/graphql/query",
        "/ajax/bulk-route-definitions/",
    ] {
        let path_alone = path.split('?').next().unwrap();
        assert_eq!(
            refused(&request(Method::Get, path, &[], None)),
            Some(format!("GET {path_alone}")),
            "{path}"
        );
    }
}

#[test]
fn the_page_goes_only_to_the_home_page_or_a_profile() {
    let navigation = |path: &str| {
        let mut sent = request(Method::Get, path, &[], None);
        sent.navigate = true;
        sent
    };
    for path in ["/", "/someone/", "/some.one_else/"] {
        assert_eq!(refused(&navigation(path)), None, "{path}");
    }
    for path in ["/Stories/", "/REELS/", "/Explore/", "/some%2Eone/"] {
        assert!(refused(&navigation(path)).is_some(), "{path}");
    }
    for path in [
        "/stories/someone/",
        "/stories/",
        "/explore/",
        "/direct/inbox/",
        "/reels/",
        "/someone/followers/",
        "/someone",
        "/someone/?next=x",
    ] {
        assert!(refused(&navigation(path)).is_some(), "{path}");
    }
    assert_eq!(
        refused(&navigation("/stories/")).as_deref(),
        Some("a navigation to /stories/")
    );
    let mut posted = navigation("/someone/");
    posted.method = Method::Post;
    assert!(refused(&posted).is_some());
    let mut nowhere = request(Method::Get, "/", &[], None);
    nowhere.url = "not an address".into();
    assert!(refused(&nowhere).is_some());
}

/// A screen is a screen whatever its case, and a name is only ever one
/// Instagram could have handed out.
#[test]
fn a_profile_is_only_a_name_instagram_could_hand_out() {
    for name in ["someone", "a.b_c", "A1", &"a".repeat(30)] {
        assert!(profile_name(name), "{name}");
        assert!(document(&format!("/{name}/")), "{name}");
    }
    for name in [
        "",
        &"a".repeat(31),
        "some-one",
        "s\u{f6}meone",
        "some%2Fone",
        "some one",
        "..%2F",
    ] {
        assert!(!profile_name(name), "{name}");
    }
    for path in [
        "/Stories/",
        "/REELS/",
        "/Explore/",
        "/Direct/",
        "/aCCounts/",
        "/some%2Eone/",
        "/%73tories/",
        "/some-one/",
    ] {
        assert!(!document(path), "{path}");
    }
}

fn rest(read: Rest, query: &[(&str, &str)]) -> Ask {
    Ask::Rest {
        read,
        query: query
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect(),
    }
}

/// The intent is held to the registry before anything is built from
/// it.
#[test]
fn an_ask_is_held_to_the_registry() {
    let pk = Pk::new(2_345_678_901);
    let allowed = [
        Ask::Viewer,
        Ask::Tray,
        Ask::Home {
            tray: true,
            feed: false,
        },
        Ask::Pk {
            name: "someone".into(),
        },
        Ask::Document { path: "/".into() },
        Ask::Document {
            path: "/some.one_else/".into(),
        },
        Ask::SignedOut {
            name: "some.one_else".into(),
        },
        Ask::Query {
            operation: Operation::ProfilePage,
            variables: "{}".into(),
        },
        Ask::Write {
            mutation: Mutation::Follow,
            variables: "{}".into(),
            doc_id: "1000000000000003".into(),
            route: "comet.igweb.PolarisProfilePostsTabRoute".into(),
        },
        rest(
            Rest::Followers(pk),
            &[
                ("count", "12"),
                ("max_id", "24"),
                ("search_surface", "follow_list_page"),
            ],
        ),
        rest(Rest::Following(pk), &[("count", "12"), ("max_id", "24")]),
        rest(
            Rest::MutualFollowers(pk),
            &[("page_size", "12"), ("max_id", "x")],
        ),
        rest(Rest::Following(pk), &[]),
        rest(
            Rest::MediaInfo(MediaPk::new(3_807_824_420_233_075_826)),
            &[],
        ),
        rest(
            Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
            &[
                ("can_support_threading", "true"),
                ("permalink_enabled", "false"),
            ],
        ),
        rest(
            Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
            &[
                ("can_support_threading", "true"),
                ("min_id", r#"{"cached_comments_cursor":"1"}"#),
                ("sort_order", "popular"),
            ],
        ),
        rest(Rest::Likers(MediaPk::new(3_807_824_420_233_075_826)), &[]),
        rest(
            Rest::Replies(
                MediaPk::new(3_807_824_420_233_075_826),
                CommentPk::new(18_012_345_678_901_234),
            ),
            &[
                ("min_id", ""),
                ("is_chronological", "true"),
                ("paging_direction", "view_more"),
            ],
        ),
        Ask::Navigation { route: "/".into() },
        Ask::Navigation {
            route: "/someone/followers/mutualOnly".into(),
        },
        Ask::Statuses { pks: vec![pk] },
        Ask::Statuses {
            pks: vec![pk; MOST_STATUSES],
        },
    ];
    for ask in allowed {
        assert_eq!(refused_ask(&ask), None, "{ask:?}");
    }

    let refusals = [
        (
            Ask::Query {
                operation: Operation::Follow,
                variables: "{}".into(),
            },
            "POST /api/graphql",
        ),
        (
            Ask::Query {
                operation: Operation::Unfollow,
                variables: "{}".into(),
            },
            "POST /api/graphql",
        ),
        (
            Ask::Pk {
                name: "stories/someone".into(),
            },
            "POST /ajax/bulk-route-definitions/",
        ),
        (
            Ask::Pk { name: "".into() },
            "POST /ajax/bulk-route-definitions/",
        ),
        (
            Ask::Document {
                path: "/stories/".into(),
            },
            "a navigation to /stories/",
        ),
        (
            Ask::SignedOut {
                name: "stories".into(),
            },
            "a signed-out navigation to /stories/",
        ),
        (
            Ask::SignedOut {
                name: "someone/followers".into(),
            },
            "a signed-out navigation to /someone/followers/",
        ),
        (
            Ask::SignedOut { name: "".into() },
            "a signed-out navigation to //",
        ),
        (
            Ask::Document {
                path: "/Stories/".into(),
            },
            "a navigation to /Stories/",
        ),
        (
            Ask::Document {
                path: "/someone/?x=1".into(),
            },
            "a navigation to /someone/?x=1",
        ),
        (
            Ask::Document {
                path: "/someone/followers/".into(),
            },
            "a navigation to /someone/followers/",
        ),
        (
            rest(
                Rest::Following(pk),
                &[("search_surface", "follow_list_page")],
            ),
            "GET /api/v1/friendships/2345678901/following/",
        ),
        (
            rest(Rest::Followers(pk), &[("search_surface", "elsewhere")]),
            "GET /api/v1/friendships/2345678901/followers/",
        ),
        (
            rest(Rest::Followers(pk), &[("query", "a")]),
            "GET /api/v1/friendships/2345678901/followers/",
        ),
        (
            rest(Rest::MutualFollowers(pk), &[("count", "12")]),
            "GET /api/v1/friendships/2345678901/mutual_followers/",
        ),
        (
            rest(
                Rest::MediaInfo(MediaPk::new(3_807_824_420_233_075_826)),
                &[("count", "12")],
            ),
            "GET /api/v1/media/3807824420233075826/info/",
        ),
        (
            rest(
                Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
                &[("permalink_enabled", "true")],
            ),
            "GET /api/v1/media/3807824420233075826/comments/",
        ),
        (
            rest(
                Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
                &[("sort_order", "newest")],
            ),
            "GET /api/v1/media/3807824420233075826/comments/",
        ),
        // Asked with no query, as the app asks it: a cursor or a count
        // would be a second page nobody has seen the app ask for.
        (
            rest(
                Rest::Likers(MediaPk::new(3_807_824_420_233_075_826)),
                &[("max_id", "1")],
            ),
            "GET /api/v1/media/3807824420233075826/likers/",
        ),
        (
            Ask::Navigation {
                route: "/stories/someone/".into(),
            },
            "POST /ajax/navigation/",
        ),
        (
            Ask::Statuses { pks: Vec::new() },
            "POST /api/v1/friendships/show_many/",
        ),
        (
            Ask::Statuses {
                pks: vec![pk; MOST_STATUSES + 1],
            },
            "POST /api/v1/friendships/show_many/",
        ),
    ];
    for (ask, said) in refusals {
        assert_eq!(refused_ask(&ask).as_deref(), Some(said), "{ask:?}");
    }
}

/// A thread's replies go out with the app's three keys, in its order,
/// the cursor empty, and in no other shape: a cursor, another direction,
/// a key left out or one more are each a page the app never asked for.
#[test]
fn a_thread_goes_out_with_the_apps_three_keys_and_an_empty_cursor() {
    let replies = Rest::Replies(
        MediaPk::new(3_807_824_420_233_075_826),
        CommentPk::new(18_012_345_678_901_234),
    );
    let said = "GET /api/v1/media/3807824420233075826/comments/18012345678901234/child_comments/";
    let apps = [
        ("min_id", ""),
        ("is_chronological", "true"),
        ("paging_direction", "view_more"),
    ];
    assert_eq!(refused_ask(&rest(replies, &apps)), None);
    for query in [
        vec![
            ("min_id", "18012345678901235"),
            ("is_chronological", "true"),
            ("paging_direction", "view_more"),
        ],
        vec![
            ("min_id", ""),
            ("is_chronological", "true"),
            ("paging_direction", "view_less"),
        ],
        vec![
            ("min_id", ""),
            ("is_chronological", "false"),
            ("paging_direction", "view_more"),
        ],
        vec![
            ("is_chronological", "true"),
            ("paging_direction", "view_more"),
        ],
        vec![
            ("is_chronological", "true"),
            ("min_id", ""),
            ("paging_direction", "view_more"),
        ],
        vec![
            ("min_id", ""),
            ("is_chronological", "true"),
            ("paging_direction", "view_more"),
            ("max_id", "1"),
        ],
        vec![],
    ] {
        assert_eq!(
            refused_ask(&rest(replies, &query)).as_deref(),
            Some(said),
            "{query:?}"
        );
    }
}

/// What makes the app's call vouch for the number it sent a read under:
/// the operation's own endpoint and variables, and its root field where
/// the app names one. A write never does.
#[test]
fn a_call_of_the_app_vouches_for_a_read_only_by_what_it_asks() {
    let profile = Operation::ProfilePage;
    let moved = "1000000000000777";
    let vouch = |operation: Operation, path, doc_id, variables, root| {
        vouched(operation, path, doc_id, variables, root)
    };
    assert!(vouch(profile, "/api/graphql", moved, r#"{"id":"1"}"#, None));
    // Wrong endpoint, wrong variables, a number that is none, a root
    // field sent where the app sends none.
    assert!(!vouch(
        profile,
        "/graphql/query",
        moved,
        r#"{"id":"1"}"#,
        None
    ));
    assert!(!vouch(
        profile,
        "/api/graphql",
        moved,
        r#"{"userID":"1"}"#,
        None
    ));
    assert!(!vouch(profile, "/api/graphql", moved, "[1]", None));
    assert!(!vouch(profile, "/api/graphql", moved, "not json", None));
    for doc_id in ["", "123", "10000000000007x7", "10000000000007770000000"] {
        assert!(
            !vouch(profile, "/api/graphql", doc_id, r#"{"id":"1"}"#, None),
            "{doc_id}"
        );
    }
    assert!(!vouch(
        profile,
        "/api/graphql",
        moved,
        r#"{"id":"1"}"#,
        Some("user")
    ));
    // The gallery left /graphql/query and its root field with it (the
    // capture of 2026-11-21): there, root field or not, it vouches for
    // nothing.
    let gallery = Operation::ReelGallery;
    let variables = r#"{"initial_reel_id":"1"}"#;
    let root = Some(gallery.root_field());
    assert!(vouch(gallery, "/api/graphql", moved, variables, None));
    assert!(!vouch(gallery, "/api/graphql", moved, variables, root));
    assert!(!vouch(gallery, "/graphql/query", moved, variables, root));
    assert!(!vouch(gallery, "/graphql/query", moved, variables, None));
    // A write's number is found in the app's code, not here.
    for write in [Operation::Follow, Operation::Unfollow] {
        assert!(!vouch(
            write,
            "/api/graphql",
            moved,
            r#"{"target_user_id":"1"}"#,
            None
        ));
    }
}

/// A number held for a read lets that read out under it, and only that
/// read, only on its own endpoint and under its own name; nothing else
/// about the check moves.
#[test]
fn a_number_held_for_a_read_lets_that_read_out_and_nothing_else() {
    let moved = "1000000000000777";
    let profile = Operation::ProfilePage;
    let sent = relay("/api/graphql", profile.friendly_name(), moved);
    assert!(refused(&sent).is_some());
    let found = Rediscovered::of(profile, moved);
    assert_eq!(refused_with(&sent, &found), None);
    // Held for another operation, or under another number: refused.
    let hover = Operation::HoverCard;
    assert!(refused_with(&sent, &Rediscovered::of(hover, moved)).is_some());
    assert!(refused_with(&sent, &Rediscovered::of(profile, "1000000000000778")).is_some());
    // The header still has to name the same operation, and the endpoint
    // is still the operation's.
    let mut other = relay("/api/graphql", profile.friendly_name(), moved);
    other.headers.clear();
    assert!(refused_with(&other, &found).is_some());
    let elsewhere = relay("/graphql/query", profile.friendly_name(), moved);
    assert!(refused_with(&elsewhere, &found).is_some());
    // A write takes none: the number is not a read's to hold.
    let follow = Operation::Follow;
    assert_eq!(Rediscovered::of(follow, moved), Rediscovered::default());
    // Nor does a number that is not one.
    assert_eq!(Rediscovered::of(profile, "abc"), Rediscovered::default());
    assert_eq!(found.get(profile), Some(moved));
    assert_eq!(found.get(hover), None);
}

/// An app read as the app sends it: its name, on its own endpoint, under
/// `doc_id`, with `variables`, naming `root` where the endpoint takes one.
fn app_sent(read: &AppRead, doc_id: &str, variables: &str, root: Option<&str>) -> PageRequest {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("fb_api_req_friendly_name", read.name),
            ("variables", variables),
            ("doc_id", doc_id),
        ])
        .finish();
    let mut headers = vec![("X-FB-Friendly-Name", read.name)];
    if let Some(root) = root {
        headers.push(("X-Root-Field-Name", root));
    }
    request(Method::Post, read.path, &headers, Some(&body))
}

/// The app's own reads that write nothing go out by name and number, on
/// their own endpoint; the rest of what the app sends does not.
#[test]
fn the_apps_boot_reads_go_out_by_name_and_number_and_nothing_else_does() {
    let nobody = Rediscovered::default();
    for read in &APP_READS {
        let Number::Pinned(doc_id) = read.number else {
            continue;
        };
        let sent = app_sent(read, doc_id, r#"{"id":"1"}"#, None);
        assert!(refused(&sent).is_some(), "{} is not snob's", read.name);
        assert_eq!(refused_app(&sent, &nobody), None, "{}", read.name);
        // Under another number, on another endpoint, or announced as
        // another name, it is anybody's guess.
        let moved = app_sent(read, "1000000000000999", "{}", None);
        assert!(refused_app(&moved, &nobody).is_some(), "{}", read.name);
        let mut elsewhere = sent.clone();
        elsewhere.url = format!("{BASE}/graphql/query");
        assert!(refused_app(&elsewhere, &nobody).is_some(), "{}", read.name);
        let mut renamed = sent.clone();
        renamed.headers = vec![("X-FB-Friendly-Name".into(), "SomethingElse".into())];
        assert!(refused_app(&renamed, &nobody).is_some(), "{}", read.name);
    }
    // Reads of the app's that are left out, a write, and the beacons.
    for name in [
        "IGDThreadDetailQuery",
        "IGDInboxTrayQuery",
        "PolarisSearchBoxRefetchableQuery",
        "PolarisAPIGetFrCookieQuery",
        "usePolarisSomethingMutation",
    ] {
        let sent = relay("/api/graphql", name, "1000000000000001");
        assert!(refused_app(&sent, &nobody).is_some(), "{name}");
    }
    for path in ["/ajax/bz", "/ajax/qm/", "/ajax/navigation/"] {
        let sent = request(Method::Post, path, &[], Some("a=b"));
        assert_eq!(
            refused_app(&sent, &nobody),
            Some(format!("POST {path}")),
            "{path}"
        );
    }
    // A GET and a navigation are the page's, as before.
    let get = request(Method::Get, "/api/v1/web/something/", &[], None);
    assert!(refused_app(&get, &nobody).is_some());
    // The registry's own go on as ever, and a rediscovered number with
    // them.
    let profile = Operation::ProfilePage;
    let sent = relay("/api/graphql", profile.friendly_name(), profile.doc_id());
    assert_eq!(refused_app(&sent, &nobody), None);
    let moved = relay("/api/graphql", profile.friendly_name(), "1000000000000777");
    assert!(refused_app(&moved, &nobody).is_some());
    assert_eq!(
        refused_app(&moved, &Rediscovered::of(profile, "1000000000000777")),
        None
    );
}

/// The stories ads pool, which tells Instagram the tray and where the
/// viewer opened (the capture of 2026-11-21), is refused for snob and
/// for the app alike, on its own endpoint and on `/api/graphql`, under
/// its number or any other.
#[test]
fn the_stories_ads_pool_is_refused_wherever_it_is_posted() {
    // In pieces, since only `no_seen.rs` may spell the call.
    let name = ["PolarisStoriesV3Ads", "PoolQuery"].concat();
    let path = ["/ads/igwww", "_ads_graphql/"].concat();
    let doc_id = ["3978978384", "7335845"].concat();
    let nobody = Rediscovered::default();
    for (path, doc_id) in [
        (path.as_str(), doc_id.as_str()),
        ("/api/graphql", doc_id.as_str()),
        (path.as_str(), "1000000000000001"),
    ] {
        let sent = relay(path, &name, doc_id);
        assert!(refused(&sent).is_some(), "{path} {doc_id}");
        assert!(refused_app(&sent, &nobody).is_some(), "{path} {doc_id}");
    }
}

/// A follow or an unfollow the app sends on its own is refused under any
/// number, its seed's and a rediscovered one's included, though the same
/// form is one [`refused`] lets out for snob.
#[test]
fn the_apps_own_follow_and_unfollow_are_refused_under_any_number() {
    for write in [Operation::Follow, Operation::Unfollow] {
        for doc_id in [write.doc_id(), "1000000000000003"] {
            let sent = relay(write.path(), write.friendly_name(), doc_id);
            assert_eq!(refused(&sent), None, "snob's {write:?}");
            let found = Rediscovered::of(write, doc_id);
            for found in [&Rediscovered::default(), &found] {
                assert_eq!(
                    refused_app(&sent, found),
                    Some(format!("POST {}", write.path())),
                    "the app's {write:?} under {doc_id}"
                );
            }
        }
    }
}

/// A like's or an unlike's whole variables, as the tab builds them.
fn like_variables(like: Operation, counted: u32) -> String {
    let mutation = like.write().expect("a write");
    let half = if mutation == Mutation::LikeReel {
        r#"{"input":{"container_module":"reels_tab","media_id":"3100000000000000011","tracking_token":"invented-token"}}"#
    } else {
        r#"{"input":{"media_id":"3100000000000000011","tracking_token":"invented-token"}}"#
    };
    crate::graphql::with_the_actor(mutation, half, "17841400000000001", counted)
        .expect("a like's half")
}

/// A like as the reels tab sends it, under `doc_id`, `route` as its
/// `__crn`, `variables` as given.
fn like_sent(like: Operation, doc_id: &str, route: &str, variables: &str) -> PageRequest {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("av", "17841400000000001"),
            ("fb_dtsg", "relay:token"),
            ("__crn", route),
            ("fb_api_req_friendly_name", like.friendly_name()),
            ("variables", variables),
            ("doc_id", doc_id),
        ])
        .finish();
    request(
        Method::Post,
        like.path(),
        &[("X-FB-Friendly-Name", like.friendly_name())],
        Some(&body),
    )
}

/// **The app's own like and unlike are refused under any number**, its
/// form as snob's or not, from either tab, by name, and by the seed's
/// number under another name; snob's own goes out from the reels tab
/// alone, in its recorded form.
#[test]
fn the_apps_own_like_and_unlike_are_refused_under_any_number() {
    let found = Rediscovered::default();
    for like in [Operation::LikeReel, Operation::UnlikeReel] {
        let variables = like_variables(like, 1);
        for doc_id in [like.doc_id(), "1000000000000003"] {
            let sent = like_sent(like, doc_id, crate::graphql::CLIPS_ROUTE, &variables);
            assert_eq!(
                refused_from(Tab::Reels, &sent, &found),
                None,
                "snob's {like:?}"
            );
            assert_eq!(
                refused(&sent),
                Some(format!("POST {}", like.path())),
                "{like:?} from the account's tab"
            );
            for tab in [Tab::Account, Tab::Reels] {
                assert_eq!(
                    refused_app_from(tab, &sent, &Rediscovered::of(like, doc_id)),
                    Some(format!("POST {}", like.path())),
                    "the app's {like:?} under {doc_id}"
                );
            }
        }
        // Under another name, its number alone holds it.
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_api_req_friendly_name", "SomeOtherQuery"),
                ("variables", variables.as_str()),
                ("doc_id", like.doc_id()),
            ])
            .finish();
        let renamed = request(
            Method::Post,
            like.path(),
            &[("X-FB-Friendly-Name", "SomeOtherQuery")],
            Some(&body),
        );
        assert!(refused_app_from(Tab::Reels, &renamed, &found).is_some());
        let query = format!("{}?doc_id={}", like.path(), like.doc_id());
        let in_a_get = request(Method::Get, &query, &[], None);
        assert!(held_in_a_get(&in_a_get).is_some(), "{like:?} in a GET");
    }
}

/// A like or an unlike shaped otherwise is refused, snob's own too:
/// another container, a container on the unlike, a key more or less,
/// keys out of order, a value that is not text, a count from 0 or not a
/// number, an actor or a media that is not digits, no token, a space,
/// another route.
#[test]
fn a_like_shaped_otherwise_is_refused() {
    let found = Rediscovered::default();
    let held = |like: Operation, route: &str, variables: &str| {
        refused_from(
            Tab::Reels,
            &like_sent(like, like.doc_id(), route, variables),
            &found,
        )
        .is_none()
    };
    let clips = crate::graphql::CLIPS_ROUTE;
    let like = like_variables(Operation::LikeReel, 1);
    let unlike = like_variables(Operation::UnlikeReel, 2);
    assert!(held(Operation::LikeReel, clips, &like));
    assert!(held(Operation::UnlikeReel, clips, &unlike));
    assert!(held(
        Operation::LikeReel,
        clips,
        &like_variables(Operation::LikeReel, 17)
    ));
    let count = |to: &str| {
        like.replace(
            r#""client_mutation_id":"1""#,
            &format!(r#""client_mutation_id":{to}"#),
        )
    };
    for (operation, changed) in [
        (
            Operation::LikeReel,
            like.replace("reels_tab", "clips_viewer_clips_tab"),
        ),
        (
            Operation::LikeReel,
            like.replace("reels_tab", "feed_timeline"),
        ),
        (
            Operation::UnlikeReel,
            unlike.replace(
                r#""media_id""#,
                r#""container_module":"reels_tab","media_id""#,
            ),
        ),
        (
            Operation::LikeReel,
            like.replace(r#""container_module":"reels_tab","#, ""),
        ),
        (Operation::UnlikeReel, like.clone()),
        (Operation::LikeReel, unlike.clone()),
        (
            Operation::LikeReel,
            like.replace(r#""media_id""#, r#""nav_chain":"x","media_id""#),
        ),
        (
            Operation::LikeReel,
            like.replace(r#""actor_id":"17841400000000001","#, ""),
        ),
        (
            Operation::LikeReel,
            like.replace(r#""client_mutation_id":"1","#, ""),
        ),
        (Operation::LikeReel, count(r#""0""#)),
        (Operation::LikeReel, count(r#""01""#)),
        (Operation::LikeReel, count("1")),
        (Operation::LikeReel, count(r#""a""#)),
        (
            Operation::LikeReel,
            like.replace("17841400000000001", "someone"),
        ),
        (
            Operation::LikeReel,
            like.replace("3100000000000000011", "DAbCdEfGhIj"),
        ),
        (Operation::LikeReel, like.replace("invented-token", "")),
        (
            Operation::LikeReel,
            like.replace(r#"{"input":"#, r#"{"extra":1,"input":"#),
        ),
        (Operation::LikeReel, like.replacen(r#"",""#, r#"", ""#, 1)),
        (Operation::LikeReel, format!("{like} ")),
        (Operation::LikeReel, r#"{"target_user_id":"7"}"#.to_string()),
        (Operation::LikeReel, "not json".to_string()),
    ] {
        assert!(
            !held(operation, clips, &changed),
            "{operation:?}: {changed}"
        );
    }
    let reordered = like.replace(
        r#""actor_id":"17841400000000001","client_mutation_id":"1","#,
        r#""client_mutation_id":"1","actor_id":"17841400000000001","#,
    );
    assert!(!held(Operation::LikeReel, clips, &reordered));
    for route in [crate::graphql::PROFILE_ROUTE, crate::web::FEED_ROUTE, ""] {
        assert!(!held(Operation::LikeReel, route, &like), "under {route:?}");
    }
    assert_eq!(LIKE_INPUT.len(), 5);
    assert!(like_variables_hold(Operation::LikeReel, &like, false));
    assert!(!like_variables_hold(Operation::Follow, &like, false));
    assert!(!like_variables_hold(Operation::LikeReel, &like, true));
}

/// A post's write's whole variables, as the home tab builds them.
fn post_variables(write: Operation, counted: u32) -> String {
    let mutation = write.write().expect("a write");
    let token = Some("invented-token").filter(|_| mutation.sends_the_token());
    crate::graphql::post_input(
        mutation,
        Some(("17841400000000001", &counted.to_string())),
        "3100000000000000011",
        token,
    )
    .expect("a post's write")
}

/// **A post's like, save, repost and their undoes go out from the home tab
/// alone**, under the home feed's route, in their recorded form; the app's
/// own is refused under any number, and one shaped otherwise is refused.
#[test]
fn a_posts_write_goes_out_from_the_home_tab_alone() {
    let found = Rediscovered::default();
    let feed = crate::web::FEED_ROUTE;
    for write in [
        Operation::LikePost,
        Operation::UnlikePost,
        Operation::SavePost,
        Operation::UnsavePost,
        Operation::Repost,
        Operation::UndoRepost,
    ] {
        let variables = post_variables(write, 3);
        let sent = like_sent(write, write.doc_id(), feed, &variables);
        assert_eq!(refused_from(Tab::Home, &sent, &found), None, "{write:?}");
        for tab in [Tab::Account, Tab::Reels] {
            assert!(
                refused_from(tab, &sent, &found).is_some(),
                "{write:?} from {tab:?}"
            );
        }
        for tab in [Tab::Account, Tab::Reels, Tab::Home] {
            assert!(
                refused_app_from(tab, &sent, &found).is_some(),
                "the app's {write:?} from {tab:?}"
            );
        }
        for route in [
            crate::graphql::CLIPS_ROUTE,
            crate::graphql::PROFILE_ROUTE,
            "",
        ] {
            let elsewhere = like_sent(write, write.doc_id(), route, &variables);
            assert!(
                refused_from(Tab::Home, &elsewhere, &found).is_some(),
                "{write:?} under {route:?}"
            );
        }
        let other_number = like_sent(write, "1000000000000003", feed, &variables);
        assert!(
            refused_from(Tab::Home, &other_number, &found).is_some(),
            "{write:?}"
        );
        for changed in [
            variables.replace(
                r#""client_mutation_id":"3""#,
                r#""client_mutation_id":"03""#,
            ),
            variables.replace("3100000000000000011", "DAbCdEfGhIj"),
            variables.replacen(r#"{"#, r#"{"extra":1,"#, 1),
            format!("{variables} "),
        ] {
            let sent = like_sent(write, write.doc_id(), feed, &changed);
            assert!(
                refused_from(Tab::Home, &sent, &found).is_some(),
                "{write:?}: {changed}"
            );
        }
        assert!(post_variables_hold(write, &variables, false));
        assert!(!post_variables_hold(write, &variables, true));
        assert!(!post_variables_hold(Operation::LikeReel, &variables, false));
    }
    let like = post_variables(Operation::LikePost, 1);
    let tokenless = like.replace(r#","tracking_token":"invented-token""#, "");
    assert_ne!(like, tokenless);
    assert!(!post_variables_hold(Operation::LikePost, &tokenless, false));
    let save = post_variables(Operation::SavePost, 1);
    assert!(!post_variables_hold(
        Operation::SavePost,
        &save.replace("feed_timeline", "reels_tab"),
        false
    ));
}

/// **A story's like and its undo go out from the home tab alone**, from
/// the story's own address, under the story viewer's route, in their
/// recorded form; the app's own is refused under any number, and one
/// shaped otherwise, or from another page, is refused.
#[test]
fn a_storys_like_goes_out_from_its_own_address_on_the_home_tab_alone() {
    let found = Rediscovered::default();
    let route = crate::web::STORIES_ROUTE;
    let story = "3200000000000000001";
    let from = |write: Operation, route: &str, variables: &str, referrer: &str| {
        let mut sent = like_sent(write, write.doc_id(), route, variables);
        sent.referrer = format!("{BASE}{referrer}");
        sent
    };
    let address = format!("/stories/someone/{story}/");
    for write in [Operation::LikeStory, Operation::UnlikeStory] {
        let mutation = write.write().expect("a write");
        let variables = crate::graphql::story_input(Some(("17841400000000001", "3")), story);
        let sent = from(write, route, &variables, &address);
        assert_eq!(refused_from(Tab::Home, &sent, &found), None, "{write:?}");
        for tab in [Tab::Account, Tab::Reels] {
            assert!(
                refused_from(tab, &sent, &found).is_some(),
                "{write:?} from {tab:?}"
            );
        }
        for tab in [Tab::Account, Tab::Reels, Tab::Home] {
            assert!(
                refused_app_from(tab, &sent, &found).is_some(),
                "the app's {write:?} from {tab:?}"
            );
        }
        for elsewhere in [crate::web::FEED_ROUTE, crate::graphql::CLIPS_ROUTE, ""] {
            let sent = from(write, elsewhere, &variables, &address);
            assert!(
                refused_from(Tab::Home, &sent, &found).is_some(),
                "{write:?} under {elsewhere:?}"
            );
        }
        for page in [
            "/".to_string(),
            "/stories/someone/".to_string(),
            "/stories/someone/3200000000000000002/".to_string(),
            format!("/stories/some%20one/{story}/"),
            format!("/stories/someone/{story}/?x=1"),
        ] {
            let sent = from(write, route, &variables, &page);
            assert!(
                refused_from(Tab::Home, &sent, &found).is_some(),
                "{write:?} from {page}"
            );
        }
        let other_number = like_sent(write, "1000000000000003", route, &variables);
        assert!(refused_from(Tab::Home, &other_number, &found).is_some());
        for changed in [
            variables.replace(
                r#""client_mutation_id":"3""#,
                r#""client_mutation_id":"03""#,
            ),
            variables.replacen(r#"{"#, r#"{"extra":1,"#, 1),
            format!("{variables} "),
        ] {
            let sent = from(write, route, &changed, &address);
            assert!(
                refused_from(Tab::Home, &sent, &found).is_some(),
                "{write:?}: {changed}"
            );
        }
        assert!(story_variables_hold(write, &variables, false));
        assert!(!story_variables_hold(write, &variables, true));
        let half = crate::graphql::story_input(None, story);
        assert!(story_variables_hold(write, &half, true));
        assert_eq!(
            crate::graphql::story_with_the_actor(mutation, &half, "17841400000000001", 3),
            Some(variables.clone())
        );
        assert!(!story_variables_hold(
            Operation::LikePost,
            &variables,
            false
        ));
    }
    assert_eq!(story_address(&address), Some(("someone", story)));
    assert_eq!(story_address("/stories/someone/"), None);
}

/// A reel's own document is the reels tab's alone, as the address of a
/// reel spells it; the account's tab goes to no reel's.
#[test]
fn the_reels_document_is_the_reels_tabs_alone() {
    let reel = "/reels/DAbCdEfGhIj/";
    assert!(document_of(Tab::Reels, reel));
    assert!(!document_of(Tab::Account, reel));
    for not_a_reels in [
        "/reels/",
        "/reels/a/b/",
        "/reels/DAbC!/",
        "/p/DAbCdEfGhIj/",
        "/reel/DAbCdEfGhIj/",
    ] {
        assert!(!document_of(Tab::Reels, not_a_reels), "{not_a_reels}");
    }
    let document = |path: &str| PageRequest {
        navigate: true,
        ..request(Method::Get, path, &[], None)
    };
    let found = Rediscovered::default();
    assert_eq!(refused_from(Tab::Reels, &document(reel), &found), None);
    assert!(refused(&document(reel)).is_some());
    let queried = document("/reels/DAbCdEfGhIj/?x=1");
    assert!(refused_from(Tab::Reels, &queried, &found).is_some());
    let asked = Ask::Document { path: reel.into() };
    assert_eq!(asked.tab(), Tab::Reels);
    assert_eq!(refused_ask(&asked), None);
    let post = Ask::Document {
        path: "/p/DAbCdEfGhIj/".into(),
    };
    assert!(refused_ask(&post).is_some());
}

mod like_properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(512) })]

        /// Any variables, and a like or an unlike of any actor, count,
        /// media and token, are judged without a panic, and held only
        /// in the web's form: the actor and the media digits, the count
        /// digits from 1, a token.
        #[test]
        fn a_like_is_judged_without_a_panic_and_held_only_in_the_web_form(
            text in ".{0,200}",
            actor in "[0-9]{0,21}[a-z]?",
            counted in "0?[0-9]{0,10}[a-z]?",
            media in "[0-9]{0,21}[a-z]?",
            token in ".{0,40}",
            like in any::<bool>(),
        ) {
            for operation in [Operation::LikeReel, Operation::UnlikeReel] {
                for asked in [false, true] {
                    let _ = like_variables_hold(operation, &text, asked);
                }
            }
            let operation = if like { Operation::LikeReel } else { Operation::UnlikeReel };
            let mutation = operation.write().expect("a write");
            let whole = crate::graphql::reel_input(mutation, Some((&actor, &counted)), &media, &token);
            let digits = |value: &str, most: usize| {
                (1..=most).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
            };
            let shaped = digits(&actor, 20)
                && digits(&counted, 10)
                && !counted.starts_with('0')
                && digits(&media, 20)
                && !token.is_empty();
            prop_assert_eq!(like_variables_hold(operation, &whole, false), shaped, "{}", whole);
        }
    }
}

/// A feed's call as the reels tab sends it, `variables` as given.
fn clips(operation: Operation, doc_id: &str, variables: &str) -> PageRequest {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("fb_dtsg", "relay:token"),
            ("__crn", crate::graphql::CLIPS_ROUTE),
            ("fb_api_req_friendly_name", operation.friendly_name()),
            ("variables", variables),
            ("doc_id", doc_id),
        ])
        .finish();
    request(
        Method::Post,
        operation.path(),
        &[("X-FB-Friendly-Name", operation.friendly_name())],
        Some(&body),
    )
}

/// A next page's variables with `list` as the reels shown.
fn next_page(list: &str) -> String {
    format!(
        concat!(
            r#"{{"after":"QVFIinvented","before":null,"data":{{"container_module":"clips_tab_desktop_page",{}:{}}},"#,
            r#""first":10,"last":null,"#,
            r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}}"#
        ),
        serde_json::Value::from(SEEN_REELS),
        serde_json::Value::from(list),
    )
}

fn reels_navigation() -> PageRequest {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("client_previous_actor_id", "17841400000000001"),
            ("route_url", REELS),
            ("routing_namespace", "igx_www"),
        ])
        .finish();
    request(Method::Post, NAVIGATION, &[], Some(&body))
}

/// The feed's container, its next page and the navigation to `/reels/`:
/// the reels tab lets snob's own out, and the app's own never, under the
/// pinned number or any other, from either tab. Without this a cold
/// reels document's app would page the feed itself and name reels no
/// viewer showed.
#[test]
fn the_apps_own_clips_pagination_is_refused_under_its_pinned_number() {
    let home = crate::web::clips_home_variables();
    let page = next_page(r#"[{"id":"3100000000000000011"}]"#);
    for (operation, variables) in [
        (Operation::ClipsHome, home.as_str()),
        (Operation::ClipsHomePage, page.as_str()),
    ] {
        let pinned = clips(operation, operation.doc_id(), variables);
        assert_eq!(
            refused_from(Tab::Reels, &pinned, &Rediscovered::default()),
            None,
            "snob's own {operation:?}"
        );
        for doc_id in [operation.doc_id(), "1000000000000003"] {
            let sent = clips(operation, doc_id, variables);
            let found = Rediscovered::of(operation, doc_id);
            for tab in [Tab::Account, Tab::Reels] {
                for found in [&Rediscovered::default(), &found] {
                    assert_eq!(
                        refused_app_from(tab, &sent, found),
                        Some("POST /api/graphql".into()),
                        "the app's {operation:?} under {doc_id} on {tab:?}"
                    );
                }
            }
        }
        assert!(
            refused_from(
                Tab::Reels,
                &clips(operation, "1000000000000003", variables),
                &Rediscovered::of(operation, "1000000000000003")
            )
            .is_some(),
            "never under another number, even snob's"
        );
        assert!(
            !vouched(
                operation,
                operation.path(),
                operation.doc_id(),
                variables,
                None
            ),
            "never vouched"
        );
    }
    let navigation = reels_navigation();
    assert_eq!(
        refused_from(Tab::Reels, &navigation, &Rediscovered::default()),
        None
    );
    for tab in [Tab::Account, Tab::Reels] {
        assert_eq!(
            refused_app_from(tab, &navigation, &Rediscovered::default()).as_deref(),
            Some("POST /ajax/navigation/")
        );
    }
}

/// The app's next page is held however it is dressed: named as one of
/// the app's own reads in its form, by its header alone, by its number
/// alone, or by the reels shown it carries.
#[test]
fn the_apps_clips_page_is_refused_under_any_name_it_goes_by() {
    let page = next_page(r#"[{"id":"3100000000000000011"}]"#);
    let as_posts = |header: &str, doc_id: &str, variables: &str| {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_api_req_friendly_name", "PolarisProfilePostsQuery"),
                ("variables", variables),
                ("doc_id", doc_id),
            ])
            .finish();
        request(
            Method::Post,
            "/api/graphql",
            &[("X-FB-Friendly-Name", header)],
            Some(&body),
        )
    };
    let posts = r#"{"username":"invented"}"#;
    let with_list = page.replace(r#""first":10,"#, r#""first":10,"username":"invented","#);
    for (dressed, sent) in [
        (
            "the header",
            as_posts(
                Operation::ClipsHomePage.friendly_name(),
                "1000000000000003",
                posts,
            ),
        ),
        (
            "the number",
            as_posts(
                "PolarisProfilePostsQuery",
                Operation::ClipsHomePage.doc_id(),
                posts,
            ),
        ),
        (
            "the list",
            as_posts("PolarisProfilePostsQuery", "1000000000000003", &with_list),
        ),
    ] {
        assert_eq!(
            refused_app(&sent, &Rediscovered::default()).as_deref(),
            Some("POST /api/graphql"),
            "{dressed}"
        );
    }
    // The app's own posts read, plainly, still goes out.
    let plain = as_posts("PolarisProfilePostsQuery", "1000000000000003", posts);
    assert_eq!(refused_app(&plain, &Rediscovered::default()), None);
}

/// The feed's calls and the navigation to `/reels/` are the reels tab's:
/// the account's tab refuses snob's own as it refuses the app's.
#[test]
fn the_reels_navigation_is_the_reels_tabs_alone() {
    assert_eq!(
        refused(&reels_navigation()).as_deref(),
        Some("POST /ajax/navigation/")
    );
    let home = crate::web::clips_home_variables();
    let home = clips(Operation::ClipsHome, Operation::ClipsHome.doc_id(), &home);
    assert_eq!(refused(&home).as_deref(), Some("POST /api/graphql"));
    assert_eq!(
        refused_from(Tab::Reels, &home, &Rediscovered::default()),
        None
    );
    // The reels tab navigates to nothing else of the app's screens.
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([("route_url", "/reels/DAbCdEfGhIj/")])
        .finish();
    let elsewhere = request(Method::Post, NAVIGATION, &[], Some(&body));
    assert!(refused_from(Tab::Reels, &elsewhere, &Rediscovered::default()).is_some());
    assert!(!list_route(REELS));
}

/// A feed's call that is not exactly what the app sends goes nowhere:
/// another surface, another count, a key more or less, a flag changed, a
/// list of reels shown that repeats one, names something else, is not
/// compact or names none.
#[test]
fn a_clips_call_shaped_otherwise_is_refused() {
    let home = crate::web::clips_home_variables();
    let held = |operation: Operation, variables: &str| {
        refused_from(
            Tab::Reels,
            &clips(operation, operation.doc_id(), variables),
            &Rediscovered::default(),
        )
        .is_none()
    };
    assert!(held(Operation::ClipsHome, &home));
    for changed in [
        home.replace("clips_tab_desktop_page", "clips_tab_following_page"),
        home.replace(r#""first":2"#, r#""first":50"#),
        home.replace(
            r#""useChannelsPagination":false"#,
            r#""useChannelsPagination":true"#,
        ),
        home.replace(r#""first":2,"#, ""),
        home.replace(r#""first":2,"#, r#""first":2,"chaining_media_id":"1","#),
        home.replace(
            "ShortDramaEnabledrelayprovider\":true",
            "ShortDramaEnabledrelayprovider\":false",
        ),
        home.replace(
            r#"{"container_module":"clips_tab_desktop_page"}"#,
            r#"{"container_module":"clips_tab_desktop_page","x":1}"#,
        ),
        "not json".into(),
    ] {
        assert!(!held(Operation::ClipsHome, &changed), "{changed}");
    }
    let one = r#"[{"id":"3100000000000000011"}]"#;
    let two = r#"[{"id":"3100000000000000011"},{"id":"3100000000000000012"}]"#;
    assert!(held(Operation::ClipsHomePage, &next_page(one)));
    assert!(held(Operation::ClipsHomePage, &next_page(two)));
    for list in [
        "[]",
        r#"[{"id":"3100000000000000011"},{"id":"3100000000000000011"}]"#,
        r#"[{"id":3100000000000000011}]"#,
        r#"[{"id":"31x"}]"#,
        r#"[{"id":"3100000000000000011","seen_at":1}]"#,
        r#"[ {"id":"3100000000000000011"} ]"#,
        r#"{"id":"3100000000000000011"}"#,
    ] {
        assert!(!held(Operation::ClipsHomePage, &next_page(list)), "{list}");
    }
    let many: Vec<String> = (0..=MOST_SHOWN)
        .map(|n| format!(r#"{{"id":"{}"}}"#, 1000 + n))
        .collect();
    assert!(!held(
        Operation::ClipsHomePage,
        &next_page(&format!("[{}]", many.join(",")))
    ));
    let page = next_page(one);
    for changed in [
        page.replace(r#""first":10"#, r#""first":12"#),
        page.replace(r#""before":null"#, r#""before":"x""#),
        page.replace(r#""after":"QVFIinvented""#, r#""after":"""#),
        page.replace(r#""after":"QVFIinvented""#, r#""after":null"#),
        page.replace(r#""last":null,"#, ""),
    ] {
        assert!(!held(Operation::ClipsHomePage, &changed), "{changed}");
    }
    // The list is the next page's alone.
    assert!(!held(Operation::ClipsHome, &page));
}

/// A reel's comment calls as the reels tab sends them: the popover, a
/// first page, a next page and a thread.
fn comment_calls() -> [(Operation, String); 4] {
    use crate::web::{CommentsRead, comments_variables};
    let reel = Some(MediaPk::new(3_100_000_000_000_000_011));
    let comment = CommentPk::parse("18000000000000001").expect("a comment's pk");
    let made = |read: CommentsRead| comments_variables(reel, &read).expect("a reel's");
    [
        (Operation::ReelCommentsHeader, made(CommentsRead::Header)),
        (Operation::ReelComments, made(CommentsRead::First)),
        (
            Operation::ReelCommentsPage,
            made(CommentsRead::After(
                r#"{"server_cursor":"QVFIinvented"}"#.into(),
            )),
        ),
        (Operation::ReelReplies, made(CommentsRead::Replies(comment))),
    ]
}

/// A reel's comment calls are the reels tab's, snob's own under their
/// pinned numbers alone; the app's own are held under any number, from
/// either tab, and none is ever vouched for. Without this the reels
/// document's app would read comments nobody opened.
#[test]
fn a_reels_comment_calls_go_out_as_snobs_own_from_the_reels_tab_alone() {
    for (operation, variables) in comment_calls() {
        let pinned = clips(operation, operation.doc_id(), &variables);
        assert_eq!(
            refused_from(Tab::Reels, &pinned, &Rediscovered::default()),
            None,
            "snob's own {operation:?}"
        );
        assert_eq!(
            refused(&pinned).as_deref(),
            Some("POST /api/graphql"),
            "{operation:?} from the account's tab"
        );
        for doc_id in [operation.doc_id(), "1000000000000003"] {
            let sent = clips(operation, doc_id, &variables);
            let found = Rediscovered::of(operation, doc_id);
            for tab in [Tab::Account, Tab::Reels] {
                for found in [&Rediscovered::default(), &found] {
                    assert_eq!(
                        refused_app_from(tab, &sent, found),
                        Some("POST /api/graphql".into()),
                        "the app's {operation:?} under {doc_id} on {tab:?}"
                    );
                }
            }
        }
        assert!(
            refused_from(
                Tab::Reels,
                &clips(operation, "1000000000000003", &variables),
                &Rediscovered::of(operation, "1000000000000003")
            )
            .is_some(),
            "never under another number, even snob's"
        );
        assert!(
            !vouched(
                operation,
                operation.path(),
                operation.doc_id(),
                &variables,
                None
            ),
            "never vouched"
        );
    }
}

/// A comment call that is not exactly what the reels surface sends goes
/// nowhere: a reel or a comment not named as digits, a key more or
/// less, a count, an order or a flag changed, an empty cursor, a next
/// page of a thread, or one call's variables under another's name.
#[test]
fn a_comment_call_shaped_otherwise_is_refused() {
    let held = |operation: Operation, variables: &str| {
        refused_from(
            Tab::Reels,
            &clips(operation, operation.doc_id(), variables),
            &Rediscovered::default(),
        )
        .is_none()
    };
    let calls = comment_calls();
    for (operation, variables) in &calls {
        assert!(held(*operation, variables), "{operation:?}");
        for (other, _) in &calls {
            if other != operation {
                assert!(!held(*other, variables), "{operation:?} as {other:?}");
            }
        }
        for changed in [
            variables.replace("3100000000000000011", "31x"),
            variables.replace(r#""3100000000000000011""#, "3100000000000000011"),
            variables.replace("3100000000000000011", ""),
            variables.replace("18000000000000001", "0"),
            variables.replace(r#""18000000000000001""#, "18000000000000001"),
            variables.replace(r#""first":10"#, r#""first":50"#),
            variables.replace(r#""sort_order":"popular""#, r#""sort_order":"recent""#),
            variables.replace(r#""after":null"#, r#""after":"QVFIinvented""#),
            variables.replace(
                r#""after":"{\"server_cursor\":\"QVFIinvented\"}""#,
                r#""after":"""#,
            ),
            variables.replace("relayprovider\":false", "relayprovider\":true"),
            variables.replace("{", r#"{"x":1,"#),
            variables.replace(",", ", "),
            format!("{variables} "),
            "not json".into(),
        ] {
            if &changed != variables {
                assert!(!held(*operation, &changed), "{changed}");
            }
        }
    }
}

mod clips_properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        /// Any variables, a next page's with any list of reels shown in
        /// it, are judged without a panic, and a list is let out only in
        /// the compact form, each id digits and none twice.
        #[test]
        fn a_clips_call_is_judged_without_a_panic_whatever_it_carries(
            text in ".{0,200}",
            ids in proptest::collection::vec("[0-9a-z]{0,21}", 0..6),
        ) {
            let _ = clips_variables_hold(Operation::ClipsHome, &text);
            let _ = clips_variables_hold(Operation::ClipsHomePage, &text);
            let list = format!(
                "[{}]",
                ids.iter().map(|id| format!(r#"{{"id":"{id}"}}"#)).collect::<Vec<_>>().join(",")
            );
            let held = clips_variables_hold(Operation::ClipsHomePage, &next_page(&list));
            let shaped = !ids.is_empty()
                && ids.iter().all(|id| (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
                && ids.iter().enumerate().all(|(at, id)| !ids[..at].contains(id));
            prop_assert_eq!(held, shaped, "{}", list);
            let _ = clips_variables_hold(Operation::ClipsHomePage, &next_page(&text));
        }

        /// Any variables are judged as a comment call without a panic,
        /// and a next page's cursor is let out whatever it holds, up to
        /// its bound, when the rest is exactly the surface's.
        #[test]
        fn a_comment_call_is_judged_without_a_panic_whatever_it_carries(
            text in ".{0,200}",
            after in ".{0,64}",
        ) {
            for operation in [
                Operation::ReelCommentsHeader,
                Operation::ReelComments,
                Operation::ReelCommentsPage,
                Operation::ReelReplies,
            ] {
                let _ = clips_variables_hold(operation, &text);
            }
            let reel = Some(MediaPk::new(3_100_000_000_000_000_011));
            let page = crate::web::comments_variables(
                reel,
                &crate::web::CommentsRead::After(after.clone()),
            ).expect("a reel's");
            prop_assert_eq!(
                clips_variables_hold(Operation::ReelCommentsPage, &page),
                !after.is_empty(),
                "{}", page
            );
        }
    }
}

/// A play report of one play start as the web writes it, every value
/// invented.
const PLAYED: &str = concat!(
    r#"{"pps":null,"ps":{"m":true,"pf":0,"s":"playing","sa":0},"#,
    r#""si":"f0123456789abcdef","so":"inline::inline","vi":"3100000000000000011"}"#
);

/// The headers every report recorded carried that the app's script sets.
const REPORTED_UNDER: [(&str, &str); 4] = [
    ("X-FB-LSD", "lsdTokenAAAAAAAAAAAAAA"),
    ("X-IG-D", "www"),
    ("X-ASBD-ID", "129477"),
    ("Content-Type", "application/x-www-form-urlencoded"),
];

/// The play report's form with `d` and `__crn` as given, its fields
/// changed by `change`.
fn report_form(d: &str, route: &str, change: impl FnOnce(&mut Vec<(String, String)>)) -> String {
    let mut form: Vec<(String, String)> = [
        ("d", d),
        ("__d", "www"),
        ("__user", "0"),
        ("__a", "1"),
        ("__req", "1a"),
        ("__hs", "20000.HYP:instagram_web_pkg.2.1...0"),
        ("dpr", "1"),
        ("__ccg", "EXCELLENT"),
        ("__rev", "1000000001"),
        ("__s", "abc123:def456:ghi789"),
        ("__hsi", "7000000000000000001"),
        ("__dyn", "7xeUmwlE"),
        ("__csr", "gP4ll"),
        ("__hsdp", ""),
        ("__hblp", ""),
        ("__sjsp", "g4o"),
        ("__comet_req", "7"),
        ("fb_dtsg", "relay:token"),
        ("jazoest", "21234"),
        ("lsd", "lsdTokenAAAAAAAAAAAAAA"),
        ("__spin_r", "1000000001"),
        ("__spin_b", "trunk"),
        ("__spin_t", "1790000001"),
        ("__crn", route),
    ]
    .iter()
    .map(|(n, v)| (n.to_string(), v.to_string()))
    .collect();
    change(&mut form);
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(form)
        .finish()
}

fn reported(d: &str) -> PageRequest {
    let body = report_form(d, crate::graphql::CLIPS_ROUTE, |_| {});
    request(Method::Post, UNIFIED_CVC, &REPORTED_UNDER, Some(&body))
}

fn lets_out(sent: &PageRequest) -> bool {
    refused_from(Tab::Reels, sent, &Rediscovered::default()).is_none()
}

/// The reels tab lets snob's report out; the account's tab never does,
/// and the app's own is refused from either tab, as a POST or as a GET
/// carrying the same report.
#[test]
fn the_apps_own_play_report_is_refused() {
    let report = reported(PLAYED);
    assert!(lets_out(&report), "snob's own, from the reels tab");
    let path = format!("POST {UNIFIED_CVC}");
    assert_eq!(refused(&report).as_deref(), Some(path.as_str()));
    for tab in [Tab::Account, Tab::Reels] {
        for found in [
            Rediscovered::default(),
            Rediscovered::of(Operation::ClipsHomePage, "1000000000000003"),
        ] {
            assert_eq!(
                refused_app_from(tab, &report, &found).as_deref(),
                Some(path.as_str()),
                "the app's, on {tab:?}"
            );
        }
    }
    let mut in_a_get = request(Method::Get, UNIFIED_CVC, &[], None);
    in_a_get.url = format!(
        "{BASE}{UNIFIED_CVC}?{}",
        report_form(PLAYED, crate::graphql::CLIPS_ROUTE, |_| {})
    );
    assert_eq!(held_in_a_get(&in_a_get), Some(format!("GET {UNIFIED_CVC}")));
    assert!(refused_from(Tab::Reels, &in_a_get, &Rediscovered::default()).is_some());
}

/// A report goes under the reels feed's route alone: never a story's, a
/// highlight's, the home feed's, a post's, explore's or a profile tab's,
/// nor the feed's other route, nor none.
#[test]
fn a_play_report_under_another_route_is_refused() {
    for route in [
        "comet.igweb.PolarisStoriesV3Route",
        "comet.igweb.PolarisStoriesV3HighlightsRoute",
        "comet.igweb.PolarisFeedRoute",
        "comet.igweb.PolarisProfilePostsTabRoute",
        "comet.igweb.PolarisProfileReelsTabRoute",
        "comet.igweb.PolarisProfileTaggedTabRoute",
        "comet.igweb.PolarisProfileRepostsTabRoute",
        "comet.igweb.PolarisDesktopPostRoute",
        "comet.igweb.PolarisExploreRoute",
        "comet.igweb.PolarisClipsTabDesktopNonProfiledContentRoute",
        "",
    ] {
        let body = report_form(PLAYED, route, |_| {});
        let sent = request(Method::Post, UNIFIED_CVC, &REPORTED_UNDER, Some(&body));
        assert!(!lets_out(&sent), "{route:?}");
    }
    let body = report_form(PLAYED, crate::graphql::CLIPS_ROUTE, |form| {
        form.retain(|(name, _)| name != "__crn")
    });
    let sent = request(Method::Post, UNIFIED_CVC, &REPORTED_UNDER, Some(&body));
    assert!(!lets_out(&sent), "no route at all");
}

/// Each way a report can differ from the web's is refused: in `d`, in the
/// form around it, or in a header no report carried.
#[test]
fn each_way_a_play_report_can_differ_is_refused() {
    for d in [
        PLAYED.replace(r#""pps":null,"#, ""),
        PLAYED.replace(r#""pps":null"#, r#""pps":{}"#),
        PLAYED.replace(r#""m":true"#, r#""m":"true""#),
        PLAYED.replace(r#""pf":0"#, r#""pf":-1"#),
        PLAYED.replace(r#""pf":0"#, r#""pf":0.5"#),
        PLAYED.replace(r#""sa":0"#, r#""sa":"0""#),
        PLAYED.replace(r#""s":"playing""#, r#""s":"paused""#),
        PLAYED.replace(r#","sa":0}"#, r#","sa":0,"t":1}"#),
        PLAYED.replace("f0123456789abcdef", "F0123456789ABCDEF"),
        PLAYED.replace("f0123456789abcdef", "f0123456789abcde"),
        PLAYED.replace("inline::inline", "feed::inline"),
        PLAYED.replace(
            r#""vi":"3100000000000000011""#,
            r#""vi":3100000000000000011"#,
        ),
        PLAYED.replace("3100000000000000011", "31x"),
        PLAYED.replace(r#""vi""#, r#""vi2""#),
        PLAYED.replace(r#"}"#, r#","extra":1}"#),
        PLAYED.replace(r#"{"pps":null,"#, r#"{ "pps":null,"#),
        // Another order of the same keys.
        concat!(
            r#"{"ps":{"m":true,"pf":0,"s":"playing","sa":0},"pps":null,"#,
            r#""si":"f0123456789abcdef","so":"inline::inline","vi":"3100000000000000011"}"#
        )
        .to_string(),
        "not json".to_string(),
    ] {
        assert!(!lets_out(&reported(&d)), "{d}");
    }
    type Change = fn(&mut Vec<(String, String)>);
    let changes: [(&str, Change); 6] = [
        ("a field less", |f| f.retain(|(n, _)| n != "__hsi")),
        ("the profile's av", |f| {
            f.insert(1, ("av".into(), "17841400000000001".into()));
        }),
        ("the flows", |f| {
            f.push(("qpl_active_flow_ids".into(), "1".into()));
        }),
        ("another order", |f| f.swap(1, 2)),
        ("signed out", |f| f[2].1 = "1".into()),
        ("an empty checksum", |f| f[18].1 = String::new()),
    ];
    for (what, change) in changes {
        let body = report_form(PLAYED, crate::graphql::CLIPS_ROUTE, change);
        let sent = request(Method::Post, UNIFIED_CVC, &REPORTED_UNDER, Some(&body));
        assert!(!lets_out(&sent), "{what}");
    }
    for (name, value) in [
        ("X-CSRFToken", "csrf"),
        ("X-IG-App-ID", "936619743392459"),
        ("X-FB-Friendly-Name", "SomeQuery"),
    ] {
        let mut headers = REPORTED_UNDER.to_vec();
        headers.push((name, value));
        let body = report_form(PLAYED, crate::graphql::CLIPS_ROUTE, |_| {});
        let sent = request(Method::Post, UNIFIED_CVC, &headers, Some(&body));
        assert!(!lets_out(&sent), "{name}");
    }
}

/// A report crosses to the tab as data: one whose play id or reel was
/// changed on the way is refused before anything is built.
#[test]
fn a_play_report_changed_on_its_way_to_the_tab_is_refused() {
    let start = r#"{"muted":true,"start_ms":0,"played_ms":0}"#;
    let crossed = |pk: &str, play: &str| -> Ask {
        serde_json::from_str(&format!(
            r#"{{"Played":{{"pk":{pk},"start":{start},"play":"{play}"}}}}"#
        ))
        .unwrap()
    };
    assert_eq!(
        refused_ask(&crossed("3100000000000000011", "f0123456789abcdef")),
        None
    );
    for (pk, play) in [
        ("3100000000000000011", "F0123456789abcdef"),
        ("3100000000000000011", "f01"),
        ("3100000000000000011", r#"f0123456789abcde\""#),
    ] {
        assert_eq!(
            refused_ask(&crossed(pk, play)),
            Some(format!("POST {UNIFIED_CVC}")),
            "{play}"
        );
    }
}

mod play_report_properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(512) })]

        /// Any `d`, and a report of any sound choice, counts, play id and
        /// reel, keys in any order or with one more, is judged without a
        /// panic, and let out only when it is the web's form exactly.
        #[test]
        fn a_play_report_shaped_otherwise_is_refused(
            text in ".{0,200}",
            muted in any::<bool>(),
            played in any::<u64>(),
            start in any::<u64>(),
            play in "[0-9a-gA-F]{0,18}",
            lead in "[fF]?",
            vi in "[0-9a-z]{0,22}",
            flipped in any::<bool>(),
            extra in any::<bool>(),
        ) {
            prop_assert!(!play_holds(&text) || lets_out(&reported(&text)));
            let si = format!("{lead}{play}");
            let ps = if flipped {
                format!(r#"{{"pf":{played},"m":{muted},"s":"playing","sa":{start}}}"#)
            } else {
                format!(r#"{{"m":{muted},"pf":{played},"s":"playing","sa":{start}}}"#)
            };
            let tail = if extra { r#","x":null"# } else { "" };
            let d = format!(
                r#"{{"pps":null,"ps":{ps},"si":"{si}","so":"inline::inline","vi":"{vi}"{tail}}}"#
            );
            let shaped = PlayId::holds(&si)
                && (1..=20).contains(&vi.len())
                && vi.bytes().all(|b| b.is_ascii_digit())
                && !flipped
                && !extra;
            prop_assert_eq!(play_holds(&d), shaped, "{}", d);
            prop_assert_eq!(lets_out(&reported(&d)), shaped, "{}", d);
        }
    }
}

/// The reel a cold reels document preloads is read from it and never
/// sent: not as a query snob asks, not as a call the app makes.
#[test]
fn the_seed_media_query_is_never_sent() {
    let seed = Operation::ClipsSeedMedia;
    let sent = relay(seed.path(), seed.friendly_name(), seed.doc_id());
    for tab in [Tab::Account, Tab::Reels] {
        assert!(refused_from(tab, &sent, &Rediscovered::default()).is_some());
        assert!(refused_app_from(tab, &sent, &Rediscovered::default()).is_some());
    }
    let ask = Ask::Query {
        operation: seed,
        variables: "{}".into(),
    };
    assert!(refused_ask(&ask).is_some());
}

/// The profile's posts go out under whatever number the app sends them,
/// the four captured among them included, when the call vouches for it:
/// on `/api/graphql`, where the app has sent them since 2026-11-13, with
/// no root-field header, asking by `username`. Not on `/graphql/query`,
/// where they were before, not naming a root field, not without the name
/// it asks by, and not under something that is not a number.
#[test]
fn the_profile_posts_go_out_under_any_number_the_call_vouches_for() {
    let nobody = Rediscovered::default();
    let posts = APP_READS
        .iter()
        .find(|read| read.name == "PolarisProfilePostsQuery")
        .unwrap();
    let asks = r#"{"data":{"count":12},"username":"someone"}"#;
    for doc_id in [
        "28570182382647478",
        "28991540097136703",
        "29114630661562380",
        "30543471925243353",
        "1000000000000777",
    ] {
        let sent = app_sent(posts, doc_id, asks, None);
        // Snob's own goes out under the registry's number alone, or one
        // the app was seen to send; the app's under any it vouches for.
        assert_eq!(
            refused(&sent).is_none(),
            doc_id == Operation::ProfilePosts.doc_id(),
            "{doc_id}"
        );
        assert_eq!(refused_app(&sent, &nobody), None, "{doc_id}");
    }
    // A number not the registry's: the app's call stands on its own.
    let doc_id = "28570182382647478";
    let root = "xdt_api__v1__feed__user_timeline_graphql_connection";
    let mut before = app_sent(posts, doc_id, asks, Some(root));
    before.url = format!("{BASE}/graphql/query");
    let refusals = [
        before,
        app_sent(posts, doc_id, asks, Some(root)),
        app_sent(posts, doc_id, r#"{"data":{"count":12}}"#, None),
        app_sent(posts, doc_id, "not json", None),
        app_sent(posts, "12ab", asks, None),
    ];
    for (i, sent) in refusals.iter().enumerate() {
        assert!(refused_app(sent, &nobody).is_some(), "case {i}");
    }
}

/// The promotions and the two message counts are held by their name and
/// the key they ask by, not by a number: all three moved between
/// 2026-10-01 and 2026-11-13, and a pinned number refused the app's own
/// call at the next move. Under any number, then, but not without the
/// key, not naming a root field `/api/graphql` never names, and not on
/// the other endpoint.
#[test]
fn an_app_read_is_held_by_its_name_and_key_not_a_pinned_number() {
    let nobody = Rediscovered::default();
    let held: Vec<_> = APP_READS
        .iter()
        .filter(|read| read.name != "PolarisProfilePostsQuery")
        .filter_map(|read| match read.number {
            Number::Vouched {
                root_field: None,
                asked_key,
            } => Some((read, asked_key)),
            _ => None,
        })
        .collect();
    let names: Vec<_> = held.iter().map(|(read, _)| read.name).collect();
    assert_eq!(
        names,
        [
            "QuickPromotionSupportIGSchemaBatchFetchQuery",
            "IGDBadgeCountOffMsysQuery",
            "IGDChatTabsJewelOffMsysQuery"
        ]
    );
    for (read, key) in held {
        let asks = format!(r#"{{"{key}":"1"}}"#);
        for doc_id in ["26673487622279953", "28774579702164828", "1000000000000999"] {
            let sent = app_sent(read, doc_id, &asks, None);
            assert!(refused(&sent).is_some(), "{} is not snob's", read.name);
            assert_eq!(refused_app(&sent, &nobody), None, "{} {doc_id}", read.name);
        }
        let doc_id = "1000000000000999";
        let mut elsewhere = app_sent(read, doc_id, &asks, None);
        elsewhere.url = format!("{BASE}/graphql/query");
        let refusals = [
            elsewhere,
            app_sent(read, doc_id, r#"{"other":"1"}"#, None),
            app_sent(read, doc_id, &asks, Some("data")),
            app_sent(read, "not-a-number", &asks, None),
        ];
        for (i, sent) in refusals.iter().enumerate() {
            assert!(
                refused_app(sent, &nobody).is_some(),
                "{} case {i}",
                read.name
            );
        }
    }
}

/// The reads a profile's own document sends that were refused until
/// 2026-10-01 go out now: its posts, and the accounts it suggests.
#[test]
fn a_profiles_posts_and_suggestions_are_the_apps_reads() {
    let names: Vec<&str> = APP_READS.iter().map(|read| read.name).collect();
    for name in [
        "PolarisProfilePostsQuery",
        "PolarisProfileSuggestedUsersWithPreloadableQuery",
        "PolarisProfileSuggestedUsersWithLazyQueryQuery",
    ] {
        assert!(names.contains(&name), "{name}");
    }
}

/// `show_many` goes out as the app sends it after a list page and in no
/// other shape: the pks, then `jazoest` and `fb_dtsg`, nothing more.
#[test]
fn show_many_goes_out_only_as_the_app_sends_it() {
    let posted = |body: &str| request(Method::Post, SHOW_MANY, &[], Some(body));
    for body in [
        "user_ids=1&jazoest=22858&fb_dtsg=t",
        "user_ids=2345678901%2C3456789012%2C7&jazoest=22858&fb_dtsg=t",
    ] {
        assert_eq!(refused(&posted(body)), None, "{body}");
    }
    let fifty_one = (0..=MOST_STATUSES)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("%2C");
    let too_many = format!("user_ids={fifty_one}&jazoest=22858&fb_dtsg=t");
    for body in [
        "",
        "user_ids=&jazoest=22858&fb_dtsg=t",
        "user_ids=1%2C&jazoest=22858&fb_dtsg=t",
        "user_ids=someone&jazoest=22858&fb_dtsg=t",
        "jazoest=22858&fb_dtsg=t&user_ids=1",
        "user_ids=1&jazoest=x&fb_dtsg=t",
        "user_ids=1&jazoest=22858&fb_dtsg=t&target_user_id=1",
        "user_ids=1&jazoest=22858",
        too_many.as_str(),
    ] {
        assert_eq!(
            refused(&posted(body)).as_deref(),
            Some("POST /api/v1/friendships/show_many/"),
            "{body}"
        );
    }
    // A GET of it is not one.
    let get = request(Method::Get, SHOW_MANY, &[], None);
    assert!(refused(&get).is_some());
}

/// The app's navigation goes out to the home page, a profile, and a
/// profile's mutual followers, and to none of the app's screens.
#[test]
fn a_navigation_goes_out_only_to_a_route_snob_reads_from() {
    let posted = |route: &str| {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("client_previous_actor_id", "17841400000000001"),
                ("route_url", route),
                ("routing_namespace", "igx_www"),
            ])
            .finish();
        request(Method::Post, NAVIGATION, &[], Some(&body))
    };
    for route in [
        "/",
        "/someone/",
        "/some.one_else/followers/mutualOnly",
        "/someone/reels/",
        "/someone/tagged/",
        "/someone/reposts/",
    ] {
        assert_eq!(refused(&posted(route)), None, "{route}");
        assert!(list_route(route), "{route}");
    }
    for route in [
        "/stories/someone/",
        "/stories/highlights/17938499744579885/?r=1",
        "/explore/",
        "/direct/inbox/",
        "/reels/",
        "/stories/reels/",
        "/someone/reels",
        "/someone/reels/x/",
        "/someone/saved/",
        "/someone/followers/",
        "/someone/followers/mutualFirst",
        "/followers/mutualOnly",
        "/stories/followers/mutualOnly",
        "/someone/?x=1",
    ] {
        assert_eq!(
            refused(&posted(route)).as_deref(),
            Some("POST /ajax/navigation/"),
            "{route}"
        );
        assert!(!list_route(route), "{route}");
    }
    // Two routes in one form, or none, are not one navigation.
    let twice = request(
        Method::Post,
        NAVIGATION,
        &[],
        Some("route_url=%2Fa%2F&route_url=%2Fstories%2F"),
    );
    assert!(refused(&twice).is_some());
    let none = request(Method::Post, NAVIGATION, &[], Some("routing_namespace=x"));
    assert!(refused(&none).is_some());
}

/// A tab's route is one the app's router is let move to, never a
/// document the tab loads: the tab stays on the profile, as with the
/// mutual followers, and `/reels/` alone is the app's reels screen.
#[test]
fn a_tab_route_is_navigated_to_only_by_the_router() {
    for tab in PROFILE_TABS {
        let route = format!("/someone/{tab}/");
        assert!(list_route(&route), "{route}");
        assert!(!document(&route), "{route}");
        let mut sent = request(Method::Get, &route, &[], None);
        sent.navigate = true;
        assert!(refused(&sent).is_some(), "{route}");
        assert_eq!(
            refused_ask(&Ask::Document {
                path: route.clone()
            })
            .as_deref(),
            Some(format!("a navigation to {route}").as_str())
        );
    }
}

/// The reels screen is no profile, and no tab of one.
#[test]
fn the_reels_screen_is_still_no_profile() {
    assert!(!document("/reels/"));
    assert!(!list_route("/reels/"));
    assert!(!list_route("/reels/reels/"));
}

/// Each tab's two queries go out on `/api/graphql` under their numbers,
/// and under no other number and on no other endpoint.
#[test]
fn a_tab_goes_out_under_its_number_on_api_graphql() {
    for operation in [
        Operation::ProfileReels,
        Operation::ProfileReelsPage,
        Operation::ProfileTagged,
        Operation::ProfileTaggedPage,
        Operation::ProfileReposts,
        Operation::ProfileRepostsPage,
    ] {
        assert_eq!(operation.family(), Family::Relay, "{operation:?}");
        let sent = relay(
            "/api/graphql",
            operation.friendly_name(),
            operation.doc_id(),
        );
        assert_eq!(refused(&sent), None, "{operation:?}");
        let moved = relay(
            "/api/graphql",
            operation.friendly_name(),
            "1000000000000777",
        );
        assert!(refused(&moved).is_some(), "{operation:?}");
        let elsewhere = relay(
            "/graphql/query",
            operation.friendly_name(),
            operation.doc_id(),
        );
        assert!(refused(&elsewhere).is_some(), "{operation:?}");
    }
}

/// Only the method and the path: the form carries tokens.
#[test]
fn a_refusal_names_no_token() {
    let sent = relay("/api/graphql", "PolarisSomethingElseQuery", "1");
    let said = refused(&sent).unwrap();
    assert!(!said.contains("relay:token"), "{said}");
}

#[test]
fn the_client_without_a_browser_reads_only_what_the_allowlist_holds() {
    for path in [
        "/api/v1/friendships/42/followers/",
        "/api/v1/friendships/42/following/",
        "/api/v1/friendships/42/mutual_followers/",
        "/api/v1/media/42/info/",
        "/api/v1/users/web_profile_info/",
        "/api/v1/users/42/info/",
        "/web/search/topsearch/",
        "/api/v1/highlights/42/highlights_tray/",
        "/api/v1/feed/reels_media/",
    ] {
        assert_eq!(refused_direct(path, false), None, "{path}");
    }
    for path in ["/", "/someone/"] {
        assert_eq!(refused_direct(path, true), None, "{path}");
    }

    for path in [
        "/api/v1/direct_v2/inbox/",
        "/api/v1/friendships/someone/followers/",
        "/api/v1/friendships/42/followers",
        "/api/v1/users/someone/info/",
        "/api/v1/users/42/info/extra/",
        "/api/v1/highlights/tray/highlights_tray/",
        "/api/v1/feed/reels_media",
        "/api/graphql",
        "/graphql/query",
        "/seen/",
        "/direct/inbox/",
    ] {
        assert!(refused_direct(path, false).is_some(), "{path}");
    }
    for path in [
        "/direct/inbox/",
        "/explore/",
        "/api/v1/users/web_profile_info/",
    ] {
        assert!(refused_direct(path, true).is_some(), "{path}");
    }
}
