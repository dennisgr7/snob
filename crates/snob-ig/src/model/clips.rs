//! The reels feed's answers: the clips connection the Reels section pages
//! through, and the Relay preloaders a document embeds.
//!
//! **A [`ServedReel`] is minted here and nowhere else**, one per reel a
//! clips connection served: the token the list of reels shown on the next
//! page, and later a play report, are built from (`web::clips_page`). It has
//! no public constructor and no `Deserialize`, so neither a `Pk`, a post, a
//! story, a highlight nor a profile tab's item can stand in for one.
//!
//! The answers are text Instagram wrote, read in a process that aborts on a
//! panic: read through `serde_json::Value` and `get`, never indexed, and an
//! answer that does not read is no page. Everything but an item's `pk` is
//! optional. An item that is not a reel (`product_type` other than `clips`,
//! an ad's `ad` among them) is dropped, and so is a pk served twice in one
//! answer.

use serde::Deserialize;
use serde_json::Value;
use snob_core::secret::Secret;

use crate::allowlist::Operation;
use crate::model::post::Media;
use crate::shortcode::MediaPk;

/// The longest cursor handed back. Recorded cursors grew about 180
/// characters a page (2026-11-22), so this is some three hundred pages.
pub const LONGEST_CURSOR: usize = 64 * 1024;

/// The most items read from one answer: a page asks ten and was answered
/// fifteen (11 of 11 across the recordings).
pub const MOST_ITEMS: usize = 64;

/// The `product_type` of a reel (77 of 77 organic items, 2026-11-22).
pub const REEL: &str = "clips";

/// A page's `end_cursor`, **handed back byte for byte and never built**: the
/// recorded app sent each one exactly as it came (5 of 5).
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

/// One reel of a page, as served.
#[derive(Debug, Clone)]
pub struct ClipsItem {
    /// The fields a post has, read as a post's are (`post::Media`).
    pub media: Media,
    /// Whether the viewer has liked it, as the answer said (`false` on 77 of
    /// 77, 2026-11-22).
    pub has_liked: Option<bool>,
    /// `organic_tracking_token`, which a like sends back. A tracking value:
    /// never printed or logged.
    pub tracking_token: Option<Secret>,
    served: ServedReel,
}

impl ClipsItem {
    /// The token the list of reels shown and a play report are built from.
    pub fn served(&self) -> &ServedReel {
        &self.served
    }
}

/// A page of the clips connection
/// (`xdt_api__v1__clips__home__connection_v2`), the container's or a next
/// page's.
#[derive(Debug, Clone)]
pub struct Connection {
    pub items: Vec<ClipsItem>,
    /// Where the next page starts; `None` when the answer named none.
    pub end_cursor: Option<Cursor>,
    /// `true` on every page recorded; absent reads as no next page.
    pub has_next_page: bool,
    /// Items left out: not reels, a pk served twice, or not read.
    pub left_out: usize,
}

impl Connection {
    /// A Relay answer's body, `{"data":{<root>:{edges, page_info}}}`.
    pub fn read(body: &str) -> Option<Self> {
        let answer: Value = serde_json::from_str(body).ok()?;
        Self::of(&answer)
    }

    /// The same, from an answer already parsed: a Relay answer, or a
    /// preloader's `result` ([`preloaded`]), which have the same shape.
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

    /// The first page a cold `/reels/` document embeds, from its container's
    /// preloader; nothing is sent to read it.
    pub fn preloaded_in(document: &str) -> Option<Self> {
        Self::of(&preloaded(document, Operation::ClipsHome)?)
    }
}

/// The reel of one edge, `node.media`, when it is one.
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
        .filter(|token| !token.is_empty())
        .map(Secret::new);
    Some(ClipsItem {
        served: ServedReel { pk: media.pk },
        media,
        has_liked,
        tracking_token,
    })
}

/// The `result` of the Relay preloader a document embeds for `operation`:
/// `["adp_<friendly name>RelayPreloader_<hash>",{"__bbox":{"result":...}}]`,
/// as the cold `/reels/` document carries its container's (2026-11-22) and
/// the home document its stories tray's. The name appears once more beside
/// the query's variables, which is passed over. `None` when the document
/// holds none that reads.
pub fn preloaded(document: &str, operation: Operation) -> Option<Value> {
    let marker = format!("\"adp_{}RelayPreloader", operation.friendly_name());
    let mut rest = document;
    while let Some(at) = rest.find(&marker) {
        let after = rest.get(at + marker.len()..)?;
        // The rest of the name, to its closing quote.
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

    /// One edge as the recording shapes it, with invented values.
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
        // The JSON escape is the answer's; the cursor is its value.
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

    mod properties {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

            /// Any answer, a real one cut anywhere included, reads without a
            /// panic, and every reel it hands over is one the text served.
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

            /// Any document reads for a preloader without a panic.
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
        }
    }
}
