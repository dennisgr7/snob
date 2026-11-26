//! Every command line `snob mcp` builds for a child is one the command line
//! takes: built by the server's own planner (`snob_mcp::tools::plan`), parsed
//! by clap's grammar here, where the dependency points down.

#![cfg(feature = "mcp")]

use clap::Parser as _;
use serde_json::{Value, json};
use snob_cli::cli::Cli;
use snob_mcp::args::ConfirmedVia;
use snob_mcp::tools::{Confirmed, Offer, Plan, plan};

const EVERYTHING: Offer<'static> = Offer {
    writes: true,
    downloads: Some("/srv/snob downloads"),
    accounts: true,
    pinned: None,
};

const BY_CHAT: Confirmed<'static> = Confirmed {
    via: ConfirmedVia::Chat,
    client: Some("client 1"),
    writes_a_day: 10,
};

fn planned(tool: &str, args: Value) -> Plan {
    plan(tool, args.as_object().unwrap(), EVERYTHING).unwrap()
}

#[track_caller]
fn taken(line: impl IntoIterator<Item = String>) {
    let parsed = Cli::try_parse_from(std::iter::once("snob".to_string()).chain(line));
    assert!(parsed.is_ok(), "{parsed:?}");
}

#[test]
fn a_call_that_names_its_account_is_a_line_the_command_line_takes() {
    let follow = planned(
        "snob_follow",
        json!({"account": "someone", "as_account": "43"}),
    );
    taken(
        follow
            .globals()
            .into_iter()
            .chain(follow.command_line(None)),
    );
}

#[test]
fn signing_one_account_out_is_a_line_the_command_line_takes() {
    let any = Offer {
        writes: false,
        downloads: None,
        ..EVERYTHING
    };
    let sign_out = plan(
        "snob_logout",
        json!({"account": "@other"}).as_object().unwrap(),
        any,
    )
    .unwrap();
    taken(
        sign_out
            .globals()
            .into_iter()
            .chain(sign_out.command_line(Some(&BY_CHAT))),
    );
}

#[test]
fn the_stored_captures_their_changes_and_the_scans_are_lines_the_command_line_takes() {
    for (tool, args) in [
        (
            "snob_snapshots",
            json!({"account": "@someone", "list": "followers"}),
        ),
        (
            "snob_changes",
            json!({"account": "someone", "list": "following", "from": 12, "to": 31}),
        ),
        ("snob_changes", json!({"since": "7d"})),
        ("snob_changes", json!({"since": "2026-11-01"})),
        ("snob_scans", json!({})),
        ("snob_scans", json!({"offset": 40})),
    ] {
        taken(planned(tool, args).args);
    }
}

#[test]
fn stories_and_highlights_are_lines_the_command_line_takes() {
    for (tool, args) in [
        ("snob_stories", json!({"account": "someone"})),
        (
            "snob_stories",
            json!({"account": "someone", "pictures": true}),
        ),
        ("snob_highlights", json!({"account": "someone"})),
        (
            "snob_highlights",
            json!({"account": "someone", "highlight": 2, "pictures": true}),
        ),
    ] {
        taken(planned(tool, args).args);
    }
}

#[test]
fn a_download_is_a_line_the_command_line_takes() {
    taken(planned("snob_post_download", json!({"link": "DTYHCKvDNxy"})).args);
}

#[test]
fn a_trays_download_is_a_line_the_command_line_takes() {
    for (tool, args) in [
        ("snob_stories_download", json!({})),
        (
            "snob_stories_download",
            json!({"account": "someone", "items": [1, 3]}),
        ),
        (
            "snob_stories_download",
            json!({"account": "someone", "quality": "best"}),
        ),
        (
            "snob_highlights_download",
            json!({"account": "someone", "highlight": 2}),
        ),
        (
            "snob_highlights_download",
            json!({"account": "someone", "highlight": 2, "items": [2, 1]}),
        ),
    ] {
        taken(planned(tool, args).args);
    }
}

#[test]
fn a_profile_picture_is_a_line_the_command_line_takes() {
    for args in [
        json!({"account": "someone"}),
        json!({"account": "@someone", "save": true}),
    ] {
        taken(planned("snob_pfp", args).args);
    }
}

#[test]
fn a_session_check_is_a_line_the_command_line_takes() {
    for args in [json!({}), json!({"offline": true})] {
        taken(planned("snob_whoami", args).args);
    }
}

