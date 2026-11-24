//! The fake's reels feed: one feed of invented reels, its two calls (the
//! container and the next page), what each reel's item and manifest are, and
//! the cold `/reels/` and `/reels/<code>/` documents, **whose app pages the
//! feed by itself as the web's does** (the recording of 2026-11-22), so a
//! test can see that call refused before it leaves.
//!
//! The variables are judged here as written out from the recordings, apart
//! from `snob_ig::web`, so a call built wrong is refused rather than agreed
//! with. The list of reels shown is named through `snob_ig::web::SEEN_REELS`
//! (`crates/snob-core/tests/no_seen.rs`).

use serde_json::{Value, json};
use snob_ig::allowlist::Operation;
use snob_ig::shortcode::{MediaPk, code_of};
use snob_ig::web::SEEN_REELS;

/// How many reels the feed holds: two on its first page and fifteen on
/// each next, so its third next page is its last and says so.
pub const REELS_IN_THE_FEED: usize = 47;

/// The container's two (every entry recorded).
pub const FIRST_PAGE: usize = 2;

/// What a next page answers, asked for ten (11 of 11 recorded).
pub const NEXT_PAGE: usize = 15;

const FIRST_REEL: u64 = 3_900_000_000_000_000_000;
const REEL_STRIDE: u64 = 1_000;

/// The route a next page is sent under (5 of 5, 2026-11-22).
const CLIPS_ROUTE: &str = "comet.igweb.PolarisClipsTabDesktopProfiledContentRoute";

/// The `n`th reel of the feed's pk.
pub fn reel_pk(n: usize) -> u64 {
    FIRST_REEL + n as u64 * REEL_STRIDE
}

/// The `n`th reel's code, the one its pk spells.
pub fn reel_code(n: usize) -> String {
    code_of(MediaPk::new(reel_pk(n)))
}

/// Which reel of the feed `code` names.
pub fn reel_of_code(code: &str) -> Option<usize> {
    (0..REELS_IN_THE_FEED).find(|n| reel_code(*n) == code)
}

/// The cursor after `offset` reels. Opaque to snob, which hands it back as
/// it came; a cursor the fake did not hand out is refused.
pub fn cursor(offset: usize) -> String {
    format!("QVFIfakeclips-{offset:04}-c2VydmVk")
}

fn offset_of(cursor: &str) -> Option<usize> {
    let offset = cursor
        .strip_prefix("QVFIfakeclips-")?
        .strip_suffix("-c2VydmVk")?;
    (offset.len() == 4)
        .then(|| offset.parse().ok())
        .flatten()
        .filter(|offset| *offset <= REELS_IN_THE_FEED)
}

/// One call of the feed the fake answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipsCall {
    /// The container rather than a next page.
    pub first_page: bool,
    /// The cursor a next page came after.
    pub after: Option<String>,
    /// The pks a next page named as shown, in its order.
    pub shown: Vec<String>,
    /// Sent by the app of a document rather than by snob ([`crate::world::APP_HEADER`]).
    pub apps: bool,
    /// Its `__crn`.
    pub route: Option<String>,
    /// Its `Referer`.
    pub referrer: String,
}

/// What the fake keeps of its feed: every call answered, in order.
#[derive(Debug, Default)]
pub(crate) struct Clips {
    pub(crate) calls: Vec<ClipsCall>,
}

