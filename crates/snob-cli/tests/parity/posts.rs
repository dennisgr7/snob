//! A grid, a tab and a post, against `snob_posts` and `snob_post`.
//!
//! A grid with posts in it is read through the browser alone: those cases
//! run against the fake world (`snob_fake_ig::world`) with a headless browser,
//! and are skipped where none starts, as `headless.rs`'s are. The two grids a
//! profile answers by itself, one kept back and one with no posts, need none.

use std::path::Path;
use std::process::Output;

use serde_json::Value;
use wiremock::matchers::{method, path as url_path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::client::{
    McpClient, PK, Row, SESSIONID, agree, command, exit_token, fake_instagram, json, log_in,
    stderr, stdout,
};
use crate::media::{handed, off_the_site_nulled, printed, serve_media, with_a_stranger};

/// Where the two fronts differ on purpose, and why.
pub const DIFFERS: &[Row] = &[];

/// Where they differ and should not, until the package that fixes it.
pub const KNOWN_DIVERGENCE: &[Row] = &[];

/// The code of the post [`with_a_post`] serves, and its pk.
pub const POST_CODE: &str = "DTYHCKvDNxy";
pub const POST_PK: &str = "3807824420233075826";

/// A post of `me`: a carousel of a photo and a clip, whose files the fake
/// serves, and a page of its comments.
pub async fn with_a_post(server: &MockServer) {
    let base = server.uri();
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"items":[{{"pk":"{POST_PK}","code":"{POST_CODE}","media_type":8,"taken_at":1790000000,
                "user":{{"username":"me"}},"caption":{{"text":"a day with @friend"}},
                "like_count":12,"comment_count":1,"top_likers":["close"],
                "carousel_media":[
                  {{"pk":"1","media_type":1,"image_versions2":{{"candidates":[
                     {{"url":"{base}/big.jpg","width":1080,"height":1350}}]}}}},
                  {{"pk":"2","media_type":2,"video_versions":[
                     {{"url":"{base}/clip.mp4","width":720,"height":1280}}]}}
                ]}}],"status":"ok"}}"#
        )))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/comments/")))
        .and(query_param("can_support_threading", "true"))
        .and(query_param("permalink_enabled", "false"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"{"comments":[{"pk":"1","text":"lovely","created_at":1790000100,
                "user":{"username":"friend"},"comment_like_count":2,"child_comment_count":0}],
               "comment_count":1,"has_more_comments":false,"has_more_headload_comments":false,
               "status":"ok"}"#,
        ))
        .mount(server)
        .await;
    serve_media(server).await;
}

/// The cursor of the second page of comments [`with_threads`] hands out.
const SECOND_PAGE: &str = r#"{"cached_comments_cursor":"15","bifilter_token":"QVFB"}"#;

