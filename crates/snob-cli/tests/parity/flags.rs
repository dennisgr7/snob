//! `snob flags`: the command line alone offers the development flags (the
//! use cases' `Offer::No` says why the MCP server does not), so its
//! `--json` is held to the document the files make, and the server to
//! offering no tool of them.

use serde_json::Value;
use snob_core::doc::flags::{Done, Flags};
use snob_core::flags::{Build, Env, Stored, resolve};

use crate::client::{McpClient, fake_instagram, json, snob, snob_with, stderr, stdout};

/// The document a test build answers from `stored` and `env`.
fn expected(stored: &Stored, env: &Env, done: Done) -> Value {
    snob_core::doc::Document::to_json(&Flags::of(&resolve(Build::Development, stored, env), done))
}

/// What `flags.json` holds under `root`.
fn kept(root: &std::path::Path) -> Stored {
    let file = snob_engine::local::paths::AppPaths::rooted_at(root)
        .config_dir()
        .join("flags.json");
    serde_json::from_slice(&std::fs::read(file).expect("flags.json is there")).unwrap()
}

/// Listed, turned on, told by the environment and reset, the command
/// answers the document of what the file and the variable hold; an id this
/// build does not know is a bad command line, and nothing is written.
#[tokio::test]
async fn the_command_answers_the_flags_document_and_the_server_offers_none() {
    let tmp = tempfile::tempdir().unwrap();
    let ok = |out: &std::process::Output| {
        assert!(out.status.success(), "{}{}", stdout(out), stderr(out));
        json(out)
    };

    let listed = ok(&snob(tmp.path(), None, &["flags", "--json"]));
    let nothing = Stored::default();
    assert_eq!(listed, expected(&nothing, &Env::default(), Done::Shown));
    assert_eq!(listed["fixed"], false, "a test build's flags change");

    let unknown = snob(tmp.path(), None, &["flags", "on", "no-such-flag"]);
    assert_eq!(unknown.status.code(), Some(2), "{}", stderr(&unknown));
    assert!(stderr(&unknown).contains("search"), "{}", stderr(&unknown));

    let on = ok(&snob(
        tmp.path(),
        None,
        &["flags", "on", "search", "--json"],
    ));
    let stored = kept(tmp.path());
    assert_eq!(stored.get(snob_core::flags::Flag::Search), Some(true));
    assert_eq!(on, expected(&stored, &Env::default(), Done::TurnedOn));

    let told = ok(&snob_with(
        tmp.path(),
        None,
        &[("SNOB_FLAGS", "-search,unknown")],
        &["flags", "--json"],
    ));
    let env = snob_core::flags::parse_env("-search,unknown");
    assert_eq!(told, expected(&stored, &env, Done::Shown));
    assert_eq!(told["flags"][0]["from"], "environment");

    let reset = ok(&snob(tmp.path(), None, &["flags", "reset", "--json"]));
    assert_eq!(kept(tmp.path()), nothing);
    assert_eq!(reset, expected(&nothing, &Env::default(), Done::Reset));

    let instagram = fake_instagram(1, 1).await;
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let tools = client.ask("tools/list", serde_json::json!({})).await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .expect("tools are listed")
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert!(!names.is_empty());
    assert!(names.iter().all(|name| !name.contains("flag")), "{names:?}");
}