/// Why `variables` are not what the app sends with `operation`: the
/// container's exactly, and a next page's keys in the app's order with a
/// cursor the fake handed out and a list of reels shown in its compact
/// form, ids as text, none twice. `None` for any other operation, and for
/// the app's own variables.
pub(crate) fn variables_wrong(operation: Operation, variables: Option<&str>) -> Option<String> {
    let variables = variables.unwrap_or_default();
    let flags = concat!(
        r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
        r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
        r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true"#
    );
    let wrong = |what: &str| {
        Some(format!(
            "{}'s {what}: {variables}",
            operation.friendly_name()
        ))
    };
    match operation {
        Operation::ClipsHome => {
            let expected = format!(
                r#"{{"data":{{"container_module":"clips_tab_desktop_page"}},"first":2,"useChannelsPagination":false,{flags}}}"#
            );
            (variables != expected)
                .then(|| wrong("variables are not the app's"))
                .flatten()
        }
        Operation::ClipsHomePage => {
            let parsed: Value = serde_json::from_str(variables).unwrap_or(Value::Null);
            let after = parsed
                .get("after")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if offset_of(after).is_none() {
                return wrong("cursor is not one the feed handed out");
            }
            let list = parsed
                .get("data")
                .and_then(|data| data.get(SEEN_REELS))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let ids = shown_in(list);
            if ids.is_empty() {
                return wrong("list of reels shown names none");
            }
            if ids
                .iter()
                .enumerate()
                .any(|(at, id)| ids[..at].contains(id))
            {
                return wrong("list of reels shown names one twice");
            }
            let written: Vec<String> = ids.iter().map(|id| format!(r#"{{"id":"{id}"}}"#)).collect();
            if list != format!("[{}]", written.join(",")) {
                return wrong("list of reels shown is not the app's compact form");
            }
            let expected = format!(
                r#"{{"after":{},"before":null,"data":{{"container_module":"clips_tab_desktop_page",{}:{}}},"first":10,"last":null,{flags}}}"#,
                Value::from(after),
                Value::from(SEEN_REELS),
                Value::from(list),
            );
            (variables != expected)
                .then(|| wrong("variables are not the app's"))
                .flatten()
        }
        _ => None,
    }
}

/// The ids of a list of reels shown, each as text; none when it does not
/// read as one.
fn shown_in(list: &str) -> Vec<String> {
    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(list) else {
        return Vec::new();
    };
    let ids: Option<Vec<String>> = entries
        .iter()
        .map(|entry| {
            let only = entry.as_object().filter(|e| e.len() == 1)?;
            let id = only.get("id")?.as_str()?;
            id.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| id.to_string())
        })
        .collect();
    ids.unwrap_or_default()
}

/// Why a call of the feed came under the wrong route: a next page goes
/// under the feed's own, the container under the route of the page left.
pub(crate) fn route_wrong(operation: Operation, route: Option<&str>) -> Option<String> {
    match operation {
        Operation::ClipsHomePage if route != Some(CLIPS_ROUTE) => {
            Some("a next page of reels off the feed's route".into())
        }
        Operation::ClipsSeedMedia => {
            Some("the seed media query is read from a document, never sent".into())
        }
        _ => None,
    }
}

impl Clips {
    /// Writes `call` down.
    pub(crate) fn heard(
        &mut self,
        operation: Operation,
        variables: &Value,
        apps: bool,
        route: Option<&str>,
        referrer: &str,
    ) {
        let first_page = operation == Operation::ClipsHome;
        let after = variables
            .get("after")
            .and_then(Value::as_str)
            .map(str::to_string);
        let shown = variables
            .get("data")
            .and_then(|data| data.get(SEEN_REELS))
            .and_then(Value::as_str)
            .map(shown_in)
            .unwrap_or_default();
        self.calls.push(ClipsCall {
            first_page,
            after,
            shown,
            apps,
            route: route.map(str::to_string),
            referrer: referrer.to_string(),
        });
    }
}

/// The page `operation` asks for with `variables`: the first two reels, or
/// the fifteen after the cursor, each made by `item`.
pub(crate) fn answer(
    operation: Operation,
    variables: &Value,
    item: impl Fn(usize) -> Value,
) -> Value {
    let from = match operation {
        Operation::ClipsHomePage => variables
            .get("after")
            .and_then(Value::as_str)
            .and_then(offset_of)
            .unwrap_or(REELS_IN_THE_FEED),
        _ => 0,
    };
    let count = if operation == Operation::ClipsHome {
        FIRST_PAGE
    } else {
        NEXT_PAGE
    };
    page(from, count, item)
}

/// `count` reels of the feed from `from`, as a connection answers them.
pub(crate) fn page(from: usize, count: usize, item: impl Fn(usize) -> Value) -> Value {
    let to = (from + count).min(REELS_IN_THE_FEED);
    let edges: Vec<Value> = (from..to)
        .map(|n| json!({ "node": { "media": item(n), "__typename": "XDTClipsItem" }, "cursor": cursor(n + 1) }))
        .collect();
    json!({
        "data": {
            Operation::ClipsHome.root_field(): {
                "edges": edges,
                "page_info": {
                    "end_cursor": cursor(to),
                    "has_next_page": to < REELS_IN_THE_FEED,
                    "has_previous_page": false,
                    "start_cursor": cursor(from),
                },
            }
        },
        "extensions": { "is_final": true },
    })
}

/// The `n`th reel as a clips connection serves it, by `owner` (`pk`,
/// `username`), its files on the fake at `base`: the keys of the items of
/// 2026-11-22, every value invented.
pub(crate) fn item(n: usize, base: &str, owner: (u64, &str)) -> Value {
    let pk = reel_pk(n);
    let (owner_pk, username) = owner;
    json!({
        "__typename": "XDTMediaDict",
        "code": reel_code(n),
        "id": format!("{pk}_{owner_pk}"),
        "pk": pk.to_string(),
        "taken_at": 1_790_000_000 + n as i64 * 60,
        "media_type": 2,
        "product_type": "clips",
        "view_state_item_type": 128,
        "inventory_source": "recommended_clips_chaining_model",
        "video_versions": [
            { "type": 101, "width": 720, "height": 1280, "url": format!("{base}/media/reel-{pk}-progressive.mp4") },
            { "type": 102, "width": 720, "height": 1280, "url": format!("{base}/media/reel-{pk}-progressive.mp4") },
            { "type": 103, "width": 720, "height": 1280, "url": format!("{base}/media/reel-{pk}-progressive.mp4") },
        ],
        "video_dash_manifest": manifest(n, base),
        "image_versions2": {
            "candidates": [{ "width": 720, "height": 1280, "url": format!("{base}/media/reel-{pk}-poster.jpg") }],
            "additional_candidates": {
                "first_frame": { "width": 720, "height": 1280, "url": format!("{base}/media/reel-{pk}-first.jpg") },
            },
        },
        "has_liked": false,
        "like_count": 100 + n,
        "comment_count": 10 + n,
        "like_and_view_counts_disabled": false,
        "view_count": null,
        "caption": { "text": format!("the invented reel number {n}"), "pk": format!("{}", 17_800_000_000_000_000u64 + n as u64) },
        "user": {
            "pk": owner_pk.to_string(),
            "id": owner_pk.to_string(),
            "username": username,
            "full_name": format!("Invented {username}"),
            "profile_pic_url": format!("{base}/media/{owner_pk}-small.jpg"),
            "is_verified": n.is_multiple_of(5),
        },
        "clips_metadata": { "original_sound_info": { "original_audio_title": "Original audio" } },
        "organic_tracking_token": format!("fake-tracking-{pk}"),
    })
}

/// The `n`th reel's manifest: its length, three video tracks of the sizes
/// the recording names (480 to 1920 on the long side, VP9) and its one
/// sound track, each a small file on the fake.
pub fn manifest(n: usize, base: &str) -> String {
    let pk = reel_pk(n);
    let video = |id: &str, width: u32, height: u32, bandwidth: u32| {
        format!(
            concat!(
                r#"<Representation id="{id}" mimeType="video/mp4" codecs="vp09.00.31.08" "#,
                r#"width="{width}" height="{height}" bandwidth="{bandwidth}" frameRate="30" "#,
                r#"FBContentLength="21"><BaseURL>{base}/media/reel-{pk}-{id}.mp4</BaseURL>"#,
                r#"<SegmentBase indexRange="818-933"><Initialization range="0-817"/></SegmentBase>"#,
                r#"</Representation>"#
            ),
            id = id,
            width = width,
            height = height,
            bandwidth = bandwidth,
            base = base,
            pk = pk,
        )
    };
    format!(
        concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?><MPD type="static" mediaPresentationDuration="PT{}.5S">"#,
            r#"<Period id="0"><AdaptationSet id="0" contentType="video">{}{}{}</AdaptationSet>"#,
            r#"<AdaptationSet id="1" contentType="audio"><Representation id="a" mimeType="audio/mp4" "#,
            r#"codecs="mp4a.40.5" bandwidth="64000" FBContentLength="21">"#,
            r#"<BaseURL>{}/media/reel-{}-audio.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#
        ),
        8 + n % 20,
        video("v480", 270, 480, 300_000),
        video("v1280", 720, 1280, 1_200_000),
        video("v1920", 1080, 1920, 3_000_000),
        base,
        pk,
    )
}

