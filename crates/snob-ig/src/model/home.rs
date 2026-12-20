use serde::Deserialize;
use serde_json::Value;
use snob_core::Pk;

use super::post::Media;

pub const TRAY_MARKER: &str = r#""xdt_api__v1__feed__reels_tray""#;

pub const FEED_MARKER: &str = r#""xdt_api__v1__feed__timeline__connection""#;

pub fn preloaded(text: &str, marker: &str) -> Option<Value> {
    let after = &text[text.find(marker)? + marker.len()..];
    let after = after.trim_start().strip_prefix(':')?;
    serde_json::Deserializer::from_str(after)
        .into_iter::<Value>()
        .next()?
        .ok()
}

#[derive(Debug, Clone, Deserialize)]
pub struct TrayReel {
    #[serde(deserialize_with = "pk_text_or_number")]
    pub id: Pk,
    #[serde(default)]
    pub user: Option<TrayUser>,
    #[serde(default)]
    pub seen: Option<i64>,
    #[serde(default)]
    pub latest_reel_media: Option<i64>,
    #[serde(default)]
    pub expiring_at: Option<i64>,
    #[serde(default)]
    pub muted: Option<bool>,
    #[serde(default)]
    pub has_besties_media: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TrayUser {
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
}

impl TrayReel {
    pub fn all_seen(&self) -> bool {
        matches!((self.seen, self.latest_reel_media), (Some(seen), Some(latest)) if seen >= latest)
    }
}

pub fn stories_tray(text: &str) -> Option<Vec<TrayReel>> {
    let tray = preloaded(text, TRAY_MARKER)?;
    let reels = tray.get("tray")?.as_array()?;
    Some(
        reels
            .iter()
            .filter_map(|reel| {
                TrayReel::deserialize(reel)
                    .inspect_err(|error| tracing::debug!(%error, "a reel of the tray did not read"))
                    .ok()
            })
            .collect(),
    )
}

#[derive(Debug, Clone, Default)]
pub struct HomeFeed {
    pub posts: Vec<FeedPost>,
    pub ads: usize,
    pub unread: usize,
    pub next: Option<String>,
}

#[derive(Debug, Clone)]
pub struct FeedPost {
    pub media: Media,
    pub suggested: bool,
    pub following: Option<bool>,
    pub has_liked: Option<bool>,
    pub token: Option<String>,
}

pub fn home_feed(text: &str) -> Option<HomeFeed> {
    feed_page(&preloaded(text, FEED_MARKER)?)
}

pub fn feed_page(connection: &Value) -> Option<HomeFeed> {
    let edges = connection.get("edges")?.as_array()?;
    let mut feed = HomeFeed {
        next: connection
            .get("page_info")
            .filter(|info| info.get("has_next_page").and_then(Value::as_bool) != Some(false))
            .and_then(|info| info.get("end_cursor"))
            .and_then(Value::as_str)
            .filter(|cursor| cursor_has_its_shape(cursor))
            .map(str::to_string),
        ..HomeFeed::default()
    };
    for edge in edges {
        let node = edge.get("node").unwrap_or(&Value::Null);
        let story = present(node, "explore_story");
        let (media, suggested) = if let Some(media) = present(node, "media") {
            (media, false)
        } else if let Some(media) = story.and_then(|s| present(s, "media")) {
            (media, true)
        } else if present(node, "ad")
            .or_else(|| story.and_then(|s| present(s, "ad")))
            .is_some()
        {
            feed.ads += 1;
            continue;
        } else {
            feed.unread += 1;
            continue;
        };
        let following = media
            .get("user")
            .and_then(|user| user.get("friendship_status"))
            .and_then(|status| status.get("following"))
            .and_then(Value::as_bool);
        let has_liked = media.get("has_liked").and_then(Value::as_bool);
        let token = media
            .get("organic_tracking_token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty() && token.len() <= super::clips::LONGEST_TOKEN)
            .map(str::to_string);
        match Media::deserialize(media) {
            Ok(media) => feed.posts.push(FeedPost {
                media,
                suggested,
                following,
                has_liked,
                token,
            }),
            Err(error) => {
                tracing::debug!(%error, "a post of the home feed did not read");
                feed.unread += 1;
            }
        }
    }
    Some(feed)
}

fn present<'a>(on: &'a Value, key: &str) -> Option<&'a Value> {
    on.get(key).filter(|v| !v.is_null())
}

pub const MOST_CURSOR_BYTES: usize = 16 * 1024;

pub fn cursor_has_its_shape(cursor: &str) -> bool {
    (1..=MOST_CURSOR_BYTES).contains(&cursor.len())
        && cursor
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'='))
}

