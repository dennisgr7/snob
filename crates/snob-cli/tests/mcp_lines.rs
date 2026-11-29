//! Every background-job command line `snob mcp` builds for a child (`snob
//! __job start ... -- <walk>`) is one the command line takes: built by the
//! server's own job planner (`snob_mcp::tools::job_plan`), parsed by clap's
//! grammar here, where the dependency points down.

#![cfg(feature = "mcp")]

use clap::Parser as _;
use serde_json::{Value, json};
use snob_cli::cli::Cli;
use snob_mcp::args::ConfirmedVia;
use snob_mcp::tools::{Confirmed, Offer, Plan, job_plan};

const EVERYTHING: Offer<'static> = Offer {
    writes: true,
    writes_a_day: 10,
    downloads: Some("/srv/snob downloads"),
    accounts: true,
    pinned: None,
};

const BY_CHAT: Confirmed<'static> = Confirmed {
    via: ConfirmedVia::Chat,
    client: Some("client 1"),
    writes_a_day: 10,
};

fn planned_job(tool: &str, args: Value) -> Plan {
    job_plan(tool, args.as_object().unwrap(), EVERYTHING)
        .unwrap()
        .unwrap_or_else(|| panic!("{tool} {args} should plan a background job"))
}

/// A list's walk once its use case has asked for a yes (`Plan::asking`):
/// the plan a yes is given to, whose line carries it.
fn asked(tool: &str, args: Value) -> Plan {
    let mut walk = planned_job(tool, args);
    walk.asking(&snob_engine::api::Question {
        text: "Read it?".into(),
        warning: None,
        about: snob_engine::api::About::Walk,
    });
    walk
}

#[track_caller]
fn taken(line: impl IntoIterator<Item = String>) {
    let parsed = Cli::try_parse_from(std::iter::once("snob".to_string()).chain(line));
    assert!(parsed.is_ok(), "{parsed:?}");
}

#[test]
fn inline_calls_plan_no_background_job_command_line() {
    for (tool, args) in [
        ("snob_follow", json!({"account": "someone"})),
        ("snob_like", json!({"reel": "DAbCdEfGhIj"})),
        ("snob_profile", json!({"account": "someone"})),
        ("snob_pfp", json!({"account": "someone"})),
        ("snob_post", json!({"link": "DTYHCKvDNxy"})),
        ("snob_posts", json!({"account": "someone"})),
        ("snob_stories", json!({"account": "someone"})),
        ("snob_highlights", json!({"account": "someone"})),
        ("snob_post_likers", json!({"link": "DTYHCKvDNxy"})),
        ("snob_whoami", json!({})),
        ("snob_status", json!({})),
        ("snob_logout", json!({"account": "other"})),
        ("snob_jobs", json!({})),
        ("snob_list", json!({"list": "fans", "mode": "stored"})),
        ("snob_list", json!({"list": "fans", "dry_run": true})),
        ("snob_list", json!({"list": "fans", "offset": 200})),
        ("snob_scan", json!({"mode": "stored"})),
        ("snob_scan", json!({"dry_run": true})),
    ] {
        assert!(
            job_plan(tool, args.as_object().unwrap(), EVERYTHING)
                .unwrap()
                .is_none(),
            "{tool} {args} should run inline"
        );
    }
}

#[test]
fn a_job_that_names_its_account_is_a_line_the_command_line_takes() {
    let args = json!({"list": "followers", "account": "someone", "as_account": "43"});
    let walk = asked("snob_list", args.clone());
    let start = walk
        .start_line("snob_list", args.as_object().unwrap(), None, Some(&BY_CHAT))
        .unwrap();
    taken(walk.globals().into_iter().chain(start));
}

#[test]
fn a_scan_and_a_list_walk_are_job_lines_the_command_line_takes() {
    for (tool, args) in [
        (
            "snob_scan",
            json!({"account": "someone", "max_age": "6h", "max_pages": 3}),
        ),
        ("snob_scan", json!({})),
        (
            "snob_scan",
            json!({"account": "@someone", "mode": "refresh", "same_day": true}),
        ),
        (
            "snob_scan",
            json!({"hide": ["verified", "no_pfp"], "only": ["private"]}),
        ),
        ("snob_list", json!({"list": "fans", "max_age": "6h"})),
        (
            "snob_list",
            json!({"list": "unfollowers", "account": "someone", "mode": "refresh"}),
        ),
        (
            "snob_list",
            json!({"list": "followers", "account": "someone", "same_day": true, "limit": 50}),
        ),
    ] {
        // A list's question is its use case's to ask, once the call is
        // made: its walk is a line the command line takes with the yes and
        // without it.
        if tool == "snob_list" {
            let walk = planned_job(tool, args.clone());
            assert!(walk.ask.is_none(), "{tool} {args}");
            let line = walk
                .start_line(tool, args.as_object().unwrap(), Some("client 1"), None)
                .unwrap();
            taken(walk.globals().into_iter().chain(line));
        }
        let walk = match tool {
            "snob_list" => asked(tool, args.clone()),
            _ => planned_job(tool, args.clone()),
        };
        // A yes is only given to a call that asked.
        let yes = walk.ask.is_some().then_some(&BY_CHAT);
        let line = walk
            .start_line(tool, args.as_object().unwrap(), Some("client 1"), yes)
            .unwrap();
        taken(walk.globals().into_iter().chain(line.iter().cloned()));
        let after = line.iter().position(|arg| arg == "--").unwrap();
        let checked = snob_cli::jobs::argv::check(&line[after + 1..]);
        assert!(checked.is_ok(), "{tool} {args}: {:?}", checked.err());
        // And the engine's clap-free reader reads it as the check does.
        assert_eq!(
            snob_engine::automation::jobs::line::read(&line[after + 1..]),
            snob_cli::jobs::argv::walk_of(&line[after + 1..]),
            "{tool} {args}"
        );
    }
}

#[test]
fn a_filtered_list_job_is_a_line_the_command_line_takes() {
    let filtered = json!({
        "list": "fans",
        "account": "x",
        "hide": ["verified", "no_pfp"],
        "only": ["private"],
    });
    let walk = asked("snob_list", filtered.clone());
    let line = walk
        .start_line(
            "snob_list",
            filtered.as_object().unwrap(),
            None,
            Some(&BY_CHAT),
        )
        .unwrap();
    taken(line.iter().cloned());
    let after = line.iter().position(|arg| arg == "--").unwrap();
    assert!(snob_cli::jobs::argv::check(&line[after + 1..]).is_ok());
}

#[test]
fn what_a_job_is_started_with_is_a_command_a_job_may_run() {
    let arguments = json!({"list": "fans", "account": "x", "wait_seconds": 45, "offset": 0});
    let walk = asked("snob_list", arguments.clone());
    let line = walk
        .start_line(
            "snob_list",
            arguments.as_object().unwrap(),
            Some("client 1"),
            Some(&BY_CHAT),
        )
        .unwrap();
    taken(line.iter().cloned());
    let after = line.iter().position(|arg| arg == "--").unwrap();
    assert!(snob_cli::jobs::argv::check(&line[after + 1..]).is_ok());
}
