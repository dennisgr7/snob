//! `scan` and the stored scan, `snapshots`, `changes` and `scans`, against
//! `snob_scan`, `snob_snapshots`, `snob_changes` and `snob_scans`.

use serde_json::{Value, json};
use wiremock::matchers::{method, path as url_path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::client::{
    Jobs, McpClient, Row, agree, exit_token, fake_instagram, json, log_in, snob, stderr,
};
use crate::lists::{as_told, page, served_lines, untimed};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[Row {
    tool: "snob_scan",
    at: "/job_id",
    why: "an agent's scan runs as a job, which its answer names; the command line scans in \
          its own process",
}];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// A fake Instagram that also knows `someone`, however it is typed.
async fn knowing_someone() -> MockServer {
    let instagram = fake_instagram(3, 2).await;
    for typed in ["someone", "SomeOne"] {
        Mock::given(method("GET"))
            .and(url_path("/api/v1/users/web_profile_info/"))
            .and(query_param("username", typed))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"data":{"user":{"id":"9001","username":"someone","is_private":false,
                    "edge_followed_by":{"count":3},"edge_follow":{"count":2}}}}"#,
            ))
            .with_priority(1)
            .mount(&instagram)
            .await;
    }
    instagram
}

/// A call answered after the yes the server asks for in the chat, or at
/// once when it asks none.
async fn answered(client: &mut McpClient, tool: &str, arguments: Value) -> Value {
    let asking = client.call(tool, arguments.clone()).await;
    let told = &asking["structuredContent"];
    if told["status"] != "confirmation_required" {
        return asking;
    }
    let mut yes = arguments;
    yes["confirmation"] = told["confirmation"].clone();
    client.call(tool, yes).await
}

/// A scan the command printed and the one the tool answered, each with
/// where its lists came from, agree; and the agent's.
async fn scans_agree(
    root: &std::path::Path,
    instagram: &MockServer,
    client: &mut McpClient,
    args: &[&str],
    arguments: Value,
) -> Value {
    let out = snob(root, Some(instagram), args);
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let answer = answered(client, "snob_scan", arguments).await;
    assert_eq!(answer["isError"], false, "{answer}");
    let mut expected = as_told(json(&out), &served_lines(&stderr(&out)));
    let mut told = answer["structuredContent"].clone();
    untimed(&mut expected);
    untimed(&mut told);
    agree("snob_scan", &expected, exit_token(&out), &[], &told);
    told
}

/// The five counts, the lists and where they came from are one document on
/// both fronts, walked and stored, for the account's own lists and for
/// another's, and so is the dry run of a scan.
#[tokio::test]
async fn a_walked_and_a_stored_scan_agree_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = knowing_someone().await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let flags = ["--format", "json", "--progress-json"];

    let (cli, exit, answer) = crate::status::settled(
        tmp.path(),
        &instagram,
        &["scan", "--dry-run", "--format", "json"],
        &mut client,
        "snob_scan",
        json!({ "dry_run": true }),
    )
    .await;
    agree("snob_scan", &cli, exit, &[], &answer["structuredContent"]);

    let walked = scans_agree(
        tmp.path(),
        &instagram,
        &mut client,
        &[&["scan", "--refresh"][..], &flags].concat(),
        json!({ "mode": "refresh" }),
    )
    .await;
    assert_eq!(walked["counts"]["fans"], 1, "{walked}");
    assert_eq!(walked["served"][0]["from"], "walked", "{walked}");
    let stored = scans_agree(
        tmp.path(),
        &instagram,
        &mut client,
        &[&["scan", "--offline"][..], &flags].concat(),
        json!({ "mode": "stored" }),
    )
    .await;
    assert_eq!(stored["served"][0]["from"], "stored", "{stored}");

    let theirs = scans_agree(
        tmp.path(),
        &instagram,
        &mut client,
        &[&["scan", "SomeOne", "-y", "--refresh"][..], &flags].concat(),
        json!({ "account": "SomeOne", "mode": "refresh" }),
    )
    .await;
    assert_eq!(theirs["target"], "SomeOne", "as typed on both: {theirs}");
    scans_agree(
        tmp.path(),
        &instagram,
        &mut client,
        &[&["scan", "SomeOne", "--offline"][..], &flags].concat(),
        json!({ "account": "SomeOne", "mode": "stored" }),
    )
    .await;
}

