use serde::Deserialize;
use serde_json::Value;
use snob_core::Pk;

use super::{
    CountEdge, Counters, Highlight, HighlightsTray, MutualEdge, PictureVersion, Reel, UsernameEdge,
    UsernameNode, Via, WebProfileInfo, flexible_pk,
};

#[derive(Debug, Clone, Deserialize)]
pub struct ProfilePage {
    #[serde(default)]
    pub data: Option<ProfilePageData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ProfilePageData {
    #[serde(default)]
    pub user: Option<GraphUser>,
    #[serde(default)]
    pub viewer: Option<PageViewer>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PageViewer {
    #[serde(default)]
    pub user: Option<ViewerUser>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ViewerUser {
    #[serde(deserialize_with = "flexible_pk")]
    pub pk: Pk,
}

impl ProfilePage {
    pub fn user(&self) -> Option<&GraphUser> {
        self.data.as_ref()?.user.as_ref()
    }

    pub fn is_self(&self) -> bool {
        let viewer = self
            .data
            .as_ref()
            .and_then(|d| d.viewer.as_ref())
            .and_then(|v| v.user.as_ref());
        matches!((viewer, self.user()), (Some(v), Some(u)) if v.pk == u.pk)
    }

    pub fn profile(self) -> Option<WebProfileInfo> {
        let is_self = self.is_self();
        self.data?.user?.into_profile(is_self)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct GraphUser {
    #[serde(deserialize_with = "flexible_pk")]
    pub pk: Pk,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub full_name: Option<String>,
    #[serde(default)]
    pub biography: Option<String>,
    #[serde(default)]
    pub external_url: Option<String>,
    #[serde(default)]
    pub is_private: Option<bool>,
    #[serde(default)]
    pub is_verified: Option<bool>,
    #[serde(default)]
    pub is_business: Option<bool>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub follower_count: Option<u64>,
    #[serde(default)]
    pub following_count: Option<u64>,
    #[serde(default)]
    pub media_count: Option<u64>,
    #[serde(default)]
    pub profile_pic_url: Option<String>,
    #[serde(default)]
    pub hd_profile_pic_url_info: Option<PictureVersion>,
    #[serde(default)]
    pub has_anonymous_profile_picture: Option<bool>,
    #[serde(default)]
    pub latest_reel_media: Option<i64>,
    #[serde(default)]
    pub friendship_status: Option<Relationship>,
    #[serde(default)]
    pub mutual_followers_count: Option<u64>,
    #[serde(default)]
    pub profile_context_links_with_user_ids: Option<Vec<ContextLink>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Relationship {
    #[serde(default)]
    pub following: Option<bool>,
    #[serde(default)]
    pub followed_by: Option<bool>,
    #[serde(default)]
    pub outgoing_request: Option<bool>,
    #[serde(default)]
    pub incoming_request: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ContextLink {
    #[serde(default)]
    pub username: Option<String>,
}

impl GraphUser {
    pub fn counters(&self) -> Counters {
        Counters {
            followers: self.follower_count,
            following: self.following_count,
        }
    }

    pub fn into_profile(self, is_self: bool) -> Option<WebProfileInfo> {
        let username = self.username?;
        let relationship = if is_self {
            None
        } else {
            self.friendship_status
        };
        let flag = |pick: fn(&Relationship) -> Option<bool>| relationship.as_ref().and_then(pick);
        let mutual = self.mutual_followers_count.map(|count| MutualEdge {
            count,
            edges: self
                .profile_context_links_with_user_ids
                .unwrap_or_default()
                .into_iter()
                .filter_map(|link| link.username)
                .map(|username| UsernameEdge {
                    node: UsernameNode { username },
                })
                .collect(),
        });
        let anonymous_picture = self.has_anonymous_profile_picture.or_else(|| {
            self.profile_pic_url
                .as_deref()
                .is_some_and(snob_core::filters::is_default_avatar)
                .then_some(true)
        });
        Some(WebProfileInfo {
            via: Via::Graph,
            id: self.pk,
            username,
            full_name: self.full_name,
            is_private: self.is_private,
            is_verified: self.is_verified,
            followed_by_viewer: flag(|r| r.following),
            requested_by_viewer: flag(|r| r.outgoing_request),
            profile_pic_url: self.profile_pic_url,
            profile_pic_url_hd: self.hd_profile_pic_url_info.map(|p| p.url),
            followers: self.follower_count.map(|count| CountEdge { count }),
            following: self.following_count.map(|count| CountEdge { count }),
            follows_viewer: flag(|r| r.followed_by),
            has_requested_viewer: flag(|r| r.incoming_request),
            biography: self.biography,
            external_url: self.external_url,
            posts: self.media_count.map(|count| CountEdge { count }),
            mutual,
            highlight_reel_count: None,
            is_business_account: self.is_business,
            category_name: self.category,
            anonymous_picture,
            latest_reel_media: self.latest_reel_media,
        })
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct HoverCard {
    #[serde(default)]
    pub data: Option<HoverCardData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HoverCardData {
    #[serde(default)]
    pub xig_user_by_igid_v2: Option<HoverCardUser>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HoverCardUser {
    #[serde(default)]
    pub user_dict: Option<GraphUser>,
}

impl HoverCard {
    pub fn user(&self) -> Option<&GraphUser> {
        self.data
            .as_ref()?
            .xig_user_by_igid_v2
            .as_ref()?
            .user_dict
            .as_ref()
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
pub struct Connection<T> {
    #[serde(default)]
    pub edges: Option<Vec<Edge<T>>>,
    #[serde(default)]
    pub page_info: Option<PageInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Edge<T> {
    pub node: T,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PageInfo {
    #[serde(default)]
    pub end_cursor: Option<String>,
    #[serde(default)]
    pub has_next_page: Option<bool>,
}

impl<T> Connection<T> {
    pub fn nodes(self) -> Vec<T> {
        self.edges
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.node)
            .collect()
    }

    pub fn next_cursor(&self) -> Option<&str> {
        let info = self.page_info.as_ref()?;
        if info.has_next_page != Some(true) {
            return None;
        }
        info.end_cursor.as_deref().filter(|c| !c.is_empty())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct HighlightsTrayPage {
    #[serde(default)]
    pub data: Option<HighlightsTrayData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct HighlightsTrayData {
    #[serde(default)]
    pub highlights: Option<Connection<Highlight>>,
}

impl HighlightsTrayPage {
    pub fn tray(self) -> HighlightsTray {
        HighlightsTray {
            tray: self
                .data
                .and_then(|d| d.highlights)
                .map(Connection::nodes)
                .unwrap_or_default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReelsPage {
    #[serde(default)]
    pub data: Option<ReelsData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReelsData {
    #[serde(default, rename = "xdt_api__v1__feed__reels_media__connection")]
    pub reels: Option<Connection<Reel>>,
}

impl ReelsPage {
    fn connection(&self) -> Option<&Connection<Reel>> {
        self.data.as_ref()?.reels.as_ref()
    }

    pub fn next_cursor(&self) -> Option<&str> {
        self.connection()?.next_cursor()
    }

    pub fn reels(self) -> Vec<Reel> {
        self.data
            .and_then(|d| d.reels)
            .map(Connection::nodes)
            .unwrap_or_default()
    }

    pub fn highlights(self) -> Vec<Reel> {
        let mut reels = self.reels();
        for item in reels.iter_mut().flat_map(|reel| reel.items.iter_mut()) {
            item.expiring_at = None;
        }
        reels
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct StandalonePage {
    #[serde(default)]
    pub data: Option<StandaloneData>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StandaloneData {
    #[serde(default, rename = "xdt_api__v1__feed__reels_media")]
    pub reels: Option<crate::model::ReelsMedia>,
}

impl StandalonePage {
    pub fn reels(self) -> Vec<Reel> {
        self.data
            .and_then(|d| d.reels)
            .map(|reels| reels.reels_media)
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum RouteAnswer {
    Pk(Pk),
    NoProfile,
    Error,
}

pub fn route_answer(body: &str, route_url: &str) -> RouteAnswer {
    let json = body.trim_start().strip_prefix("for (;;);").unwrap_or(body);
    let Ok(answer) = serde_json::from_str::<Value>(json) else {
        return RouteAnswer::Error;
    };
    let Some(route) = answer
        .get("payload")
        .and_then(|p| p.get("payloads"))
        .and_then(|p| p.get(route_url))
    else {
        return RouteAnswer::Error;
    };
    if erred(&answer) {
        return RouteAnswer::Error;
    }
    if route
        .as_object()
        .is_some_and(|entry| entry.len() == 1 && entry.get("error") == Some(&Value::Bool(true)))
    {
        return RouteAnswer::NoProfile;
    }
    if erred(route) {
        return RouteAnswer::Error;
    }
    let redirect = route
        .get("result")
        .and_then(|r| r.get("type"))
        .and_then(Value::as_str)
        == Some("route_redirect");
    match props_id(route) {
        Some(pk) if !redirect => RouteAnswer::Pk(pk),
        _ => RouteAnswer::NoProfile,
    }
}

fn erred(value: &Value) -> bool {
    value
        .get("error")
        .is_some_and(|e| !matches!(e, Value::Null | Value::Bool(false)))
}

#[cfg(test)]
fn route_pk(body: &str, route_url: &str) -> Option<Pk> {
    match route_answer(body, route_url) {
        RouteAnswer::Pk(pk) => Some(pk),
        RouteAnswer::NoProfile | RouteAnswer::Error => None,
    }
}

pub fn document_pk(html: &str) -> Option<Pk> {
    const OPEN: &str = "<script";
    const CLOSE: &str = "</script>";
    let mut rest = html;
    while let Some(at) = rest.find(OPEN) {
        let tag = &rest[at..];
        let end = tag.find('>')?;
        let attributes = &tag[OPEN.len()..end];
        let body = &tag[end + 1..];
        let close = body.find(CLOSE)?;
        if attributes.contains(r#"type="application/json""#)
            && let Ok(json) = serde_json::from_str::<Value>(&body[..close])
            && let Some(pk) = props_id(&json)
        {
            return Some(pk);
        }
        rest = &body[close + CLOSE.len()..];
    }
    None
}

pub fn document_is_the_error_page(html: &str) -> bool {
    html.contains(r#""canonicalRouteName":"comet.igweb.PolarisErrorRoute""#)
}

pub fn tray_ids(text: &str) -> Option<Vec<String>> {
    const MARKER: &str = r#""xdt_api__v1__feed__reels_tray""#;
    let after = &text[text.find(MARKER)? + MARKER.len()..];
    let after = after.trim_start().strip_prefix(':')?;
    let tray: Value = serde_json::Deserializer::from_str(after)
        .into_iter::<Value>()
        .next()?
        .ok()?;
    let ids = tray
        .get("tray")?
        .as_array()?
        .iter()
        .take_while(|reel| not_seen(reel))
        .filter_map(|reel| match reel.get("id")? {
            Value::String(id) if !id.is_empty() => Some(id.clone()),
            Value::Number(id) => Some(id.to_string()),
            _ => None,
        })
        .collect();
    Some(ids)
}

fn not_seen(reel: &Value) -> bool {
    let time = |key| reel.get(key).and_then(Value::as_i64);
    matches!((time("seen"), time("latest_reel_media")), (Some(seen), Some(latest)) if seen < latest)
}

fn props_id(value: &Value) -> Option<Pk> {
    match value {
        Value::Object(map) => {
            if let Some(pk) = map
                .get("props")
                .and_then(|props| props.get("id"))
                .and_then(pk_of)
            {
                return Some(pk);
            }
            map.values().find_map(props_id)
        }
        Value::Array(items) => items.iter().find_map(props_id),
        _ => None,
    }
}

fn pk_of(value: &Value) -> Option<Pk> {
    match value {
        Value::String(text) => text.parse().ok(),
        Value::Number(n) => n.as_u64().map(Pk::new),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::largest;

    const PROFILE: &str = r#"{"data":{"user":{"pk":"1000000001","id":"1000000001",
        "fbid_v2":"17800000000000001","username":"someone","full_name":"Some One",
        "biography":"hello","bio_links":[],"external_url":null,"is_private":true,
        "is_verified":true,"is_business":false,"category":"Artist","account_type":1,
        "follower_count":1200,"following_count":340,"media_count":0,
        "total_clips_count":null,"profile_pic_url":"https://cdn.test/s.jpg",
        "hd_profile_pic_url_info":{"url":"https://cdn.test/full.jpg"},
        "latest_reel_media":0,"has_story_archive":null,
        "friendship_status":{"following":false,"followed_by":true,
            "outgoing_request":true,"incoming_request":false,"blocking":false,
            "muting":false,"is_muting_reel":false,"is_restricted":false,
            "is_bestie":false,"is_feed_favorite":false},
        "mutual_followers_count":31,
        "profile_context_links_with_user_ids":[{"username":"a","id":null},
            {"username":"b","id":null},{"username":null,"id":null}]},
        "viewer":{"user":{"pk":"2000000002","id":"2000000002"}}},
        "extensions":{"is_final":true}}"#;

    #[test]
    fn the_profile_query_fills_what_web_profile_info_did() {
        let page: ProfilePage = serde_json::from_str(PROFILE).unwrap();
        assert!(!page.is_self());
        let u = page.profile().unwrap();
        assert_eq!(u.via, Via::Graph);
        assert!(u.counters_are_knowable());
        assert_eq!(
            u.anonymous_picture, None,
            "no flag, and not the default's address"
        );
        assert_eq!(u.latest_reel_media, Some(0));
        assert!(u.counters_are_knowable());
        assert_eq!(u.id, Pk::new(1_000_000_001));
        assert_eq!(u.username, "someone");
        assert_eq!(u.full_name.as_deref(), Some("Some One"));
        assert_eq!(u.biography.as_deref(), Some("hello"));
        assert_eq!(u.is_verified, Some(true));
        assert_eq!(u.follower_count(), Some(1200));
        assert_eq!(u.following_count(), Some(340));
        assert_eq!(u.posts.map(|p| p.count), Some(0));
        assert_eq!(u.is_private, Some(true));
        assert_eq!(u.followed_by_viewer, Some(false));
        assert_eq!(u.requested_by_viewer, Some(true));
        assert_eq!(u.follows_viewer, Some(true));
        assert_eq!(u.has_requested_viewer, Some(false));
        let mutual = u.mutual.as_ref().unwrap();
        assert_eq!(mutual.count, 31);
        assert_eq!(
            mutual.names().collect::<Vec<_>>(),
            ["a", "b"],
            "a link with no name is no one's"
        );
        assert_eq!(u.is_business_account, Some(false));
        assert_eq!(u.category_name.as_deref(), Some("Artist"));
        assert_eq!(
            u.profile_pic_url_hd.as_deref(),
            Some("https://cdn.test/full.jpg")
        );
        assert_eq!(u.highlight_reel_count, None, "this route has no count");
    }

    #[test]
    fn the_own_profile_is_known_by_pk_and_has_no_relationship() {
        let own = r#"{"data":{"user":{"pk":"2000000002","username":"me",
            "follower_count":10,"following_count":20,"friendship_status":null,
            "mutual_followers_count":null,"profile_context_links_with_user_ids":null},
            "viewer":{"user":{"pk":2000000002}}}}"#;
        let page: ProfilePage = serde_json::from_str(own).unwrap();
        assert!(page.is_self());
        let u = page.profile().unwrap();
        assert_eq!(u.followed_by_viewer, None);
        assert_eq!(u.requested_by_viewer, None);
        assert!(u.mutual.is_none());
        assert_eq!(u.follower_count(), Some(10));
    }

    #[test]
    fn the_default_avatar_is_told_by_its_address_where_no_flag_says_it() {
        let default = "https://scontent.cdninstagram.com/v/t51.89012-19/573323465_1219825463302212_7278921664109726296_n.png?stp=dst-jpg_tt6";
        let profile = format!(
            r#"{{"data":{{"user":{{"pk":"1000000001","username":"faceless",
            "profile_pic_url":"{default}","hd_profile_pic_url_info":{{"url":"{default}"}},
            "latest_reel_media":null}},"viewer":{{"user":{{"pk":"2000000002"}}}}}}}}"#
        );
        let page: ProfilePage = serde_json::from_str(&profile).unwrap();
        let u = page.profile().unwrap();
        assert_eq!(u.anonymous_picture, Some(true));
        assert_eq!(u.latest_reel_media, None, "a story the viewer may not see");

        let card = format!(
            r#"{{"data":{{"xig_user_by_igid_v2":{{"user_dict":{{"pk":"1000000001",
            "username":"faceless","profile_pic_url":"{default}"}}}}}}}}"#
        );
        let card: HoverCard = serde_json::from_str(&card).unwrap();
        let u = card.user().cloned().unwrap().into_profile(false).unwrap();
        assert_eq!(u.anonymous_picture, Some(true));

        let flagged = PROFILE.replace(
            r#""latest_reel_media":0"#,
            r#""has_anonymous_profile_picture":false,"latest_reel_media":0"#,
        );
        let page: ProfilePage = serde_json::from_str(&flagged).unwrap();
        assert_eq!(
            page.profile().unwrap().anonymous_picture,
            Some(false),
            "a flag, where one comes, is believed"
        );
    }

    #[test]
    fn a_missing_user_is_no_profile() {
        let page: ProfilePage =
            serde_json::from_str(r#"{"data":{"user":null,"viewer":null}}"#).unwrap();
        assert!(!page.is_self());
        assert!(page.profile().is_none());
    }

    #[test]
    fn the_hover_card_carries_the_counters_by_pk() {
        let card = r#"{"data":{"xig_user_by_igid_v2":{"user_dict":{"pk":1000000001,
            "follower_count":1200,"following_count":340,"media_count":5,
            "is_private":false,"friendship_status":{"following":true}}}}}"#;
        let card: HoverCard = serde_json::from_str(card).unwrap();
        let u = card.user().unwrap();
        assert_eq!(u.pk, Pk::new(1_000_000_001));
        assert_eq!(
            u.counters(),
            Counters {
                followers: Some(1200),
                following: Some(340),
            }
        );
        assert_eq!(u.username, None);
        assert_eq!(
            u.friendship_status.as_ref().and_then(|r| r.following),
            Some(true)
        );
    }

    #[test]
    fn a_highlights_tray_has_no_counts_or_dates() {
        let tray = r#"{"data":{"highlights":{"edges":[{"node":{"id":"highlight:17900000000000001",
            "title":"trip","cover_media":{"cropped_image_version":{"url":"https://cdn.test/c.jpg"}},
            "user":{"id":"1000000001"}}},{"node":{"id":"highlight:17900000000000002",
            "title":null,"cover_media":null}}],
            "page_info":{"end_cursor":null,"has_next_page":false}}}}"#;
        let tray = serde_json::from_str::<HighlightsTrayPage>(tray)
            .unwrap()
            .tray()
            .tray;
        assert_eq!(tray.len(), 2);
        assert_eq!(tray[0].id, "highlight:17900000000000001");
        assert_eq!(tray[0].title.as_deref(), Some("trip"));
        assert_eq!(tray[0].media_count, None);
        assert_eq!(tray[0].created_at, None);
        assert_eq!(tray[0].updated_timestamp, None);
        assert!(tray[1].cover_media.is_none());

        let hidden: HighlightsTrayPage =
            serde_json::from_str(r#"{"data":{"highlights":{"edges":[]}}}"#).unwrap();
        assert!(hidden.tray().tray.is_empty());
    }

    const GALLERY: &str = r#"{"data":{"xdt_api__v1__feed__reels_media__connection":{
        "edges":[{"node":{"id":"1000000001","reel_type":"user_reel",
            "user":{"pk":"1000000001","username":"someone"},
            "items":[{"pk":"3600000000000000001","id":"3600000000000000001_1000000001",
                "code":"AbCd","media_type":2,"taken_at":1700000000,"expiring_at":1700086400,
                "image_versions2":{"candidates":[{"url":"https://cdn.test/s.jpg","width":320,"height":568},
                    {"url":"https://cdn.test/b.jpg","width":1080,"height":1920}]},
                "video_versions":[{"type":101,"url":"https://cdn.test/first.mp4"},
                    {"type":102,"url":"https://cdn.test/second.mp4"},
                    {"type":103,"url":"https://cdn.test/third.mp4"}],
                "video_dash_manifest":"<MPD/>",
                "story_bloks_stickers":[{"bloks_sticker":{"sticker_data":{
                    "ig_mention":{"username":"friend","full_name":"A Friend"}}}},
                    {"bloks_sticker":{"sticker_data":{"other":{}}}}]}]},
            "cursor":"1000000001"},
            {"node":{"id":"1000000003","user":{"pk":"1000000003","username":"other"},"items":null}}],
        "page_info":{"end_cursor":"1000000003","has_next_page":true}}}}"#;

    #[test]
    fn a_gallery_reads_as_reels() {
        let page: ReelsPage = serde_json::from_str(GALLERY).unwrap();
        assert_eq!(page.next_cursor(), Some("1000000003"));
        let reels = page.reels();
        assert_eq!(reels.len(), 2);
        assert_eq!(reels[0].id.as_deref(), Some("1000000001"));
        assert!(reels[1].items.is_empty(), "a reel not loaded yet");

        let item = &reels[0].items[0];
        assert_eq!(item.mentioned().collect::<Vec<_>>(), ["friend"]);
        assert_eq!(
            largest(&item.video_versions).unwrap().url,
            "https://cdn.test/first.mp4",
            "with no sizes, the first listed wins, not the last"
        );
        assert_eq!(
            largest(&item.image_versions2.as_ref().unwrap().candidates)
                .unwrap()
                .url,
            "https://cdn.test/b.jpg"
        );
        assert!(item.expiring_at.is_some(), "a story does expire");
    }

    #[test]
    fn highlight_items_do_not_expire() {
        let page = r#"{"data":{"xdt_api__v1__feed__reels_media__connection":{
            "edges":[{"node":{"id":"highlight:17900000000000001","reel_type":"highlight_reel",
            "items":[{"pk":"3600000000000000009","media_type":1,"taken_at":1600000000,
            "expiring_at":1600086400}]}}],
            "page_info":{"has_next_page":false,"end_cursor":"x"}}}}"#;
        let page: ReelsPage = serde_json::from_str(page).unwrap();
        assert_eq!(
            page.next_cursor(),
            None,
            "no next page, whatever the cursor"
        );
        let reels = page.highlights();
        assert_eq!(reels[0].id.as_deref(), Some("highlight:17900000000000001"));
        assert_eq!(reels[0].items[0].expiring_at, None);
    }

    const ROUTES: &str = r#"for (;;);{"__ar":1,"payload":{"payloads":{
        "/someone/":{"error":false,"result":{"type":"route_definition","exports":{
            "rootView":{"props":{"page_logging":"profile"}},
            "hostableView":{"props":{"id":"1000000001","polaris_route":"profile"}}}}},
        "/other/":{"error":false,"result":{"type":"route_definition","exports":{
            "hostableView":{"props":{"id":1000000003}}}}},
        "/explore/tags/x/":{"error":false,"result":{"type":"route_redirect",
            "redirect_result":{"url":"/explore/search/keyword/?q=x"}}}}}}"#;

    #[test]
    fn a_route_definition_names_the_profile_pk() {
        assert_eq!(route_pk(ROUTES, "/someone/"), Some(Pk::new(1_000_000_001)));
        assert_eq!(route_pk(ROUTES, "/other/"), Some(Pk::new(1_000_000_003)));
        assert_eq!(route_pk(ROUTES, "/explore/tags/x/"), None);
        assert_eq!(route_pk(ROUTES, "/nobody/"), None, "only the asked route");
        assert_eq!(route_pk("<html>", "/someone/"), None);
    }

    #[test]
    fn a_route_answer_tells_a_missing_account_from_an_error() {
        assert_eq!(
            route_answer(ROUTES, "/someone/"),
            RouteAnswer::Pk(Pk::new(1_000_000_001))
        );
        assert_eq!(
            route_answer(ROUTES, "/explore/tags/x/"),
            RouteAnswer::NoProfile
        );
        let propless = r#"for (;;);{"payload":{"payloads":{"/nobody/":{"error":false,
            "result":{"type":"route_definition","exports":{"rootView":{"props":{"id":"x"}}}}}}}}"#;
        assert_eq!(route_answer(propless, "/nobody/"), RouteAnswer::NoProfile);
        assert_eq!(route_answer(ROUTES, "/nobody/"), RouteAnswer::Error);
        assert_eq!(route_answer("<html>", "/someone/"), RouteAnswer::Error);
        let envelope = r#"for (;;);{"__ar":1,"error":1000001,"errorSummary":"Something",
            "errorDescription":"Something went wrong","payload":null}"#;
        assert_eq!(route_answer(envelope, "/someone/"), RouteAnswer::Error);
        let entry = r#"for (;;);{"payload":{"payloads":{"/someone/":{"error":true,
            "result":{"exports":{"hostableView":{"props":{"id":"1000000001"}}}}}}}}"#;
        assert_eq!(route_answer(entry, "/someone/"), RouteAnswer::Error);
        let coded = r#"for (;;);{"payload":{"payloads":{"/someone/":{"error":{"code":1}}}}}"#;
        assert_eq!(route_answer(coded, "/someone/"), RouteAnswer::Error);
    }

    #[test]
    fn a_bare_error_entry_is_no_profile() {
        let bare = r#"for (;;);{"__ar":1,"payload":{"payloads":{"/someone/":{"error":true}}}}"#;
        assert_eq!(route_answer(bare, "/someone/"), RouteAnswer::NoProfile);
        let enveloped =
            r#"for (;;);{"error":1357004,"payload":{"payloads":{"/someone/":{"error":true}}}}"#;
        assert_eq!(route_answer(enveloped, "/someone/"), RouteAnswer::Error);
    }

    #[test]
    fn the_error_page_is_told_from_a_profile() {
        let error = r#"<script type="application/json">{"prefetchable":true,"canonicalRouteName":"comet.igweb.PolarisErrorRoute","hostableView":{}}</script>"#;
        assert!(document_is_the_error_page(error));
        let profile = r#"<script type="application/json">{"canonicalRouteName":"comet.igweb.PolarisProfilePostsTabRoute"}</script>"#;
        assert!(!document_is_the_error_page(profile));
    }

    #[test]
    fn a_profile_document_names_its_pk() {
        let document = r#"<!DOCTYPE html><html><head>
            <script type="application/json" data-sjs>{"require":[["Badge",[],{"count":3}]]}</script>
            <script>var props = {"id": 7};</script>
            </head><body>
            <script type="application/json" data-content-len="80" data-sjs>{"require":[["RouteProps",null,null,[{"rootView":{"props":{"id":"1000000001","page_logging":"profile"}}}]]]}</script>
            <script type="application/json">{"props":{"id":"1000000009"}}</script>
            </body></html>"#;
        assert_eq!(document_pk(document), Some(Pk::new(1_000_000_001)));
        let home = r#"<html><script type="application/json">{"require":[["Badge",[],{"count":3}]]}</script>
            <script>{"props":{"id":"1000000001"}}</script></html>"#;
        assert_eq!(document_pk(home), None);
        assert_eq!(document_pk(""), None);
        assert_eq!(
            document_pk(r#"<script type="application/json">{"props":{"id":"1"#),
            None
        );
    }

    #[test]
    fn a_tray_hands_the_gallery_its_leading_run_of_reels_not_seen() {
        let preload = r#""xdt_api__v1__feed__reels_tray":{"broadcasts":[],"tray":[
            {"id":"1000000003","user":{"username":"other"},"latest_reel_media":1700000500,"seen":0},
            {"id":1000000001,"latest_reel_media":1700000000,"seen":1690000000},
            {"user":{},"latest_reel_media":1700000000,"seen":0},
            {"id":"1000000005","latest_reel_media":1700000000,"seen":1700000000},
            {"id":"1000000007","latest_reel_media":1700000000,"seen":0,"muted":true}]},
            "extensions":{}}]]]}"#;
        assert_eq!(
            tray_ids(preload),
            Some(vec!["1000000003".to_string(), "1000000001".to_string()])
        );
        assert_eq!(
            tray_ids(
                r#""xdt_api__v1__feed__reels_tray":{"tray":[{"id":"1","latest_reel_media":5},
                {"id":"2","latest_reel_media":5,"seen":0}]}"#
            ),
            Some(Vec::new())
        );
        assert_eq!(
            tray_ids(
                r#""xdt_api__v1__feed__reels_tray":{"tray":[{"id":"1","latest_reel_media":"5","seen":0}]}"#
            ),
            Some(Vec::new())
        );
        assert_eq!(
            tray_ids(r#"x "xdt_api__v1__feed__reels_tray" : {"tray":[]}"#),
            Some(Vec::new())
        );
        assert_eq!(tray_ids("no tray here"), None);
        assert_eq!(
            tray_ids(r#""xdt_api__v1__feed__reels_tray":{"tray":[{"id":"1"#),
            None,
            "cut short"
        );
        assert_eq!(tray_ids(r#""xdt_api__v1__feed__reels_tray":null"#), None);
    }

    #[test]
    fn a_standalone_reel_reads_as_reels() {
        let page = r#"{"data":{"xdt_api__v1__feed__reels_media":{"reels_media":[
            {"id":"1000000001","reel_type":"user_reel","seen":0,"latest_reel_media":1700000000,
            "user":{"pk":"1000000001","id":"1000000001","username":"someone"},
            "items":[{"pk":"3600000000000000001","id":"3600000000000000001_1000000001",
                "media_type":1,"taken_at":1700000000,"expiring_at":1700086400,
                "image_versions2":{"candidates":[{"url":"https://cdn.test/b.jpg","width":1080,"height":1920}]},
                "video_versions":null}]}],
            "unviewable_authors_infos":[]},
            "xdt_viewer":{"user":{"id":"42","pk":"42"}}},"extensions":{"is_final":true}}"#;
        let page: StandalonePage = serde_json::from_str(page).unwrap();
        let reels = page.reels();
        assert_eq!(reels.len(), 1);
        assert_eq!(reels[0].id.as_deref(), Some("1000000001"));
        assert_eq!(reels[0].items.len(), 1);
        assert!(reels[0].items[0].expiring_at.is_some());

        let none: StandalonePage = serde_json::from_str(
            r#"{"data":{"xdt_api__v1__feed__reels_media":{"reels_media":[],"unviewable_authors_infos":[]}}}"#,
        )
        .unwrap();
        assert!(none.reels().is_empty());
    }

    mod properties {
        use proptest::prelude::*;

        use super::super::tray_ids;

        proptest! {
            #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

            #[test]
            fn a_tray_never_panics_and_names_only_its_own_reels(
                text in ".{0,200}",
                cut in 0usize..400,
            ) {
                let tray = format!(
                    r#""xdt_api__v1__feed__reels_tray":{{"tray":[{{"id":"7","seen":0,"latest_reel_media":9}},{text}]}}"#
                );
                for text in [text.as_str(), tray.get(..cut.min(tray.len())).unwrap_or(&tray), tray.as_str()] {
                    if let Some(ids) = tray_ids(text) {
                        for id in ids {
                            prop_assert!(text.contains(&id), "{id}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_full_size_picture_has_no_size() {
        let page: ProfilePage = serde_json::from_str(PROFILE).unwrap();
        let picture = page
            .user()
            .unwrap()
            .hd_profile_pic_url_info
            .as_ref()
            .unwrap();
        assert_eq!(picture.url, "https://cdn.test/full.jpg");
        assert_eq!((picture.width, picture.height), (None, None));
    }
}
