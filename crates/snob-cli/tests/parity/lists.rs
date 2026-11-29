//! A list, a stored list and a dry run of each kind, against `snob_list`.
//!
//! Also the shapes the other files of lists use: a list's page
//! ([`page`]), its `served` as an agent is told it ([`told_served`],
//! [`as_told`]) and the moments two walks read their lists at ([`untimed`]).

use serde_json::{Value, json};

use crate::client::{
    Jobs, McpClient, Row, agree, exit_token, fake_instagram, json, log_in, snob, stderr,
};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[Row {
    tool: "snob_list",
    at: "/job_id",
    why: "an agent's walk runs as a job, which its answer names; the command line walks in \
          its own process",
}];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

const KINDS: [&str; 5] = ["followers", "following", "unfollowers", "fans", "friends"];

/// The lists `kind` walks, in the order it walks and prices them: a
/// crossing's list crossed against first (`Crossing::walk_order`).
fn walk_order(kind: &str) -> Vec<&'static str> {
    match kind {
        "followers" => vec!["followers"],
        "following" => vec!["following"],
        "unfollowers" => vec!["followers", "following"],
        "fans" | "friends" => vec!["following", "followers"],
        other => panic!("not a list: {other}"),
    }
}

/// A list's accounts as one page of a list call hands them back: every one,
/// since none of these lists is longer than a page.
pub fn page(items: &Value) -> Value {
    let count = items.as_array().map_or(0, Vec::len);
    json!({
        "total": count,
        "count": count,
        "offset": 0,
        "items": items,
        "next_offset": null,
    })
}

/// The `served` lines a run under `--progress-json` wrote on standard error.
pub fn served_lines(err: &str) -> Vec<Value> {
    err.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|line| line.get("progress").cloned())
        .filter(|said| said["event"] == "served")
        .collect()
}

/// `served` lines as an agent is told them (`answer::told_served`): where
/// each list came from and when, and for one not read whole why it stopped
/// and how many it read of how many.
pub fn told_served(served: &[Value]) -> Vec<Value> {
    served
        .iter()
        .map(|said| {
            let mut told = json!({
                "list": said["list"],
                "from": said["from"],
                "taken_at": said["taken_at"],
            });
            if said["own_changes"].is_u64() {
                told["own_changes"] = said["own_changes"].clone();
            }
            if let Some(reason) = said["reason"].as_str().filter(|r| *r != "completed") {
                told["stopped"] = json!(reason);
                told["read"] = said.get("accounts").cloned().unwrap_or(Value::Null);
                told["of"] = said.get("of").cloned().unwrap_or(Value::Null);
                if said["limited"] == true {
                    told["limited"] = json!(true);
                }
            }
            told
        })
        .collect()
}

/// `body` with what a run said of where its lists came from (its `served`
/// lines) beside it, as a list or a scan is handed to an agent: `served`,
/// `complete: false` when one stopped short, and the moment a cooldown lifts
/// when one served it.
pub fn as_told(mut body: Value, served: &[Value]) -> Value {
    let told = told_served(served);
    if told.is_empty() {
        return body;
    }
    if told.iter().any(|told| told.get("stopped").is_some()) {
        body["complete"] = json!(false);
    }
    if let Some(lifts) = served.iter().find(|said| said["cooldown_until"].is_i64()) {
        body["cooldown_until"] = lifts["cooldown_until"].clone();
    }
    body["served"] = Value::Array(told);
    body
}

/// `value` with every `taken_at` null, once it is a moment: two walks of the
/// same list, one by each front, read it a second or so apart.
pub fn untimed(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                if key == "taken_at" && field.is_i64() {
                    *field = Value::Null;
                } else {
                    untimed(field);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(untimed),
        _ => {}
    }
}

/// The command's accounts and the agent's page of them agree, and so does
/// what each said of where the lists came from, for a walk of each kind
/// and then for what it stored.
#[tokio::test]
async fn a_walked_and_a_stored_list_agree_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    for kind in ["followers", "fans"] {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[kind, "--refresh", "--format", "json", "--progress-json"],
        );
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = client
            .call("snob_list", json!({ "list": kind, "mode": "refresh" }))
            .await;
        assert_eq!(answer["isError"], false, "{answer}");
        let mut expected = as_told(page(&json(&out)), &served_lines(&stderr(&out)));
        let mut told = answer["structuredContent"].clone();
        untimed(&mut expected);
        untimed(&mut told);
        assert_eq!(told["served"][0]["from"], "walked", "{told}");
        agree("snob_list", &expected, exit_token(&out), &[], &told);

        let out = snob(
            tmp.path(),
            Some(&instagram),
            &[kind, "--offline", "--format", "json", "--progress-json"],
        );
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = client
            .call("snob_list", json!({ "list": kind, "mode": "stored" }))
            .await;
        assert_eq!(answer["isError"], false, "{answer}");
        let told = &answer["structuredContent"];
        assert_eq!(told["served"][0]["from"], "stored", "{told}");
        agree(
            "snob_list",
            &as_told(page(&json(&out)), &served_lines(&stderr(&out))),
            exit_token(&out),
            &[],
            told,
        );
    }
}