/// The post of [`with_a_post`] with two pages of comments and threads under
/// them, as `sandbox.rs`'s `with_threads` serves them: a thread named by a
/// comment of another post is answered as that post's.
async fn with_threads(server: &MockServer) {
    Mock::given(method("GET"))
        .and(url_path(format!("/api/v1/media/{POST_PK}/info/")))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"items":[{{"pk":"{POST_PK}","code":"{POST_CODE}","media_type":1,
                "user":{{"username":"me"}},"comment_count":4}}],"status":"ok"}}"#
        )))
        .mount(server)
        .await;
    let comment = |pk: &str, count: u64, previews: usize| {
        serde_json::json!({
            "pk": pk, "text": format!("comment {pk}"), "created_at": 1_790_000_100,
            "user": {"username": "friend"}, "child_comment_count": count,
            "preview_child_comments": (0..previews)
                .map(|n| serde_json::json!({"pk": format!("1{n}"), "text": "a preview", "user": {"username": "owner"}}))
                .collect::<Vec<_>>(),
        })
    };
    let comments = format!("/api/v1/media/{POST_PK}/comments/");
    Mock::given(method("GET"))
        .and(url_path(comments.clone()))
        .and(query_param("permalink_enabled", "false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "comments": [
                comment("18000000000000001", 3, 1),
                comment("18000000000000002", 9, 0),
                comment("18000000000000003", 1, 1),
            ],
            "comment_count": 4, "has_more_comments": false,
            "has_more_headload_comments": true, "next_min_id": SECOND_PAGE, "status": "ok",
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(url_path(comments))
        .and(query_param("min_id", SECOND_PAGE))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "comments": [comment("18000000000000004", 2, 0)],
            "comment_count": 4, "has_more_comments": false,
            "has_more_headload_comments": false, "status": "ok",
        })))
        .mount(server)
        .await;
    for (comment, on, handed) in [
        ("18000000000000001", POST_PK, 2),
        ("18000000000000004", POST_PK, 1),
        ("18000000000000099", "3807824420233075999", 1),
    ] {
        let replies: Vec<_> = (0..handed)
            .map(|n| {
                serde_json::json!({
                    "pk": format!("181{n:014}"), "text": format!("reply {n} to {comment}"),
                    "created_at": 1_790_000_200, "user": {"pk": 42 + n, "username": format!("replier{n}")},
                })
            })
            .collect();
        Mock::given(method("GET"))
            .and(url_path(format!(
                "/api/v1/media/{POST_PK}/comments/{comment}/child_comments/"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "child_comment_count": handed + 2, "child_comments": replies,
                "has_more_head_child_comments": false, "has_more_tail_child_comments": false,
                "parent_comment": {"pk": comment, "media_id": on}, "status": "ok",
            })))
            .mount(server)
            .await;
    }
}

/// A command's grid document as `snob_posts` hands it back a page at a time
/// (`answer::paged_object_list`): its posts under `items`, with `total`,
/// `count`, `offset` and `next_offset` beside the rest. A grid whose posts are
/// not shown (`null`) is handed back whole.
pub(crate) fn as_a_page(cli: &Value) -> Value {
    let mut page = cli.clone();
    let Some(fields) = page.as_object_mut() else {
        return page;
    };
    let Some(Value::Array(posts)) = fields.get("posts").cloned() else {
        return page;
    };
    fields.remove("posts");
    fields.insert("total".into(), posts.len().into());
    fields.insert("count".into(), posts.len().into());
    fields.insert("offset".into(), 0.into());
    fields.insert("items".into(), Value::Array(posts));
    fields.insert("next_offset".into(), Value::Null);
    page
}

/// A post and its first page of comments are one document on both fronts,
/// their files' addresses aside.
#[tokio::test]
async fn a_post_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    log_in(tmp.path(), &instagram);
    let link = format!("https://www.instagram.com/p/{POST_CODE}/");

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &["post", &link, "--format", "json", "--no-interactive"],
    );
    assert_eq!(cli["post"]["code"], POST_CODE, "{cli}");
    assert_eq!(cli["comments"].as_array().map(Vec::len), Some(1), "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(
        &mut client,
        "snob_post",
        serde_json::json!({ "link": POST_CODE }),
    )
    .await;

    agree("snob_post", &off_the_site_nulled(&cli), exit, &[], &agent);
}

/// More threads than one read takes are refused on both fronts in the
/// engine's words, a comment named twice counted once, **and nothing is
/// sent**: what is asked for is checked before the post is opened.
#[tokio::test]
async fn too_many_threads_are_refused_alike_and_nothing_is_sent() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_post(&instagram).await;
    log_in(tmp.path(), &instagram);
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let before = instagram.received_requests().await.unwrap().len();
    let refused = "11 threads of replies were asked for";

    let out = command(tmp.path(), Some(&instagram))
        .args([
            "post",
            POST_CODE,
            "--replies",
            "9",
            "--replies-of",
            "18000000000000001",
            "--replies-of",
            "18000000000000002",
            "--format",
            "json",
            "--no-interactive",
        ])
        .output()
        .unwrap();
    assert_eq!(exit_token(&out), "error", "{}", stderr(&out));
    assert!(stderr(&out).contains(refused), "{}", stderr(&out));
    assert!(stdout(&out).is_empty(), "{}", stdout(&out));

    let asked = serde_json::json!({
        "link": POST_CODE,
        "replies": 9,
        "replies_of": ["18000000000000001", "18000000000000002"],
    });
    let answer = client.call("snob_post", asked).await;
    assert!(answer.to_string().contains(refused), "{answer}");
    assert!(
        answer["structuredContent"].get("post").is_none(),
        "{answer}"
    );

    // Named twice, the same comment is one thread: ten in all, and read.
    let twice = serde_json::json!({
        "link": POST_CODE,
        "replies": 9,
        "replies_of": ["18000000000000001", "18000000000000001"],
    });
    assert_eq!(
        instagram.received_requests().await.unwrap().len(),
        before,
        "a refusal sent a request"
    );
    let answer = client.call("snob_post", twice).await;
    assert!(!answer.to_string().contains(refused), "{answer}");
}

