use anyhow::Result;
use snob_core::doc::Document;
use snob_core::model::printable;
use snob_core::{Epoch, Pk};

use crate::actions::highlights::{Highlight, Tray};
use crate::actions::media::{Stories, Story, story_from};
use crate::session::app::Acting;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Open {
    Stories,
    Highlight { id: String, tray: Vec<String> },
}

#[derive(Debug, Clone)]
pub struct Reel {
    pub id: String,
    pub title: String,
    pub latest_at: Option<Epoch>,
    pub items: Vec<Story>,
}

#[derive(Debug, Clone)]
pub struct Opened {
    pub username: String,
    pub open: Open,
    pub reels: Vec<Reel>,
}

impl Document for Opened {
    const NAME: &'static str = "story_viewer";
    fn to_json(&self) -> serde_json::Value {
        match &self.open {
            Open::Stories => Stories {
                username: self.username.clone(),
                items: self
                    .reels
                    .first()
                    .map(|reel| reel.items.clone())
                    .unwrap_or_default(),
            }
            .document()
            .to_json(),
            Open::Highlight { id, tray } => {
                let opened = self.reels.iter().find(|reel| reel.id == *id);
                let entry = Highlight {
                    id: id.clone(),
                    title: opened.map(|reel| reel.title.clone()).unwrap_or_default(),
                    declared_items: None,
                    created_at: None,
                    updated_at: None,
                    cover: None,
                };
                let number = tray
                    .iter()
                    .position(|each| each == id)
                    .map_or(0, |at| at + 1);
                let items = opened.map_or(&[][..], |reel| reel.items.as_slice());
                Tray {
                    username: self.username.clone(),
                    entries: Vec::new(),
                }
                .items_document(number, &entry, items)
                .to_json()
            }
        }
    }
}

pub async fn open(
    app: &Acting,
    username: &str,
    pk: Pk,
    open: Open,
    follows: bool,
) -> Result<Option<Opened>> {
    if let Open::Highlight { id, tray } = &open
        && !tray.contains(id)
    {
        anyhow::bail!("the highlight to open is not one of the tray's");
    }
    if follows && app.step_between().await {
        return Ok(None);
    }
    let client = app.client();
    let reels = match &open {
        Open::Stories => client
            .stories(pk, username)
            .await?
            .iter()
            .filter_map(reel_of)
            .collect(),
        Open::Highlight { id, tray } => {
            let window: Vec<Reel> = client
                .highlights_around(id, tray, username)
                .await?
                .iter()
                .filter_map(reel_of)
                .collect();
            tray.iter()
                .filter_map(|id| window.iter().find(|reel| reel.id == *id).cloned())
                .collect()
        }
    };
    Ok(Some(Opened {
        username: printable(username),
        open,
        reels,
    }))
}

fn reel_of(reel: &snob_ig::model::Reel) -> Option<Reel> {
    let items: Vec<Story> = reel.items.iter().map(story_from).collect();
    Some(Reel {
        id: printable(reel.id.as_deref()?),
        title: printable(reel.title.as_deref().unwrap_or("")),
        latest_at: reel
            .latest_reel_media
            .filter(|at| *at > 0)
            .map(Epoch::new)
            .or_else(|| items.iter().map(|story| story.taken_at).max()),
        items,
    })
}