/// One rule names a scan's account, walked or stored, on both fronts: the
/// name it was asked for by, cleaned.
#[tokio::test]
async fn a_walked_and_a_stored_scan_name_their_account_alike() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = knowing_someone().await;
    log_in(tmp.path(), &instagram);
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["scan", "@SomeOne", "-y", "--format", "json"],
    );
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    assert_eq!(json(&out)["target"], "SomeOne");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["scan", "SomeOne", "--offline", "--format", "json"],
    );
    assert_eq!(json(&out)["target"], "SomeOne");
    let answer = client
        .call(
            "snob_scan",
            json!({ "account": "@SomeOne", "mode": "stored" }),
        )
        .await;
    assert_eq!(answer["structuredContent"]["target"], "SomeOne", "{answer}");
    // The account's own is named by its own name on both.
    let out = snob(tmp.path(), Some(&instagram), &["scan", "--format", "json"]);
    assert_eq!(json(&out)["target"], "me", "{}", stderr(&out));
    let answer = client.call("snob_scan", json!({ "mode": "stored" })).await;
    assert_eq!(answer["structuredContent"]["target"], "me", "{answer}");
}

/// The captures, what moved between them and the stored scans are one
/// document on both fronts, a page of them for an agent, for the account's
/// own lists and for another's, newest, by list, since a moment and from a
/// capture named.
#[tokio::test]
async fn the_stored_history_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = knowing_someone().await;
    log_in(tmp.path(), &instagram);
    let scan = |args: &[&str]| {
        let out = snob(tmp.path(), Some(&instagram), args);
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    };
    scan(&["scan", "--format", "json"]);
    scan(&["scan", "SomeOne", "-y", "--format", "json"]);
    // Then user2 is gone, user3 has come and user0 goes by another name.
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex(
            r"^/api/v1/friendships/\d+/followers/$",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"users":[{"pk":1000,"username":"renamed0"},{"pk":1001,"username":"user1"},
                {"pk":1003,"username":"user3"}]}"#,
        ))
        .with_priority(1)
        .mount(&instagram)
        .await;
    scan(&["scan", "--refresh", "--format", "json"]);
    scan(&["scan", "SomeOne", "-y", "--refresh", "--format", "json"]);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let before = instagram.received_requests().await.unwrap().len();

    for (args, arguments) in [
        (&["snapshots"][..], json!({})),
        (
            &["snapshots", "--list", "followers"],
            json!({ "list": "followers" }),
        ),
        (&["snapshots", "someone"], json!({ "account": "someone" })),
        (&["scans"], json!({})),
    ] {
        let tool = if args[0] == "scans" {
            "snob_scans"
        } else {
            "snob_snapshots"
        };
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[args, &["--format", "json"]].concat(),
        );
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = client.call(tool, arguments).await;
        assert_eq!(answer["isError"], false, "{answer}");
        let rows = json(&out);
        assert!(
            rows.as_array().is_some_and(|rows| rows.len() >= 2),
            "{rows}"
        );
        agree(
            tool,
            &page(&rows),
            exit_token(&out),
            &[],
            &answer["structuredContent"],
        );
    }

    let first = client
        .call("snob_snapshots", json!({ "list": "followers" }))
        .await;
    let oldest = first["structuredContent"]["items"][1]["id"].to_string();
    for (args, arguments) in [
        (&["changes"][..], json!({})),
        (
            &["changes", "--list", "following"],
            json!({ "list": "following" }),
        ),
        (&["changes", "--since", "1h"], json!({ "since": "1h" })),
        (
            &["changes", "--from", &oldest],
            json!({ "from": first["structuredContent"]["items"][1]["id"] }),
        ),
        (&["changes", "someone"], json!({ "account": "someone" })),
    ] {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[args, &["--format", "json"]].concat(),
        );
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = client.call("snob_changes", arguments).await;
        assert_eq!(answer["isError"], false, "{answer}");
        agree(
            "snob_changes",
            &bounded(json(&out)),
            exit_token(&out),
            &[],
            &answer["structuredContent"],
        );
    }

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["changes", "--list", "followers", "--format", "json"],
    );
    let moved = &json(&out)["lists"][0];
    assert_eq!(moved["lost"][0]["username"], "user2", "{moved}");
    assert_eq!(moved["gained"][0]["username"], "user3", "{moved}");

    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "none of it sent anything"
    );
}

