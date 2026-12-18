//! `snob_scan` and the stored captures (`snob_snapshots`, `snob_changes`, `snob_scans`) on their use cases.

use serde_json::{Value, json};

use super::{EVERYTHING, call};
use crate::tools::case::Case;
use crate::tools::{Plan, Run, Spends, ToolAction, Unplannable, WAIT_SECONDS, prepare, recorded};

/// A call as the case it runs as, and its plan.
fn case(tool: &str, args: Value) -> (Box<dyn Case>, Plan) {
    let prepared = prepare(tool, args.as_object().unwrap(), EVERYTHING).unwrap();
    match prepared.action {
        ToolAction::Case(case) => (case, prepared.plan),
        other => panic!("{tool} is no use case: {other:?}"),
    }
}

/// What a yes to the call is bound to: its request, as JSON.
fn request(tool: &str, args: Value) -> Value {
    let bound: Value = serde_json::from_str(&case(tool, args).0.binding(tool, None)).unwrap();
    bound[2].clone()
}

fn refused(tool: &str, args: Value) -> bool {
    matches!(call(tool, args), Err(Unplannable::Invalid(_)))
}

/// The scan is a walk of two lists, so it runs as a job, the `scan`
/// command; **its plan carries no question**, which its use case asks, and
/// the yes it is given goes on the line as `-y`. Stored, it is read in the
/// call and sends nothing.
#[test]
fn a_scan_is_its_use_case_run_as_a_job_and_a_stored_one_is_read_in_the_call() {
    let (own, plan) = case("snob_scan", json!({}));
    assert_eq!(own.spec().name, "scan");
    assert_eq!(
        plan.args,
        [
            "scan",
            "--format",
            "json",
            "--no-interactive",
            "--no-progress"
        ]
    );
    assert!(plan.ask.is_none());
    assert_eq!(plan.spends, Spends::Reads);
    assert_eq!(plan.run, Run::Job { wait: WAIT_SECONDS });
    assert!(plan.page.is_none());

    let (_, mut other) = case(
        "snob_scan",
        json!({
            "account": "@someone", "max_pages": 3, "max_age": "12h", "wait_seconds": 5,
            "same_day": true, "hide": ["verified", "no_pfp"], "only": ["private"],
        }),
    );
    assert_eq!(
        other.args,
        [
            "scan",
            "someone",
            "--hide=verified,no-pfp",
            "--only=private",
            "--format",
            "json",
            "--no-interactive",
            "--no-progress",
            "--max-pages",
            "3",
            "--max-age=12h",
            "--same-day",
        ]
    );
    assert_eq!(other.run, Run::Job { wait: 5 });
    other.asking(&snob_engine::api::Question {
        text: "Read them?".into(),
        warning: None,
        about: snob_engine::api::About::Walk,
    });
    assert_eq!(other.args.last().map(String::as_str), Some("-y"));

    let asked = request(
        "snob_scan",
        json!({"account": "@someone", "mode": "refresh", "only": ["private"]}),
    );
    assert_eq!(asked["walk"]["target"], "someone");
    assert_eq!(asked["walk"]["refresh"], true);
    assert_eq!(asked["filter"]["only"], json!(["private"]));

    let (stored, plan) = case(
        "snob_scan",
        json!({"account": "x", "mode": "stored", "only": ["verified"]}),
    );
    assert_eq!(stored.spec().name, "stored_scan");
    assert!(plan.ask.is_none() && plan.args.is_empty());
    assert_eq!(plan.spends, Spends::Nothing);
    assert_eq!(plan.run, Run::Inline);
    let asked = request(
        "snob_scan",
        json!({"account": "x", "mode": "stored", "only": ["verified"]}),
    );
    assert_eq!(asked["target"], "x");
    assert_eq!(asked["filter"]["only"], json!(["verified"]));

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
        json!({"hide": "verified"}),
        json!({"only": ["--refresh"]}),
        json!({"mode": "stored", "max_pages": 2}),
        json!({"mode": "stored", "dry_run": true}),
        json!({"mode": "stored", "same_day": true}),
        json!({"dry_run": true, "hide": ["private"]}),
        json!({"account": "--refresh"}),
        json!({"wait_seconds": 51}),
    ] {
        assert!(refused("snob_scan", wrong.clone()), "{wrong}");
    }
}

