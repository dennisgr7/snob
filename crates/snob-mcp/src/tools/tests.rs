use super::*;

mod autojobs;
mod case;
mod likers;
mod lists;
mod media;
mod posts;
mod profile;
mod scan;
mod sign_out;
mod status;
mod whoami;
mod writes;

fn plan(name: &str, args: &Map<String, Value>, offer: Offer<'_>) -> Result<Plan, Unplannable> {
    prepare(name, args, offer).map(|prepared| prepared.plan)
}

/// A server that offers everything: the writes, and downloads into
/// [`DOWNLOADS`].
const EVERYTHING: Offer<'static> = Offer {
    writes: true,
    downloads: Some(DOWNLOADS),
    accounts: true,
    pinned: None,
};
const DOWNLOADS: &str = "/srv/snob downloads";
/// One that offers the reads alone.
const READS: Offer<'static> = Offer {
    writes: false,
    downloads: None,
    accounts: false,
    pinned: None,
};

/// A call says which account it acts as only where the server lets it,
/// and then the account is the child's own flag, part of what a yes is
/// bound to and of what a page is held under, and named in the question.
#[test]
fn a_call_acts_as_the_account_it_names_where_the_server_lets_it() {
    let follow = |args: Value| call("snob_follow", args).unwrap();
    let plain = follow(json!({"account": "someone"}));
    let as_me = follow(json!({"account": "someone", "as_account": "@me"}));
    let as_other = follow(json!({"account": "someone", "as_account": "43"}));
    assert_eq!(as_me.args, plain.args, "no part of the command");
    assert_eq!(plain.globals(), Vec::<String>::new());
    assert_eq!(as_me.globals(), ["--account=me"]);
    assert_eq!(as_other.globals(), ["--account=43"]);
    let bound = |plan: &Plan| plan.binding("snob_follow");
    assert_ne!(bound(&as_me), bound(&plain));
    assert_ne!(bound(&as_me), bound(&as_other));
    assert_eq!(
        bound(&plain),
        r#"["snob_follow",["follow","someone","-y","--json"]]"#,
        "a call that names none is bound as before"
    );
    assert!(as_me.ask.unwrap().text.ends_with("as the account me."));

    // A page of one account's list is not another's.
    let list = |args: Value| call("snob_list", args).unwrap().page.unwrap().of;
    assert_ne!(
        list(json!({"list": "followers", "as_account": "me"})),
        list(json!({"list": "followers", "as_account": "other"}))
    );
    assert_ne!(
        list(json!({"list": "followers", "as_account": "me"})),
        list(json!({"list": "followers"}))
    );

    // Not a name, or a flag: refused.
    for wrong in ["--no-keyring", "a b", "", "x".repeat(40).as_str()] {
        assert!(
            call("snob_status", json!({"as_account": wrong})).is_err(),
            "{wrong}"
        );
    }
    assert!(call("snob_accounts", json!({"as_account": "me"})).is_err());

    // A server that does not let a call choose refuses the argument,
    // lists no accounts, and says why.
    let refused = plan(
        "snob_status",
        json!({"as_account": "me"}).as_object().unwrap(),
        READS,
    );
    assert!(
        matches!(refused, Err(Unplannable::Invalid(_))),
        "{refused:?}"
    );
    assert_eq!(
        plan("snob_accounts", &Map::new(), READS),
        Err(Unplannable::NoSuchTool("snob_accounts".into()))
    );
    let names = |offer| specs(offer).iter().map(|s| s.name).collect::<Vec<_>>();
    assert!(!names(READS).contains(&"snob_accounts"));
    let takes = |offer: Offer<'_>, tool: &str| {
        specs(offer)
            .into_iter()
            .find(|spec| spec.name == tool)
            .is_some_and(|spec| spec.input["properties"].get(AS_ACCOUNT).is_some())
    };
    assert!(takes(EVERYTHING, "snob_list"));
    assert!(takes(EVERYTHING, "snob_job"));
    assert!(!takes(EVERYTHING, "snob_accounts"));
    assert!(!takes(EVERYTHING, "snob_logout"));
    assert!(!takes(READS, "snob_list"));
}

/// Signing out names its account, asks first, and is the plain command
/// as that account: never one that signs every account out, and on a
/// server started for one account, never another's.
#[test]
fn signing_out_names_one_account_and_asks() {
    let plan_of = |offer| {
        plan(
            "snob_logout",
            json!({"account": "@other"}).as_object().unwrap(),
            offer,
        )
    };
    // Any account only where the person said any; on a server told
    // nothing the child acts as its own account and refuses another.
    let any = Offer {
        accounts: true,
        ..READS
    };
    let unsaid = plan_of(READS).unwrap();
    assert_eq!(unsaid.args, ["logout", "other"]);
    assert_eq!(unsaid.globals(), Vec::<String>::new());
    let signed_out = plan_of(any).unwrap();
    assert_eq!(signed_out.args, ["logout", "other"]);
    assert_eq!(signed_out.globals(), ["--account=other"]);
    assert_eq!(signed_out.spends, Spends::Nothing);
    let asked = signed_out.ask.clone().unwrap();
    assert_eq!(asked.about, About::SignOut);
    assert!(
        asked.text.contains("account other out of snob"),
        "{}",
        asked.text
    );
    // A yes for one account's sign-out is none for another's.
    let another = plan(
        "snob_logout",
        json!({"account": "me"}).as_object().unwrap(),
        READS,
    )
    .unwrap();
    assert_ne!(
        signed_out.binding("snob_logout"),
        another.binding("snob_logout")
    );
    assert!(
        signed_out
            .start_line("snob_logout", &Map::new(), None, None)
            .is_none()
    );

    // Started for one account: that one, with no flag of the call's.
    let pinned = Offer {
        pinned: Some("other"),
        ..READS
    };
    let own = plan_of(pinned).unwrap();
    assert_eq!(own.args, ["logout", "other"]);
    assert_eq!(own.globals(), Vec::<String>::new());
    assert!(
        plan(
            "snob_logout",
            json!({"account": "me"}).as_object().unwrap(),
            pinned
        )
        .is_err()
    );
    // Never without a name, and never every account.
    for wrong in [
        json!({}),
        json!({"account": "--all"}),
        json!({"account": "me", "all": true}),
    ] {
        assert!(
            plan("snob_logout", wrong.as_object().unwrap(), READS).is_err(),
            "{wrong}"
        );
    }
}

fn call(name: &str, args: Value) -> Result<Plan, Unplannable> {
    plan(name, args.as_object().unwrap(), EVERYTHING)
}

/// A refusal says back the start of what the client sent, filtered, and
/// never the whole of it: a name, a value of any JSON type, a key.
#[test]
fn a_refusal_says_back_only_the_start_of_what_it_was_sent() {
    assert_eq!(echoed("friends"), "friends");
    assert_eq!(echoed(json!("x")), "\"x\"");
    assert_eq!(echoed("a\u{202e}b\u{1b}c"), "abc");
    let long = "x".repeat(100_000);
    let said = echoed(&long);
    assert_eq!(said, format!("{}...", "x".repeat(MOST_ECHOED)));
    let refused = |tool: &str, args: Value| match call(tool, args) {
        Err(Unplannable::Invalid(why)) => why,
        other => panic!("{other:?}"),
    };
    for why in [
        refused("snob_list", json!({ "list": long })),
        refused("snob_list", json!({ "list": "followers", "mode": [long] })),
        refused("snob_list", json!({ "list": "followers", "account": long })),
        refused(
            "snob_list",
            json!({ "list": "followers", long.as_str(): 1 }),
        ),
        refused("snob_list", json!({ "list": "followers", "limit": long })),
        refused("snob_job", json!({ "job_id": long })),
        refused(
            "snob_post",
            json!({ "link": "DAbCdEfGhIj", "replies_of": [long] }),
        ),
    ] {
        assert!(why.len() < 200, "{} bytes said back", why.len());
    }
}

/// What was stored is read as the commands read it: nothing is sent,
/// nothing is asked, another account's included, and no value can be
/// read as a flag.
#[test]
fn the_stored_captures_and_their_changes_spend_and_ask_nothing() {
    let captures = call(
        "snob_snapshots",
        json!({"account": "@someone", "list": "followers"}),
    )
    .unwrap();
    assert_eq!(
        captures.args,
        [
            "snapshots",
            "someone",
            "--list=followers",
            "--format",
            "json"
        ]
    );
    let changes = call(
        "snob_changes",
        json!({"account": "someone", "list": "following", "from": 12, "to": 31}),
    )
    .unwrap();
    assert_eq!(
        changes.args,
        [
            "changes",
            "someone",
            "--list=following",
            "--from=12",
            "--to=31",
            "--format",
            "json"
        ]
    );
    let since = call("snob_changes", json!({"since": "7d"})).unwrap();
    assert_eq!(since.args, ["changes", "--since=7d", "--format", "json"]);
    let dated = call("snob_changes", json!({"since": "2026-11-01"})).unwrap();
    let up_to = call("snob_changes", json!({"to": 3})).unwrap();
    assert_eq!(up_to.args, ["changes", "--to=3", "--format", "json"]);
    for plan in [&captures, &changes, &since, &dated, &up_to] {
        assert!(plan.ask.is_none());
        assert_eq!(plan.spends, Spends::Nothing);
        assert_eq!(plan.run, Run::Inline);
    }
    for wrong in [
        json!({"since": "--offline"}),
        json!({"since": "7d", "from": 3}),
        json!({"from": 0}),
        json!({"list": "fans"}),
        json!({"since": 7}),
    ] {
        assert!(call("snob_changes", wrong.clone()).is_err(), "{wrong}");
    }
    assert!(call("snob_snapshots", json!({"list": "unfollowers"})).is_err());
}