/// The account's own scan, first in the listing, and another account's are
/// named by the usernames stored, alike on both fronts. A scan of the own
/// account with no username stored is named null by both, where the app
/// names it from the registry: no row here, since the two fronts agree, and
/// a sandbox signed in always has its username stored.
#[tokio::test]
async fn the_own_scan_and_another_are_named_alike_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = knowing_someone().await;
    log_in(tmp.path(), &instagram);
    for args in [
        &["scan", "--format", "json"][..],
        &["scan", "SomeOne", "-y", "--format", "json"],
    ] {
        let out = snob(tmp.path(), Some(&instagram), args);
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    }
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let out = snob(tmp.path(), Some(&instagram), &["scans", "--format", "json"]);
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let answer = client.call("snob_scans", json!({})).await;
    assert_eq!(answer["isError"], false, "{answer}");
    for items in [&json(&out), &answer["structuredContent"]["items"]] {
        assert_eq!(items[0]["own"], true, "{items}");
        assert_eq!(items[0]["account"]["username"], "me", "{items}");
        assert_eq!(items[1]["account"]["username"], "someone", "{items}");
    }
}

/// What moved between two captures as an agent is handed it: each list's
/// rows with how many there are of each beside them (`answer::bounded_changes`),
/// all of them here, since none is past a page.
fn bounded(mut document: Value) -> Value {
    for list in document["lists"].as_array_mut().into_iter().flatten() {
        for key in ["gained", "lost", "renamed"] {
            let total = list[key].as_array().map_or(0, Vec::len);
            list[format!("{key}_count")] = json!(total);
        }
    }
    document
}

/// What a person is told beside a comparison is in the document too, on
/// both fronts: that it was compared from the oldest capture stored, for
/// want of one as old as asked (`oldest_instead`), and the one capture
/// there was nothing to compare with (`alone`).
#[tokio::test]
async fn a_comparison_from_the_oldest_capture_says_so_in_json() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let out = snob(tmp.path(), Some(&instagram), &["scan", "--format", "json"]);
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let both = async |client: &mut McpClient, args: &[&str], arguments: Value| {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[args, &["--format", "json"]].concat(),
        );
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = client.call("snob_changes", arguments).await;
        assert_eq!(answer["isError"], false, "{answer}");
        let told = answer["structuredContent"].clone();
        agree(
            "snob_changes",
            &bounded(json(&out)),
            exit_token(&out),
            &[],
            &told,
        );
        (stderr(&out), told)
    };

    // One capture of each list: nothing to compare, and none alone.
    let (said, told) = both(&mut client, &["changes"], json!({})).await;
    assert!(said.contains("nothing to compare"), "{said}");
    for list in told["lists"].as_array().unwrap() {
        assert_eq!(list["from"], Value::Null, "{told}");
        assert_eq!(list["alone"], Value::Null, "{told}");
        assert_eq!(list["oldest_instead"], Value::Null, "{told}");
    }

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["scan", "--refresh", "--format", "json"],
    );
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let (said, told) = both(
        &mut client,
        &["changes", "--since", "30d"],
        json!({ "since": "30d" }),
    )
    .await;
    assert!(
        said.contains("compared from the oldest one stored"),
        "{said}"
    );
    for list in told["lists"].as_array().unwrap() {
        assert_eq!(list["oldest_instead"], list["from"], "{told}");
        assert!(list["oldest_instead"]["id"].is_i64(), "{told}");
        assert_eq!(list["alone"], Value::Null, "{told}");
    }

    // Up to the oldest capture: there is none before it.
    let captures = client
        .call("snob_snapshots", json!({ "list": "followers" }))
        .await;
    let oldest = captures["structuredContent"]["items"]
        .as_array()
        .and_then(|items| items.last())
        .map(|capture| capture["id"].clone())
        .expect("a capture");
    let (said, told) = both(
        &mut client,
        &[
            "changes",
            "--list",
            "followers",
            "--to",
            &oldest.to_string(),
        ],
        json!({ "list": "followers", "to": oldest }),
    )
    .await;
    assert!(said.contains("no whole capture older"), "{said}");
    let alone = &told["lists"][0]["alone"];
    assert_eq!(alone["id"], oldest, "{told}");
    assert_eq!(alone["missing"], "earlier", "{told}");
    assert_eq!(told["lists"][0]["from"], Value::Null, "{told}");
}

