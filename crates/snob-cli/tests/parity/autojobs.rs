//! `jobs` and the automations, against `snob_job`, `snob_jobs`,
//! `snob_job_cancel`, `snob_automations` and `snob_automation_run`.

use serde_json::{Value, json};
use snob_core::automation::{Account, Automation, Read, Step};

use crate::client::{
    Jobs, McpClient, PK, Row, agree, exit_token, fake_instagram, json, log_in, snob, stderr,
};
use crate::lists::{as_told, page};
use crate::status::settled;

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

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

/// A finished job as `snob_job` hands it back: the walk's answer, as the
/// call that started it would have been answered, with the job's id
/// (`job::finished_of`, `answer::from_walk`).
fn as_answered(job: &Value) -> Value {
    let output = job["finished"]["output"].clone();
    let mut body = if job["tool"] == "snob_list" {
        page(&output)
    } else {
        output
    };
    body["job_id"] = job["job_id"].clone();
    let served = job["finished"]["served"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    as_told(body, &served)
}

/// How a job stands as `snob_job_cancel` tells it (`job::standing`): what
/// tells it apart and how far it went, and whether it is done.
fn standing(job: &Value) -> Value {
    let mut body = json!({ "done": !matches!(job["status"].as_str(), Some("queued" | "running")) });
    for key in [
        "status",
        "job_id",
        "command",
        "account",
        "created_at",
        "stop_asked",
        "progress",
        "eta_seconds",
        "detached",
        "started_by",
    ] {
        body[key] = job.get(key).cloned().unwrap_or(Value::Null);
    }
    body
}

/// The jobs an agent started, listed, shown and canceled, are one document
/// on both fronts: the listing as it is, a finished one as the walk's
/// answer, and a cancel as how the job stands; an id with no job is refused
/// in the same words.
#[tokio::test]
async fn the_jobs_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let _jobs = Jobs {
        root: tmp.path(),
        instagram: &instagram,
    };
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    for (tool, arguments) in [
        ("snob_scan", json!({ "mode": "refresh" })),
        ("snob_list", json!({ "list": "fans", "mode": "refresh" })),
    ] {
        let answer = client.call(tool, arguments).await;
        assert!(
            answer["structuredContent"]["job_id"].is_string(),
            "{answer}"
        );
    }

    for (args, arguments) in [
        (&["jobs", "list", "--json"][..], json!({})),
        (&["jobs", "list", "--all", "--json"], json!({ "all": true })),
    ] {
        let (cli, exit, answer) = settled(
            tmp.path(),
            &instagram,
            args,
            &mut client,
            "snob_jobs",
            arguments,
        )
        .await;
        agree("snob_jobs", &cli, exit, &[], &answer["structuredContent"]);
    }

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["jobs", "list", "--all", "--json"],
    );
    let listed = json(&out)["jobs"].as_array().cloned().unwrap_or_default();
    assert_eq!(listed.len(), 2, "{listed:?}");
    for job in listed {
        let id = job["job_id"].as_str().unwrap();
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &["jobs", "show", id, "--json"],
        );
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = client.call("snob_job", json!({ "job_id": id })).await;
        assert_eq!(answer["isError"], false, "{answer}");
        agree(
            "snob_job",
            &as_answered(&json(&out)),
            exit_token(&out),
            &[],
            &answer["structuredContent"],
        );

        let out = snob(
            tmp.path(),
            Some(&instagram),
            &["jobs", "cancel", id, "--json"],
        );
        assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
        let answer = client
            .call("snob_job_cancel", json!({ "job_id": id }))
            .await;
        assert_eq!(answer["isError"], false, "{answer}");
        agree(
            "snob_job_cancel",
            &standing(&json(&out)),
            exit_token(&out),
            &[],
            &answer["structuredContent"],
        );
    }

    let none = "j01M8J0AZBDAVSGDT3M3VEFJXA3";
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["jobs", "show", none, "--json"],
    );
    let printed: Value =
        serde_json::from_str(stderr(&out).lines().last().unwrap_or_default()).unwrap();
    let answer = client.call("snob_job", json!({ "job_id": none })).await;
    let told = &answer["structuredContent"];
    assert_eq!(told["exit"], exit_token(&out), "{answer}");
    assert_eq!(told["error"]["reason"], "no_such_job", "{answer}");
    assert_eq!(
        told["error"]["message"], printed["error"]["message"],
        "{answer}"
    );
}

/// Whether any run of an automation was started here: each start writes
/// to this log as it spawns the run, before the run writes anything else.
fn anything_started(paths: &snob_engine::local::paths::AppPaths) -> bool {
    paths
        .data_dir()
        .join("logs")
        .join("automations.log")
        .exists()
}

