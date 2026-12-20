use serde::Deserialize;
use serde_json::Value;
use snob_core::secret::Secret;

use crate::allowlist::Operation;
use crate::model::post::Media;
use crate::shortcode::MediaPk;

pub const LONGEST_CURSOR: usize = 64 * 1024;

pub const MOST_ITEMS: usize = 64;

pub const REEL: &str = "clips";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor(String);

impl Cursor {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A reel a clips connection served: what the list of reels shown and a
/// play report name. Made only by this module's readers.
///
/// # `a_story_highlight_or_post_video_cannot_be_reported`
///
/// Nothing outside this module builds one, from a media pk, a post or
/// anything else:
///
/// ```compile_fail
/// use snob_ig::model::clips::ServedReel;
/// use snob_ig::shortcode::MediaPk;
/// let _ = ServedReel { pk: MediaPk::new(3_100_000_000_000_000_001) };
/// ```
///
/// ```compile_fail
/// use snob_ig::model::clips::ServedReel;
/// let _: ServedReel = serde_json::from_str(r#"{"pk":"1"}"#).unwrap();
/// ```
///
/// ```compile_fail
/// use snob_ig::model::clips::ServedReel;
/// use snob_ig::model::post::Media;
/// fn reported(post: Media) -> ServedReel { ServedReel::from(post) }
/// ```
///
/// ```compile_fail
/// use snob_ig::model::clips::ServedReel;
/// fn reported(story: snob_ig::model::ReelItem) -> ServedReel { story.into() }
/// ```
///
/// The one way is a clips answer:
///
/// ```
/// use snob_ig::model::clips::{Connection, ServedReel};
/// let answer = r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{
///     "edges":[{"node":{"media":{"pk":"3100000000000000001","product_type":"clips"}}}],
///     "page_info":{"end_cursor":"c1","has_next_page":true}}}}"#;
/// let page = Connection::read(answer).unwrap();
/// let served: &ServedReel = page.items[0].served();
/// assert_eq!(served.pk().get(), 3_100_000_000_000_000_001);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedReel {
    pk: MediaPk,
}

impl ServedReel {
    pub fn pk(&self) -> MediaPk {
        self.pk
    }
}

/// A reel a like or its undo is made to: its pk and the tracking token its
/// page served it with, which the like sends back. Made only by this
/// module's readers ([`ClipsItem::liked`], [`Seed::liked`]).
///
/// ```compile_fail
/// use snob_ig::model::clips::LikedReel;
/// use snob_ig::shortcode::MediaPk;
/// let _ = LikedReel { pk: MediaPk::new(3_100_000_000_000_000_001), token: Default::default() };
/// ```
#[derive(Debug, Clone)]
pub struct LikedReel {
    pk: MediaPk,
    token: Secret,
}

impl LikedReel {
    pub fn pk(&self) -> MediaPk {
        self.pk
    }

    pub(crate) fn token(&self) -> &str {
        self.token.expose()
    }
}

#[derive(Debug, Clone)]
pub struct ClipsItem {
    pub media: Media,
    pub has_liked: Option<bool>,
    pub tracking_token: Option<Secret>,
    served: ServedReel,
}

impl ClipsItem {
    pub fn served(&self) -> &ServedReel {
        &self.served
    }

    pub fn liked(&self) -> Option<LikedReel> {
        Some(LikedReel {
            pk: self.media.pk,
            token: self.tracking_token.clone()?,
        })
    }
}

pub const LONGEST_TOKEN: usize = 4 * 1024;

#[derive(Debug, Clone)]
pub struct Seed {
    pub pk: MediaPk,
    pub code: Option<String>,
    pub product_type: Option<String>,
    pub has_liked: Option<bool>,
    token: Option<Secret>,
}

impl Seed {
    pub fn read(result: &str) -> Option<Self> {
        let result: Value = serde_json::from_str(result).ok()?;
        Self::of(&result)
    }

    pub fn of(result: &Value) -> Option<Self> {
        let media = result
            .get("data")?
            .get(Operation::ClipsSeedMedia.root_field())?;
        let pk = media.get("pk").and_then(|pk| match pk {
            Value::String(pk) => pk.parse().ok(),
            Value::Number(pk) => pk.as_u64(),
            _ => None,
        })?;
        let text = |key: &str| media.get(key).and_then(Value::as_str);
        Some(Self {
            pk: MediaPk::new(pk),
            code: text("code").map(str::to_string),
            product_type: text("product_type").map(str::to_string),
            has_liked: media.get("has_liked").and_then(Value::as_bool),
            token: text("organic_tracking_token")
                .filter(|token| !token.is_empty() && token.len() <= LONGEST_TOKEN)
                .map(Secret::new),
        })
    }

