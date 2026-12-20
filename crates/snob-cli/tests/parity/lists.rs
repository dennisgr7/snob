use serde_json::{Value, json};

use crate::client::{
    Jobs, McpClient, Row, agree, exit_token, fake_instagram, json, log_in, snob, stderr,
};

pub const DIFFERS: &[Row] = &[Row {
    tool: "snob_list",
    at: "/job_id",
    why: "an agent's walk runs as a job, which its answer names; the command line walks in \
          its own process",
}];

pub const KNOWN_DIVERGENCE: &[Row] = &[];

const KINDS: [&str; 5] = ["followers", "following", "unfollowers", "fans", "friends"];

fn walk_order(kind: &str) -> Vec<&'static str> {
    match kind {
        "followers" => vec!["followers"],
        "following" => vec!["following"],
        "unfollowers" => vec!["followers", "following"],
        "fans" | "friends" => vec!["following", "followers"],
        other => panic!("not a list: {other}"),
    }
}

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

pub fn served_lines(err: &str) -> Vec<Value> {
    err.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|line| line.get("progress").cloned())
        .filter(|said| said["event"] == "served")
        .collect()
}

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
        snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(crate::client::PK);
    snob_engine::session::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();
    dry_runs(&mut client, None).await;
}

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