/// CLI (`snob scans --format json`), MCP (`snob_scans`), and the engine scan
/// list that desktop's `ScansBackend::scans` reads (`actions::history::scans`
/// and `api::history::Scans`) return the exact same accounts, order, ownership,
/// and five counts on the same store.
#[tokio::test]
async fn cli_mcp_and_desktop_list_the_same_scans() {
    use crate::client::PK;
    use snob_engine::api::{Call, Document as _, Who};

    let tmp = tempfile::tempdir().unwrap();
    let instagram = knowing_someone().await;
    log_in(tmp.path(), &instagram);
    for args in [
        &["scan", "--format", "json"][..],
        &["scan", "SomeOne", "-y", "--format", "json"],
    ] {
        let out = snob(tmp.path(), Some(&instagram), args);
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    }

    let cli_out = snob(tmp.path(), Some(&instagram), &["scans", "--format", "json"]);
    assert_eq!(exit_token(&cli_out), "ok", "{}", stderr(&cli_out));
    let cli_items = json(&cli_out);

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let mcp_answer = client.call("snob_scans", json!({})).await;
    assert_eq!(mcp_answer["isError"], false, "{mcp_answer}");
    let mcp_items = mcp_answer["structuredContent"]["items"].clone();

    // What the desktop app's `ScansBackend::scans` reads (`history::scans`),
    // and the engine use case (`api::history::Scans`) that underpins CLI/MCP.
    let paths = snob_engine::runtime::paths::AppPaths::rooted_at(tmp.path());
    let secrets = snob_engine::runtime::secrets::SecretStore::new(paths.clone(), true)
        .with_service(&format!("snob-ig-test-parity-scans-{}", std::process::id()));
    let engine = snob_engine::Engine::open(snob_engine::EngineConfig {
        transport: snob_engine::Transport::Nothing,
        ..snob_engine::EngineConfig::new(paths.clone(), secrets)
    })
    .await
    .unwrap()
    .engine;
    let doc = engine
        .run::<snob_engine::api::history::Scans>(
            Call::quiet(Who::Active),
            snob_engine::api::history::scans::Request::default(),
        )
        .await
        .unwrap();
    let engine_items = doc.to_json();
    let desktop_rows = snob_engine::actions::history::scans(&paths.account(PK), PK).unwrap();

    assert_eq!(cli_items, mcp_items, "CLI and MCP scans match");
    assert_eq!(cli_items, engine_items, "CLI and engine Scans match");
    assert_eq!(
        desktop_rows.len(),
        cli_items.as_array().unwrap().len(),
        "desktop row count matches CLI/MCP"
    );
    for (row, item) in desktop_rows.iter().zip(cli_items.as_array().unwrap()) {
        assert_eq!(row.pk.get(), item["account"]["pk"].as_u64().unwrap());
        assert_eq!(
            row.username.as_deref(),
            item["account"]["username"].as_str()
        );
        assert_eq!(row.pk == PK, item["own"].as_bool().unwrap());
        assert_eq!(row.one_moment, item["one_moment"].as_bool().unwrap());
        let counts = row.counts.expect("both seeded accounts have a full scan");
        assert_eq!(
            counts.followers,
            item["followers"]["count"].as_u64().unwrap() as usize
        );
        assert_eq!(
            counts.following,
            item["following"]["count"].as_u64().unwrap() as usize
        );
        assert_eq!(
            counts.friends,
            item["counts"]["friends"].as_u64().unwrap() as usize
        );
        assert_eq!(
            counts.fans,
            item["counts"]["fans"].as_u64().unwrap() as usize
        );
        assert_eq!(
            counts.unfollowers,
            item["counts"]["unfollowers"].as_u64().unwrap() as usize
        );
    }
}
