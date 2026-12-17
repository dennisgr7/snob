//! `tray` and `snob_stories_tray`, `feed` and `snob_home_feed`: the home
//! page the browser opens, one document on both fronts.

use crate::client::{McpClient, Row, SESSIONID, agree, exit_token, json, stderr, stdout};
use crate::media::{handed, off_the_site_nulled};
use crate::posts::{a_browser_starts, through_the_browser};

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
        agree(
            tool,
            &off_the_site_nulled(&cli),
            exit_token(&out),
            &[],
            &agent,
        );
    }
}