/// Two pages of comments, the replies of the first thread and the threads
/// named, one of another post's, are one document on both fronts.
#[tokio::test]
async fn a_posts_comments_and_threads_are_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_threads(&instagram).await;
    log_in(tmp.path(), &instagram);
    let link = format!("https://www.instagram.com/p/{POST_CODE}/");

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "post",
            &link,
            "--format",
            "json",
            "--no-interactive",
            "--comments=2",
            "--replies=1",
            "--replies-of=18000000000000004",
            "--replies-of=18000000000000099",
        ],
    );
    assert_eq!(cli["comments"].as_array().map(Vec::len), Some(4), "{cli}");
    assert_eq!(cli["replies_of"][1]["found"], false, "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(
        &mut client,
        "snob_post",
        serde_json::json!({
            "link": POST_CODE,
            "comments": 2,
            "replies": 1,
            "replies_of": ["18000000000000004", "18000000000000099"],
        }),
    )
    .await;

    agree("snob_post", &off_the_site_nulled(&cli), exit, &[], &agent);
}

/// A grid the account keeps back is null on both fronts.
#[tokio::test]
async fn a_hidden_grid_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    with_a_stranger(&instagram).await;
    log_in(tmp.path(), &instagram);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "posts",
            "stranger",
            "--pages",
            "1",
            "--format",
            "json",
            "--no-interactive",
        ],
    );
    assert!(cli["posts"].is_null(), "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(
        &mut client,
        "snob_posts",
        serde_json::json!({ "account": "stranger" }),
    )
    .await;

    agree("snob_posts", &as_a_page(&cli), exit, &[], &agent);
}

/// A grid the profile says holds no posts is one page of none on both
/// fronts, read from the profile alone.
#[tokio::test]
async fn a_grid_of_no_posts_is_one_document_on_both_fronts() {
    let tmp = tempfile::tempdir().unwrap();
    let instagram = fake_instagram(3, 2).await;
    Mock::given(method("GET"))
        .and(url_path("/api/v1/users/web_profile_info/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(format!(
            r#"{{"data":{{"user":{{"id":"{PK}","username":"me",
                "edge_followed_by":{{"count":3}},"edge_follow":{{"count":2}},
                "edge_owner_to_timeline_media":{{"count":0}}}}}}}}"#
        )))
        .with_priority(1)
        .mount(&instagram)
        .await;
    log_in(tmp.path(), &instagram);

    let (cli, exit) = printed(
        tmp.path(),
        &instagram,
        &[
            "posts",
            "--pages",
            "1",
            "--format",
            "json",
            "--no-interactive",
        ],
    );
    assert_eq!(cli["posts"], serde_json::json!([]), "{cli}");
    assert_eq!(cli["declared_posts"], 0, "{cli}");
    let mut client = McpClient::start(tmp.path(), &instagram, &[]).await;
    let agent = handed(&mut client, "snob_posts", serde_json::json!({})).await;

    agree("snob_posts", &as_a_page(&cli), exit, &[], &agent);
}

