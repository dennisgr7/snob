//! What an opened post reads, against the fake: its comments a page at a
//! time by the cursor the page before handed out, its info, a thread of
//! replies, the posts of an account's reels tab, what a test says a post
//! shows of itself (`World::post_shows`), and each read kept in order
//! (`World::post_reads`). A tab with no browser sends;
//! nothing here reaches Instagram.

use serde_json::Value;
use snob_core::session::{Session, SessionOrigin};
use snob_fake_ig::tab::TestTab;
use snob_fake_ig::world::{
    COMMENTS, COMMENTS_PER_PAGE, PostShows, SOMEONE, World, code_of, post_pk, tab_post_pk,
};
use snob_ig::allowlist::Rest;
use snob_ig::client::page::Page;
use snob_ig::shortcode::{CommentPk, MediaPk};
use snob_ig::web::{Ask, Call, Told};
use wiremock::MockServer;

const SESSION_ID: &str = "42%3AAbCdEfGh%3A20";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

async fn served(world: &World) -> (MockServer, TestTab) {
    let server = world.serve_web().await;
    let session = Session::from_sessionid(SESSION_ID, USER_AGENT, SessionOrigin::Paste).unwrap();
    let tab = TestTab::new(world, &session);
    (server, tab)
}

/// The REST read `read` with `query`, asked from the post's page, as its
/// status and its body read as JSON.
async fn asked(
    tab: &TestTab,
    server: &MockServer,
    read: Rest,
    query: &[(&str, &str)],
    from: &str,
) -> (u16, Value) {
    let call = Call {
        ask: Ask::Rest {
            read,
            query: query
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        },
        origin: server.uri(),
        referrer: from.into(),
        claim: "0".into(),
        cap: 4 << 20,
        timeout_ms: 20_000,
    };
    match tab.ask(call).await {
        Ok(Told::Answer(answer)) => (
            answer.status,
            serde_json::from_str(&answer.body).unwrap_or(Value::Null),
        ),
        other => panic!("not an answer: {other:?}"),
    }
}

const FIRST: [(&str, &str); 2] = [
    ("can_support_threading", "true"),
    ("permalink_enabled", "false"),
];

fn after(cursor: &str) -> [(&str, &str); 3] {
    [
        ("can_support_threading", "true"),
        ("min_id", cursor),
        ("sort_order", "popular"),
    ]
}

const THREAD: [(&str, &str); 3] = [
    ("min_id", ""),
    ("is_chronological", "true"),
    ("paging_direction", "view_more"),
];

/// A carousel of a photo and a video opened: two pages of comments by the
/// cursor the first handed out, its info with both items' files, and the
/// thread of its first comment.
#[tokio::test]
async fn an_opened_carousel_is_served_its_pages_of_comments_its_info_and_a_thread() {
    let world = World::new();
    let (server, tab) = served(&world).await;
    let media = MediaPk::new(post_pk(SOMEONE, 0));
    let from = format!("/p/{}/", code_of(media.get()));

    let (status, first) = asked(&tab, &server, Rest::Comments(media), &FIRST, &from).await;
    assert_eq!(status, 200, "{first}");
    assert_eq!(
        first["comments"].as_array().map(Vec::len),
        Some(COMMENTS_PER_PAGE as usize)
    );
    let cursor = first["next_min_id"].as_str().expect("a cursor").to_string();
    let (status, second) =
        asked(&tab, &server, Rest::Comments(media), &after(&cursor), &from).await;
    assert_eq!(status, 200, "{second}");
    assert_eq!(
        second["comments"].as_array().map(Vec::len),
        Some((COMMENTS - COMMENTS_PER_PAGE) as usize)
    );
    assert!(second.get("next_min_id").is_none());

    let (status, info) = asked(&tab, &server, Rest::MediaInfo(media), &[], &from).await;
    assert_eq!(status, 200, "{info}");
    let items = info["items"][0]["carousel_media"].as_array().unwrap();
    assert_eq!(items[1]["media_type"], 2);
    assert!(
        items[1]["video_versions"][0]["url"]
            .as_str()
            .unwrap()
            .ends_with(".mp4")
    );
    assert!(items[0]["image_versions2"]["candidates"][1]["url"].is_string());

    let comment = CommentPk::new(18_000_000_000_000_000);
    let (status, thread) =
        asked(&tab, &server, Rest::Replies(media, comment), &THREAD, &from).await;
    assert_eq!(status, 200, "{thread}");
    assert_eq!(thread["child_comments"].as_array().map(Vec::len), Some(3));

    let reads = world.post_reads();
    assert_eq!(reads.len(), 4, "{reads:?}");
    assert!(reads[2].ends_with("/info/"), "{reads:?}");
    assert!(reads[3].ends_with("/child_comments/"), "{reads:?}");
}