/// What a cold reels document at `path` embeds and what its app sends: its
/// preloads (the container's first page, and on `/reels/<code>/` that
/// reel's seed), and the variables of the next page the app asks by itself
/// at once, naming the first reel. `None` when `path` is no reels document.
pub(crate) fn document(path: &str, item: impl Fn(usize) -> Value) -> Option<(String, String)> {
    let seed = match path.strip_prefix("/reels/") {
        Some("") => None,
        Some(rest) => {
            let code = rest.strip_suffix('/')?;
            Some(reel_of_code(code)?)
        }
        None => return None,
    };
    let first = page(0, FIRST_PAGE, &item);
    let mut preloads = format!(
        r#"<script type="application/json">{{"require":[["ScheduledServerJS","handle",null,[{{"__bbox":{{"require":[["RelayPrefetchedStreamCache","next",[],["adp_{}RelayPreloader_0fake",{{"__bbox":{{"complete":true,"result":{}}}}}]]]}}}}]]]}}</script>"#,
        Operation::ClipsHome.friendly_name(),
        first,
    );
    if let Some(n) = seed {
        preloads.push_str(&format!(
            r#"<script type="application/json">{{"require":[["ScheduledServerJS","handle",null,[{{"__bbox":{{"require":[["RelayPrefetchedStreamCache","next",[],["adp_{}RelayPreloader_0fake",{{"__bbox":{{"complete":true,"result":{}}}}}]]]}}}}]]]}}</script>"#,
            Operation::ClipsSeedMedia.friendly_name(),
            json!({ "data": { Operation::ClipsSeedMedia.root_field(): item(n) } }),
        ));
    }
    let shown = format!(r#"[{{"id":"{}"}}]"#, reel_pk(seed.unwrap_or(0)));
    let variables = format!(
        r#"{{"after":{},"before":null,"data":{{"container_module":"clips_tab_desktop_page",{}:{}}},"first":10,"last":null,{}}}"#,
        Value::from(cursor(FIRST_PAGE)),
        Value::from(SEEN_REELS),
        Value::from(shown),
        concat!(
            r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true"#
        ),
    );
    Some((preloads, variables))
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_ig::model::clips::Connection;

    fn invented(n: usize) -> Value {
        item(n, "http://127.0.0.1:9", (1000, "user0"))
    }

    #[test]
    fn the_feed_pages_two_then_fifteen_until_it_ends() {
        let first = Connection::of(&answer(Operation::ClipsHome, &Value::Null, invented)).unwrap();
        assert_eq!(first.items.len(), FIRST_PAGE);
        let mut after = first.end_cursor.unwrap().as_str().to_string();
        let mut served: Vec<u64> = first.items.iter().map(|i| i.served().pk().get()).collect();
        loop {
            let next = Connection::of(&answer(
                Operation::ClipsHomePage,
                &json!({ "after": after }),
                invented,
            ))
            .unwrap();
            served.extend(next.items.iter().map(|i| i.served().pk().get()));
            if !next.has_next_page {
                break;
            }
            after = next.end_cursor.unwrap().as_str().to_string();
        }
        let every: Vec<u64> = (0..REELS_IN_THE_FEED).map(reel_pk).collect();
        assert_eq!(served, every, "each reel once, in order");
    }

    #[test]
    fn a_reels_manifest_reads_with_its_three_tracks_and_its_sound() {
        let read = snob_ig::model::dash::manifest(&manifest(3, "http://127.0.0.1:9")).unwrap();
        assert_eq!(read.videos.len(), 3);
        assert_eq!(read.duration_ms, Some(11_500));
        assert!(read.audio.is_some());
    }

    #[test]
    fn a_cold_reels_document_preloads_its_first_page_and_its_app_pages_on() {
        let (preloads, variables) = document("/reels/", invented).unwrap();
        let first = Connection::preloaded_in(&preloads).unwrap();
        assert_eq!(first.items.len(), FIRST_PAGE);
        assert_eq!(
            variables_wrong(Operation::ClipsHomePage, Some(&variables)),
            None
        );
        let code = reel_code(1);
        let (preloads, _) = document(&format!("/reels/{code}/"), invented).unwrap();
        let seed = snob_ig::model::clips::preloaded(&preloads, Operation::ClipsSeedMedia).unwrap();
        assert_eq!(seed["data"]["xig_fetch_media"]["code"], code.as_str());
        assert!(document("/reels/notacode/", invented).is_none());
        assert!(document("/someone/", invented).is_none());
    }

    #[test]
    fn a_next_page_is_held_to_the_apps_variables() {
        let (_, good) = document("/reels/", invented).unwrap();
        assert_eq!(variables_wrong(Operation::ClipsHomePage, Some(&good)), None);
        for bad in [
            good.replace("QVFIfakeclips-0002", "QVFIfakeclips-9999"),
            good.replace(r#""first":10"#, r#""first":12"#),
            good.replace(r#"\"}]"#, r#"\"},{\"id\":\"3900000000000000000\"}]"#),
            good.replace(r#"[{\"id\""#, r#"[ {\"id\""#),
        ] {
            assert!(
                variables_wrong(Operation::ClipsHomePage, Some(&bad)).is_some(),
                "{bad}"
            );
        }
    }
}