fn pk_text_or_number<'de, D>(deserializer: D) -> Result<Pk, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error as _;
    match Value::deserialize(deserializer)? {
        Value::String(text) => text.parse().map_err(D::Error::custom),
        Value::Number(n) => n
            .as_u64()
            .map(Pk::new)
            .ok_or_else(|| D::Error::custom("not a pk")),
        _ => Err(D::Error::custom("not a pk")),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const TRAY: &str = r#"x,"xdt_api__v1__feed__reels_tray":{"broadcasts":[],"tray":[
        {"id":"1000000001","reel_type":"user_reel","has_besties_media":false,
         "latest_besties_reel_media":null,"muted":false,"latest_reel_media":1795290000,
         "seen":0,"expiring_at":1795376400,"ranked_position":1,"seen_ranked_position":1,
         "user":{"pk":"1000000001","id":"1000000001","username":"someone",
            "profile_pic_url":"https://cdn.test/a_s.jpg","is_unpublished":false,
            "hd_profile_pic_url_info":{"url":"https://cdn.test/a.jpg"},
            "latest_reel_media":1795290000},
         "latest_wearables_reel_media_long":null,"unseen_wearables_media_igids":null,
         "__typename":"XDTReelDict"},
        {"id":"1000000002","reel_type":"user_reel","has_besties_media":true,"muted":false,
         "latest_reel_media":1795280000,"seen":1795280000,"expiring_at":1795366400,
         "ranked_position":2,"user":{"pk":"1000000002","username":"other",
            "profile_pic_url":"https://cdn.test/b_s.jpg","hd_profile_pic_url_info":null,
            "reel_media_seen_timestamp":1795285000}},
        {"id":1000000003,"latest_reel_media":5,"seen":null,"user":{"username":"third"}},
        {"reel_type":"user_reel","latest_reel_media":5,"seen":0}
    ]}}"#;

    #[test]
    fn the_tray_reads_each_reel_in_its_order() {
        let tray = stories_tray(TRAY).unwrap();
        assert_eq!(tray.len(), 3, "the reel with no id is left out");
        assert_eq!(tray[0].id, Pk::new(1_000_000_001));
        assert!(!tray[0].all_seen());
        let user = tray[0].user.as_ref().unwrap();
        assert_eq!(user.username.as_deref(), Some("someone"));
        assert_eq!(
            user.profile_pic_url.as_deref(),
            Some("https://cdn.test/a_s.jpg")
        );
        assert_eq!(tray[0].expiring_at, Some(1_795_376_400));
        assert!(tray[1].all_seen());
        assert_eq!(tray[1].has_besties_media, Some(true));
        assert_eq!(tray[2].id, Pk::new(1_000_000_003));
        assert!(!tray[2].all_seen(), "a time unknown is not seen");
    }

    #[test]
    fn no_tray_or_a_broken_one_reads_as_none() {
        assert!(stories_tray("no tray here").is_none());
        assert!(stories_tray(r#""xdt_api__v1__feed__reels_tray":null"#).is_none());
        assert!(stories_tray(r#""xdt_api__v1__feed__reels_tray":{"tray":[{"id":"1"#).is_none());
        assert_eq!(
            stories_tray(r#""xdt_api__v1__feed__reels_tray" : {"tray":[]}"#).map(|t| t.len()),
            Some(0)
        );
    }

    pub(crate) const FEED: &str = r#"{"xdt_api__v1__feed__timeline__connection":{
        "pagination_source":null,"edges":[
        {"node":{"__typename":"XDTFeedItem","media":{"pk":"3800000000000000001",
            "id":"3800000000000000001_1000000001","code":"DAAAAAAAAA1","media_type":1,
            "product_type":"feed","taken_at":1795290000,"like_count":12,"comment_count":3,
            "caption":{"text":"hello @friend"},"inventory_source":"media_or_ad",
            "image_versions2":{"candidates":[{"url":"https://cdn.test/p1.jpg","width":1080,"height":1350}]},
            "original_width":1080,"original_height":1350,
            "user":{"pk":"1000000001","username":"someone","profile_pic_url":"https://cdn.test/a_s.jpg",
               "friendship_status":{"following":true,"is_feed_favorite":false}}},
            "explore_story":null,"ad":null}},
        {"node":{"__typename":"XDTFeedItem","media":null,"explore_story":null,
            "ad":{"ad_id":"1","label":"Ad","items":[]}}},
        {"node":{"__typename":"XDTFeedItem","media":null,"ad":null,
            "explore_story":{"id":"x","inventory_source":"mixed_unconnected","ad":null,
               "media":{"pk":"3800000000000000002","code":"DAAAAAAAAA2","media_type":2,
               "product_type":"clips","taken_at":1795280000,"like_count":40,
               "video_versions":[{"url":"https://cdn.test/v2.mp4","width":720,"height":1280}],
               "image_versions2":{"candidates":[{"url":"https://cdn.test/v2.jpg","width":720,"height":1280}]},
               "user":{"pk":"1000000009","username":"stranger",
                  "friendship_status":{"following":false,"is_feed_favorite":false}}}}}},
        {"node":{"__typename":"XDTFeedItem","media":null,"ad":null,
            "explore_story":{"id":"y","media":null,"ad":{"ad_id":"2","label":"Ad","items":[]}}}},
        {"node":{"__typename":"XDTFeedItem","media":null,"explore_story":{"id":"z","media":null},
            "ad":{"ad_id":"3","label":"Ad","items":[]}}},
        {"node":{"__typename":"XDTFeedItem","media":null,"ad":null,
            "explore_story":{"id":"w","media":null,"ad":null}}},
        {"node":{"__typename":"XDTFeedItem","media":{"code":"no pk"}}},
        {"node":{"__typename":"XDTFeedItem","something_new":{}}}
        ],"page_info":{"has_next_page":true,"end_cursor":"KCEAcursor","has_previous_page":false,"start_cursor":null}}}"#;

    #[test]
    fn the_feed_reads_posts_and_suggestions_and_leaves_ads_out() {
        let feed = home_feed(FEED).unwrap();
        assert_eq!(feed.posts.len(), 2);
        assert_eq!(
            feed.ads, 3,
            "an ad beside or under a suggestion with no post"
        );
        assert_eq!(
            feed.unread, 3,
            "a suggestion with neither, a post with no pk and an unknown node"
        );
        assert_eq!(feed.next.as_deref(), Some("KCEAcursor"));
        let first = &feed.posts[0];
        assert!(!first.suggested);
        assert_eq!(first.following, Some(true));
        assert_eq!(first.media.code.as_deref(), Some("DAAAAAAAAA1"));
        assert_eq!(first.media.owner(), Some("someone"));
        let second = &feed.posts[1];
        assert!(second.suggested);
        assert_eq!(second.following, Some(false));
        assert!(second.media.is_video());
    }

    #[test]
    fn a_last_page_has_no_next() {
        let text = r#""xdt_api__v1__feed__timeline__connection":{"edges":[],
            "page_info":{"has_next_page":false,"end_cursor":"KCEA"}}"#;
        let feed = home_feed(text).unwrap();
        assert!(feed.posts.is_empty());
        assert_eq!(feed.next, None);
        assert!(home_feed("nothing").is_none());
        assert!(home_feed(r#""xdt_api__v1__feed__timeline__connection":{"edges":null}"#).is_none());
    }

    #[test]
    fn a_cursor_of_another_shape_ends_the_feed() {
        for (cursor, kept) in [
            (
                "KCEAt-IyNt-mLDgLEqB96iZBOJf8Ahx9-xA4VWuNA097QDgWiq_Xs9BoMhYCgnaokp2yDQA=",
                true,
            ),
            ("", false),
            ("KCEA cursor", false),
            ("KCEA\"}", false),
        ] {
            let text = format!(
                r#""xdt_api__v1__feed__timeline__connection":{{"edges":[],
                    "page_info":{{"has_next_page":true,"end_cursor":{}}}}}"#,
                serde_json::Value::from(cursor)
            );
            let next = home_feed(&text).unwrap().next;
            assert_eq!(next.is_some(), kept, "{cursor:?}");
        }
        assert!(cursor_has_its_shape(&"K".repeat(MOST_CURSOR_BYTES)));
        assert!(!cursor_has_its_shape(&"K".repeat(MOST_CURSOR_BYTES + 1)));
    }

    #[test]
    fn a_next_page_reads_as_the_first_does() {
        let answer: Value = serde_json::from_str(FEED).unwrap();
        let page = feed_page(&answer["xdt_api__v1__feed__timeline__connection"]).unwrap();
        assert_eq!((page.posts.len(), page.ads, page.unread), (2, 3, 3));
        assert!(feed_page(&Value::Null).is_none());
    }

    proptest::proptest! {
        #[test]
        fn reading_a_page_never_panics(text in ".{0,400}") {
            let _ = home_feed(&format!(r#""xdt_api__v1__feed__timeline__connection":{text}"#));
            let _ = cursor_has_its_shape(&text);
        }
    }
}
