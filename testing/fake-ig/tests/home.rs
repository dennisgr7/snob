//! The home feed's pages against the fake: what `snob_ig::web` builds for a
//! next page is what the fake's oracle, written apart from it, takes; each
//! cursor leads to the page after it, and the last hands out none. A tab
//! with no browser sends; nothing here reaches Instagram.

use snob_core::session::{Session, SessionOrigin};
use snob_fake_ig::tab::TestTab;
use snob_fake_ig::world::{self as ig, FEED_PAGES, World};
use snob_ig::allowlist::Operation;
use snob_ig::client::page::Page;
use snob_ig::model::home::{feed_page, home_feed};
use snob_ig::web::{Ask, Call, Told, home_page_variables};
use wiremock::MockServer;

const SESSION_ID: &str = "42%3AAbCdEfGh%3A20";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

fn call_on(server: &MockServer, ask: Ask, referrer: &str) -> Call {
    Call {
        ask,
        origin: server.uri(),
        referrer: referrer.into(),
        claim: "0".into(),
        cap: 4 << 20,
        timeout_ms: 20_000,
    }
}

async fn told(tab: &TestTab, server: &MockServer, ask: Ask, referrer: &str) -> Told {
    tab.ask(call_on(server, ask, referrer)).await.unwrap()
}

#[tokio::test]
async fn each_cursor_leads_to_the_next_page_and_the_last_hands_out_none() {
    let world = World::new();
    world.person(ig::FIRST_USER + 1, |p| p.posts = 12);
    let server = world.serve_web().await;
    let session = Session::from_sessionid(SESSION_ID, USER_AGENT, SessionOrigin::Paste).unwrap();
    let tab = TestTab::new(&world, &session);

    let Told::Document { answer, .. } =
        told(&tab, &server, Ask::Document { path: "/".into() }, "").await
    else {
        panic!("not a document");
    };
    assert_eq!(answer.status, 200);
    let ask = Ask::Home {
        tray: false,
        feed: true,
    };
    let Told::Home(home) = told(&tab, &server, ask, "/").await else {
        panic!("not the home page");
    };
    let mut page = home_feed(&home.feed.unwrap()).unwrap();
    let mut seen: Vec<String> = page.posts.iter().map(|p| p.media.pk.to_string()).collect();
    let mut pages = 1;
    while let Some(after) = page.next.clone() {
        let ask = Ask::Query {
            operation: Operation::HomeFeedPage,
            variables: home_page_variables(&after, None),
        };
        let Told::Answer(answer) = told(&tab, &server, ask, "/").await else {
            panic!("not an answer");
        };
        assert_eq!(answer.status, 200, "{}", answer.body);
        let body: serde_json::Value = serde_json::from_str(&answer.body).unwrap();
        page = feed_page(&body["data"]["xdt_api__v1__feed__timeline__connection"]).unwrap();
        assert_eq!(page.ads, 1);
        seen.extend(page.posts.iter().map(|p| p.media.pk.to_string()));
        pages += 1;
    }
    assert_eq!(pages, FEED_PAGES);
    let mut once = seen.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), seen.len(), "no post twice: {seen:?}");
    assert_eq!(seen.len(), 3 * FEED_PAGES);
    let audit = world.audit(&server, &[]).await;
    assert!(audit.is_empty(), "{audit:?}");
}

/// A cursor of the shape, but not one a page handed out, is answered with
/// an error, as Instagram answers one it does not know.
#[tokio::test]
async fn a_cursor_no_page_handed_out_is_answered_with_an_error() {
    let world = World::new();
    let server = world.serve_web().await;
    let session = Session::from_sessionid(SESSION_ID, USER_AGENT, SessionOrigin::Paste).unwrap();
    let tab = TestTab::new(&world, &session);
    told(&tab, &server, Ask::Document { path: "/".into() }, "").await;
    let ask = Ask::Query {
        operation: Operation::HomeFeedPage,
        variables: home_page_variables("KCEAnothing", None),
    };
    let Told::Answer(answer) = told(&tab, &server, ask, "/").await else {
        panic!("not an answer");
    };
    assert!(answer.body.contains("errors"), "{}", answer.body);
}