#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Opened {
    let stories = crate::actions::stories::populated().stories;
    Opened {
        username: stories.username,
        open: Open::Stories,
        reels: vec![Reel {
            id: "7".into(),
            title: String::new(),
            latest_at: Some(Epoch::new(1_773_576_000)),
            items: stories.items,
        }],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn populated_highlight() -> Opened {
    use crate::actions::highlights::Listed;
    let Listed::Items { tray, items, .. } = crate::actions::highlights::populated_items() else {
        unreachable!("a highlight's items");
    };
    let reel = |at: usize, items: Vec<Story>| Reel {
        id: tray.entries[at].id.clone(),
        title: tray.entries[at].title.clone(),
        latest_at: items.iter().map(|story| story.taken_at).max(),
        items,
    };
    Opened {
        username: tray.username.clone(),
        open: Open::Highlight {
            id: tray.entries[0].id.clone(),
            tray: tray.entries.iter().map(|entry| entry.id.clone()).collect(),
        },
        reels: vec![reel(0, items), reel(1, Vec::new())],
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    let stories: Opened = populated();
    vec![
        ("story_viewer", stories.to_json()),
        ("story_viewer_highlight", populated_highlight().to_json()),
    ]
}

#[cfg(test)]
mod tests {
    use snob_core::doc::media as doc;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::session::app::Viewer;

    #[test]
    fn what_a_viewer_opened_serializes_to_the_contract_shape() {
        let stories = populated();
        assert_eq!(stories.to_json(), doc::stories().to_json());
        insta::assert_snapshot!(
            "story_viewer",
            serde_json::to_string_pretty(&stories.to_json()).unwrap()
        );
        let highlight = populated_highlight();
        assert_eq!(highlight.to_json(), doc::highlight_items().to_json());
        insta::assert_snapshot!(
            "story_viewer_highlight",
            serde_json::to_string_pretty(&highlight.to_json()).unwrap()
        );
        assert_eq!(samples().len(), 2);
    }

    fn opened(server: &MockServer) -> Acting {
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(url::Url::parse(&server.uri()).unwrap());
        Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            Viewer {
                pk: Pk::new(42),
                username: Some("me".into()),
            },
        )
    }

    #[tokio::test]
    async fn a_viewer_opened_on_stories_reads_the_reel_and_nothing_else() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/feed/reels_media/"))
            .and(query_param("reel_ids", "9001"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"reels_media":[{"id":9001,"latest_reel_media":1700000300,
                    "user":{"pk":9001,"username":"someone"},"items":[
                    {"pk":"31","media_type":1,"taken_at":1700000000,"expiring_at":1700086400,
                     "code":"DgBL6Brsu7E","original_width":1080,"original_height":1920},
                    {"pk":"32","media_type":2,"taken_at":1700000300,"expiring_at":1700086700,
                     "has_audio":true,"video_duration":12.5,
                     "video_versions":[{"type":101,"url":"https://cdn.test/v.mp4"}],
                     "reshared_story_media_author":{"username":"shared"}}]}],
                    "status":"ok"}"#,
            ))
            .mount(&server)
            .await;
        let app = opened(&server);

        let read = open(&app, "someone", Pk::new(9001), Open::Stories, false)
            .await
            .unwrap()
            .expect("nothing stopped it");
        assert_eq!(read.username, "someone");
        assert_eq!(read.reels.len(), 1);
        let reel = &read.reels[0];
        assert_eq!((reel.id.as_str(), reel.title.as_str()), ("9001", ""));
        assert_eq!(reel.latest_at, Some(Epoch::new(1_700_000_300)));
        assert_eq!(reel.items.len(), 2);
        assert_eq!(reel.items[0].viewed.code.as_deref(), Some("DgBL6Brsu7E"));
        assert_eq!(reel.items[0].viewed.size, Some((1080, 1920)));
        assert!(reel.items[1].viewed.sound);
        assert_eq!(
            reel.items[1].viewed.reshared_from.as_deref(),
            Some("shared")
        );
        let asked = server.received_requests().await.unwrap();
        assert_eq!(asked.len(), 1, "the reel, and no profile");
    }

    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn from_the_browser_a_window_of_highlights_is_one_query_with_what_a_viewer_shows() {
        use snob_fake_ig::world::{Highlight, ME, SOMEONE, Shows, Story as Kept, World};

        use crate::actions::media::{Kind, USUAL_RATE};

        let world = World::new();
        world.give_video_stories_their_tracks();
        let video = |pk: &str, minutes: i64| Kept {
            pk: pk.into(),
            taken_at: 1_790_000_000 + minutes * 60,
            video: true,
        };
        world.person(SOMEONE, |someone| {
            someone.highlights.push(Highlight {
                id: "17900000000000003".into(),
                title: "Walks".into(),
                items: vec![
                    video("3100000000000000004", 20),
                    video("3100000000000000005", 30),
                ],
            });
        });
        world.story_shows(
            "3100000000000000003",
            Shows {
                reshared_from: Some("user1".into()),
                mentions: vec!["user2".into()],
                made_with: Some("Ray-Ban Meta glasses".into()),
                ..Shows::default()
            },
        );
        world.story_shows(
            "3100000000000000004",
            Shows {
                song: Some(("A Song".into(), "An Artist".into())),
                seconds: Some(4.5),
                ..Shows::default()
            },
        );
        world.story_shows(
            "3100000000000000005",
            Shows {
                silent: true,
                ..Shows::default()
            },
        );
        let server = world.serve_web().await;
        let session = snob_core::session::Session::from_sessionid(
            &format!("{ME}%3Aviewer%3A20"),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let tab = snob_fake_ig::tab::TestTab::new(&world, &session);
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(server.uri().parse().unwrap())
            .with_page(std::sync::Arc::new(tab));
        let app = Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            Viewer {
                pk: Pk::new(ME),
                username: Some("me".into()),
            },
        );
        let tray: Vec<String> = (1..=3)
            .map(|n| format!("highlight:1790000000000000{n}"))
            .collect();
        let asked = |name: &'static str| {
            let server = &server;
            async move {
                server
                    .received_requests()
                    .await
                    .unwrap()
                    .iter()
                    .filter(|request| {
                        String::from_utf8_lossy(&request.body)
                            .contains(&format!("fb_api_req_friendly_name={name}&"))
                    })
                    .count()
            }
        };

        let at = Open::Highlight {
            id: tray[1].clone(),
            tray: tray.clone(),
        };
        let read = open(&app, "someone", Pk::new(SOMEONE), at, false)
            .await
            .unwrap()
            .expect("nothing stopped it");
        assert_eq!(asked("PolarisStoriesV3HighlightsPageQuery").await, 1);
        let ids: Vec<&str> = read.reels.iter().map(|reel| reel.id.as_str()).collect();
        assert_eq!(ids, [&tray[0], &tray[1], &tray[2]]);
        let titles: Vec<&str> = read.reels.iter().map(|reel| reel.title.as_str()).collect();
        assert_eq!(titles, ["Trips", "Food", "Walks"]);
        assert_eq!(
            read.reels[2].latest_at,
            Some(Epoch::new(1_790_000_000 + 30 * 60))
        );

        let shared = &read.reels[1].items[0];
        assert_eq!(shared.kind, Kind::Photo);
        assert_eq!(shared.mentions, ["user1", "user2"]);
        assert_eq!(shared.viewed.reshared_from.as_deref(), Some("user1"));
        assert_eq!(
            shared.viewed.made_with.as_deref(),
            Some("Ray-Ban Meta glasses")
        );
        assert_eq!(shared.viewed.size, Some((1080, 1920)));
        assert_eq!(shared.viewed.code.as_ref().map(String::len), Some(11));
        assert!(shared.viewed.song.is_none() && !shared.viewed.sound);
        assert_eq!(
            shared.expiring_at, None,
            "a highlight's item does not expire"
        );

        let sung = &read.reels[2].items[0];
        assert_eq!(sung.kind, Kind::Video);
        let song = sung.viewed.song.as_ref().expect("its song");
        assert_eq!(
            (song.title.as_str(), song.artist.as_deref(), song.silenced),
            ("A Song", Some("An Artist"), false)
        );
        assert_eq!(
            sung.viewed.lasts,
            Some(std::time::Duration::from_millis(4_500))
        );
        assert!(sung.best.as_ref().is_some_and(|best| best.audio.is_some()));
        assert!(sung.viewed.sound);
        assert_eq!(sung.viewed.rate, Some(USUAL_RATE));
        let silent = &read.reels[2].items[1];
        assert!(
            silent
                .best
                .as_ref()
                .is_some_and(|best| best.audio.is_none())
        );
        assert!(!silent.viewed.sound);

        let read = open(&app, "someone", Pk::new(SOMEONE), Open::Stories, true)
            .await
            .unwrap()
            .expect("a test server is not waited for");
        assert_eq!(asked("PolarisStoriesV3ReelPageStandaloneQuery").await, 1);
        assert_eq!(asked("PolarisStoriesV3HighlightsPageQuery").await, 1);
        assert_eq!(read.reels.len(), 1);
        assert_eq!(
            (read.reels[0].id.as_str(), read.reels[0].title.as_str()),
            ("9001", "")
        );
        assert_eq!(read.reels[0].items.len(), 2);
        assert!(read.reels[0].items[0].expiring_at.is_some());
        assert_eq!(read.reels[0].latest_at, Some(Epoch::new(1_790_000_060)));
    }

    #[tokio::test]
    async fn a_viewer_opened_on_an_account_with_nothing_up_holds_no_reel() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/feed/reels_media/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{"reels":{},"reels_media":[],"status":"ok"}"#),
            )
            .mount(&server)
            .await;
        let app = opened(&server);
        let read = open(&app, "someone", Pk::new(9001), Open::Stories, true)
            .await
            .unwrap()
            .expect("a test server is not waited for");
        assert!(read.reels.is_empty());
        assert_eq!(read.to_json()["stories"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn a_viewer_opened_at_a_highlight_reads_it_and_refuses_one_outside_its_tray() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/feed/reels_media/"))
            .and(query_param("reel_ids", "highlight:2"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"reels":{"highlight:2":{"id":"highlight:2","title":"tr\u001bip",
                    "items":[{"pk":"41","media_type":1,"taken_at":1700000000},
                    {"pk":"42","media_type":1,"taken_at":1700000900}]}},"status":"ok"}"#,
            ))
            .mount(&server)
            .await;
        let app = opened(&server);
        let tray = vec!["highlight:1".to_string(), "highlight:2".to_string()];

        let at = Open::Highlight {
            id: "highlight:2".into(),
            tray: tray.clone(),
        };
        let read = open(&app, "someone", Pk::new(9001), at, false)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read.reels.len(), 1);
        assert_eq!(read.reels[0].title, "trip");
        assert_eq!(read.reels[0].latest_at, Some(Epoch::new(1_700_000_900)));
        let printed = read.to_json();
        assert_eq!(printed["highlight"]["number"], 2);
        assert_eq!(printed["items"].as_array().map(Vec::len), Some(2));

        let outside = Open::Highlight {
            id: "highlight:9".into(),
            tray,
        };
        let refused = open(&app, "someone", Pk::new(9001), outside, false)
            .await
            .unwrap_err();
        assert!(
            refused.to_string().contains("not one of the tray"),
            "{refused}"
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}