    pub fn is_a_reel(&self) -> bool {
        self.product_type.as_deref() == Some(REEL)
    }

    pub fn liked(&self) -> Option<LikedReel> {
        self.is_a_reel().then_some(())?;
        Some(LikedReel {
            pk: self.pk,
            token: self.token.clone()?,
        })
    }
}

pub fn liked_in(answer: &Value, root: &str, pk: MediaPk) -> Option<bool> {
    let media = answer.get("data")?.get(root)?.get("media")?;
    let id = media.get("id").and_then(|id| match id {
        Value::String(id) => id
            .split_once('_')
            .map_or(id.as_str(), |(pk, _)| pk)
            .parse::<u64>()
            .ok(),
        Value::Number(id) => id.as_u64(),
        _ => None,
    })?;
    (id == pk.get())
        .then(|| media.get("has_liked").and_then(Value::as_bool))
        .flatten()
}

#[derive(Debug, Clone)]
pub struct Connection {
    pub items: Vec<ClipsItem>,
    pub end_cursor: Option<Cursor>,
    pub has_next_page: bool,
    pub left_out: usize,
}

impl Connection {
    pub fn read(body: &str) -> Option<Self> {
        let answer: Value = serde_json::from_str(body).ok()?;
        Self::of(&answer)
    }

    pub fn of(answer: &Value) -> Option<Self> {
        let root = Operation::ClipsHome.root_field();
        let connection = answer.get("data")?.get(root)?;
        let edges = connection.get("edges")?.as_array()?;
        let page_info = connection.get("page_info");
        let end_cursor = page_info
            .and_then(|info| info.get("end_cursor"))
            .and_then(Value::as_str)
            .filter(|cursor| !cursor.is_empty() && cursor.len() <= LONGEST_CURSOR)
            .map(|cursor| Cursor(cursor.to_string()));
        let has_next_page = page_info
            .and_then(|info| info.get("has_next_page"))
            .and_then(Value::as_bool)
            .unwrap_or(false);

        let mut items: Vec<ClipsItem> = Vec::new();
        let mut left_out = 0;
        for edge in edges.iter().take(MOST_ITEMS) {
            match item_of(edge) {
                Some(item) if !items.iter().any(|kept| kept.served == item.served) => {
                    items.push(item);
                }
                _ => left_out += 1,
            }
        }
        left_out += edges.len().saturating_sub(MOST_ITEMS);
        Some(Self {
            items,
            end_cursor,
            has_next_page,
            left_out,
        })
    }

    #[cfg(test)]
    fn preloaded_in(document: &str) -> Option<Self> {
        Self::of(&preloaded(document, Operation::ClipsHome)?)
    }
}

fn item_of(edge: &Value) -> Option<ClipsItem> {
    let media_value = edge.get("node")?.get("media")?;
    if media_value.get("product_type").and_then(Value::as_str) != Some(REEL) {
        return None;
    }
    let media = Media::deserialize(media_value).ok()?;
    let has_liked = media_value.get("has_liked").and_then(Value::as_bool);
    let tracking_token = media_value
        .get("organic_tracking_token")
        .and_then(Value::as_str)
        .filter(|token| !token.is_empty() && token.len() <= LONGEST_TOKEN)
        .map(Secret::new);
    Some(ClipsItem {
        served: ServedReel { pk: media.pk },
        media,
        has_liked,
        tracking_token,
    })
}