/// The app's "Run now", as its engine backend calls it: the use case on an
/// engine of the same directory, as the account in use (`run_automation`).
async fn run_now_as_the_app(root: &std::path::Path, id: &str) -> Result<(), String> {
    use snob_engine::api::{self, Call, Who};
    let paths = snob_engine::local::paths::AppPaths::rooted_at(root);
    let secrets = snob_engine::local::secrets::SecretStore::new(paths.clone(), true).with_service(
        &format!("snob-ig-test-parity-autojobs-{}", std::process::id()),
    );
    let engine = snob_engine::Engine::open(snob_engine::EngineConfig {
        transport: snob_engine::Transport::Nothing,
        ..snob_engine::EngineConfig::new(paths, secrets)
    })
    .await
    .unwrap()
    .engine;
    engine
        .run::<api::automations::AutomationStart>(
            Call::quiet(Who::Active),
            api::automations::start::Request {
                id: id.into(),
                flags: Vec::new(),
            },
        )
        .await
        .map(drop)
        .map_err(|refused| refused.doc.message.clone())
}

/// An automation that cannot run, and one there is none of, are refused by
/// `watch start`, by `snob_automation_run` and by the app's "Run now" in the
/// same words and with the same exit, **the agent's before the person is
/// asked**, and no run of either begins. The app's own backends are held
/// to the same refusal in apps/desktop (`tests/engine.rs`, the scripted
/// one in `tests/app/automation_flow.rs`).
#[tokio::test]
async fn an_automation_that_cannot_run_is_refused_on_every_front() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let mut idle = Automation::new("abcd0000", "Nothing to do");
    idle.insert(Step::Manual {}, (0, 0));
    snob_engine::fixtures::save_automation_file(&paths, &idle).unwrap();
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    for id in ["abcd0000", "gone"] {
        let out = snob(
            tmp.path(),
            Some(&instagram),
            &["watch", "start", id, "--json"],
        );
        let printed: Value =
            serde_json::from_str(stderr(&out).lines().last().unwrap_or_default()).unwrap();
        let answer = client
            .call("snob_automation_run", json!({ "id": id }))
            .await;
        let told = &answer["structuredContent"];
        assert_ne!(told["status"], "confirmation_required", "{answer}");
        assert_eq!(answer["isError"], true, "{answer}");
        assert_eq!(told["exit"], exit_token(&out), "{answer}");
        assert_eq!(
            told["error"]["message"], printed["error"]["message"],
            "{answer}"
        );
        let said = printed["error"]["message"].as_str().unwrap_or_default();
        assert!(
            said.contains("cannot run") || said.contains("there is no automation"),
            "{said}"
        );
        assert_eq!(
            run_now_as_the_app(tmp.path(), id).await,
            Err(said.to_string())
        );
    }
    assert!(!anything_started(&paths), "nothing was started");
}

/// **Several accounts signed in and none active, the automations are still
/// listed** on both fronts, as one document, as `watch automations` always
/// listed them; a run, which acts as an account, is refused on every front
/// in the words `watch once` itself refuses with, and none is started.
#[tokio::test]
async fn the_automations_are_listed_with_no_account_chosen_and_a_run_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let registry = paths.registry_file();
    let kept = std::fs::read_to_string(&registry).unwrap();
    let mut unchosen: String = kept
        .lines()
        .filter(|line| !line.starts_with("active"))
        .map(|line| format!("{line}\n"))
        .collect();
    unchosen.push_str("\n[[account]]\npk = 43\nusername = \"other\"\nadded_at = 1\n");
    std::fs::write(&registry, unchosen).unwrap();
    let mut by_hand = Automation::new("abcd5678", "Fans, by hand");
    let trigger = by_hand.insert(Step::Manual {}, (0, 0));
    let action = by_hand.insert(
        Step::Read {
            account: Some(Account::own(Some(PK))),
            what: Read::Fans,
            changes: None,
        },
        (300, 0),
    );
    by_hand.connect(trigger, action).unwrap();
    snob_engine::fixtures::save_automation_file(&paths, &by_hand).unwrap();
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let (cli, exit, answer) = settled(
        tmp.path(),
        &instagram,
        &["watch", "automations", "--json"],
        &mut client,
        "snob_automations",
        json!({}),
    )
    .await;
    assert_eq!(exit, "ok");
    assert_eq!(
        cli["automations"].as_array().map(Vec::len),
        Some(1),
        "{cli}"
    );
    agree(
        "snob_automations",
        &cli,
        exit,
        &[],
        &answer["structuredContent"],
    );

    let once = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "once", "--automation", "abcd5678", "--json"],
    );
    let refused: Value =
        serde_json::from_str(stderr(&once).lines().last().unwrap_or_default()).unwrap();
    let said = refused["error"]["message"].as_str().unwrap_or_default();
    assert!(said.contains("none is active"), "{}", stderr(&once));
    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "start", "abcd5678", "--json"],
    );
    let printed: Value =
        serde_json::from_str(stderr(&out).lines().last().unwrap_or_default()).unwrap();
    assert_eq!(exit_token(&out), exit_token(&once), "{}", stderr(&out));
    assert_eq!(printed["error"]["message"], said);
    let answer = client
        .call("snob_automation_run", json!({ "id": "abcd5678" }))
        .await;
    let told = &answer["structuredContent"];
    assert_ne!(told["status"], "confirmation_required", "{answer}");
    assert_eq!(told["exit"], exit_token(&out), "{answer}");
    assert_eq!(told["error"]["message"], said, "{answer}");
    assert_eq!(
        run_now_as_the_app(tmp.path(), "abcd5678").await,
        Err(said.to_string())
    );
    assert!(!anything_started(&paths), "nothing was started");
}

