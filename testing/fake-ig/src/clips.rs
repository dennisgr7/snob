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
//!
//! **The play report** (`snob_ig::web::UNIFIED_CVC`) is judged the same
//! way, from the recording of 2026-11-22 ([`report_of`]), and each one
//! answered is kept ([`PlayReport`]), snob's and the app's; the cold
//! documents' apps send one too, for their first reel, as the web's would
//! once its player started.
//!
//! **A reel's like and its undo** are judged as the recording of
//! 2026-11-22 wrote them ([`like_wrong`]): the reel's own token, the
//! document's count, the like alone naming its container, under the feed's
//! route; each answered is kept ([`Like`]), and the reel stays liked for
//! every later answer that names it. Their names, numbers and roots come
//! through `snob_ig` (`crates/snob-core/tests/no_seen.rs`).
//!
//! **A reel's comments** answer the reels surface's four calls of
//! 2026-11-21, judged as they were written out ([`comments_wrong`]): the
//! popover's count, pages of ten after a cursor the fake handed out, and a
//! thread's first page; each answered is kept ([`CommentCall`]), and a
//! switch pushes back on every one.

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

/// What the fake keeps of its feed: every call answered, and every play
/// report, in order, and whether it pushes back on a report; every like
/// and unlike answered, the reels liked, the reels served as posts, how
/// long a like's answer waits, and whether a like is pushed back on; and
/// the reels' comment calls.
#[derive(Debug, Default)]
pub(crate) struct Clips {
    pub(crate) calls: Vec<ClipsCall>,
    pub(crate) reports: Vec<PlayReport>,
    pub(crate) push_back_on_reports: bool,
    pub(crate) likes: Vec<Like>,
    pub(crate) liked: std::collections::HashSet<u64>,
    pub(crate) posts: std::collections::HashSet<usize>,
    pub(crate) clips_waits: Option<std::time::Duration>,
    pub(crate) like_waits: Option<std::time::Duration>,
    pub(crate) push_back_on_likes: bool,
    pub(crate) comments: Comments,
}

/// One like or unlike the fake answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Like {
    /// A like rather than its undo.
    pub like: bool,
    /// The reel, by its media pk as text.
    pub media_id: String,
    /// The actor it names (`actor_id`).
    pub actor_id: String,
    /// The document's count of mutations it carried.
    pub client_mutation_id: String,
    /// Its `container_module`, on a like alone.
    pub container_module: Option<String>,
    /// Sent by the app of a document rather than by snob.
    pub apps: bool,
    /// Its `__crn`.
    pub route: Option<String>,
    /// Its `Referer`.
    pub referrer: String,
}

/// One play report the fake answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayReport {
    /// The reel, by its media pk as text (`vi`).
    pub vi: String,
    /// The play start's id (`si`).
    pub si: String,
    /// The sound choice (`ps.m`).
    pub muted: bool,
    /// Where the play started (`ps.sa`).
    pub start_ms: u64,
    /// How far it had played (`ps.pf`).
    pub played_ms: u64,
    /// Sent by the app of a document rather than by snob.
    pub apps: bool,
    /// Its `__crn`.
    pub route: Option<String>,
    /// Its `Referer`.
    pub referrer: String,
}

/// The play report's form, written out from the recording of 2026-11-22
/// (56 of 56): `d`, then the page's own fields, `__crn` last.
const REPORT_FIELDS: [&str; 24] = [
    "d",
    "__d",
    "__user",
    "__a",
    "__req",
    "__hs",
    "dpr",
    "__ccg",
    "__rev",
    "__s",
    "__hsi",
    "__dyn",
    "__csr",
    "__hsdp",
    "__hblp",
    "__sjsp",
    "__comet_req",
    "fb_dtsg",
    "jazoest",
    "lsd",
    "__spin_r",
    "__spin_b",
    "__spin_t",
    "__crn",
];

/// What the report of the `n`th reel's play from the top says, under the
/// play id `si`: muted, from 0, played 0, in the web's compact form.
pub fn report_d(n: usize, si: &str) -> String {
    format!(
        r#"{{"pps":null,"ps":{{"m":true,"pf":0,"s":"playing","sa":0}},"si":"{si}","so":"inline::inline","vi":"{}"}}"#,
        reel_pk(n)
    )
}