/// The scans stored are `scans` as a person types it, paged from one
/// read: nothing sent, nothing asked, and no argument but where a page
/// starts.
#[test]
fn snob_scans_runs_scans_json_and_asks_no_yes() {
    let first = call("snob_scans", json!({})).unwrap();
    assert_eq!(first.args, ["scans", "--format", "json"]);
    assert!(first.ask.is_none());
    assert_eq!(first.spends, Spends::Nothing);
    assert_eq!(first.run, Run::Inline);
    let later = call("snob_scans", json!({"offset": 200})).unwrap();
    assert_eq!(later.args, first.args);
    let page = later.page.unwrap();
    assert_eq!(page.offset, 200);
    assert_eq!(page.of, first.page.unwrap().of, "held under the first read");
    for wrong in [
        json!({"account": "someone"}),
        json!({"offset": -1}),
        json!({"offset": "--offline"}),
    ] {
        assert!(call("snob_scans", wrong.clone()).is_err(), "{wrong}");
    }
}

/// Stories and highlights are read as the commands read them, which
/// ask nothing and mark nothing; the pictures are asked of the command,
/// and a highlight's number never stands where an account's name would.
#[test]
fn stories_and_highlights_are_the_commands_and_take_their_pictures() {
    let stories = call(
        "snob_stories",
        json!({"account": "@someone", "pictures": true}),
    )
    .unwrap();
    assert_eq!(
        stories.args,
        [
            "stories",
            "someone",
            "--format",
            "json",
            "--no-interactive",
            "pictures"
        ]
    );
    assert!(stories.ask.is_none());
    assert_eq!(stories.spends, Spends::Reads);
    let own = call("snob_stories", json!({})).unwrap();
    assert_eq!(
        own.args,
        ["stories", "--format", "json", "--no-interactive"]
    );

    let tray = call("snob_highlights", json!({"account": "someone"})).unwrap();
    assert_eq!(
        tray.args,
        [
            "highlights",
            "someone",
            "--format",
            "json",
            "--no-interactive"
        ]
    );
    let one = call(
        "snob_highlights",
        json!({"account": "someone", "highlight": 2, "pictures": true}),
    )
    .unwrap();
    assert_eq!(
        one.args,
        [
            "highlights",
            "someone",
            "2",
            "--format",
            "json",
            "--no-interactive",
            "pictures"
        ]
    );
    assert!(matches!(
        call("snob_highlights", json!({"highlight": 2})),
        Err(Unplannable::Invalid(_))
    ));
    assert!(call("snob_highlights", json!({"account": "x", "highlight": 0})).is_err());
    assert!(call("snob_stories", json!({"pictures": "yes"})).is_err());
    assert!(call("snob_stories", json!({"download": "all"})).is_err());

    // A post and a grid take their pictures the same way.
    let post = call(
        "snob_post",
        json!({"link": "DTYHCKvDNxy", "pictures": true}),
    )
    .unwrap();
    assert_eq!(post.args.last().map(String::as_str), Some("pictures"));
    let grid = call("snob_posts", json!({"pictures": true})).unwrap();
    assert!(grid.args.contains(&"pictures".to_string()));
    let plain = call("snob_posts", json!({})).unwrap();
    assert_ne!(
        grid.page.unwrap().of,
        plain.page.unwrap().of,
        "a read with its pictures is held apart from one without"
    );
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
    let fetched = call("snob_fetch", good).unwrap();
    assert_eq!(fetched.args[0], "fetch");
    assert_eq!(
        fetched.args[1],
        "https://scontent.cdninstagram.com/v/t51/1_n.jpg?oe=2"
    );
    assert!(fetched.args[2].starts_with("--into="), "{:?}", fetched.args);
    assert_eq!(fetched.args[3], "--json");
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

/// A download is offered only by a server given a directory, goes into
/// that directory and no other, and takes nothing that could name one.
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

    let all = call("snob_post_download", args).unwrap();
    assert_eq!(
        all.args,
        [
            "post",
            "https://www.instagram.com/p/DTYHCKvDNxy/",
            "--download=all",
            "--output=/srv/snob downloads",
            "--quality=compat",
            "--json",
            "--save-at-most=1073741824",
            "--save-within=120s",
        ]
    );
    assert!(all.ask.is_none());
    assert_eq!(all.spends, Spends::Reads);
    assert_eq!(all.run, Run::Inline);

    let some = call(
        "snob_post_download",
        json!({"link": "DTYHCKvDNxy", "items": [3, 1, 3], "quality": "best"}),
    )
    .unwrap();
    assert!(some.args.contains(&"--download=3,1".to_string()));
    assert!(some.args.contains(&"--quality=best".to_string()));

    // Nothing a call says is a path, a file name or a flag.
    for wrong in [
        json!({"link": "DTYHCKvDNxy", "output": "/etc"}),
        json!({"link": "DTYHCKvDNxy", "directory": "/etc"}),
        json!({"link": "DTYHCKvDNxy", "items": ["all"]}),
        json!({"link": "DTYHCKvDNxy", "items": [0]}),
        json!({"link": "DTYHCKvDNxy", "items": []}),
        json!({"link": "DTYHCKvDNxy", "items": [21]}),
        json!({"link": "DTYHCKvDNxy", "items": "1-3"}),
        json!({"link": "DTYHCKvDNxy", "quality": "--ffmpeg=/tmp/x"}),
        json!({"link": "../../etc/passwd"}),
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

/// A tray's items are saved only by a server given a directory, into that
/// directory and no other, by the numbers a listing gave, and the child is
/// told to name them after their ids and to bound the call; a story's
/// video is the app's file unless best is asked, and a highlight takes no
/// quality.
#[test]
fn a_trays_items_are_saved_where_the_server_was_told_and_nowhere_else() {
    let names = |offer| specs(offer).iter().map(|s| s.name).collect::<Vec<_>>();
    for tool in ["snob_stories_download", "snob_highlights_download"] {
        assert!(!names(READS).contains(&tool), "{tool}");
        assert!(names(EVERYTHING).contains(&tool), "{tool}");
    }
    assert_eq!(
        plan("snob_stories_download", &Map::new(), READS),
        Err(Unplannable::NoSuchTool("snob_stories_download".into()))
    );

    let bounds = ["--json", "--save-at-most=1073741824", "--save-within=120s"];
    let stories = call("snob_stories_download", json!({"account": "@someone"})).unwrap();
    assert_eq!(
        stories.args,
        [
            "stories",
            "someone",
            "--download=all",
            "--output=/srv/snob downloads",
            bounds[0],
            bounds[1],
            bounds[2],
            "--quality=compat",
        ]
    );
    let own = call(
        "snob_stories_download",
        json!({"items": [2, 1, 2], "quality": "best"}),
    )
    .unwrap();
    assert_eq!(own.args[..2], ["stories", "--download=2,1"]);
    assert_eq!(own.args.last().map(String::as_str), Some("--quality=best"));
    let highlight = call(
        "snob_highlights_download",
        json!({"account": "me", "highlight": 3, "items": [1]}),
    )
    .unwrap();
    assert_eq!(
        highlight.args,
        [
            "highlights",
            "me",
            "3",
            "--download=1",
            "--output=/srv/snob downloads",
            bounds[0],
            bounds[1],
            bounds[2],
        ]
    );
    for plan in [&stories, &own, &highlight] {
        assert!(plan.ask.is_none());
        assert_eq!(plan.spends, Spends::Reads);
        assert_eq!(plan.run, Run::Inline);
        assert!(plan.records);
    }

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

/// The profile picture is handed back as an image by every server, and
/// saved only by one given a directory, into it and no other.
#[test]
fn a_profile_picture_is_embedded_and_saved_only_where_the_server_was_told() {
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
    let viewed = reads(json!({"account": "@someone"})).unwrap();
    assert_eq!(viewed.args, ["pfp", "someone", "--json"]);
    assert!(viewed.ask.is_none());
    assert_eq!(viewed.spends, Spends::Reads);
    assert_eq!(viewed.run, Run::Inline);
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

    let saved = call("snob_pfp", json!({"account": "someone", "save": true})).unwrap();
    assert_eq!(
        saved.args,
        ["pfp", "someone", "--json", "--output=/srv/snob downloads"]
    );
    let not = call("snob_pfp", json!({"account": "someone", "save": false})).unwrap();
    assert_eq!(not.args, viewed.args);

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

/// The session check is an answer whatever the session is, spends a
/// request only when it asks Instagram, and asks nothing.
#[test]
fn the_session_check_is_an_answer_and_spends_only_when_it_asks() {
    let live = call("snob_whoami", json!({})).unwrap();
    assert_eq!(live.args, ["whoami", "--json"]);
    assert_eq!(live.spends, Spends::Reads);
    assert!(live.ask.is_none());
    assert_eq!(live.run, Run::Inline);
    for code in [
        ExitCode::Ok,
        ExitCode::NoSession,
        ExitCode::Challenge,
        ExitCode::RateLimited,
    ] {
        assert!(live.answers.contains(&code), "{code:?}");
    }
    assert!(!live.answers.contains(&ExitCode::Error));

    let stored = call("snob_whoami", json!({"offline": true})).unwrap();
    assert_eq!(stored.args, ["whoami", "--json", "--offline"]);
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

/// How old a stored list may be is the call's to say, in plain units
/// within bounds, and only where age decides.
#[test]
fn a_stored_list_may_be_given_an_age_only_where_age_decides() {
    let list = |args: Value| call("snob_list", args);
    let aged = list(json!({"list": "fans", "max_age": "6h"})).unwrap();
    assert!(aged.args.contains(&"--max-age=6h".to_string()));
    let at = |flag: &str| aged.args.iter().position(|arg| arg == flag).unwrap();
    assert!(
        at("--max-age=6h") > at("--format"),
        "after the delivery flags"
    );
    // Held under it: another age is another read.
    assert_ne!(
        aged.page.as_ref().unwrap().of,
        list(json!({"list": "fans"})).unwrap().page.unwrap().of
    );
    // An estimate honors it too.
    let estimate = list(json!({"list": "fans", "dry_run": true, "max_age": "2d"})).unwrap();
    assert!(estimate.args.contains(&"--max-age=2d".to_string()));
    assert_eq!(estimate.spends, Spends::Nothing);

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
    ] {
        assert!(
            matches!(list(wrong.clone()), Err(Unplannable::Invalid(_))),
            "{wrong}"
        );
    }
}

/// The scan is a walk of two lists, so it runs as a job and asks for
/// another account's as a list does; stored or estimated, it sends
/// nothing, inline.
#[test]
fn reading_past_the_day_is_always_asked_and_never_from_storage() {
    let own = call("snob_list", json!({"list": "followers", "same_day": true})).unwrap();
    assert!(own.args.contains(&"--same-day".to_string()));
    assert!(!own.args.contains(&"-y".to_string()));
    let ask = own.ask.expect("asked, even for the account's own list");
    assert_eq!(ask.about, About::Walk);
    assert!(
        ask.text.starts_with("Read your followers list"),
        "{}",
        ask.text
    );
    assert!(ask.text.contains("past today's budget"), "{}", ask.text);
    assert_eq!(own.run, Run::Job { wait: WAIT_SECONDS });

    let theirs = call(
        "snob_list",
        json!({"list": "fans", "account": "someone", "same_day": true}),
    )
    .unwrap();
    let text = theirs.ask.expect("asked").text;
    assert!(text.starts_with("Read @someone's fans list"), "{text}");
    assert!(text.contains("past today's budget"), "{text}");

    // Without it, nothing changes.
    let plain = call("snob_list", json!({"list": "followers"})).unwrap();
    assert!(plain.ask.is_none());
    assert!(!plain.args.contains(&"--same-day".to_string()));

    // An estimate says what it would cost, and asks nothing.
    let estimate = call(
        "snob_list",
        json!({"list": "followers", "same_day": true, "dry_run": true}),
    )
    .unwrap();
    assert!(estimate.args.contains(&"--same-day".to_string()));
    assert!(estimate.ask.is_none());

    assert!(
        call(
            "snob_list",
            json!({"list": "followers", "same_day": true, "mode": "stored"})
        )
        .is_err()
    );
    assert!(call("snob_list", json!({"list": "followers", "same_day": "yes"})).is_err());

    let scan = call("snob_scan", json!({"same_day": true})).unwrap();
    assert!(scan.args.contains(&"--same-day".to_string()));
    assert!(
        scan.ask
            .expect("asked")
            .text
            .starts_with("Read your followers and following lists")
    );
    assert!(call("snob_scan", json!({"same_day": true, "mode": "stored"})).is_err());
}

#[test]
fn an_automation_is_listed_for_nothing_and_run_only_on_a_yes() {
    let listed = call("snob_automations", json!({})).unwrap();
    assert_eq!(listed.args, ["watch", "automations", "--json"]);
    assert!(listed.ask.is_none());
    assert_eq!(listed.spends, Spends::Nothing);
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
        assert_eq!(run.args, ["watch", "start", id, "--json"]);
        let asked = run.ask.expect("asked");
        assert_eq!(asked.about, About::Automation);
        assert!(
            asked
                .text
                .starts_with(&format!("Run the automation \"{id}\" now?"))
        );
        assert_eq!(run.spends, Spends::Nothing);
        assert_eq!(run.run, Run::Inline);
        assert!(!run.records);
    }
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
    // It may act as another account, which its run reads as.
    let as_other = plan(
        "snob_automation_run",
        json!({"id": "watch", AS_ACCOUNT: "other"})
            .as_object()
            .unwrap(),
        anyone,
    )
    .unwrap();
    assert_eq!(as_other.globals(), ["--account=other"]);
}

#[test]
fn the_accounts_here_change_only_with_any_account_and_a_yes() {
    let accounts = Offer {
        accounts: true,
        ..READS
    };
    let in_offer = |offer: Offer<'_>| {
        specs(offer)
            .into_iter()
            .filter(|spec| ACCOUNT_TOOLS.contains(&spec.name))
            .count()
    };
    assert_eq!(in_offer(READS), 0);
    assert_eq!(in_offer(accounts), 3);
    for name in ACCOUNT_TOOLS {
        assert!(matches!(
            plan(name, json!({"account": "me"}).as_object().unwrap(), READS),
            Err(Unplannable::NoSuchTool(_))
        ));
        // None of them acts as an account.
        assert!(
            !specs(accounts)
                .iter()
                .find(|spec| spec.name == name)
                .unwrap()
                .input["properties"]
                .as_object()
                .unwrap()
                .contains_key(AS_ACCOUNT)
        );
    }
    let planned = |name: &str, args: Value| plan(name, args.as_object().unwrap(), accounts);

    let using = planned("snob_account_use", json!({"account": "@other"})).unwrap();
    assert_eq!(using.args, ["account", "use", "other"]);
    let asked = using.ask.expect("asked");
    assert_eq!(asked.about, About::Accounts);
    assert!(asked.text.starts_with("Make other the active account"));
    assert_eq!(using.spends, Spends::Nothing);
    assert!(planned("snob_account_use", json!({})).is_err());
    assert!(planned("snob_account_use", json!({"account": "--all"})).is_err());

    let all = planned("snob_logout_all", json!({})).unwrap();
    assert_eq!(all.args, ["logout", "--all"]);
    assert_eq!(all.ask.map(|ask| ask.about), Some(About::Accounts));
    assert!(planned("snob_logout_all", json!({"account": "me"})).is_err());

    let everything = planned("snob_purge", json!({})).unwrap();
    assert_eq!(everything.args, ["purge", "--yes"]);
    assert!(everything.acting_as.is_none());
    assert!(
        everything
            .ask
            .as_ref()
            .unwrap()
            .text
            .contains("every account's")
    );
    let one = planned("snob_purge", json!({"account": "other"})).unwrap();
    assert_eq!(one.args, ["purge", "--yes"]);
    assert_eq!(one.globals(), ["--account=other"]);
    assert!(
        one.ask
            .as_ref()
            .unwrap()
            .text
            .contains("of the account other")
    );
    // A yes to purging one account is no yes to purging everything.
    assert_ne!(one.binding("snob_purge"), everything.binding("snob_purge"));
    assert!(planned("snob_purge", json!({"account": "other", AS_ACCOUNT: "me"})).is_err());
}

#[test]
fn a_scan_is_a_job_that_asks_for_another_accounts_lists() {
    let scan = |args: Value| call("snob_scan", args).unwrap();

    let own = scan(json!({}));
    assert_eq!(
        own.args,
        [
            "scan",
            "--format",
            "json",
            "--no-interactive",
            "--no-progress"
        ]
    );
    assert!(own.ask.is_none());
    assert_eq!(own.spends, Spends::Reads);
    assert_eq!(own.run, Run::Job { wait: WAIT_SECONDS });
    assert!(own.page.is_none());

    let other = scan(json!({
        "account": "@someone", "max_pages": 3, "max_age": "12h", "wait_seconds": 5,
    }));
    assert_eq!(
        other.args,
        [
            "scan",
            "someone",
            "--format",
            "json",
            "--no-interactive",
            "--no-progress",
            "--max-pages",
            "3",
            "--max-age=12h",
            "-y",
        ]
    );
    assert_eq!(other.run, Run::Job { wait: 5 });
    let ask = other.ask.as_ref().expect("another account's lists ask");
    assert_eq!(ask.about, About::Walk);
    assert!(ask.text.contains("@someone"));
    assert!(
        ask.text
            .chars()
            .all(|c| c == ' ' || c.is_ascii_graphic() || c == '\''),
        "{}",
        ask.text
    );

    // Refreshing asks too; stored does not, and sends nothing.
    assert!(
        scan(json!({"account": "x", "mode": "refresh"}))
            .ask
            .is_some()
    );
    let stored = scan(json!({"account": "x", "mode": "stored"}));
    assert!(stored.ask.is_none());
    assert_eq!(stored.spends, Spends::Nothing);
    assert_eq!(stored.run, Run::Inline);
    assert!(stored.args.contains(&"--offline".to_string()));
    assert!(stored.args.contains(&"--progress-json".to_string()));

    let estimate = scan(json!({"account": "x", "dry_run": true, "mode": "refresh"}));
    assert_eq!(
        estimate.args,
        ["scan", "x", "--dry-run", "--format", "json", "--refresh"]
    );
    assert!(estimate.ask.is_none());
    assert_eq!(estimate.spends, Spends::Nothing);
    assert!(estimate.answers.contains(&ExitCode::RateLimited));

    // What a job is started from keeps its arguments, but for how the
    // call is answered.
    let given = json!({"account": "x", "wait_seconds": 9, "confirmation": "t"});
    let recorded = recorded(given.as_object().unwrap());
    assert_eq!(Value::Object(recorded), json!({"account": "x"}));

    for wrong in [
        json!({"list": "fans"}),
        json!({"limit": 5}),
        json!({"offset": 1}),
        json!({"hide": ["bot"]}),
        json!({"mode": "stored", "max_pages": 2}),
        json!({"mode": "stored", "dry_run": true}),
        json!({"account": "--refresh"}),
        json!({"wait_seconds": 51}),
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

#[test]
fn the_writes_are_offered_only_when_allowed() {
    let names = |offer| specs(offer).iter().map(|s| s.name).collect::<Vec<_>>();
    assert!(!names(READS).contains(&"snob_follow"));
    assert!(names(EVERYTHING).contains(&"snob_follow"));
    // Not listed is not there: the same answer as for a name made up.
    let refused = plan(
        "snob_follow",
        json!({"account": "x"}).as_object().unwrap(),
        READS,
    );
    assert_eq!(refused, Err(Unplannable::NoSuchTool("snob_follow".into())));
    assert_eq!(
        call("snob_nothing", json!({})),
        Err(Unplannable::NoSuchTool("snob_nothing".into()))
    );
    // A tool that is there, called wrongly, is a different answer.
    assert!(matches!(
        call("snob_follow", json!({})),
        Err(Unplannable::Invalid(_))
    ));
}

#[test]
fn every_write_asks_and_every_read_of_your_own_does_not() {
    let follow = call("snob_follow", json!({"account": "@someone"})).unwrap();
    assert_eq!(follow.args, ["follow", "someone", "-y", "--json"]);
    let asked = follow.ask.unwrap();
    assert!(asked.text.contains("@someone"));
    assert_eq!(asked.about, About::Write);

    let own = call("snob_list", json!({"list": "followers"})).unwrap();
    assert!(own.ask.is_none());
    assert!(!own.args.contains(&"-y".to_string()));
}

#[test]
fn a_yes_is_bound_to_the_command_however_the_call_spells_it() {
    let bound = |name: &str, args: Value| call(name, args).unwrap().binding(name);
    let plain = bound("snob_follow", json!({"account": "someone"}));
    assert_eq!(
        plain,
        r#"["snob_follow",["follow","someone","-y","--json"]]"#
    );
    assert_eq!(bound("snob_follow", json!({"account": "@someone"})), plain);
    assert_ne!(bound("snob_unfollow", json!({"account": "someone"})), plain);
    assert_ne!(
        bound("snob_follow", json!({"account": "someone_else"})),
        plain
    );

    let theirs = json!({"list": "followers", "account": "x"});
    assert_eq!(
        bound("snob_list", theirs.clone()),
        bound(
            "snob_list",
            json!({"list": "followers", "account": "x", "limit": 5})
        ),
        "the question is the walk, and a limit walks the same list: it only trims what \
             the server hands back"
    );
    assert_ne!(
        bound("snob_list", theirs),
        bound("snob_list", json!({"list": "following", "account": "x"}))
    );
}

/// The account a call resolved to before its question is part of what the
/// yes is bound to: the same call as another account is another call.
#[test]
fn a_yes_is_bound_to_the_account_resolved_before_asking() {
    let plain = call("snob_follow", json!({"account": "someone"}))
        .unwrap()
        .binding("snob_follow");
    assert_eq!(bound_as(plain.clone(), None), plain);
    let as_one = bound_as(plain.clone(), Some(snob_core::Pk::new(42)));
    let as_another = bound_as(plain.clone(), Some(snob_core::Pk::new(43)));
    assert_ne!(as_one, plain);
    assert_ne!(as_one, as_another);
    assert_eq!(as_one, bound_as(plain, Some(snob_core::Pk::new(42))));
}

#[test]
fn another_accounts_list_asks_unless_it_is_only_read_from_storage() {
    let walked = call("snob_list", json!({"list": "following", "account": "x"})).unwrap();
    assert_eq!(walked.ask.map(|asked| asked.about), Some(About::Walk));
    assert!(walked.args.contains(&"-y".to_string()));

    let stored = call(
        "snob_list",
        json!({"list": "following", "account": "x", "mode": "stored"}),
    )
    .unwrap();
    assert!(stored.ask.is_none());
    assert!(stored.args.contains(&"--offline".to_string()));
    assert!(!stored.args.contains(&"-y".to_string()));
}

#[test]
fn a_name_that_could_be_a_flag_is_refused() {
    for name in ["--refresh", "-y", "a b", "", "åå‰", "x\u{202e}"] {
        assert!(
            call("snob_profile", json!({ "account": name })).is_err(),
            "{name}"
        );
    }
}

#[test]
fn an_argument_the_tool_does_not_take_is_refused() {
    assert!(call("snob_list", json!({"list": "fans", "mod": "stored"})).is_err());
    assert!(call("snob_status", json!({"x": 1})).is_err());
}

#[test]
fn a_dry_run_is_an_estimate_and_takes_no_shaping_flags() {
    let dry = call("snob_list", json!({"list": "fans", "dry_run": true})).unwrap();
    assert!(dry.args.contains(&"--dry-run".to_string()));
    assert!(!dry.args.contains(&"--no-interactive".to_string()));
    assert!(
        call(
            "snob_list",
            json!({"list": "fans", "dry_run": true, "limit": 3})
        )
        .is_err()
    );
}

/// A list is filtered by attributes in the command, so a later page, held
/// or read from the store, is the filtered list; each attribute counts
/// once, and nothing else is a flag.
#[test]
fn a_list_is_filtered_by_attributes_in_its_command() {
    let first = call(
        "snob_list",
        json!({"list": "fans", "hide": ["verified", "no_pfp", "verified"], "only": ["private"]}),
    )
    .unwrap();
    assert!(first.args.contains(&"--hide=verified,no-pfp".to_string()));
    assert!(first.args.contains(&"--only=private".to_string()));
    // Before the delivery flags, as the page's own command reads them.
    let at = |plan: &Plan, flag: &str| plan.args.iter().position(|arg| arg == flag).unwrap();
    assert!(at(&first, "--hide=verified,no-pfp") < at(&first, "--format"));

    // Not the same list as the unfiltered one, so not held under its key.
    let plain = call("snob_list", json!({"list": "fans"})).unwrap();
    assert_ne!(first.page.unwrap().of, plain.page.unwrap().of);

    // A later page reads the filtered list from the store.
    let later = call(
        "snob_list",
        json!({"list": "fans", "hide": ["private"], "offset": 200}),
    )
    .unwrap();
    assert!(later.args.contains(&"--hide=private".to_string()));
    assert!(later.args.contains(&"--offline".to_string()));
    assert_eq!(later.spends, Spends::Nothing);

    // From the store, and in a job's recorded arguments.
    let stored = call(
        "snob_list",
        json!({"list": "friends", "mode": "stored", "only": ["verified"]}),
    )
    .unwrap();
    assert!(stored.args.contains(&"--only=verified".to_string()));
    assert_eq!(stored.spends, Spends::Nothing);

    for wrong in [
        json!({"list": "fans", "hide": "verified"}),
        json!({"list": "fans", "hide": []}),
        json!({"list": "fans", "hide": ["bot"]}),
        json!({"list": "fans", "hide": ["no-pfp"]}),
        json!({"list": "fans", "only": ["--refresh"]}),
        json!({"list": "fans", "only": [1]}),
        json!({"list": "fans", "dry_run": true, "hide": ["private"]}),
    ] {
        assert!(
            matches!(
                call("snob_list", wrong.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{wrong}"
        );
    }
}

/// A scan's counts are cut as `scan --hide/--only` cuts them, walked or
/// stored, and an estimate takes neither.
#[test]
fn snob_scan_takes_hide_and_only_as_the_command_line_does() {
    let walked = call(
        "snob_scan",
        json!({"account": "x", "hide": ["verified", "no_pfp"], "only": ["private"]}),
    )
    .unwrap();
    assert!(walked.args.contains(&"--hide=verified,no-pfp".to_string()));
    assert!(walked.args.contains(&"--only=private".to_string()));
    let at = |plan: &Plan, flag: &str| plan.args.iter().position(|arg| arg == flag).unwrap();
    assert!(at(&walked, "--only=private") < at(&walked, "--format"));
    let stored = call("snob_scan", json!({"mode": "stored", "only": ["verified"]})).unwrap();
    assert!(stored.args.contains(&"--only=verified".to_string()));
    assert!(stored.args.contains(&"--offline".to_string()));
    assert_eq!(stored.spends, Spends::Nothing);
    for wrong in [
        json!({"hide": "verified"}),
        json!({"hide": ["bot"]}),
        json!({"only": ["--refresh"]}),
        json!({"dry_run": true, "hide": ["private"]}),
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

#[test]
fn status_in_cooldown_is_an_answer() {
    let status = call("snob_status", json!({})).unwrap();
    assert!(status.answers.contains(&ExitCode::RateLimited));
}

#[test]
fn the_calls_that_ask_take_a_confirmation_and_the_others_do_not() {
    let takes = |name: &str| {
        specs(EVERYTHING)
            .into_iter()
            .find(|spec| spec.name == name)
            .unwrap()
            .input["properties"]
            .get(CONFIRMATION)
            .is_some()
    };
    for name in [
        "snob_list",
        "snob_follow",
        "snob_unfollow",
        "snob_like",
        "snob_unlike",
    ] {
        assert!(takes(name), "{name}");
    }
    for name in ["snob_status", "snob_profile"] {
        assert!(!takes(name), "{name}");
    }
    // Taken out before planning: a tool that never asks refuses it as
    // any other argument it does not take.
    assert!(matches!(
        call("snob_status", json!({ "confirmation": "x" })),
        Err(Unplannable::Invalid(_))
    ));
}

/// A reel's like is a write as a follow is: offered with the writes
/// alone, asked about in snob's words and the reel's code, run with the yes,
/// and counted as a write.
#[test]
fn a_like_is_a_write_named_by_its_reels_code_alone() {
    let names = |offer| specs(offer).iter().map(|s| s.name).collect::<Vec<_>>();
    for tool in ["snob_like", "snob_unlike"] {
        assert!(!names(READS).contains(&tool), "{tool}");
        assert!(names(EVERYTHING).contains(&tool), "{tool}");
        let refused = plan(tool, json!({"reel": "x"}).as_object().unwrap(), READS);
        assert_eq!(refused, Err(Unplannable::NoSuchTool(tool.into())));
    }

    // A link with a share token, a reels-tab link and a bare code are
    // one command, which names the code alone.
    let like = |reel: &str| call("snob_like", json!({ "reel": reel })).unwrap();
    let planned = like("https://www.instagram.com/reel/DAbCdEfGhIj/?igsh=c2hhcmVk");
    assert_eq!(planned.args, ["like", "DAbCdEfGhIj", "-y", "--json"]);
    assert_eq!(planned, like("instagram.com/reels/DAbCdEfGhIj/"));
    assert_eq!(planned, like("DAbCdEfGhIj"));
    assert_eq!(planned.spends, Spends::Writes);
    assert_eq!(planned.run, Run::Inline);
    assert!(planned.records);
    let asked = planned.ask.clone().unwrap();
    assert_eq!(asked.about, About::Write);
    assert_eq!(
        asked.text,
        "Like the reel DAbCdEfGhIj on Instagram? Its author will be notified."
    );
    let unlike = call("snob_unlike", json!({"reel": "DAbCdEfGhIj"})).unwrap();
    assert_eq!(unlike.args, ["unlike", "DAbCdEfGhIj", "-y", "--json"]);
    assert_eq!(
        unlike.ask.clone().unwrap().text,
        "Take back your like of the reel DAbCdEfGhIj on Instagram?"
    );
    assert_ne!(unlike.binding("snob_unlike"), planned.binding("snob_like"));

    // A post's link, a story's, another site's or no reel at all is
    // refused, and the refusal never says back what was given.
    for wrong in [
        json!({"reel": "https://www.instagram.com/p/DAbCdEfGhIj/?igsh=c2hhcmVk"}),
        json!({"reel": "https://www.instagram.com/tv/DAbCdEfGhIj/"}),
        json!({"reel": "https://www.instagram.com/stories/someone/1/"}),
        json!({"reel": "https://example.com/reel/DAbCdEfGhIj/"}),
        json!({"reel": "--json"}),
        json!({"reel": 7}),
        json!({}),
        json!({"reel": "DAbCdEfGhIj", "account": "someone"}),
    ] {
        match call("snob_like", wrong.clone()) {
            Err(Unplannable::Invalid(why)) => {
                assert!(!why.contains("c2hhcmVk"), "{why}");
                assert!(!why.contains("example"), "{why}");
            }
            other => panic!("{wrong}: {other:?}"),
        }
    }
}

#[test]
fn the_question_names_only_the_validated_account() {
    // Every question there is, for two names: with the name taken out
    // they are the same text, so nothing else in it came from the call,
    // and that text is plain printable ASCII of our own.
    let asked = |name: &str, args: Value| call(name, args).unwrap().ask.unwrap().text;
    for (tool, args) in [
        ("snob_follow", json!({})),
        ("snob_unfollow", json!({})),
        ("snob_list", json!({"list": "followers"})),
        ("snob_list", json!({"list": "fans", "mode": "refresh"})),
    ] {
        let with = |who: &str| {
            let mut args = args.clone();
            args["account"] = json!(who);
            asked(tool, args).replace(who.trim_start_matches('@'), "{who}")
        };
        let one = with("@someone");
        assert_eq!(one, with("other.name_2"), "{tool}");
        assert!(one.contains("@{who}"), "{one}");
        assert!(
            one.chars().all(|c| c == ' ' || c.is_ascii_graphic()),
            "{one}"
        );
    }
}

#[test]
fn only_calls_that_may_reach_instagram_take_the_spending_permit() {
    let spends = |name: &str, args: Value| call(name, args).unwrap().spends;
    for (name, args, expected) in [
        ("snob_status", json!({}), Spends::Nothing),
        (
            "snob_list",
            json!({"list": "fans", "mode": "stored"}),
            Spends::Nothing,
        ),
        (
            "snob_list",
            json!({"list": "fans", "dry_run": true}),
            Spends::Nothing,
        ),
        ("snob_list", json!({"list": "fans"}), Spends::Reads),
        (
            "snob_list",
            json!({"list": "fans", "account": "x", "mode": "refresh"}),
            Spends::Reads,
        ),
        ("snob_profile", json!({}), Spends::Reads),
        ("snob_follow", json!({"account": "x"}), Spends::Writes),
        ("snob_unfollow", json!({"account": "x"}), Spends::Writes),
    ] {
        assert_eq!(spends(name, args.clone()), expected, "{name} {args}");
        let plan = call(name, args.clone()).unwrap();
        assert!(!plan.binding(name).contains("spend-alone"), "{name}");
    }
}

#[test]
fn a_job_run_on_a_yes_is_told_how_it_was_given_after_the_binding() {
    let args = json!({"list": "fans", "account": "x"});
    let walk = call("snob_list", args.clone()).unwrap();
    let line = walk
        .start_line(
            "snob_list",
            args.as_object().unwrap(),
            Some("Claude Code 2.1"),
            Some(&Confirmed {
                via: ConfirmedVia::Chat,
                client: Some("Claude Code 2.1"),
                writes_a_day: 10,
            }),
        )
        .unwrap();
    let after = line.iter().position(|arg| arg == "--").unwrap();
    assert!(
        line[after + 1..].ends_with(&[
            "--confirmed-via=chat".to_string(),
            "--confirmed-for=Claude Code 2.1".to_string(),
        ]),
        "{line:?}"
    );
    assert!(!line.iter().any(|arg| arg.starts_with("--mcp-write-cap")));
    assert!(!walk.binding("snob_list").contains("confirmed"));

    // No client, no flag for one; no confirmation, no confirmed flags.
    let form = walk
        .start_line(
            "snob_list",
            args.as_object().unwrap(),
            None,
            Some(&Confirmed {
                via: ConfirmedVia::Form,
                client: None,
                writes_a_day: 10,
            }),
        )
        .unwrap();
    let after = form.iter().position(|arg| arg == "--").unwrap();
    assert!(
        form[after + 1..].ends_with(&["--confirmed-via=form".to_string()]),
        "{form:?}"
    );
    let plain = walk
        .start_line("snob_list", args.as_object().unwrap(), None, None)
        .unwrap();
    let after = plain.iter().position(|arg| arg == "--").unwrap();
    assert_eq!(&plain[after + 1..], walk.args.as_slice());

    // Only Run::Job calls produce a start_line, and job_plan filters to them.
    let follow = call("snob_follow", json!({"account": "someone"})).unwrap();
    assert!(
        follow
            .start_line("snob_follow", &Map::new(), None, None)
            .is_none()
    );
    assert!(
        job_plan(
            "snob_follow",
            json!({"account": "someone"}).as_object().unwrap(),
            EVERYTHING
        )
        .unwrap()
        .is_none()
    );
    assert!(
        job_plan("snob_list", args.as_object().unwrap(), EVERYTHING)
            .unwrap()
            .is_some()
    );
}

/// An inline act is recorded with the yes it ran on, as it was given, and a
/// call with none records no yes at all: never one "given in the chat" that
/// nobody gave.
#[test]
fn an_act_is_recorded_with_the_yes_it_had_and_none_is_made_up() {
    assert!(confirmed_record(None).is_none());
    let given = Confirmed {
        via: ConfirmedVia::Form,
        client: Some("Claude Code 2.1"),
        writes_a_day: 10,
    };
    let recorded = confirmed_record(Some(&given)).expect("the yes it had");
    assert_eq!(recorded.via, ConfirmedVia::Form);
    assert_eq!(recorded.client, Some("Claude Code 2.1"));
}

#[test]
fn a_client_is_named_in_a_few_plain_characters() {
    assert_eq!(
        client_label("claude-code", "2.1.0").as_deref(),
        Some("claude-code 2.1.0")
    );
    // Controls, invisibles and anything else outside the set are gone,
    // and what is left is one line of at most 64.
    assert_eq!(
        client_label("evil\u{202e}\n--yes; rm", "1\u{200b}.0").as_deref(),
        Some("evil --yes rm 1.0")
    );
    assert_eq!(client_label(&"x".repeat(100), "1").unwrap().len(), 64);
    assert_eq!(client_label("\u{202e}", ""), None);
    assert_eq!(client_label("åå‰", "ç‰ˆ"), None);
}

#[test]
fn a_later_page_is_read_from_the_store_and_asks_nothing() {
    let first = call(
        "snob_list",
        json!({"list": "followers", "account": "x", "limit": 900}),
    )
    .unwrap();
    assert!(first.ask.is_some());
    let first_page = first.page.clone().unwrap();
    assert_eq!(first_page.offset, 0);
    assert_eq!(first_page.of, first.binding("snob_list"));
    assert!(!first_page.held_only);
    // An offset of 0 is the first page, spelled out.
    assert_eq!(
        call(
            "snob_list",
            json!({"list": "followers", "account": "x", "limit": 900, "offset": 0})
        )
        .unwrap(),
        first
    );

    let later = call(
        "snob_list",
        json!({"list": "followers", "account": "@x", "limit": 900, "offset": 200}),
    )
    .unwrap();
    assert!(later.ask.is_none(), "stored data is not asked about");
    assert_eq!(later.spends, Spends::Nothing);
    assert!(later.args.contains(&"--offline".to_string()));
    assert!(!later.args.contains(&"-y".to_string()));
    assert!(
        !later.args.contains(&"--limit".to_string()),
        "the server applies the limit, so it can say the whole list's total: {:?}",
        later.args
    );
    let page = later.page.unwrap();
    assert_eq!(page.offset, 200);
    assert_eq!(page.limit, Some(900));
    assert_eq!(page.of, first_page.of, "held under the call that read it");
    assert!(!page.of.contains("offset") && !page.of.contains("200"));

    // From a list read in auto mode or in stored mode alike, never a walk.
    for mode in ["auto", "stored"] {
        let later = call(
            "snob_list",
            json!({"list": "fans", "mode": mode, "offset": 5}),
        )
        .unwrap();
        assert!(later.args.contains(&"--offline".to_string()), "{mode}");
        assert_eq!(later.spends, Spends::Nothing, "{mode}");
    }
}

/// A refresh reads the list a later page is of, so the page is held under
/// the key a later page computes, whatever its mode, and a later page
/// with mode "refresh" (the same arguments, and an offset) is the same
/// later page, which walks nothing.
#[test]
fn a_refresh_is_held_where_its_later_pages_look() {
    for max_pages in [None, Some(2)] {
        let with = |mut args: Value| {
            if let Some(pages) = max_pages {
                args["max_pages"] = json!(pages);
            }
            call("snob_list", args).unwrap()
        };
        let first = with(json!({"list": "followers", "account": "x", "mode": "refresh"}));
        assert!(first.args.contains(&"--refresh".to_string()));
        let of = first.page.unwrap().of;
        assert!(!of.contains("--refresh"), "{of}");
        for mode in [json!("refresh"), json!("auto"), Value::Null] {
            let mut args = json!({"list": "followers", "account": "x", "offset": 200});
            if !mode.is_null() {
                args["mode"] = mode.clone();
            }
            let later = with(args);
            assert_eq!(later.spends, Spends::Nothing, "{mode}");
            assert!(later.ask.is_none(), "{mode}");
            assert!(!later.args.contains(&"--refresh".to_string()), "{mode}");
            let page = later.page.unwrap();
            assert_eq!(page.of, of, "{mode}");
            assert_eq!(page.held_only, max_pages.is_some());
        }
    }
}

/// What is stored is read with `--progress-json`, for the `served` line
/// that says when it was stored; a walk run as a job gets it from its
/// supervisor, and nothing else is given it.
#[test]
fn a_stored_read_says_where_its_list_came_from() {
    for args in [
        json!({"list": "fans", "mode": "stored"}),
        json!({"list": "fans", "offset": 5}),
        json!({"list": "fans", "mode": "refresh", "offset": 5}),
    ] {
        let plan = call("snob_list", args.clone()).unwrap();
        assert!(plan.args.contains(&"--offline".to_string()), "{args}");
        assert!(plan.args.contains(&"--progress-json".to_string()), "{args}");
    }
    let walk = call("snob_list", json!({"list": "fans"})).unwrap();
    assert!(!walk.args.contains(&"--progress-json".to_string()));
}

#[test]
fn a_page_takes_no_dry_run_and_only_a_whole_number() {
    for args in [
        json!({"list": "fans", "offset": -1}),
        json!({"list": "fans", "offset": 1.5}),
        json!({"list": "fans", "offset": "200"}),
        json!({"list": "fans", "dry_run": true, "offset": 1}),
    ] {
        assert!(
            matches!(
                call("snob_list", args.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{args}"
        );
    }
    // The first page of a refresh is still a refresh.
    let refresh = call(
        "snob_list",
        json!({"list": "fans", "mode": "refresh", "offset": 0}),
    )
    .unwrap();
    assert!(refresh.args.contains(&"--refresh".to_string()));
    // And a page is a list's: no other tool takes one.
    assert!(call("snob_profile", json!({"offset": 1})).is_err());
    assert!(
        call("snob_list", json!({"list": "fans", "dry_run": true}))
            .unwrap()
            .page
            .is_none()
    );
    // Only a later page is refused with a dry run, not the first.
    assert!(
        call(
            "snob_list",
            json!({"list": "fans", "dry_run": true, "offset": 0})
        )
        .is_ok()
    );
}

#[test]
fn a_page_of_a_walk_given_max_pages_is_handed_back_only_while_held() {
    let later = call(
        "snob_list",
        json!({"list": "fans", "max_pages": 30, "offset": 200}),
    )
    .unwrap();
    assert!(later.page.as_ref().unwrap().held_only);
    // Not passed on: a stored list is not walked.
    assert!(!later.args.contains(&"--max-pages".to_string()));
    let first = call("snob_list", json!({"list": "fans", "max_pages": 30})).unwrap();
    assert_eq!(later.page.unwrap().of, first.binding("snob_list"));
}

#[test]
fn the_description_gives_the_page_size() {
    let list = specs(READS)
        .into_iter()
        .find(|spec| spec.name == "snob_list")
        .unwrap();
    assert!(
        list.description
            .contains(&format!("up to {}", crate::answer::PAGE)),
        "{}",
        list.description
    );
    assert!(list.input["properties"].get("offset").is_some());
}

#[test]
fn wait_seconds_and_offset_stay_out_of_the_command_line() {
    let plain = call("snob_list", json!({"list": "fans", "account": "x"})).unwrap();
    let waiting = call(
        "snob_list",
        json!({"list": "fans", "account": "x", "wait_seconds": 45}),
    )
    .unwrap();
    assert_eq!(waiting.args, plain.args);
    assert_eq!(waiting.binding("snob_list"), plain.binding("snob_list"));
    assert_eq!(waiting.page, plain.page, "held under the same call");
    assert_eq!(plain.run, Run::Job { wait: WAIT_SECONDS });
    assert_eq!(waiting.run, Run::Job { wait: 45 });

    // Started as a job: the wait goes to the start, the command after
    // `--` is the plan's with its yes, and neither the wait nor the
    // offset is in what the job records it was started with.
    let arguments = json!({"list": "fans", "account": "x", "wait_seconds": 45, "offset": 0});
    let line = waiting
        .start_line(
            "snob_list",
            arguments.as_object().unwrap(),
            Some("client 1"),
            Some(&Confirmed {
                via: ConfirmedVia::Chat,
                client: Some("client 1"),
                writes_a_day: 10,
            }),
        )
        .unwrap();
    assert_eq!(
        line[..5],
        [
            "__job",
            "start",
            "--wait=45s",
            "--tool=snob_list",
            r#"--arguments={"account":"x","list":"fans"}"#,
        ]
    );
    assert_eq!(line[5], "--started-by=client 1");
    let after = line.iter().position(|arg| arg == "--").unwrap();
    let mut command = waiting.args.clone();
    command.extend([
        "--confirmed-via=chat".into(),
        "--confirmed-for=client 1".into(),
    ]);
    assert_eq!(line[after + 1..], command[..]);
    assert!(
        !line.iter().any(|arg| arg == "--spend-alone"),
        "the walk is given it by its supervisor"
    );

    for refused in [json!(51), json!(-1), json!(1.5), json!("20")] {
        assert!(
            call(
                "snob_list",
                json!({"list": "fans", "wait_seconds": refused})
            )
            .is_err(),
            "{refused}"
        );
    }
    assert_eq!(
        call("snob_list", json!({"list": "fans", "wait_seconds": 0}))
            .unwrap()
            .run,
        Run::Job { wait: 0 }
    );
}

#[test]
fn only_a_list_that_may_be_walked_runs_as_a_job() {
    let run = |name: &str, args: Value| call(name, args).unwrap().run;
    for (name, args) in [
        ("snob_list", json!({"list": "followers"})),
        (
            "snob_list",
            json!({"list": "fans", "account": "x", "mode": "refresh"}),
        ),
        ("snob_list", json!({"list": "fans", "offset": 0})),
    ] {
        assert!(matches!(run(name, args.clone()), Run::Job { .. }), "{args}");
    }
    for (name, args) in [
        ("snob_status", json!({})),
        ("snob_list", json!({"list": "fans", "mode": "stored"})),
        ("snob_list", json!({"list": "fans", "dry_run": true})),
        ("snob_list", json!({"list": "fans", "offset": 200})),
        ("snob_profile", json!({})),
        ("snob_follow", json!({"account": "x"})),
        ("snob_unfollow", json!({"account": "x"})),
        ("snob_like", json!({"reel": "DAbCdEfGhIj"})),
        ("snob_unlike", json!({"reel": "DAbCdEfGhIj"})),
        ("snob_jobs", json!({})),
    ] {
        assert_eq!(run(name, args.clone()), Run::Inline, "{name} {args}");
    }
}

/// `openWorldHint` says what a tool's plans can spend: a tool none of
/// whose plans reaches Instagram is not open world, and one that may is.
#[test]
fn only_the_tools_that_may_reach_instagram_are_open_world() {
    let id = format!("j{}", "0".repeat(26));
    let reaching = |name: &str| match name {
        "snob_status" | "snob_accounts" | "snob_snapshots" | "snob_changes" | "snob_whoami"
        | "snob_automations" | "snob_scans" => vec![json!({})],
        "snob_automation_run" => vec![json!({"id": "watch"})],
        "snob_logout" => vec![json!({"account": "me"})],
        "snob_logout_all" => vec![json!({})],
        "snob_purge" => vec![json!({}), json!({"account": "x"})],
        "snob_jobs" => vec![json!({}), json!({"all": true})],
        "snob_job" | "snob_job_cancel" => vec![json!({"job_id": id})],
        "snob_list" => vec![
            json!({"list": "fans"}),
            json!({"list": "fans", "mode": "stored"}),
        ],
        "snob_profile" | "snob_posts" | "snob_stories" | "snob_highlights" => {
            vec![json!({})]
        }
        "snob_post" | "snob_post_likers" | "snob_post_download" => {
            vec![json!({"link": "DTYHCKvDNxy"})]
        }
        "snob_highlights_download" => vec![json!({"account": "x", "highlight": 1})],
        "snob_like" | "snob_unlike" => vec![json!({"reel": "DAbCdEfGhIj"})],
        "snob_fetch" => vec![json!({"address": "https://scontent.cdninstagram.com/v/1_n.jpg"})],
        _ => vec![json!({"account": "x"})],
    };
    let every = specs(EVERYTHING);
    assert_eq!(every.len(), 32, "every tool is pinned here");
    for spec in every {
        // Its child sends nothing, and starts a run that does.
        let starts_a_run = spec.name == "snob_automation_run";
        let may_reach = starts_a_run
            || reaching(spec.name)
                .into_iter()
                .map(|args| call(spec.name, args).unwrap())
                .any(|plan| plan.spends != Spends::Nothing);
        assert_eq!(spec.open_world, may_reach, "{}", spec.name);
    }
}

/// A pasted link reaches the child as the post's own address and
/// nothing of the link's: not where it was shared from, not the share
/// token. A reel stays a reel, as the page it opens on.
#[test]
fn a_pasted_link_reaches_the_child_as_its_canonical_form() {
    let plan = call(
            "snob_post",
            json!({"link": "https://www.instagram.com/reel/DTYHCKvDNxy/?utm_source=ig_web_copy_link&igsh=secret"}),
        )
        .unwrap();
    assert_eq!(
        plan.args,
        [
            "post",
            "https://www.instagram.com/reel/DTYHCKvDNxy/",
            "--format",
            "json",
            "--no-interactive"
        ]
    );
    assert!(plan.ask.is_none());
    assert_eq!(plan.spends, Spends::Reads);
    let code = call("snob_post", json!({"link": "DTYHCKvDNxy"})).unwrap();
    assert_eq!(code.args[1], "https://www.instagram.com/p/DTYHCKvDNxy/");
    for refused in [
        json!({}),
        json!({"link": 3}),
        json!({"link": "https://example.com/p/DTYHCKvDNxy/?igsh=secret"}),
        json!({"link": "--help"}),
        json!({"link": "DTYHCKvDNxy", "account": "x"}),
    ] {
        let why = call("snob_post", refused.clone()).unwrap_err();
        assert!(!format!("{why:?}").contains("secret"), "{refused} {why:?}");
    }
}

/// A profile's tab is part of the command, named as the child takes
/// it, within the same pages; the grid is the default and goes without
/// one, and anything else is refused.
#[test]
fn a_tab_reaches_the_child_as_its_flag() {
    let reels = call(
        "snob_posts",
        json!({"account": "someone", "tab": "reels", "pages": 2}),
    )
    .unwrap();
    assert_eq!(
        reels.args,
        [
            "posts",
            "someone",
            "--pages",
            "2",
            "--tab=reels",
            "--format",
            "json",
            "--no-interactive"
        ]
    );
    let grid = call("snob_posts", json!({"account": "someone", "tab": "posts"})).unwrap();
    let plain = call("snob_posts", json!({"account": "someone"})).unwrap();
    assert_eq!(grid.args, plain.args);
    for tab in ["tagged", "reposts"] {
        let plan = call("snob_posts", json!({"tab": tab})).unwrap();
        assert!(plan.args.contains(&format!("--tab={tab}")), "{tab}");
    }
    for refused in [
        json!({"tab": "saved"}),
        json!({"tab": "--help"}),
        json!({"tab": 1}),
        json!({"tab": "reels", "pages": 4}),
    ] {
        assert!(
            matches!(
                call("snob_posts", refused.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{refused}"
        );
    }
}

/// A post's comments and the replies under them are part of the
/// command, each checked: pages up to twenty, threads up to ten in all,
/// each comment by its digits, said to the child with `=`.
#[test]
fn a_posts_comments_and_replies_reach_the_child_as_flags() {
    let plan = call(
        "snob_post",
        json!({
            "link": "DTYHCKvDNxy",
            "comments": 3,
            "replies": 2,
            "replies_of": ["18000000000000001", "18000000000000002", "18000000000000001"],
        }),
    )
    .unwrap();
    assert_eq!(
        plan.args,
        [
            "post",
            "https://www.instagram.com/p/DTYHCKvDNxy/",
            "--format",
            "json",
            "--no-interactive",
            "--comments=3",
            "--replies=2",
            "--replies-of=18000000000000001",
            "--replies-of=18000000000000002",
        ]
    );
    assert!(plan.ask.is_none());
    assert_eq!(plan.spends, Spends::Reads);
    let one = call("snob_post", json!({"link": "DTYHCKvDNxy", "comments": 1})).unwrap();
    assert_eq!(one.args.len(), 5, "one page is the default: {:?}", one.args);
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

    for refused in [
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
        assert!(
            matches!(
                call("snob_post", refused.clone()),
                Err(Unplannable::Invalid(_))
            ),
            "{refused}"
        );
    }
    // Eleven named, without the count: the list itself is too long.
    let eleven: Vec<String> = (1..=11)
        .map(|n| format!("1800000000000000{n:02}"))
        .collect();
    assert!(
        call(
            "snob_post",
            json!({"link": "DTYHCKvDNxy", "replies_of": eleven})
        )
        .is_err()
    );
}

/// A post's likers ask first, of our words and the code, and are
/// checked before they are asked about; a yes is bound to the post.
#[test]
fn the_likers_tool_asks_before_it_runs() {
    let plan = call(
        "snob_post_likers",
        json!({"link": "https://www.instagram.com/p/DTYHCKvDNxy/liked_by/"}),
    )
    .unwrap();
    assert_eq!(
        plan.args,
        [
            "likers",
            "https://www.instagram.com/p/DTYHCKvDNxy/",
            "-y",
            "--format",
            "json"
        ]
    );
    let question = plan.ask.as_ref().expect("a question");
    assert_eq!(question.about, About::Walk);
    assert!(question.text.contains("DTYHCKvDNxy"), "{}", question.text);
    assert_eq!(plan.run, Run::Inline);
    let other = call("snob_post_likers", json!({"link": "AAAAAAAAAAC"})).unwrap();
    assert_ne!(
        plan.binding("snob_post_likers"),
        other.binding("snob_post_likers")
    );
}

/// The grid is read inline, up to three pages, and a later page of its
/// posts is held under the call without the offset, never read again.
#[test]
fn the_grid_is_read_inline_and_its_later_pages_are_only_held() {
    let first = call("snob_posts", json!({"account": "someone", "pages": 2})).unwrap();
    assert_eq!(
        first.args,
        [
            "posts",
            "someone",
            "--pages",
            "2",
            "--format",
            "json",
            "--no-interactive"
        ]
    );
    assert!(first.ask.is_none());
    let page = first.page.clone().expect("paged");
    assert!(page.held_only);
    assert_eq!(page.rows, Some("posts"));
    let later = call(
        "snob_posts",
        json!({"account": "someone", "pages": 2, "offset": 12}),
    )
    .unwrap();
    assert_eq!(later.page.as_ref().unwrap().of, page.of);
    assert_eq!(later.page.as_ref().unwrap().offset, 12);
    assert!(call("snob_posts", json!({"pages": 4})).is_err());
    assert!(call("snob_posts", json!({"pages": 0})).is_err());
}

/// The posts a read stops at reach the child as their codes, a link and
/// its code as one, each in a form that cannot be read as a flag; the
/// read may then go as far as a call reads at all. `brief` shapes the
/// answer and is no part of the read, so both are held as one.
#[test]
fn a_grid_read_stops_at_the_posts_it_was_told_of() {
    let code = "DTYHCKvDNxy";
    let plan = call(
        "snob_posts",
        json!({
            "account": "someone",
            "until": [
                format!("https://www.instagram.com/reel/{code}/?igsh=secret"),
                code,
                "BTYHCKvDNxy",
            ],
        }),
    )
    .unwrap();
    assert_eq!(
        plan.args,
        [
            "posts",
            "someone",
            "--pages",
            "3",
            "--until=DTYHCKvDNxy",
            "--until=BTYHCKvDNxy",
            "--format",
            "json",
            "--no-interactive"
        ]
    );
    assert!(!plan.binding("snob_posts").contains("secret"));

    let one = call("snob_posts", json!({"until": code, "pages": 1})).unwrap();
    assert!(one.args.contains(&format!("--until={code}")));
    assert!(one.args.windows(2).any(|pair| pair == ["--pages", "1"]));

    let brief = call(
        "snob_posts",
        json!({"account": "someone", "until": [code], "brief": true}),
    )
    .unwrap();
    let full = call("snob_posts", json!({"account": "someone", "until": [code]})).unwrap();
    assert_eq!(brief.args, full.args);
    assert!(brief.page.as_ref().unwrap().brief);
    assert_eq!(brief.page.unwrap().of, full.page.unwrap().of);

    // Not a post, too many, or not text: refused, and never repeated.
    for wrong in [
        json!({"until": ["https://example.com/?igsh=secret"]}),
        json!({"until": [7]}),
        json!({"until": ["-TYHCKvDNxy"]}),
        json!({"until": 7}),
        json!({"until": vec!["DTYHCKvDNxy"; MOST_UNTIL + 1]}),
        json!({"brief": "yes"}),
    ] {
        let Err(Unplannable::Invalid(why)) = call("snob_posts", wrong) else {
            panic!("refused");
        };
        assert!(!why.contains("secret"), "{why}");
    }
}

#[test]
fn the_job_tools_read_one_job_by_its_id_and_send_nothing() {
    let id = format!("j{}", "0".repeat(26));
    let show = prepare(
        "snob_job",
        json!({"job_id": id, "offset": 400}).as_object().unwrap(),
        EVERYTHING,
    )
    .unwrap();
    assert_eq!(show.plan.run, Run::Show { offset: 400 });
    assert_eq!(show.plan.spends, Spends::Nothing);
    assert!(show.plan.ask.is_none());
    assert!(matches!(
        show.action,
        ToolAction::Jobs(jobs::JobCall::Show {
            wait_seconds: WAIT_SECONDS,
            offset: 400,
            ..
        })
    ));
    let waited = prepare(
        "snob_job",
        json!({"job_id": id, "wait_seconds": 0})
            .as_object()
            .unwrap(),
        EVERYTHING,
    )
    .unwrap();
    assert!(matches!(
        waited.action,
        ToolAction::Jobs(jobs::JobCall::Show {
            wait_seconds: 0,
            ..
        })
    ));

    let cancel = call("snob_job_cancel", json!({"job_id": id})).unwrap();
    assert_eq!(cancel.run, Run::Cancel);
    assert_eq!(cancel.spends, Spends::Nothing);

    let all = prepare(
        "snob_jobs",
        json!({"all": true}).as_object().unwrap(),
        EVERYTHING,
    )
    .unwrap();
    assert_eq!(all.plan.run, Run::Inline);
    assert!(matches!(
        all.action,
        ToolAction::Jobs(jobs::JobCall::List { all: true })
    ));
    let running = prepare("snob_jobs", json!({}).as_object().unwrap(), EVERYTHING).unwrap();
    assert!(matches!(
        running.action,
        ToolAction::Jobs(jobs::JobCall::List { all: false })
    ));

    // Offered whether or not writes are.
    let names: Vec<_> = specs(READS).iter().map(|spec| spec.name).collect();
    for name in ["snob_job", "snob_jobs", "snob_job_cancel"] {
        assert!(names.contains(&name), "{name}");
    }
}

#[test]
fn snob_job_refuses_an_id_that_is_not_one() {
    for id in [
        json!("--all"),
        json!("j123"),
        json!("../j00000000000000000000000000"),
        json!(format!("J{}", "0".repeat(26))),
        json!(7),
        json!(null),
    ] {
        for tool in ["snob_job", "snob_job_cancel"] {
            assert!(
                matches!(
                    call(tool, json!({ "job_id": id })),
                    Err(Unplannable::Invalid(_))
                ),
                "{tool} {id}"
            );
        }
    }
    assert!(call("snob_job", json!({})).is_err());
    assert!(call("snob_jobs", json!({"all": "yes"})).is_err());
    assert!(
        call(
            "snob_job_cancel",
            json!({"job_id": format!("j{}", "0".repeat(26)), "wait_seconds": 5})
        )
        .is_err()
    );
}

#[test]
fn the_time_a_walk_takes_is_said_as_the_pace_gives_it() {
    // "About an hour for 2,000 accounts": inside what the pace alone
    // gives for the pages 2,000 accounts take, as the fewest and the
    // most accounts a page can hold.
    let pages = (
        snob_engine::actions::lists::walk::pages_to_walk(2_000),
        snob_engine::actions::lists::walk::pages_to_walk_at_most(2_000),
    );
    let (least, most) = snob_engine::actions::lists::estimate::walks_seconds(&[pages], 0, 0);
    assert!(least <= 3600 && 3600 <= most, "{least} to {most}");
    let list = specs(READS)
        .into_iter()
        .find(|spec| spec.name == "snob_list")
        .unwrap();
    assert!(
        list.description
            .contains("about an hour for 2,000 accounts")
    );
    assert!(
        list.description
            .contains("rest of 5 to 15 minutes every 40 pages")
    );
    assert_eq!(snob_engine::runtime::pace::PAGES_PER_SITTING, 40);
    assert_eq!(
        snob_engine::runtime::pace::SITTING_PAUSE_MS,
        (5 * 60_000, 15 * 60_000)
    );
}

#[test]
fn status_without_a_session_is_an_answer() {
    let status = call("snob_status", json!({})).unwrap();
    assert!(status.answers.contains(&ExitCode::NoSession));
    // Only `status`: a list asked for with no session did fail.
    let list = call("snob_list", json!({"list": "followers"})).unwrap();
    assert!(!list.answers.contains(&ExitCode::NoSession));
}

/// A finished job's list is held under the job and the account the call
/// acts as, whatever page and wait the call asks for: one account is
/// never handed the list held for another, nor one job another's.
#[test]
fn a_jobs_list_is_held_under_the_job_and_the_account() {
    let id = format!("j{}", "0".repeat(26));
    let other = format!("j{}", "1".repeat(26));
    let held_as = |args: Value| call("snob_job", args).unwrap().page.unwrap().of;
    let plain = held_as(json!({"job_id": id}));
    assert_eq!(plain, job_held_as(&id));
    assert_eq!(
        held_as(json!({"job_id": id, "wait_seconds": 0, "offset": 200})),
        plain
    );
    assert_ne!(held_as(json!({"job_id": other})), plain);
    let as_me = held_as(json!({"job_id": id, "as_account": "me"}));
    assert_ne!(as_me, plain);
    assert_ne!(as_me, held_as(json!({"job_id": id, "as_account": "other"})));
    // And never what a list's own call is held under.
    let list = call("snob_list", json!({"list": "followers"})).unwrap();
    assert_ne!(list.page.unwrap().of, plain);
    let page = call("snob_job", json!({"job_id": id, "offset": 200}))
        .unwrap()
        .page
        .unwrap();
    assert_eq!(page.offset, 200);
    assert!(
        !page.held_only,
        "a page not held is read from the job's file"
    );
}