/// The stored captures, what moved between two of them and the scans are
/// read in the call by their use cases: nothing sent, nothing asked.
#[test]
fn the_stored_history_is_read_by_its_use_cases_and_asks_nothing() {
    for (tool, args, name) in [
        (
            "snob_snapshots",
            json!({"account": "@someone", "list": "followers"}),
            "snapshots",
        ),
        (
            "snob_changes",
            json!({"account": "someone", "list": "following", "from": 12, "to": 31}),
            "changes",
        ),
        ("snob_changes", json!({"since": "7d"}), "changes"),
        ("snob_changes", json!({"since": "2026-11-01"}), "changes"),
        ("snob_changes", json!({"to": 3}), "changes"),
        ("snob_scans", json!({}), "scans"),
        ("snob_scans", json!({"offset": 200}), "scans"),
    ] {
        let (case, plan) = case(tool, args.clone());
        assert_eq!(case.spec().name, name, "{tool} {args}");
        assert!(plan.ask.is_none() && plan.args.is_empty(), "{tool} {args}");
        assert_eq!(plan.spends, Spends::Nothing, "{tool} {args}");
        assert_eq!(plan.run, Run::Inline, "{tool} {args}");
    }

    let captures = request(
        "snob_snapshots",
        json!({"account": "@someone", "list": "followers"}),
    );
    assert_eq!(captures, json!({"target": "someone", "list": "followers"}));
    assert_eq!(
        request("snob_snapshots", json!({})),
        json!({"target": null, "list": null})
    );

    let between = request(
        "snob_changes",
        json!({"account": "someone", "list": "following", "from": 12, "to": 31}),
    );
    assert_eq!(between["target"], "someone");
    assert_eq!(between["list"], "following");
    assert_eq!(between["pick"], json!({"Between": {"from": 12, "to": 31}}));
    assert_eq!(
        request("snob_changes", json!({"to": 3}))["pick"],
        json!({"UpTo": 3})
    );
    assert_eq!(request("snob_changes", json!({}))["pick"], "Newest");
    let since = request("snob_changes", json!({"since": "7d"}));
    let at = since["pick"]["Since"].as_i64().expect("a moment");
    let week = 7 * 24 * 3600;
    assert!(
        (snob_core::clock::now().get() - at - week).abs() < 60,
        "{since}"
    );
    let dated = request("snob_changes", json!({"since": "2026-11-01"}));
    assert!(dated["pick"]["Since"].is_i64(), "{dated}");

    // The scans are paged from where the first page's read is held.
    let (first, _) = case("snob_scans", json!({}));
    let (later, plan) = case("snob_scans", json!({"offset": 200}));
    assert_eq!(plan.page.unwrap().offset, 200);
    assert_eq!(
        later.page_key("snob_scans", None),
        first.page_key("snob_scans", None),
        "held under the first read"
    );

    for wrong in [
        json!({"since": "--offline"}),
        json!({"since": "7d", "from": 3}),
        json!({"from": 0}),
        json!({"list": "fans"}),
        json!({"since": 7}),
    ] {
        assert!(refused("snob_changes", wrong.clone()), "{wrong}");
    }
    assert!(refused("snob_snapshots", json!({"list": "unfollowers"})));
    for wrong in [
        json!({"account": "someone"}),
        json!({"offset": -1}),
        json!({"offset": "--offline"}),
    ] {
        assert!(refused("snob_scans", wrong.clone()), "{wrong}");
    }
}

/// A scan the app started (`jobs::scan::ScanJob`) is the job an agent's
/// `snob_scan` of the same account is handed, however each front words the
/// walk and gives its yes; a scan of another account is refused beside it.
#[test]
fn a_desktop_scan_is_handed_back_to_an_mcp_scan_of_the_same_account() {
    use snob_engine::jobs::{self, Found, Job, SCHEMA, Seen, Status, line, scan};

    let running = |command: Vec<String>| {
        let id = jobs::id::new(1).unwrap();
        Seen {
            id: id.clone(),
            dir: std::path::PathBuf::new(),
            job: Some(Job {
                schema: SCHEMA,
                id: id.to_string(),
                created_at: 1,
                viewer_pk: snob_core::Pk::new(42),
                tool: None,
                arguments: Value::Null,
                argv: command,
                globals: Vec::new(),
                estimate: None,
                detached: None,
                started_by: Some("snob app".into()),
                max_wait_seconds: None,
            }),
            state: None,
            held: true,
            stop_asked: false,
            status: Status::Running,
        }
    };
    // What `__job start` is handed after `--`, as the agent's call starts it.
    let mcp = |args: Value| {
        let (_, mut plan) = case("snob_scan", args.clone());
        if args.get("account").is_some() {
            plan.asking(&snob_engine::api::Question {
                text: "Read them?".into(),
                warning: None,
                about: snob_engine::api::About::Walk,
            });
        }
        let started = plan
            .start_line(
                "snob_scan",
                args.as_object().unwrap(),
                Some("Claude Code 2.1"),
                Some(&crate::tools::Confirmed {
                    via: crate::args::ConfirmedVia::Elicitation,
                    client: Some("Claude Code 2.1"),
                    agent: None,
                }),
            )
            .unwrap();
        let after = started.iter().position(|arg| arg == "--").unwrap();
        line::read(&started[after + 1..]).unwrap()
    };

    for (target, args) in [
        (None, json!({})),
        (Some("someone"), json!({"account": "@Someone"})),
    ] {
        let desktop = scan::ScanJob {
            target: target.map(str::to_string),
        };
        let jobs = [running(desktop.command())];
        let id = jobs[0].id.clone();
        assert_eq!(
            jobs::vet(&jobs, &mcp(args.clone()), 2).unwrap(),
            Found::Reuse(id),
            "{args}"
        );
        // Asked ahead of the yes, the same walk is the same job.
        let (_, plan) = case("snob_scan", args.clone());
        let ahead = line::read(&plan.args).unwrap();
        assert!(matches!(jobs::vet(&jobs, &ahead, 2), Ok(Found::Reuse(_))));
    }

    let desktop = [running(scan::ScanJob { target: None }.command())];
    for other in [
        json!({"account": "another"}),
        json!({"mode": "refresh"}),
        json!({"only": ["private"]}),
    ] {
        let refused = jobs::vet(&desktop, &mcp(other.clone()), 2).unwrap_err();
        let reason = refused
            .downcast_ref::<snob_engine::foundations::exit::ExitError>()
            .and_then(snob_engine::foundations::exit::ExitError::reason);
        assert_eq!(reason, Some("too_many_jobs"), "{other}");
    }
}