#[test]
fn a_scan_and_an_aged_list_are_lines_the_command_line_and_a_job_take() {
    for (tool, args) in [
        ("snob_scan", json!({})),
        (
            "snob_scan",
            json!({"account": "@someone", "mode": "refresh", "max_pages": 2}),
        ),
        ("snob_scan", json!({"account": "x", "max_age": "6h"})),
        ("snob_scan", json!({"account": "x", "mode": "stored"})),
        ("snob_scan", json!({"account": "x", "dry_run": true})),
        (
            "snob_scan",
            json!({"account": "x", "mode": "stored", "hide": ["private"]}),
        ),
        ("snob_list", json!({"list": "fans", "max_age": "2d"})),
        (
            "snob_list",
            json!({"list": "fans", "dry_run": true, "max_age": "2d"}),
        ),
    ] {
        taken(planned(tool, args).args);
    }
    // The walks run as jobs, whose command line allows a few flags only.
    for (tool, args) in [
        (
            "snob_scan",
            json!({"account": "someone", "max_age": "6h", "max_pages": 3}),
        ),
        ("snob_scan", json!({})),
        (
            "snob_scan",
            json!({"hide": ["verified", "no_pfp"], "only": ["private"]}),
        ),
        ("snob_list", json!({"list": "fans", "max_age": "6h"})),
    ] {
        let walk = planned(tool, args.clone());
        // A yes is only given to a call that asked.
        let yes = walk.ask.is_some().then_some(&BY_CHAT);
        let line = walk.start_line(tool, args.as_object().unwrap(), None, yes);
        let after = line.iter().position(|arg| arg == "--").unwrap();
        let checked = snob_cli::jobs::argv::check(&line[after + 1..]);
        assert!(checked.is_ok(), "{tool} {args}: {:?}", checked.err());
        // And the engine's clap-free reader reads it as the check does.
        assert_eq!(
            snob_engine::automation::jobs::line::read(&line[after + 1..]),
            snob_cli::jobs::argv::walk_of(&line[after + 1..]),
            "{tool} {args}"
        );
        // And the check that runs before the person is asked.
        let ahead = walk.check_line();
        let after = ahead.iter().position(|arg| arg == "--").unwrap();
        assert!(snob_cli::jobs::argv::check(&ahead[after + 1..]).is_ok());
    }
}

#[test]
fn a_write_checked_ahead_is_a_line_the_command_line_takes() {
    let follow = planned("snob_follow", json!({"account": "someone"}));
    taken(follow.ahead_line(3).unwrap());
}

#[test]
fn a_like_run_on_a_yes_and_checked_ahead_is_a_line_the_command_line_takes() {
    for tool in ["snob_like", "snob_unlike"] {
        let like = planned(
            tool,
            json!({"reel": "https://www.instagram.com/reel/DAbCdEfGhIj/", "as_account": "43"}),
        );
        taken(
            like.globals()
                .into_iter()
                .chain(like.command_line(Some(&BY_CHAT))),
        );
        taken(like.ahead_line(3).unwrap());
    }
}

#[test]
fn a_filtered_list_is_a_line_the_command_line_takes() {
    let filtered = json!({
        "list": "fans",
        "account": "x",
        "hide": ["verified", "no_pfp"],
        "only": ["private"],
    });
    let walk = planned("snob_list", filtered.clone());
    taken(walk.args.clone());
    // And as a job's command, which allows only a few flags.
    let line = walk.start_line(
        "snob_list",
        filtered.as_object().unwrap(),
        None,
        Some(&BY_CHAT),
    );
    let after = line.iter().position(|arg| arg == "--").unwrap();
    assert!(snob_cli::jobs::argv::check(&line[after + 1..]).is_ok());

    let stored = planned(
        "snob_list",
        json!({"list": "friends", "mode": "stored", "hide": ["private"]}),
    );
    taken(stored.args);
}

#[test]
fn what_a_job_is_started_with_is_a_command_a_job_may_run() {
    let arguments = json!({"list": "fans", "account": "x", "wait_seconds": 45, "offset": 0});
    let walk = planned("snob_list", arguments.clone());
    let line = walk.start_line(
        "snob_list",
        arguments.as_object().unwrap(),
        Some("client 1"),
        Some(&BY_CHAT),
    );
    let after = line.iter().position(|arg| arg == "--").unwrap();
    assert!(snob_cli::jobs::argv::check(&line[after + 1..]).is_ok());
}

#[test]
fn a_grid_read_told_where_to_stop_is_a_line_the_command_line_takes() {
    let grid = planned(
        "snob_posts",
        json!({
            "account": "someone",
            "until": [
                "https://www.instagram.com/reel/DTYHCKvDNxy/?igsh=secret",
                "DTYHCKvDNxy",
                "BTYHCKvDNxy",
            ],
        }),
    );
    taken(grid.args);
}