/// The report `form` makes, from `referrer`, when it is one as the web
/// sends it, else why not: its fields in their order, `d` exactly the
/// web's form of one play start of a reel of the feed, `__crn` the feed's
/// route, and from that reel's own address.
pub(crate) fn report_of(
    form: &[(String, String)],
    referrer: &str,
    apps: bool,
) -> Result<PlayReport, String> {
    let report = report_under(form, referrer, apps, CLIPS_ROUTE)?;
    let Some(n) = (0..REELS_IN_THE_FEED).find(|n| reel_pk(*n).to_string() == report.vi) else {
        return Err("a report of a reel the feed never served".into());
    };
    if !apps && !referrer.ends_with(&format!("/reels/{}/", reel_code(n))) {
        return Err("a report made from another address than its reel's".into());
    }
    Ok(report)
}

/// A story video's play report, as a reel's but under the story viewer's
/// route, of a story of `owner`'s, from its own address; snob's alone.
pub(crate) fn story_report_of(
    form: &[(String, String)],
    referrer: &str,
    owner: impl Fn(&str) -> Option<String>,
) -> Result<PlayReport, String> {
    let report = report_under(form, referrer, false, snob_ig::web::STORIES_ROUTE)?;
    let Some(owner) = owner(&report.vi) else {
        return Err("a report of a story no gallery served".into());
    };
    if !referrer.ends_with(&format!("/stories/{owner}/{}/", report.vi)) {
        return Err("a story's report made from another address than its own".into());
    }
    Ok(report)
}

fn report_under(
    form: &[(String, String)],
    referrer: &str,
    apps: bool,
    wanted: &str,
) -> Result<PlayReport, String> {
    let names: Vec<&str> = form.iter().map(|(name, _)| name.as_str()).collect();
    if names != REPORT_FIELDS {
        return Err(format!("not the web's play report: {names:?}"));
    }
    let field = |name: &str| {
        form.iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    for (name, value) in [
        ("__d", "www"),
        ("__user", "0"),
        ("__a", "1"),
        ("__comet_req", "7"),
    ] {
        if field(name) != Some(value) {
            return Err(format!("a report's {name} is not {value}"));
        }
    }
    let route = field("__crn").map(str::to_string);
    if route.as_deref() != Some(wanted) {
        return Err("a play report off its route".into());
    }
    let d = field("d").unwrap_or_default();
    let parsed: Value = serde_json::from_str(d).map_err(|_| "a d that is not JSON")?;
    let ps = &parsed["ps"];
    let (Some(muted), Some(played_ms), Some(start_ms)) =
        (ps["m"].as_bool(), ps["pf"].as_u64(), ps["sa"].as_u64())
    else {
        return Err("a d whose ps is not the web's".into());
    };
    let si = parsed["si"].as_str().unwrap_or_default().to_string();
    let vi = parsed["vi"].as_str().unwrap_or_default().to_string();
    let written = format!(
        r#"{{"pps":null,"ps":{{"m":{muted},"pf":{played_ms},"s":"playing","sa":{start_ms}}},"si":{},"so":"inline::inline","vi":{}}}"#,
        Value::from(si.as_str()),
        Value::from(vi.as_str()),
    );
    if d != written {
        return Err(format!("not the web's d: {d}"));
    }
    let id = si.strip_prefix('f').unwrap_or_default();
    if id.len() != 16 || !id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("a play id that is not f and sixteen lowercase hex".into());
    }
    Ok(PlayReport {
        vi,
        si,
        muted,
        start_ms,
        played_ms,
        apps,
        route,
        referrer: referrer.to_string(),
    })
}

