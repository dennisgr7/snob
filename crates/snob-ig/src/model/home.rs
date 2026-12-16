//! What the signed-in home document preloads, read off its text: the
//! stories tray ([`stories_tray`]) and the home feed's first page
//! ([`home_feed`]). Every home document of the captures of 2026-11-13 to
//! 2026-12-07 preloaded both (9 of 9), whole, so reading either sends
//! nothing beyond the document (docs/instagram.md, "The home page").
//!
//! **Reading the tray marks nothing as seen**: a story is marked seen only
//! by the viewer's seen mutation, sent from a `/stories/` page as a story is
//! shown (every one of the captures'), which snob never sends.

use serde::Deserialize;
use serde_json::Value;
use snob_core::Pk;

use super::post::Media;

/// Where the home document's stories tray starts.
pub const TRAY_MARKER: &str = r#""xdt_api__v1__feed__reels_tray""#;

/// Where the home document's first page of the feed starts.
pub const FEED_MARKER: &str = r#""xdt_api__v1__feed__timeline__connection""#;

/// The JSON value after the first `marker` of `text` and its colon; `None`
/// when there is none or it does not read whole.
pub fn preloaded(text: &str, marker: &str) -> Option<Value> {
    let after = &text[text.find(marker)? + marker.len()..];
    let after = after.trim_start().strip_prefix(':')?;
    serde_json::Deserializer::from_str(after)
        .into_iter::<Value>()
        .next()?
        .ok()
}

/// One account's ring in the stories tray. Of every reel of the captures'
/// nine trays (267), each carried all of these but the besties' and the
/// muted flag's values, which may be `null`.
#[derive(Debug, Clone, Deserialize)]
pub struct TrayReel {
    #[serde(deserialize_with = "pk_text_or_number")]
    pub id: Pk,
    #[serde(default)]
    pub user: Option<TrayUser>,
    /// When the newest story the viewer has seen of it was posted; 0 when
    /// none.
    #[serde(default)]
    pub seen: Option<i64>,
    /// When its newest story was posted.
    #[serde(default)]
    pub latest_reel_media: Option<i64>,
    #[serde(default)]
    pub expiring_at: Option<i64>,
    #[serde(default)]
    pub muted: Option<bool>,
    /// From 1, the tray's own order in 8 trays of 9.
    #[serde(default)]
    pub ranked_position: Option<u32>,
    /// Holds a story for close friends.
    #[serde(default)]
    pub has_besties_media: Option<bool>,
    /// `user_reel` on every reel of the captures.
    #[serde(default)]
    pub reel_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TrayUser {
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
    #[serde(default)]
    pub hd_profile_pic_url_info: Option<Url>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Url {
    #[serde(default)]
    pub url: Option<String>,
}

impl TrayReel {
    /// Whether every story up is one the viewer has seen: its newest seen
    /// is not older than its newest (`model::web::tray_ids` reads the same).
    /// Unknown times read as not seen.
    pub fn all_seen(&self) -> bool {
        matches!((self.seen, self.latest_reel_media), (Some(seen), Some(latest)) if seen >= latest)
    }
}

/// The reels of the stories tray `text` holds from its [`TRAY_MARKER`], in
/// the order it lists them: unseen first in every capture (a run of 13 to
/// 21), with 0 or 1 unseen after a seen one. A reel that does not read is
/// left out. `None` when there is no tray, or it does not read whole.
pub fn stories_tray(text: &str) -> Option<Vec<TrayReel>> {
    let tray = preloaded(text, TRAY_MARKER)?;
    let reels = tray.get("tray")?.as_array()?;
    Some(
        reels
            .iter()
            .filter_map(|reel| TrayReel::deserialize(reel).ok())
            .collect(),
    )
}

/// A page of the home feed.
#[derive(Debug, Clone, Default)]
pub struct HomeFeed {
    /// In the feed's order.
    pub posts: Vec<FeedPost>,
    /// The ads the page held (a node's `ad`), left out: one in every
    /// home document's page of the captures.
    pub ads: usize,
    /// Entries of no kind snob knows, or that did not read, left out.
    pub unread: usize,
    /// The cursor of the next page, which snob does not read yet
    /// (docs/instagram.md, "Open questions").
    pub next: Option<String>,
}

/// A post of the home feed.
#[derive(Debug, Clone)]
pub struct FeedPost {
    pub media: Media,
    /// Instagram's suggestion (a node's `explore_story`, its
    /// `inventory_source` `mixed_unconnected`): its author was not followed
    /// in every one recorded.
    pub suggested: bool,
    /// Whether the viewer follows its author, as the answer says
    /// (`user.friendship_status.following`): a plain post's author is not
    /// always followed (3 of the 22 plain posts of the home documents).
    pub following: Option<bool>,
}

/// The first page of the home feed `text` holds from its [`FEED_MARKER`]:
/// each edge's node is a post (`media`), a suggestion (`explore_story`,
/// with its post under `media`) or an ad (`ad`). `None` when there is no
/// page, or it does not read whole.
pub fn home_feed(text: &str) -> Option<HomeFeed> {
    let connection = preloaded(text, FEED_MARKER)?;
    let edges = connection.get("edges")?.as_array()?;
    let mut feed = HomeFeed {
        next: connection
            .get("page_info")
            .filter(|info| info.get("has_next_page").and_then(Value::as_bool) != Some(false))
            .and_then(|info| info.get("end_cursor"))
            .and_then(Value::as_str)
            .filter(|cursor| !cursor.is_empty())
            .map(str::to_string),
        ..HomeFeed::default()
    };
    for edge in edges {
        let node = edge.get("node").unwrap_or(&Value::Null);
        let present = |key: &str| node.get(key).filter(|v| !v.is_null());
        let (media, suggested) = if let Some(media) = present("media") {
            (media, false)
        } else if let Some(media) = present("explore_story").and_then(|s| s.get("media")) {
            (media, true)
        } else if present("ad").is_some() {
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
        match Media::deserialize(media) {
            Ok(media) => feed.posts.push(FeedPost {
                media,
                suggested,
                following,
            }),
            Err(error) => {
                tracing::debug!(%error, "a post of the home feed did not read");
                feed.unread += 1;
            }
        }
    }
    Some(feed)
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

    /// A tray as the home document preloads it, shaped like the captures'
    /// (2026-11-21), with made-up values: an unseen reel, a seen one, one
    /// whose id is a number, and one with no id.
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
            user.hd_profile_pic_url_info
                .as_ref()
                .unwrap()
                .url
                .as_deref(),
            Some("https://cdn.test/a.jpg")
        );
        assert_eq!(tray[0].ranked_position, Some(1));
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

    /// A first page as the home document preloads it, shaped like the
    /// captures' (four edges: posts, an ad, a suggestion), with made-up
    /// values.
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
        {"node":{"__typename":"XDTFeedItem","media":{"code":"no pk"}}},
        {"node":{"__typename":"XDTFeedItem","something_new":{}}}
        ],"page_info":{"has_next_page":true,"end_cursor":"KCEAcursor","has_previous_page":false,"start_cursor":null}}}"#;

    #[test]
    fn the_feed_reads_posts_and_suggestions_and_leaves_ads_out() {
        let feed = home_feed(FEED).unwrap();
        assert_eq!(feed.posts.len(), 2);
        assert_eq!(feed.ads, 1);
        assert_eq!(feed.unread, 2, "a post with no pk and an unknown node");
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
}
