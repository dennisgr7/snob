//! The reels feed's wire against the fake: what `snob_ig::web` builds for
//! the feed is what the fake's oracle, written apart from it, takes; the
//! cursor goes back as it came; and the list of reels shown is the one asked
//! for. A tab with no browser sends; nothing here reaches Instagram.

use snob_core::session::{Session, SessionOrigin};
use snob_fake_ig::clips::{FIRST_PAGE, NEXT_PAGE, REELS_IN_THE_FEED, reel_code, reel_pk};
use snob_fake_ig::tab::TestTab;
use snob_fake_ig::world::World;
use snob_ig::client::page::Page;
use snob_ig::model::clips::Connection;
use snob_ig::web::{Ask, Call, Told, clips_home, clips_page, reels_navigation};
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

async fn asked(tab: &TestTab, server: &MockServer, ask: Ask, referrer: &str) -> (u16, String) {
    match tab.ask(call_on(server, ask, referrer)).await {
        Ok(Told::Answer(answer)) => (answer.status, answer.body),
        other => panic!("not an answer: {other:?}"),
    }
}

async fn served() -> (World, MockServer, TestTab) {
    let world = World::new();
    let server = world.serve_web().await;
    let session = Session::from_sessionid(SESSION_ID, USER_AGENT, SessionOrigin::Paste).unwrap();
    let tab = TestTab::new(&world, &session);
    (world, server, tab)
}

#[tokio::test]
async fn the_feed_hands_its_cursor_back_as_it_came_and_names_each_reel_shown_once() {
    let (world, server, tab) = served().await;
    let (status, body) = asked(&tab, &server, clips_home(), "/").await;
    assert_eq!(status, 200, "{body}");
    let first = Connection::read(&body).unwrap();
    assert_eq!(first.items.len(), FIRST_PAGE);

    let (status, body) = asked(&tab, &server, reels_navigation(), "/reels/").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(world.navigations(), ["/reels/"]);

    let mut page = first;
    let mut pages = 0;
    let mut seen_by_pk: Vec<u64> = Vec::new();
    while page.has_next_page {
        let shown: Vec<_> = page.items.iter().map(|item| item.served()).collect();
        // The first reel twice: listed once.
        let mut with_a_repeat = shown.clone();
        with_a_repeat.push(shown[0]);
        let cursor = page.end_cursor.clone().unwrap();
        let current = page.items.last().unwrap().media.code.clone().unwrap();
        let (status, body) = asked(
            &tab,
            &server,
            clips_page(&cursor, &with_a_repeat),
            &format!("/reels/{current}/"),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        seen_by_pk.extend(shown.iter().map(|reel| reel.pk().get()));
        let call = world.clips_calls().pop().unwrap();
        assert_eq!(
            call.after.as_deref(),
            Some(cursor.as_str()),
            "the cursor as it came"
        );
        assert_eq!(
            call.shown,
            shown
                .iter()
                .map(|reel| reel.pk().to_string())
                .collect::<Vec<_>>()
        );
        assert!(!call.apps);
        page = Connection::read(&body).unwrap();
        assert!(page.items.len() <= NEXT_PAGE);
        pages += 1;
    }
    assert_eq!(pages, 3);
    let calls = world.clips_calls();
    assert_eq!(calls.len(), 4);
    assert!(calls[0].first_page && calls[0].shown.is_empty());
    let expected: Vec<u64> = (0..REELS_IN_THE_FEED - page.items.len())
        .map(reel_pk)
        .collect();
    assert_eq!(seen_by_pk, expected);
    let audit = world.audit(&server, &[]).await;
    assert!(audit.is_empty(), "{audit:?}");
}

/// The cold reels documents embed the feed's first page, and their app asks
/// the next one by itself: the fake serves both as the web did, so a guard
/// in front of a tab can be seen to refuse the app's call.
#[tokio::test]
async fn a_cold_reels_document_preloads_its_first_page_and_its_app_asks_the_next() {
    let world = World::new();
    for path in ["/reels/".to_string(), format!("/reels/{}/", reel_code(3))] {
        let rendered = world.render(Some(42), &path, "");
        assert_eq!(rendered.status, 200);
        let preloaded = snob_ig::model::clips::preloaded(
            &rendered.html,
            snob_ig::allowlist::Operation::ClipsHome,
        )
        .unwrap();
        let first = Connection::of(&preloaded).unwrap();
        assert_eq!(first.items.len(), FIRST_PAGE);
        let apps = rendered
            .forms
            .iter()
            .filter(|(_, form)| form.contains("PolarisClipsTabDesktopPaginationQuery"))
            .count();
        assert_eq!(apps, 1, "{path}: the app pages on by itself");
    }
}

/// What a cold reels document's app sends by itself, the next page naming
/// its first reel, is refused as the app's from either tab, as it would be
/// paused in a guard, while the same call armed as snob's goes from the
/// reels tab alone.
#[test]
fn a_cold_reels_documents_own_page_is_refused_as_the_apps() {
    use snob_ig::allowlist::{Rediscovered, refused_app_from, refused_from};
    use snob_ig::client::page::{Method, PageRequest, Tab};

    let world = World::new();
    let rendered = world.render(Some(42), "/reels/", "");
    let (to, form) = rendered
        .forms
        .iter()
        .find(|(_, form)| form.contains("PolarisClipsTabDesktopPaginationQuery"))
        .unwrap();
    let request = PageRequest {
        method: Method::Post,
        url: format!("https://www.instagram.com{to}"),
        headers: vec![(
            "X-FB-Friendly-Name".into(),
            "PolarisClipsTabDesktopPaginationQuery".into(),
        )],
        referrer: "https://www.instagram.com/reels/".into(),
        body: Some(form.clone()),
        navigate: false,
        cap: 0,
        timeout_ms: 0,
    };
    for tab in [Tab::Account, Tab::Reels] {
        assert_eq!(
            refused_app_from(tab, &request, &Rediscovered::default()).as_deref(),
            Some("POST /api/graphql"),
            "{tab:?}"
        );
    }
    assert!(refused_from(Tab::Account, &request, &Rediscovered::default()).is_some());
    assert_eq!(
        refused_from(Tab::Reels, &request, &Rediscovered::default()),
        None,
        "shaped as the app's, it is what snob's own armed page is"
    );
}