/// The answer to `report`: its echo, as every one recorded was.
pub(crate) fn report_answer(report: &PlayReport) -> String {
    let body = json!({
        "__ar": 1,
        "rid": "AbCdEfGhIjKlMnOpQrStUv",
        "payload": { "vi": report.vi, "si": report.si, "d": { "c": 0 }, "a": { "t": "s" } },
        "lid": "7000000000000000009",
    });
    format!("for (;;);{body}")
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

/// Why a like's or an unlike's variables are not what the web sent from the
/// reels feed (2026-11-22), written out here: one `input` whose keys are
/// `actor_id`, `client_mutation_id`, the like's `container_module`
/// (`reels_tab`), `media_id` and `tracking_token`, in that order, compact,
/// each a string; the actor the viewer's `av`, the count digits from 1, the
/// media a reel of the feed and the token the one the fake served it with.
/// `None` for any other operation.
pub(crate) fn like_wrong(
    operation: Operation,
    variables: Option<&str>,
    av: &str,
) -> Option<String> {
    let like = match operation.write() {
        Some(mutation) if mutation.of_a_reel() => operation == Operation::LikeReel,
        _ => return None,
    };
    let variables = variables.unwrap_or_default();
    let wrong = |what: &str| {
        Some(format!(
            "{}'s {what}: {variables}",
            operation.friendly_name()
        ))
    };
    let parsed: Value = serde_json::from_str(variables).unwrap_or(Value::Null);
    let input = parsed.get("input");
    let text = |key: &str| {
        input
            .and_then(|input| input.get(key))
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let counted = text("client_mutation_id");
    if counted.is_empty()
        || counted.starts_with('0')
        || !counted.bytes().all(|b| b.is_ascii_digit())
    {
        return wrong("count is not the document's");
    }
    let media = text("media_id");
    let Some(n) = (0..REELS_IN_THE_FEED).find(|n| reel_pk(*n).to_string() == media) else {
        return wrong("media is no reel of the feed");
    };
    let token = format!("fake-tracking-{}", reel_pk(n));
    let container = if like {
        r#","container_module":"reels_tab""#
    } else {
        ""
    };
    let expected = format!(
        r#"{{"input":{{"actor_id":{},"client_mutation_id":{}{container},"media_id":{},"tracking_token":{}}}}}"#,
        Value::from(av),
        Value::from(counted),
        Value::from(media),
        Value::from(token),
    );
    (variables != expected)
        .then(|| wrong("variables are not the web's"))
        .flatten()
}

/// Why a call of the feed came under the wrong route: a next page goes
/// under the feed's own, the container under the route of the page left, a
/// like and its undo under the feed's own.
pub(crate) fn route_wrong(operation: Operation, route: Option<&str>) -> Option<String> {
    match operation {
        Operation::ClipsHomePage if route != Some(CLIPS_ROUTE) => {
            Some("a next page of reels off the feed's route".into())
        }
        Operation::LikeReel | Operation::UnlikeReel if route != Some(CLIPS_ROUTE) => {
            Some("a like off the feed's route".into())
        }
        operation if operation.of_reel_comments() && route != Some(CLIPS_ROUTE) => {
            Some("a reel's comments off the feed's route".into())
        }
        Operation::ClipsSeedMedia => {
            Some("the seed media query is read from a document, never sent".into())
        }
        _ => None,
    }
}

impl Clips {
    /// Writes a like or an unlike down, and keeps the reel liked or not.
    pub(crate) fn liked_now(
        &mut self,
        operation: Operation,
        variables: &Value,
        apps: bool,
        route: Option<&str>,
        referrer: &str,
    ) {
        let input = variables.get("input");
        let text = |key: &str| {
            input
                .and_then(|input| input.get(key))
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let like = operation == Operation::LikeReel;
        let media_id = text("media_id").unwrap_or_default();
        if let Ok(pk) = media_id.parse::<u64>() {
            if like {
                self.liked.insert(pk);
            } else {
                self.liked.remove(&pk);
            }
        }
        self.likes.push(Like {
            like,
            media_id,
            actor_id: text("actor_id").unwrap_or_default(),
            client_mutation_id: text("client_mutation_id").unwrap_or_default(),
            container_module: text("container_module"),
            apps,
            route: route.map(str::to_string),
            referrer: referrer.to_string(),
        });
    }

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

/// A like's or an unlike's answer, as the web was answered (2026-11-22):
/// the reel by its id and whether it is liked now.
pub(crate) fn like_answer(operation: Operation, variables: &Value) -> Value {
    let media = variables
        .get("input")
        .and_then(|input| input.get("media_id"))
        .cloned()
        .unwrap_or(Value::Null);
    json!({
        "data": { operation.root_field(): {
            "media": { "id": media, "has_liked": operation == Operation::LikeReel },
        }},
        "extensions": { "is_final": true },
    })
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

/// How many comments each reel of the feed has: a first page and a next of
/// ten, then the five after them.
pub const COMMENTS_ON_A_REEL: usize = 25;

/// A page of comments, asked for ten as every next page recorded was.
const COMMENTS_PAGE: usize = 10;

/// How many replies a thread holds, and how many of them its first page
/// answers: a comment of every four has a thread, and the first comment's
/// says it has more than it answers, as a short thread of 2026-11-21 did.
pub const REPLIES_IN_A_THREAD: usize = 3;

/// The `i`th comment of the `n`th reel's pk.
pub fn comment_pk(n: usize, i: usize) -> u64 {
    18_000_000_000_000_000 + n as u64 * 1_000 + i as u64
}

/// The `j`th reply under the `i`th comment of the `n`th reel's pk.
pub fn reply_pk(n: usize, i: usize, j: usize) -> u64 {
    18_100_000_000_000_000 + n as u64 * 100_000 + i as u64 * 10 + j as u64
}

/// Which reel and comment `pk` is, when it is a comment of the feed.
fn comment_of_pk(pk: u64) -> Option<(usize, usize)> {
    (0..REELS_IN_THE_FEED).find_map(|n| {
        (0..COMMENTS_ON_A_REEL)
            .find(|i| comment_pk(n, *i) == pk)
            .map(|i| (n, i))
    })
}

/// Whether the `i`th comment of a reel has replies.
fn has_a_thread(i: usize) -> bool {
    i.is_multiple_of(4)
}

/// The cursor after `offset` comments of the `n`th reel: JSON in a string,
/// as every recorded one was, opaque to snob, which hands it back as it
/// came; a cursor the fake did not hand out is refused.
pub fn comments_cursor(n: usize, offset: usize) -> String {
    format!(
        r#"{{"server_cursor":"QVFIfakecomments-{n:02}-{offset:04}","is_server_cursor_inverse":true}}"#
    )
}

fn comments_offset_of(n: usize, cursor: &str) -> Option<usize> {
    (COMMENTS_PAGE..COMMENTS_ON_A_REEL)
        .step_by(COMMENTS_PAGE)
        .find(|offset| comments_cursor(n, *offset) == cursor)
}

/// One of a reel's comment calls the fake answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommentCall {
    pub operation: Operation,
    /// The reel it names (`media_id`), a thread's none.
    pub media_id: Option<String>,
    /// The cursor a next page came after.
    pub after: Option<String>,
    /// The comment a thread is read under.
    pub parent: Option<String>,
    /// Sent by the app of a document rather than by snob.
    pub apps: bool,
    /// Its `__crn`.
    pub route: Option<String>,
    /// Its `Referer`.
    pub referrer: String,
}

/// What the fake keeps of a reel's comment calls: each one answered, and
/// whether it pushes back on them.
#[derive(Debug, Default)]
pub(crate) struct Comments {
    pub(crate) calls: Vec<CommentCall>,
    pub(crate) push_back: bool,
}

/// The flags of a first and a next page, of a thread and of the popover,
/// written out from the recordings of 2026-11-21 apart from `snob_ig`.
const PAGE_FLAGS: &str = concat!(
    r#""__relay_internal__pv__PolarisIsMobileWebrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisLikedByAuthorBadgeEnabledrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisIsLoggedInrelayprovider":true,"#,
    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisPinnedCommentsEnabledrelayprovider":false"#
);
const THREAD_FLAGS: &str = concat!(
    r#""__relay_internal__pv__PolarisIsLoggedInrelayprovider":true,"#,
    r#""__relay_internal__pv__PolarisLikedByAuthorBadgeEnabledrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisPinnedCommentsEnabledrelayprovider":false"#
);
const POPOVER_FLAG: &str =
    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false"#;

/// Which reel of the feed a comment call is of: the one its `media_id`
/// names, or a thread's comment's.
pub(crate) fn reel_of(operation: Operation, variables: &Value) -> Option<usize> {
    let text = |key: &str| variables.get(key).and_then(Value::as_str);
    match operation {
        Operation::ReelReplies => text("parent_comment_id")
            .and_then(|pk| pk.parse().ok())
            .and_then(comment_of_pk)
            .map(|(n, _)| n),
        _ => text("media_id")
            .and_then(|pk| (0..REELS_IN_THE_FEED).find(|n| reel_pk(*n).to_string() == pk)),
    }
}

/// Why a reel's comment call is not what the reels surface sent
/// (2026-11-21): its variables exactly, a reel of the feed, a cursor the
/// fake handed out for that reel, a thread under a comment that has one;
/// and snob's from that reel's own address. `None` for any other
/// operation.
pub(crate) fn comments_wrong(
    operation: Operation,
    variables: Option<&str>,
    referrer: &str,
    apps: bool,
) -> Option<String> {
    if !matches!(
        operation,
        Operation::ReelCommentsHeader
            | Operation::ReelComments
            | Operation::ReelCommentsPage
            | Operation::ReelReplies
    ) {
        return None;
    }
    let variables = variables.unwrap_or_default();
    let wrong = |what: &str| {
        Some(format!(
            "{}'s {what}: {variables}",
            operation.friendly_name()
        ))
    };
    let parsed: Value = serde_json::from_str(variables).unwrap_or(Value::Null);
    let Some(n) = reel_of(operation, &parsed) else {
        return wrong("reel or comment is none of the feed's");
    };
    let media = Value::from(reel_pk(n).to_string());
    let expected = match operation {
        Operation::ReelCommentsHeader => format!(r#"{{"media_id":{media},{POPOVER_FLAG}}}"#),
        Operation::ReelComments => format!(r#"{{"media_id":{media},{PAGE_FLAGS}}}"#),
        Operation::ReelCommentsPage => {
            let after = parsed
                .get("after")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if comments_offset_of(n, after).is_none() {
                return wrong("cursor is not one the reel's comments handed out");
            }
            format!(
                r#"{{"after":{},"first":10,"is_mobile_web":false,"liked_by_author_badge_enabled":false,"media_id":{media},"sort_order":"popular",{PAGE_FLAGS}}}"#,
                Value::from(after)
            )
        }
        _ => {
            let parent = parsed
                .get("parent_comment_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let with_a_thread = parent
                .parse()
                .ok()
                .and_then(comment_of_pk)
                .is_some_and(|(_, i)| has_a_thread(i));
            if !with_a_thread {
                return wrong("comment has no thread");
            }
            format!(
                r#"{{"after":null,"before":null,"parent_comment_id":{},"first":null,"last":null,{THREAD_FLAGS}}}"#,
                Value::from(parent)
            )
        }
    };
    if variables != expected {
        return wrong("variables are not the reels surface's");
    }
    if !apps && !referrer.ends_with(&format!("/reels/{}/", reel_code(n))) {
        return wrong("call made from another address than its reel's");
    }
    None
}

impl Comments {
    /// Writes a comment call down.
    pub(crate) fn heard(
        &mut self,
        operation: Operation,
        variables: &Value,
        apps: bool,
        route: Option<&str>,
        referrer: &str,
    ) {
        let text = |key: &str| {
            variables
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        self.calls.push(CommentCall {
            operation,
            media_id: text("media_id"),
            after: text("after"),
            parent: text("parent_comment_id"),
            apps,
            route: route.map(str::to_string),
            referrer: referrer.to_string(),
        });
    }
}

/// The `i`th comment of the `n`th reel, or the `j`th reply under it, as a
/// node of the recordings of 2026-11-21 writes one, every value invented.
/// The second comment's text carries a right-to-left override, which snob
/// must not print.
fn comment_node(n: usize, i: usize, reply: Option<usize>, base: &str) -> Value {
    let (pk, author, text, parent, replies) = match reply {
        None => (
            comment_pk(n, i),
            i,
            if i == 1 {
                "an invented \u{202e}comment".to_string()
            } else {
                format!("the invented comment {i} of reel {n}")
            },
            Value::Null,
            json!(if has_a_thread(i) {
                REPLIES_IN_A_THREAD + usize::from(i == 0) * 2
            } else {
                0
            }),
        ),
        Some(j) => (
            reply_pk(n, i, j),
            100 + j,
            format!("the invented reply {j} to comment {i}"),
            Value::from(comment_pk(n, i).to_string()),
            Value::Null,
        ),
    };
    let user = 7_000_000_000 + author as u64;
    json!({
        "user": {
            "is_verified": author.is_multiple_of(3),
            "id": user.to_string(),
            "pk": user.to_string(),
            "is_unpublished": false,
            "profile_pic_url": format!("{base}/media/{user}-small.jpg"),
            "username": format!("commenter{author}"),
            "fbid_v2": format!("1784140{user}"),
        },
        "pk": pk.to_string(),
        "created_at": 1_790_000_000 + i as i64 * 60,
        "is_covered": false,
        "is_pinned": null,
        "has_liked_comment": false,
        "child_comment_count": replies,
        "parent_comment_id": parent,
        "restricted_status": null,
        "text": text,
        "giphy_media_info": null,
        "has_translation": false,
        "is_edited": i == 2,
        "fallback_user_info": null,
        "comment_like_count": i * 3,
        "id": pk.to_string(),
        "__typename": "XDTCommentDict",
    })
}

/// The answer to a reel's comment call, once [`comments_wrong`] has taken
/// it: the popover's count, a page of ten from the start or from the
/// cursor, or a thread's first page, under the roots the recordings
/// named. Pictures are on the fake at `base`.
pub(crate) fn comments_answer(
    operation: Operation,
    variables: &Value,
    base: &str,
    owner: u64,
) -> Value {
    let Some(n) = reel_of(operation, variables) else {
        return json!({ "data": null });
    };
    let pk = reel_pk(n);
    let connection = |edges: Vec<Value>, end: Option<String>, next: bool| {
        json!({
            "edges": edges.into_iter().map(|node| json!({ "node": node, "cursor": null })).collect::<Vec<_>>(),
            "geoblocked_comment_notices": [],
            "page_info": {
                "end_cursor": end,
                "has_next_page": next,
                "start_cursor": null,
                "has_previous_page": false,
            },
        })
    };
    let data = match operation {
        Operation::ReelCommentsHeader => json!({ operation.root_field(): {
            "pk": pk.to_string(),
            "comment_count": COMMENTS_ON_A_REEL,
            "commenting_disabled_for_viewer": false,
            "product_type": "clips",
            "user": { "pk": owner.to_string(), "id": owner.to_string() },
            "code": reel_code(n),
            "comments_disabled": null,
            "crosspost_metadata": {},
            "fb_comment_count": null,
            "id": format!("{pk}_{owner}"),
        }}),
        Operation::ReelReplies => {
            let i = variables
                .get("parent_comment_id")
                .and_then(Value::as_str)
                .and_then(|pk| pk.parse().ok())
                .and_then(comment_of_pk)
                .map(|(_, i)| i)
                .unwrap_or_default();
            let replies = (0..REPLIES_IN_A_THREAD)
                .map(|j| comment_node(n, i, Some(j), base))
                .collect();
            let more = i == 0;
            let end = more.then(|| format!("AQHTfakethread{n:02}{i:02}"));
            json!({ operation.root_field(): {
                "child_comments_connection": connection(replies, end, more),
                "id": comment_pk(n, i).to_string(),
            }})
        }
        _ => {
            let from = variables
                .get("after")
                .and_then(Value::as_str)
                .and_then(|after| comments_offset_of(n, after))
                .unwrap_or(0);
            let to = (from + COMMENTS_PAGE).min(COMMENTS_ON_A_REEL);
            let nodes = (from..to).map(|i| comment_node(n, i, None, base)).collect();
            let more = to < COMMENTS_ON_A_REEL;
            json!({ operation.root_field(): {
                "__typename": "XDTMediaDict",
                "comments_connection": connection(nodes, more.then(|| comments_cursor(n, to)), more),
                "id": format!("{pk}_{owner}"),
            }})
        }
    };
    json!({ "data": data, "extensions": { "is_final": true } })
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
        let first = Connection::of(
            &snob_ig::model::clips::preloaded(&preloads, Operation::ClipsHome).unwrap(),
        )
        .unwrap();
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

    /// A like is judged as the web sent it: the reel's own token, a count
    /// from 1, the like alone naming its container, under the feed's route.
    #[test]
    fn a_like_is_judged_as_the_web_sent_it() {
        let pk = reel_pk(2);
        let like = format!(
            r#"{{"input":{{"actor_id":"9","client_mutation_id":"1","container_module":"reels_tab","media_id":"{pk}","tracking_token":"fake-tracking-{pk}"}}}}"#
        );
        let unlike = format!(
            r#"{{"input":{{"actor_id":"9","client_mutation_id":"2","media_id":"{pk}","tracking_token":"fake-tracking-{pk}"}}}}"#
        );
        assert_eq!(like_wrong(Operation::LikeReel, Some(&like), "9"), None);
        assert_eq!(like_wrong(Operation::UnlikeReel, Some(&unlike), "9"), None);
        assert!(like_wrong(Operation::LikeReel, Some(&like), "8").is_some());
        assert!(like_wrong(Operation::UnlikeReel, Some(&like), "9").is_some());
        assert!(like_wrong(Operation::LikeReel, Some(&unlike), "9").is_some());
        let other_token = like.replace(&format!("fake-tracking-{pk}"), "another");
        assert!(like_wrong(Operation::LikeReel, Some(&other_token), "9").is_some());
        let from_zero = like.replace(r#""client_mutation_id":"1""#, r#""client_mutation_id":"0""#);
        assert!(like_wrong(Operation::LikeReel, Some(&from_zero), "9").is_some());
        assert_eq!(like_wrong(Operation::Follow, Some("{}"), "9"), None);
        assert!(route_wrong(Operation::LikeReel, Some("elsewhere")).is_some());
        assert_eq!(route_wrong(Operation::UnlikeReel, Some(CLIPS_ROUTE)), None);
    }

    /// A play report's form, every value invented, of the `n`th reel.
    fn report_form(d: &str) -> Vec<(String, String)> {
        REPORT_FIELDS
            .iter()
            .map(|name| {
                let value = match *name {
                    "d" => d,
                    "__d" => "www",
                    "__user" => "0",
                    "__a" => "1",
                    "__comet_req" => "7",
                    "jazoest" => "21234",
                    "__crn" => CLIPS_ROUTE,
                    _ => "x",
                };
                (name.to_string(), value.to_string())
            })
            .collect()
    }

    #[test]
    fn a_play_report_is_kept_only_as_the_web_sends_it() {
        let si = "f0123456789abcdef";
        let from = format!("http://127.0.0.1:9/reels/{}/", reel_code(2));
        let good = report_form(&report_d(2, si));
        let kept = report_of(&good, &from, false).unwrap();
        assert_eq!(kept.vi, reel_pk(2).to_string());
        assert_eq!(kept.si, si);
        assert!(kept.muted && !kept.apps);
        assert_eq!((kept.start_ms, kept.played_ms), (0, 0));
        assert_eq!(kept.route.as_deref(), Some(CLIPS_ROUTE));
        let echo = snob_ig::model::comet::read(&report_answer(&kept));
        assert!(matches!(
            echo,
            Some(snob_ig::model::comet::Answer::Payload(ref payload))
                if snob_ig::model::comet::echoes(payload, &kept.vi, si)
        ));

        // The app's own goes from wherever its document is.
        assert!(report_of(&good, "http://127.0.0.1:9/reels/", true).is_ok());

        let with = |name: &str, value: &str| {
            let mut form = good.clone();
            for (n, v) in &mut form {
                if n == name {
                    *v = value.to_string();
                }
            }
            form
        };
        let mut missing = good.clone();
        missing.retain(|(name, _)| name != "__hsi");
        let mut extra = good.clone();
        extra.push(("av".into(), "17841400000000001".into()));
        let mut moved = good.clone();
        moved.swap(1, 2);
        for (why, form, referrer) in [
            (
                "another reel's address",
                good.clone(),
                format!("http://127.0.0.1:9/reels/{}/", reel_code(3)),
            ),
            ("a field missing", missing, from.clone()),
            ("a field more", extra, from.clone()),
            ("fields out of order", moved, from.clone()),
            (
                "another route",
                with("__crn", "PolarisFeedRoute"),
                from.clone(),
            ),
            ("another comet_req", with("__comet_req", "1"), from.clone()),
            (
                "a d spaced",
                with("d", &report_d(2, si).replace(',', ", ")),
                from.clone(),
            ),
            (
                "a d of another kind",
                with("d", &report_d(2, si).replace("playing", "paused")),
                from.clone(),
            ),
            (
                "an uppercase id",
                with("d", &report_d(2, "f0123456789ABCDEF")),
                from.clone(),
            ),
            ("a short id", with("d", &report_d(2, "f0123")), from.clone()),
            (
                "a reel never served",
                with(
                    "d",
                    &report_d(2, si).replace(&reel_pk(2).to_string(), "3999999999999999999"),
                ),
                from.clone(),
            ),
        ] {
            assert!(report_of(&form, &referrer, false).is_err(), "{why}");
        }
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

    /// A reel's comments read through the fake as snob reads them: the
    /// count, three pages of ten, ten and five, each reel's own cursor
    /// handed back, every comment once, and a thread under each comment
    /// that has one, its first saying it has more.
    #[test]
    fn a_reels_comments_page_through_to_their_end_and_their_threads_answer() {
        use snob_ig::model::comments::{CommentsHeader, CommentsPage};

        let n = 4;
        let media = json!({ "media_id": reel_pk(n).to_string() });
        let header = CommentsHeader::of(&comments_answer(
            Operation::ReelCommentsHeader,
            &media,
            "b",
            9,
        ))
        .unwrap();
        assert_eq!(header.comment_count, Some(COMMENTS_ON_A_REEL as u64));
        assert_eq!(header.pk.map(MediaPk::get), Some(reel_pk(n)));

        let mut page =
            CommentsPage::comments_of(&comments_answer(Operation::ReelComments, &media, "b", 9))
                .unwrap();
        let mut read: Vec<u64> = Vec::new();
        loop {
            read.extend(page.comments.iter().map(|comment| comment.pk.get()));
            if !page.has_next_page {
                assert!(page.end_cursor.is_none());
                break;
            }
            let after = page.end_cursor.unwrap().as_str().to_string();
            let asked = json!({ "after": after, "media_id": reel_pk(n).to_string() });
            page = CommentsPage::comments_of(&comments_answer(
                Operation::ReelCommentsPage,
                &asked,
                "b",
                9,
            ))
            .unwrap();
        }
        let every: Vec<u64> = (0..COMMENTS_ON_A_REEL).map(|i| comment_pk(n, i)).collect();
        assert_eq!(read, every);

        for (i, more) in [(0, true), (4, false)] {
            let thread = json!({ "parent_comment_id": comment_pk(n, i).to_string() });
            let replies =
                CommentsPage::replies_of(&comments_answer(Operation::ReelReplies, &thread, "b", 9))
                    .unwrap();
            assert_eq!(replies.comments.len(), REPLIES_IN_A_THREAD);
            assert!(
                replies
                    .comments
                    .iter()
                    .all(|reply| reply.parent.map(|p| p.get()) == Some(comment_pk(n, i)))
            );
            assert_eq!(replies.has_next_page, more);
        }
    }

    /// A comment call is held to what the reels surface sent: its exact
    /// variables, a reel of the feed, a cursor that reel's comments handed
    /// out, a thread under a comment with one, from the reel's own address,
    /// under the feed's route.
    #[test]
    fn a_comment_call_is_judged_as_the_reels_surface_sent_it() {
        let n = 2;
        let from = format!("http://127.0.0.1:9/reels/{}/", reel_code(n));
        let media = reel_pk(n);
        let header = format!(r#"{{"media_id":"{media}",{POPOVER_FLAG}}}"#);
        let first = format!(r#"{{"media_id":"{media}",{PAGE_FLAGS}}}"#);
        let next = format!(
            r#"{{"after":{},"first":10,"is_mobile_web":false,"liked_by_author_badge_enabled":false,"media_id":"{media}","sort_order":"popular",{PAGE_FLAGS}}}"#,
            Value::from(comments_cursor(n, 10))
        );
        let thread = format!(
            r#"{{"after":null,"before":null,"parent_comment_id":"{}","first":null,"last":null,{THREAD_FLAGS}}}"#,
            comment_pk(n, 4)
        );
        for (operation, variables) in [
            (Operation::ReelCommentsHeader, &header),
            (Operation::ReelComments, &first),
            (Operation::ReelCommentsPage, &next),
            (Operation::ReelReplies, &thread),
        ] {
            assert_eq!(
                comments_wrong(operation, Some(variables), &from, false),
                None,
                "{operation:?}"
            );
            let elsewhere = format!("http://127.0.0.1:9/reels/{}/", reel_code(n + 1));
            assert!(comments_wrong(operation, Some(variables), &elsewhere, false).is_some());
            assert!(route_wrong(operation, Some("elsewhere")).is_some());
            assert_eq!(route_wrong(operation, Some(CLIPS_ROUTE)), None);
        }
        for (operation, bad) in [
            (Operation::ReelCommentsPage, next.replace("-0010", "-0011")),
            (
                Operation::ReelCommentsPage,
                next.replace(&format!("-{n:02}-"), "-03-"),
            ),
            (
                Operation::ReelCommentsPage,
                next.replace(r#""first":10"#, r#""first":20"#),
            ),
            (
                Operation::ReelReplies,
                thread.replace(&comment_pk(n, 4).to_string(), &comment_pk(n, 5).to_string()),
            ),
            (Operation::ReelComments, first.replace("true", "false")),
            (Operation::ReelCommentsHeader, first.clone()),
            (
                Operation::ReelComments,
                first.replace(&media.to_string(), "3999999999999999999"),
            ),
        ] {
            assert!(
                comments_wrong(operation, Some(&bad), &from, false).is_some(),
                "{operation:?} {bad}"
            );
        }
        assert_eq!(
            comments_wrong(Operation::ClipsHome, Some("{}"), &from, false),
            None
        );
    }
}
