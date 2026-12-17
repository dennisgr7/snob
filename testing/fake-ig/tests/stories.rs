//! The story gallery against the fake: what `snob_ig::web` builds is what
//! the fake's oracle takes, under the numbers of the recording of
//! 2026-12-17, and the same call under the numbers before them is refused.
//! A tab with no browser sends; nothing here reaches Instagram.

use snob_core::session::{Session, SessionOrigin};
use snob_fake_ig::tab::TestTab;
use snob_fake_ig::world::{FIRST_USER, SOMEONE, Story, World};
use snob_ig::allowlist::Operation;
use snob_ig::client::page::Page;
use snob_ig::web::{Ask, Call, Told, gallery_variables};
use wiremock::MockServer;

const SESSION_ID: &str = "42%3AAbCdEfGh%3A20";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";

/// The gallery's two numbers before the recording of 2026-12-17.
const RETIRED: [(Operation, &str); 2] = [
    (Operation::ReelGallery, "30276333305287704"),
    (Operation::ReelGalleryPage, "41115181571413845"),
];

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

#[tokio::test]
async fn the_gallery_goes_under_its_new_numbers_and_the_old_pair_is_refused() {
    let world = World::new();
    world.person(SOMEONE, |p| {
        p.stories.push(Story {
            pk: "3000000000000000202".into(),
            taken_at: 1_790_000_200,
            video: false,
        });
    });
    let server = world.serve_web().await;
    let session = Session::from_sessionid(SESSION_ID, USER_AGENT, SessionOrigin::Paste).unwrap();
    let tab = TestTab::new(&world, &session);
    tab.ask(call_on(&server, Ask::Document { path: "/".into() }, ""))
        .await
        .unwrap();
    let reel = SOMEONE.to_string();
    let ask = Ask::Query {
        operation: Operation::ReelGallery,
        variables: gallery_variables(&reel, &[reel.clone(), FIRST_USER.to_string()]),
    };
    let Told::Answer(answer) = tab.ask(call_on(&server, ask, "/")).await.unwrap() else {
        panic!("not an answer");
    };
    assert_eq!(answer.status, 200, "{}", answer.body);
    assert!(answer.body.contains("reels_media"), "{}", answer.body);
    let audit = world.audit(&server, &[]).await;
    assert!(audit.is_empty(), "{audit:?}");

    let sent = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .rfind(|r| r.url.path() == "/api/graphql")
        .expect("the gallery was sent");
    let body = String::from_utf8(sent.body.clone()).unwrap();
    let client = reqwest::Client::new();
    for (refused, (operation, retired)) in RETIRED.into_iter().enumerate() {
        assert_ne!(operation.doc_id(), retired);
        let form = next_req(&body, refused + 1)
            .replace(Operation::ReelGallery.doc_id(), retired)
            .replace(
                Operation::ReelGallery.friendly_name(),
                operation.friendly_name(),
            );
        let mut resend = client
            .post(format!("{}/api/graphql", server.uri()))
            .body(form);
        for (name, value) in &sent.headers {
            if ["host", "content-length"].contains(&name.as_str()) {
                continue;
            }
            let value = value.to_str().unwrap().replace(
                Operation::ReelGallery.friendly_name(),
                operation.friendly_name(),
            );
            resend = resend.header(name.as_str(), value);
        }
        let answer = resend.send().await.unwrap();
        let status = answer.status();
        let said = answer.text().await.unwrap();
        assert!(
            said.contains("under another doc_id"),
            "{operation:?} under {retired}: {status} {said}"
        );
        // snob's own allowlist refuses it too.
        let audit = world.audit(&server, &[]).await;
        assert_eq!(audit.len(), refused + 1, "{audit:?}");
    }
}

/// `form` with its `__req` counter `by` past the one sent, as a later call
/// of the same document carries.
fn next_req(form: &str, by: usize) -> String {
    form.split('&')
        .map(|pair| match pair.strip_prefix("__req=") {
            Some(req) => {
                let n = usize::from_str_radix(req, 36).unwrap() + by;
                let mut digits = Vec::new();
                let mut left = n;
                loop {
                    digits.push(std::char::from_digit((left % 36) as u32, 36).unwrap());
                    left /= 36;
                    if left == 0 {
                        break;
                    }
                }
                format!("__req={}", digits.iter().rev().collect::<String>())
            }
            None => pair.to_string(),
        })
        .collect::<Vec<_>>()
        .join("&")
}