/// What a test says a post shows reaches its info, every item of a
/// carousel and its comments: the place, the description, a video's length
/// and sound, how many comments it has, and the people it names.
#[tokio::test]
async fn what_a_post_shows_reaches_its_info_its_items_and_its_comments() {
    let world = World::new();
    let media = post_pk(SOMEONE, 0);
    world.post_shows(
        media,
        PostShows {
            location: Some("A harbor".into()),
            alt: Some("Boats at dusk".into()),
            seconds: Some(12.5),
            sound: Some(true),
            comments: Some(3),
            comments_refused: false,
            people: true,
        },
    );
    let (server, tab) = served(&world).await;
    let pk = MediaPk::new(media);
    let from = format!("/p/{}/", code_of(media));

    let (_, info) = asked(&tab, &server, Rest::MediaInfo(pk), &[], &from).await;
    let post = &info["items"][0];
    assert_eq!(post["location"]["name"], "A harbor");
    assert_eq!(post["comment_count"], 3);
    let items = post["carousel_media"].as_array().unwrap();
    assert!(
        items
            .iter()
            .all(|item| item["accessibility_caption"] == "Boats at dusk")
    );
    assert_eq!(items[1]["video_duration"], 12.5);
    assert_eq!(items[1]["has_audio"], true);
    assert!(
        items[0].get("video_duration").is_none(),
        "a photo lasts no time"
    );

    assert_eq!(post["coauthor_producers"][0]["username"], "user4");
    let tags = |item: &serde_json::Value| -> Vec<(String, serde_json::Value)> {
        item["usertags"]["in"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tag| {
                assert!(tag["user"]["profile_pic_url"].is_string());
                (
                    tag["user"]["username"].as_str().unwrap().to_string(),
                    tag.get("position").cloned().unwrap_or_default(),
                )
            })
            .collect()
    };
    assert_eq!(
        tags(&items[0]),
        [
            ("user1".to_string(), serde_json::json!([0.5, 0.5])),
            ("user5".to_string(), serde_json::json!([0.86, 0.93])),
            ("user6".to_string(), serde_json::Value::Null),
        ]
    );
    assert_eq!(tags(&items[1])[0].0, "user7");

    let (_, comments) = asked(&tab, &server, Rest::Comments(pk), &FIRST, &from).await;
    assert_eq!(comments["comments"].as_array().map(Vec::len), Some(3));
    assert_eq!(comments["comment_count"], 3);
    assert!(comments.get("next_min_id").is_none());

    // A post nobody said anything of is as it was.
    let other = MediaPk::new(post_pk(SOMEONE, 2));
    let (_, info) = asked(&tab, &server, Rest::MediaInfo(other), &[], &from).await;
    assert!(info["items"][0].get("location").is_none());
    assert_eq!(
        info["items"][0]["coauthor_producers"],
        serde_json::json!([])
    );
}

/// A post whose comments are refused is still answered by its info.
#[tokio::test]
async fn refused_comments_leave_the_info_answered() {
    let world = World::new();
    let media = post_pk(SOMEONE, 1);
    world.post_shows(
        media,
        PostShows {
            comments_refused: true,
            ..PostShows::default()
        },
    );
    let (server, tab) = served(&world).await;
    let pk = MediaPk::new(media);
    let from = format!("/p/{}/", code_of(media));
    let (status, _) = asked(&tab, &server, Rest::Comments(pk), &FIRST, &from).await;
    assert_eq!(status, 400);
    let (status, info) = asked(&tab, &server, Rest::MediaInfo(pk), &[], &from).await;
    assert_eq!(status, 200, "{info}");
    assert_eq!(info["items"][0]["product_type"], "clips");
}

/// A reel of an account's reels tab is read by its info as a whole post,
/// with its video's file, and its comments from its reel's page.
#[tokio::test]
async fn a_reel_of_the_reels_tab_is_served_whole_with_its_comments() {
    let world = World::new();
    world.person(SOMEONE, |someone| someone.tab_posts = 3);
    let media = tab_post_pk(SOMEONE, "reels", 1).expect("a tab");
    assert_eq!(tab_post_pk(SOMEONE, "highlights", 1), None);
    world.post_shows(
        media,
        PostShows {
            seconds: Some(30.0),
            sound: Some(false),
            ..PostShows::default()
        },
    );
    let (server, tab) = served(&world).await;
    let pk = MediaPk::new(media);
    let from = format!("/reel/{}/", code_of(media));

    let (status, info) = asked(&tab, &server, Rest::MediaInfo(pk), &[], &from).await;
    assert_eq!(status, 200, "{info}");
    let reel = &info["items"][0];
    assert_eq!(reel["product_type"], "clips");
    assert!(
        reel["video_versions"][0]["url"]
            .as_str()
            .unwrap()
            .ends_with(".mp4")
    );
    assert_eq!(reel["video_duration"], 30.0);
    assert_eq!(reel["has_audio"], false);
    let (status, comments) = asked(&tab, &server, Rest::Comments(pk), &FIRST, &from).await;
    assert_eq!(status, 200, "{comments}");
    assert!(
        comments["comments"]
            .as_array()
            .is_some_and(|c| !c.is_empty())
    );
    // Past the tab's posts there is none.
    let past = MediaPk::new(tab_post_pk(SOMEONE, "reels", 3).unwrap());
    let (status, _) = asked(&tab, &server, Rest::MediaInfo(past), &[], &from).await;
    assert_eq!(status, 400);
}