/// The automations, `watch.toml`'s and the app's, one that cannot run
/// among them, are one document on both fronts before and after a run each
/// front started; a start says the same, and one that cannot run is refused
/// in the same words, starting nothing.
#[tokio::test]
async fn the_automations_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    log_in(tmp.path(), &instagram);
    let config = tmp.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("watch.toml"),
        "schema = 2\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\n",
    )
    .unwrap();
    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path());
    let mut by_hand = Automation::new("abcd5678", "Fans, by hand");
    let trigger = by_hand.insert(Step::Manual {}, (0, 0));
    let action = by_hand.insert(
        Step::Read {
            account: Some(Account::own(Some(PK))),
            what: Read::Fans,
            changes: None,
        },
        (300, 0),
    );
    by_hand.connect(trigger, action).unwrap();
    snob_engine::fixtures::save_automation_file(&paths, &by_hand).unwrap();
    let mut idle = Automation::new("abcd0000", "Nothing to do");
    idle.insert(Step::Manual {}, (0, 0));
    snob_engine::fixtures::save_automation_file(&paths, &idle).unwrap();
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;

    let listed = async |client: &mut McpClient| {
        let (cli, exit, answer) = settled(
            tmp.path(),
            &instagram,
            &["watch", "automations", "--json"],
            client,
            "snob_automations",
            json!({}),
        )
        .await;
        agree(
            "snob_automations",
            &cli,
            exit,
            &[],
            &answer["structuredContent"],
        );
        cli
    };
    let before = listed(&mut client).await;
    assert_eq!(before["automations"].as_array().map(Vec::len), Some(3));

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "start", "abcd5678", "--json"],
    );
    assert_eq!(exit_token(&out), "ok", "{}", stderr(&out));
    let answer = answered(
        &mut client,
        "snob_automation_run",
        json!({ "id": "abcd5678" }),
    )
    .await;
    assert_eq!(answer["isError"], false, "{answer}");
    agree(
        "snob_automation_run",
        &json(&out),
        exit_token(&out),
        &[],
        &answer["structuredContent"],
    );

    let out = snob(
        tmp.path(),
        Some(&instagram),
        &["watch", "start", "abcd0000", "--json"],
    );
    let printed: Value =
        serde_json::from_str(stderr(&out).lines().last().unwrap_or_default()).unwrap();
    let answer = answered(
        &mut client,
        "snob_automation_run",
        json!({ "id": "abcd0000" }),
    )
    .await;
    let told = &answer["structuredContent"];
    assert_eq!(told["exit"], exit_token(&out), "{answer}");
    assert_eq!(
        told["error"]["message"], printed["error"]["message"],
        "{answer}"
    );
    assert!(anything_started(&paths), "what tells a start apart");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let runs = snob_engine::automation::automations::runs(
            &paths,
            "abcd5678",
            10,
            snob_core::clock::now(),
        )
        .unwrap();
        if runs.len() == 2 && runs.iter().all(|run| !run.running) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{runs:?}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let after = listed(&mut client).await;
    let idle = after["automations"]
        .as_array()
        .and_then(|all| all.iter().find(|one| one["id"] == "abcd0000"))
        .unwrap();
    assert_eq!(idle["runs"], json!([]), "nothing was started: {after}");
}
