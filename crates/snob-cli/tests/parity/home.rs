//! `tray` and `snob_stories_tray`, `feed` and `snob_home_feed`: the home
//! page the browser opens, one document on both fronts.

use snob_core::doc::Document;
use snob_core::doc::home::StoriesTray;

use crate::client::{
    McpClient, PK, Row, SESSIONID, agree, exit_token, fake_instagram, json, log_in, snob, stderr,
    stdout,
};
use crate::failures::{one_reading, printed};
use crate::media::{handed, off_the_site_nulled};
use crate::posts::{a_browser_starts, as_a_page, through_the_browser};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// The tray of the accounts the viewer follows, its feed's first page read
/// off the home document through the browser, and two pages of it, are
/// each one document on both fronts, its addresses on the CDN aside.
#[tokio::test]
async fn the_tray_and_the_feed_are_one_document_on_both_fronts() {
    use snob_fake_ig::world::{self as ig, World};

    if !a_browser_starts() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let world = World::new();
    world.person(ig::FIRST_USER + 1, |p| p.posts = 6);
    let instagram = world.serve_web().await;
    let login = through_the_browser(
        tmp.path(),
        &instagram,
        &["login", "--paste"],
        Some(&format!("{SESSIONID}\n")),
    );
    assert!(
        login.status.success(),
        "{}{}",
        stdout(&login),
        stderr(&login)
    );
    let (root, base) = (tmp.path().to_str().unwrap(), instagram.uri());
    let mut client = McpClient::start(
        tmp.path(),
        &instagram,
        &[
            "--sandbox-root",
            root,
            "--ig-base-url",
            &base,
            "--through-the-browser",
        ],
    )
    .await;

    for (command, tool, holds) in [
        (
            &["tray"][..],
            ("snob_stories_tray", serde_json::json!({})),
            "reels",
        ),
        (
            &["feed"],
            ("snob_home_feed", serde_json::json!({})),
            "posts",
        ),
        (
            &["feed", "--pages", "2"],
            ("snob_home_feed", serde_json::json!({"pages": 2})),
            "posts",
        ),
        (
            &["feed", "--no-suggested"],
            ("snob_home_feed", serde_json::json!({"suggested": false})),
            "posts",
        ),
        (
            &["tray", "--state", "unseen", "--limit", "1"],
            (
                "snob_stories_tray",
                serde_json::json!({"state": "unseen", "limit": 1}),
            ),
            "reels",
        ),
    ] {
        let (tool, args) = tool;
        let mut argv = command.to_vec();
        argv.push("--json");
        let out = through_the_browser(tmp.path(), &instagram, &argv, None);
        assert!(
            out.status.success(),
            "{command:?}: {}{}",
            stdout(&out),
            stderr(&out)
        );
        let cli = json(&out);
        assert!(
            !cli[holds].as_array().unwrap().is_empty(),
            "{command:?}: {cli}"
        );
        let agent = handed(&mut client, tool, args).await;
        // The feed comes to an agent a page at a time, as a grid does.
        let (drops, cli) = if tool == "snob_stories_tray" {
            (StoriesTray::AGENT_DROPS, cli)
        } else {
            (&[][..], as_a_page(&cli))
        };
        agree(
            tool,
            &off_the_site_nulled(&cli),
            exit_token(&out),
            drops,
            &agent,
        );
    }
}

/// With no session, in a run without snob's browser, and in a cooldown, the
/// tray and the feed are refused on both fronts as the one error, and
/// nothing is sent for them.
#[tokio::test]
async fn the_tray_and_the_feed_are_refused_alike_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    let reads = [
        (&["tray", "--json"][..], "snob_stories_tray"),
        (&["feed", "--json"][..], "snob_home_feed"),
    ];
    let refused = async |client: &mut McpClient, token: &str, reason: Option<&str>| {
        for (args, tool) in reads {
            let out = snob(tmp.path(), Some(&instagram), args);
            assert_eq!(exit_token(&out), token, "{args:?}: {}", stderr(&out));
            assert_eq!(stdout(&out), "", "{args:?}");
            let cli = printed(&out);
            if let Some(reason) = reason {
                assert_eq!(cli["error"]["reason"], reason, "{args:?}: {cli}");
            }
            let agent = client.call(tool, serde_json::json!({})).await;
            one_reading(tool, &cli, &agent);
        }
    };

    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    refused(&mut client, "no_session", None).await;
    drop(client);

    log_in(tmp.path(), &instagram);
    let sent = instagram.received_requests().await.unwrap().len();
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    refused(&mut client, "error", Some("browser_only")).await;
    drop(client);

    let paths = snob_engine::local::paths::AppPaths::rooted_at(tmp.path()).account(PK);
    snob_engine::session::budget::start_cooldown_for_test(
        &paths,
        "429",
        std::time::Duration::from_secs(3600),
    )
    .unwrap();
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    refused(&mut client, "rate_limited", None).await;
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        sent,
        "nothing was sent for a read refused"
    );
}