/// Whether a browser will start headless on this machine, asked once a
/// process; where `SNOB_TEST_REQUIRE_BROWSER` is set, one that will not is a
/// failure rather than a skip (`headless.rs`'s `a_browser_starts`).
pub(crate) fn a_browser_starts() -> bool {
    static STARTS: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    let answer = STARTS.get_or_init(|| {
        std::thread::spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("a runtime for the probe")
                .block_on(probe())
        })
        .join()
        .expect("the probe finishes")
    });
    match answer {
        Ok(()) => true,
        Err(why) => {
            let required = snob_engine::platform::system::env::flag("SNOB_TEST_REQUIRE_BROWSER");
            assert!(!required, "{why}, and SNOB_TEST_REQUIRE_BROWSER needs one");
            eprintln!("{why}; skipping");
            false
        }
    }
}

async fn probe() -> Result<(), String> {
    use snob_engine::browser::{self, cdp};
    let found = browser::detect().ok_or("no browser installed")?;
    let temporary = tempfile::tempdir().expect("a temporary directory");
    let paths = snob_engine::local::paths::AppPaths::rooted_at(temporary.path());
    let cancel = snob_engine::api::CancelToken::default();
    let flags = ["--headless=new".to_string()];
    let started = match cdp::launch_headless(&found, &paths.browser_profile(), &flags) {
        Ok(launched) => cdp::Cdp::connect(launched, &cancel).await,
        Err(e) => Err(e),
    };
    match started {
        Ok(cdp) => {
            cdp.close().await;
            Ok(())
        }
        Err(e) => Err(format!("the browser found here will not start ({e})")),
    }
}

/// The binary at `args`, its requests sent from the browser, with `typed` on
/// its standard input.
pub(crate) fn through_the_browser(
    root: &Path,
    instagram: &MockServer,
    args: &[&str],
    typed: Option<&str>,
) -> Output {
    use std::io::Write;

    let mut child = command(root, Some(instagram))
        .arg("--through-the-browser")
        .args(args)
        .env_remove("SNOB_NO_BROWSER")
        .env_remove("SNOB_NO_OWNER")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("the binary runs");
    if let Some(typed) = typed {
        child
            .stdin
            .as_mut()
            .expect("stdin was piped")
            .write_all(typed.as_bytes())
            .expect("the binary reads what it is given");
    }
    drop(child.stdin.take());
    child.wait_with_output().expect("the binary finishes")
}

/// The grid of an account with posts, read on to its second page, a tab of
/// it and a read that stops at a post named are one document each on both
/// fronts, through the browser, their files' addresses aside.
#[tokio::test]
async fn a_grid_a_tab_and_a_read_until_are_one_document_on_both_fronts() {
    use snob_fake_ig::world::{self as ig, World};

    if !a_browser_starts() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let world = World::new();
    world.person(ig::SOMEONE, |p| {
        p.posts = 14;
        p.tab_posts = 5;
    });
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
    // After `mcp`, clap holds `--through-the-browser` to the two flags it
    // requires only when they are given there too.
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
    let known = ig::code_of(ig::post_pk(ig::SOMEONE, 3));

    for (args, arguments) in [
        (
            vec!["--pages", "2"],
            serde_json::json!({ "account": "someone", "pages": 2 }),
        ),
        (
            vec!["--pages", "1", "--tab=reels"],
            serde_json::json!({ "account": "someone", "tab": "reels" }),
        ),
        (
            vec!["--pages", "3", "--until", known.as_str()],
            serde_json::json!({ "account": "someone", "until": [known.clone()] }),
        ),
    ] {
        let mut all = vec!["posts", "someone"];
        all.extend(args.iter().copied());
        all.extend(["--format", "json", "--no-interactive"]);
        let out = through_the_browser(tmp.path(), &instagram, &all, None);
        assert!(
            out.status.success(),
            "{all:?}: {}{}",
            stdout(&out),
            stderr(&out)
        );
        let cli = json(&out);
        assert!(
            !cli["posts"].as_array().unwrap().is_empty(),
            "{all:?}: {cli}"
        );
        if arguments.get("until").is_some() {
            assert_eq!(cli["until"]["reached"], true, "{cli}");
        }
        let agent = handed(&mut client, "snob_posts", arguments).await;
        agree(
            "snob_posts",
            &as_a_page(&off_the_site_nulled(&cli)),
            exit_token(&out),
            &[],
            &agent,
        );
    }
}