pub fn preloaded(document: &str, operation: Operation) -> Option<Value> {
    let marker = format!("\"adp_{}RelayPreloader", operation.friendly_name());
    let mut rest = document;
    while let Some(at) = rest.find(&marker) {
        let after = rest.get(at + marker.len()..)?;
        let close = after.find('"')?;
        let tail = after.get(close + 1..)?;
        rest = tail;
        let Some(value) = tail.trim_start().strip_prefix(',') else {
            continue;
        };
        let Some(Ok(value)) = serde_json::Deserializer::from_str(value)
            .into_iter::<Value>()
            .next()
        else {
            continue;
        };
        if let Some(result) = value.get("__bbox").and_then(|bbox| bbox.get("result")) {
            return Some(result.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(pk: u64, product: &str) -> String {
        format!(
            concat!(
                r#"{{"node":{{"media":{{"__typename":"XDTMediaDict","code":"C{pk}","#,
                r#""id":"{pk}_77","pk":"{pk}","product_type":"{product}","media_type":2,"#,
                r#""has_liked":false,"like_count":12,"comment_count":3,"#,
                r#""organic_tracking_token":"tracking-{pk}","#,
                r#""video_versions":[{{"width":720,"height":1280,"url":"https://x.fbcdn.net/{pk}.mp4"}}],"#,
                r#""user":{{"pk":"77","username":"invented"}}}}}},"cursor":"e{pk}"}}"#
            ),
            pk = pk,
            product = product,
        )
    }

    fn answer(edges: &[String], cursor: &str, more: bool) -> String {
        format!(
            r#"{{"data":{{"xdt_api__v1__clips__home__connection_v2":{{"edges":[{}],"page_info":{{"end_cursor":"{cursor}","has_next_page":{more},"has_previous_page":false,"start_cursor":"s"}}}}}},"extensions":{{"is_final":true}}}}"#,
            edges.join(",")
        )
    }

    #[test]
    fn a_page_reads_its_reels_and_hands_its_cursor_back_as_it_came() {
        let cursor = "QVFIUmVlbHMtaW52ZW50ZWQ=\\u00e9";
        let page = Connection::read(&answer(
            &[edge(11, "clips"), edge(12, "clips")],
            cursor,
            true,
        ))
        .unwrap();
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].served().pk(), MediaPk::new(11));
        assert_eq!(page.items[1].media.code.as_deref(), Some("C12"));
        assert_eq!(page.items[0].has_liked, Some(false));
        assert_eq!(
            page.items[0].tracking_token.as_ref().map(Secret::expose),
            Some("tracking-11")
        );
        assert_eq!(
            page.end_cursor.as_ref().map(Cursor::as_str),
            Some("QVFIUmVlbHMtaW52ZW50ZWQ=\u{e9}")
        );
        assert!(page.has_next_page);
        assert_eq!(page.left_out, 0);
        assert!(!format!("{:?}", page.items[0]).contains("tracking-11"));
    }

    #[test]
    fn only_reels_are_kept_and_a_pk_served_twice_is_kept_once() {
        let page = Connection::read(&answer(
            &[
                edge(11, "clips"),
                edge(12, "ad"),
                edge(11, "clips"),
                edge(13, "feed"),
                r#"{"node":{"media":{"product_type":"clips"}}}"#.to_string(),
                edge(14, "clips"),
            ],
            "c",
            false,
        ))
        .unwrap();
        let pks: Vec<u64> = page.items.iter().map(|i| i.served().pk().get()).collect();
        assert_eq!(pks, [11, 14]);
        assert_eq!(page.left_out, 4);
        assert!(!page.has_next_page);
    }

    #[test]
    fn an_answer_of_another_shape_is_no_page() {
        assert!(Connection::read("").is_none());
        assert!(Connection::read(r#"{"data":null}"#).is_none());
        assert!(
            Connection::read(r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{}}}"#)
                .is_none()
        );
        let no_info = Connection::read(
            r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{"edges":[]}}}"#,
        )
        .unwrap();
        assert!(no_info.end_cursor.is_none() && !no_info.has_next_page);
    }

    #[test]
    fn a_cold_documents_container_is_read_from_its_preloader() {
        let result = answer(&[edge(21, "clips"), edge(22, "clips")], "first", true);
        let document = format!(
            concat!(
                r#"<script type="application/json">{{"require":[["ScheduledServerJS","handle",null,[{{"__bbox":{{"require":[["#,
                r#"["RelayPrefetchedStreamCache","next",[],["adp_PolarisClipsTabDesktopContainerQueryRelayPreloader_0abc",{{"queryID":"1","variables":{{}}}}]],"#,
                r#"["RelayPrefetchedStreamCache","next",[],["adp_PolarisClipsTabDesktopContainerQueryRelayPreloader_0abc",{{"__bbox":{{"complete":true,"result":{}}}}}]]"#,
                r#"]}}}}]]]}}</script>"#
            ),
            result
        );
        let page = Connection::preloaded_in(&document).unwrap();
        let pks: Vec<u64> = page.items.iter().map(|i| i.served().pk().get()).collect();
        assert_eq!(pks, [21, 22]);
        assert_eq!(page.end_cursor.unwrap().as_str(), "first");
        assert!(preloaded(&document, Operation::ClipsHomePage).is_none());
        assert!(Connection::preloaded_in("<html></html>").is_none());
    }

    fn seed(pk: u64, product: &str, token: &str) -> String {
        serde_json::json!({ "data": { Operation::ClipsSeedMedia.root_field(): {
            "pk": pk.to_string(), "code": format!("C{pk}"), "product_type": product,
            "has_liked": true, "organic_tracking_token": token,
        }}})
        .to_string()
    }

    #[test]
    fn only_a_reel_a_document_preloads_with_its_token_is_liked() {
        let reel = Seed::read(&seed(41, REEL, "invented")).expect("a seed");
        assert!(reel.is_a_reel());
        assert_eq!(reel.has_liked, Some(true));
        assert_eq!(reel.code.as_deref(), Some("C41"));
        let liked = reel.liked().expect("a reel");
        assert_eq!(liked.pk().get(), 41);
        assert_eq!(liked.token(), "invented");

        for product in ["feed", "carousel_container", "igtv", "ad", ""] {
            let post = Seed::read(&seed(42, product, "invented")).expect("a seed");
            assert!(!post.is_a_reel(), "{product}");
            assert!(post.liked().is_none(), "{product}");
        }
        assert!(Seed::read(&seed(43, REEL, "")).unwrap().liked().is_none());
        let long = "t".repeat(LONGEST_TOKEN + 1);
        assert!(
            Seed::read(&seed(44, REEL, &long))
                .unwrap()
                .liked()
                .is_none()
        );
        assert!(Seed::read(r#"{"data":{}}"#).is_none());
    }

    #[test]
    fn a_likes_answer_says_how_its_own_reel_stands() {
        let root = Operation::LikeReel.root_field();
        let answer = serde_json::json!({ "data": { root: {
            "media": { "id": "51", "has_liked": true },
        }}});
        assert_eq!(liked_in(&answer, root, MediaPk::new(51)), Some(true));
        assert_eq!(liked_in(&answer, root, MediaPk::new(52)), None);
        let other = Operation::UnlikeReel.root_field();
        assert_eq!(liked_in(&answer, other, MediaPk::new(51)), None);
        let owned = serde_json::json!({ "data": { root: {
            "media": { "id": "51_7", "has_liked": true },
        }}});
        assert_eq!(liked_in(&owned, root, MediaPk::new(51)), Some(true));
        assert_eq!(liked_in(&owned, root, MediaPk::new(7)), None);
        let unsaid = serde_json::json!({ "data": { root: { "media": { "id": "51" } } } });
        assert_eq!(liked_in(&unsaid, root, MediaPk::new(51)), None);
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

            #[test]
            fn a_clips_answer_never_panics_and_names_only_its_own_reels(
                text in ".{0,200}",
                cut in 0usize..2_000,
            ) {
                let whole = answer(&[edge(31, "clips"), text.clone(), edge(32, "clips")], &text, true);
                let cut = whole.char_indices().map(|(i, _)| i).find(|i| *i >= cut).unwrap_or(whole.len());
                for body in [&whole[..cut], whole.as_str(), text.as_str()] {
                    if let Some(page) = Connection::read(body) {
                        for item in &page.items {
                            prop_assert!(body.contains(&item.served().pk().to_string()));
                        }
                        prop_assert!(page.items.len() <= MOST_ITEMS);
                    }
                }
            }

            #[test]
            fn a_document_never_panics_for_its_preloader(
                text in ".{0,300}",
                cut in 0usize..600,
            ) {
                let document = format!(
                    r#"["adp_PolarisClipsTabDesktopContainerQueryRelayPreloader_1",{{"__bbox":{{"result":{text}}}}}]"#
                );
                let cut = document.char_indices().map(|(i, _)| i).find(|i| *i >= cut).unwrap_or(document.len());
                let _ = Connection::preloaded_in(&document[..cut]);
                let _ = Connection::preloaded_in(&text);
                let _ = preloaded(&document, Operation::ClipsHome);
            }

            #[test]
            fn a_seed_never_panics_and_only_a_reel_is_liked(
                text in ".{0,200}",
                cut in 0usize..400,
            ) {
                let whole = seed(61, &text, &text);
                let cut = whole.char_indices().map(|(i, _)| i).find(|i| *i >= cut).unwrap_or(whole.len());
                for result in [&whole[..cut], whole.as_str(), text.as_str()] {
                    if let Some(read) = Seed::read(result)
                        && read.liked().is_some()
                    {
                        prop_assert_eq!(read.product_type.as_deref(), Some(REEL));
                    }
                }
            }
        }
    }
}