/// A dry run of each kind is one estimate on both fronts, its lists in the
/// order they would be walked, before anything is stored, once something
/// is, for another account, and in a cooldown, where both exit 5.
#[tokio::test]
async fn a_dry_run_of_each_kind_is_one_estimate_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let dry_runs = async |client: &mut McpClient, target: Option<&str>| {
        for kind in KINDS {
            let mut args = vec![kind, "--dry-run", "--format", "json"];
            args.extend(target);
            let mut arguments = json!({ "list": kind, "dry_run": true });
            if let Some(target) = target {
                arguments["account"] = json!(target);
            }
            let (cli, exit, answer) = crate::status::settled(
                tmp.path(),
                &instagram,
                &args,
                client,
                "snob_list",
                arguments,
            )
            .await;
            assert_eq!(answer["isError"], false, "{kind}: {answer}");
            for told in [&cli, &answer["structuredContent"]] {
                let order: Vec<&str> = told["lists"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|list| list["list"].as_str())
                    .collect();
                assert_eq!(order, walk_order(kind), "{kind}: {told}");
            }
            agree("snob_list", &cli, exit, &[], &answer["structuredContent"]);
        }
    };

    dry_runs(&mut client, None).await;
    let out = snob(tmp.path(), Some(&instagram), &["scan", "--format", "json"]);
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    dry_runs(&mut client, None).await;
    dry_runs(&mut client, Some("someone")).await;

    let paths =
        snob_engine::runtime::paths::AppPaths::rooted_at(tmp.path()).account(crate::client::PK);
    snob_engine::runtime::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();
    dry_runs(&mut client, None).await;
}

/// Another account's list needs a yes on both fronts, asked before the
/// account is resolved: the command, with no terminal and no `-y`, is exit
/// 130 with reason `consent_required`, an agent is asked in the chat, and
/// **neither sends a request**. With the yes both read the same list. An
/// agent's walk past the day's accounts is asked about too, for its own
/// list, and its own list read within the day is not.
#[tokio::test]
async fn another_accounts_list_is_asked_for_on_both_fronts_before_anything_is_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let before = instagram.received_requests().await.unwrap().len();

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["followers", "someone", "--format", "json"],
    );
    assert_eq!(exit_token(&out), "interrupted", "{}", stderr(&out));
    let said = stderr(&out);
    let error: Value = serde_json::from_str(said.trim().lines().last().unwrap_or_default())
        .unwrap_or_else(|e| panic!("no error object ({e}): {said}"));
    assert_eq!(error["error"]["reason"], "consent_required", "{error}");
    assert!(out.stdout.is_empty(), "{out:?}");

    let arguments = json!({ "list": "followers", "account": "someone", "mode": "refresh" });
    let asking = client.call("snob_list", arguments.clone()).await;
    let asked = asking["structuredContent"].clone();
    assert_eq!(asked["status"], "confirmation_required", "{asking}");
    assert!(
        asked["question"]
            .as_str()
            .is_some_and(|text| text.starts_with("Read @someone's followers list")),
        "{asking}"
    );
    let past_the_day = client
        .call(
            "snob_list",
            json!({ "list": "followers", "same_day": true }),
        )
        .await;
    let question = &past_the_day["structuredContent"]["question"];
    assert!(
        question
            .as_str()
            .is_some_and(|text| text.starts_with("Read your followers list")
                && text.contains("past today's budget")),
        "{past_the_day}"
    );
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "a question sent a request"
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &[
            "followers",
            "someone",
            "-y",
            "--refresh",
            "--format",
            "json",
            "--progress-json",
        ],
    );
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let mut yes = arguments;
    yes["confirmation"] = asked["confirmation"].clone();
    let answer = client.call("snob_list", yes).await;
    assert_eq!(answer["isError"], false, "{answer}");
    let mut expected = as_told(page(&json(&out)), &served_lines(&stderr(&out)));
    let mut told = answer["structuredContent"].clone();
    untimed(&mut expected);
    untimed(&mut told);
    agree("snob_list", &expected, exit_token(&out), &[], &told);

    let own = client
        .call("snob_list", json!({ "list": "following" }))
        .await;
    assert_eq!(own["isError"], false, "{own}");
    assert!(own["structuredContent"]["items"].is_array(), "{own}");
}
