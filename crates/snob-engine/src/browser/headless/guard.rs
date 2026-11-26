//! The tab's guard: what the browser pauses on its way out, and the verdict
//! on each. Instagram's app runs on every document the tab loads and sends
//! calls of its own, which snob's own path never sees, so each is judged here.
//!
//! - **Paused by what sends it, not only by where it goes**
//!   (`SENT_BY_A_PAGE`): every request a page's scripts make and every
//!   document, whatever its address. A GET goes on, but one whose query
//!   carries a call only snob's armed POST may send (`held_in_a_get`); a
//!   POST only when the allowlist lets it (`refused_app`); a request whose
//!   address cannot be read fails whatever its method.
//! - **snob's own write goes on only as the request it armed** ([`Armed`]):
//!   the first paused POST matching its address and form exactly, sent from
//!   the frame it was armed on, spends it, and any other write fails. The
//!   Reels section's container, pages and navigation go out the same way,
//!   held to the reels tab's rules (`Tab::Reels`); the app's own fail from
//!   either tab, under any number.
//! - The app's POST to [`CLAIM_HANDED_OUT`] goes on though the allowlist does
//!   not name it, and only with the app's form ([`claim_form`]): its answer
//!   alone hands out `X-IG-WWW-Claim`.
//! - **The view count, the event log, the Facebook sync and the app's two
//!   beacons fail whatever the method** (`EVENTS`): a GET carries a signal as
//!   well as a POST does. The one GET that goes on is the tab's own navigation
//!   to a profile whose name happens to be one of them, and **the one POST is
//!   snob's own play report, as it was armed**, held to the reels tab's rules;
//!   the page's own never goes.
//! - **No video reaches the page**: a muted video plays under every
//!   `--autoplay-policy` (measured on Chromium 153), and Instagram counts a
//!   play from its start. By address as well as by kind, since the player
//!   fetches its pieces with `fetch()`.
//! - **A request paused on its way off Instagram and its CDN fails**
//!   whatever its method ([`off_the_site`]), and the ad-conversion pixels'
//!   hosts are paused by address ([`PIXELS`]), since a script or a picture is
//!   not paused by its kind.
//!
//! **What it cannot see**: a WebSocket, whose handshake `Fetch` never pauses
//! and `Network.setBlockedURLs` does not refuse (measured on Chrome 156), so
//! the browser is started unable to resolve `edge-chat` and Instagram's
//! gateway (`cdp`, `--host-resolver-rules`; no help behind a proxy); a
//! script, a style, a font or a picture from a host [`PIXELS`] does not
//! name; what the network service uploads on its own (Reporting API, NEL);
//! and a route the app takes inside the page. snob never clicks, and the tab
//! goes only where the allowlist lets it.

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{Value, json};
use snob_ig::allowlist::{
    Operation, Rediscovered, document, held_in_a_get, refused_app, refused_asset, refused_from,
};
use snob_ig::client::page::{Method, PageRequest, Tab};
use snob_ig::web::UNIFIED_CVC;
use url::Url;

use crate::browser::cdp::Paused;

/// The one call of the app's let through that the allowlist does not name:
/// sent after every signed-in document load, and the only answer that handed
/// out a claim (13 calls of 13 in the captures of 2026-11-13, 2026-11-14 and
/// 2026-11-21). Matched exactly: a wrong one leaves every read on claim `0`.
const CLAIM_HANDED_OUT: &str = "/api/v1/web/fxcal/ig_sso_users/";

/// Whether `url` is [`CLAIM_HANDED_OUT`] on the site itself, with no query,
/// as the app sends it (26 requests of 26 in the captures of 2026-11-13,
/// 2026-11-14 and 2026-11-21, all to `www.instagram.com`).
fn the_claim_call(url: &Url) -> bool {
    let origin = url.origin().ascii_serialization();
    url.path() == CLAIM_HANDED_OUT
        && url.query().is_none()
        && (origin == snob_ig::client::site().origin().ascii_serialization()
            || super::site::a_tests_own_server(&origin))
}

/// Whether `form` is the one the app posts to [`CLAIM_HANDED_OUT`]: `fb_dtsg`
/// then `jazoest`, the one made from that token, and nothing else (13 of 13
/// in the captures of 2026-11-13, 2026-11-14 and 2026-11-21, each `jazoest`
/// the one of the Relay calls of its document).
fn claim_form(form: &str) -> bool {
    let fields: Vec<(String, String)> = url::form_urlencoded::parse(form.as_bytes())
        .into_owned()
        .collect();
    match fields.as_slice() {
        [(dtsg_name, dtsg), (jazoest_name, sent)] => {
            dtsg_name == "fb_dtsg"
                && jazoest_name == "jazoest"
                && !dtsg.is_empty()
                && *sent == snob_ig::graphql::jazoest(dtsg)
        }
        _ => false,
    }
}

/// Why a call to Facebook is refused.
const FACEBOOK: &str = "the app's sync with Facebook";

/// Where the app's login screens load their ad-conversion pixels from, some
/// as a script or a picture, which no kind in [`SENT_BY_A_PAGE`] pauses
/// (`/accounts/onetap/`, in the captures of 2026-11-13, 2026-11-14 and
/// 2026-11-21). `cdn.fbsbx.com` is left out: the app draws pictures of
/// posts and reels from it.
const PIXELS: [&str; 7] = [
    "*://www.fbsbx.com/*",
    "*://doubleclick.net/*",
    "*://*.doubleclick.net/*",
    "*://google.com/*",
    "*://*.google.com/*",
    "*://googletagmanager.com/*",
    "*://*.googletagmanager.com/*",
];

/// Where the app reports what was seen and done: the view count, its event log
/// and the sync with Facebook outside the API, and its two beacons under it
/// (`/ajax/bz` batches its events, impressions among them; `/ajax/qm/` is the
/// other, whose payload was never recorded; `snob_ig::allowlist`, at
/// `APP_READS`).
const EVENTS: [&str; 5] = [
    "/video/",
    "/logging_client_events",
    "/sync/instagram",
    "/ajax/bz",
    "/ajax/qm/",
];

/// Every piece of video the site would load, feed and reels and stories
/// alike.
pub(super) fn video_patterns() -> Vec<Value> {
    vec![
        json!({ "urlPattern": "*.mp4\\?*", "requestStage": "Request" }),
        json!({ "urlPattern": "*.webm\\?*", "requestStage": "Request" }),
        json!({ "urlPattern": "*.m3u8\\?*", "requestStage": "Request" }),
        json!({ "resourceType": "Media", "requestStage": "Request" }),
    ]
}

/// The kinds of request, as the protocol names them, that are paused whatever
/// their address: everything a page's scripts send (`fetch` is `Fetch`,
/// `navigator.sendBeacon` is `Ping`), and the documents, where a form is
/// posted.
const SENT_BY_A_PAGE: [&str; 7] = [
    "Document",
    "XHR",
    "Fetch",
    "EventSource",
    "Ping",
    "CSPViolationReport",
    "Other",
];

/// Why a page's report of its Content Security Policy is refused.
const CSP_REPORT: &str = "a page's report of its content security policy";

/// The one `Fetch.enable` a target gets: a second would replace it.
pub(super) fn patterns() -> Value {
    let api = [
        // The API, the app's and snob's.
        "*/api/graphql*",
        "*/graphql/query*",
        "*/ajax/*",
        "*/api/v1/*",
    ]
    .map(str::to_string);
    // What the app sends outside the API and snob never does.
    let events = EVENTS.map(|event| format!("*{event}*"));
    let facebook = ["*://facebook.com/*", "*://*.facebook.com/*"].map(str::to_string);
    let pixels = PIXELS.map(str::to_string);
    let mut patterns = video_patterns();
    patterns.extend(
        api.into_iter()
            .chain(events)
            .chain(facebook)
            .chain(pixels)
            .map(|pattern| json!({ "urlPattern": pattern, "requestStage": "Request" })),
    );
    patterns.extend(
        SENT_BY_A_PAGE.map(|kind| json!({ "resourceType": kind, "requestStage": "Request" })),
    );
    json!({ "patterns": patterns })
}

/// The one request of snob's the guard is told to expect, if any: a write,
/// or the Reels section's container, page or navigation, armed by the tab
/// just before it sends one ([`Armed::expect_from`]), spent by the first
/// paused POST that is it ([`Armed::spend`]).
#[derive(Default)]
pub(super) struct Armed(Mutex<Held>);

#[derive(Default)]
struct Held {
    /// The request expected, and the number of the [`Expecting`] that armed
    /// it.
    expected: Option<(u64, Expected)>,
    /// The number the next [`Expecting`] takes.
    next: u64,
}

/// A request of snob's, by what a paused request must match exactly to be
/// it, and the tab whose rules it is held to.
struct Expected {
    url: String,
    form: String,
    tab: Tab,
    /// The main frame of the tab it is sent from, when known: a request
    /// paused from another frame, the other tab's above all, is not it.
    frame: Option<String>,
}

impl Armed {
    /// [`Self::expect_from`] for a write of the account's tab, from any
    /// frame.
    #[cfg(test)]
    pub(super) fn expect(self: &Arc<Self>, request: &PageRequest) -> Expecting {
        self.expect_from(request, Tab::Account, None)
    }

    /// Expects `request`, snob's own about to be fetched from `tab`'s
    /// `frame`, until the guard handed back is dropped, which is once the
    /// fetch has answered or was given up. One at a time: arming again
    /// replaces it.
    pub(super) fn expect_from(
        self: &Arc<Self>,
        request: &PageRequest,
        tab: Tab,
        frame: Option<&str>,
    ) -> Expecting {
        let mut armed = self.lock();
        let number = armed.next;
        armed.next = armed.next.wrapping_add(1);
        armed.expected = Some((
            number,
            Expected {
                url: request.url.clone(),
                form: request.body.clone().unwrap_or_default(),
                tab,
                frame: frame.map(str::to_string),
            },
        ));
        Expecting {
            armed: Arc::clone(self),
            number,
        }
    }

    /// The tab of the request expected, when the POST to `url` with `form`
    /// paused from `frame` is it, which it then spends: a second one like
    /// it is not.
    fn spend(&self, url: &str, form: Option<&str>, frame: Option<&str>) -> Option<Tab> {
        let mut armed = self.lock();
        let is_it = armed.expected.as_ref().is_some_and(|(_, expected)| {
            same_address(&expected.url, url)
                && expected.form == form.unwrap_or_default()
                && expected
                    .frame
                    .as_deref()
                    .is_none_or(|armed_on| frame == Some(armed_on))
        });
        if !is_it {
            return None;
        }
        armed.expected.take().map(|(_, expected)| expected.tab)
    }

    /// The state, whether or not a thread panicked holding it: the guard is
    /// fed by a browser and never panics.
    fn lock(&self) -> std::sync::MutexGuard<'_, Held> {
        crate::platform::system::sync::lock(&self.0)
    }
}

/// While held, the guard expects the write it was made for; dropped, it no
/// longer does, unless another was armed since.
#[must_use = "the write is expected only while this is held"]
pub(super) struct Expecting {
    armed: Arc<Armed>,
    number: u64,
}

impl Drop for Expecting {
    fn drop(&mut self) {
        let mut armed = self.armed.lock();
        if armed
            .expected
            .as_ref()
            .is_some_and(|(number, _)| *number == self.number)
        {
            armed.expected = None;
        }
    }
}

/// Whether two addresses are one, as the browser writes back the one it was
/// asked for: compared parsed, and whole when either does not parse.
fn same_address(asked: &str, paused: &str) -> bool {
    match (Url::parse(asked), Url::parse(paused)) {
        (Ok(asked), Ok(paused)) => asked == paused,
        _ => asked == paused,
    }
}

/// What becomes of one paused request, from the `Fetch.requestPaused`
/// event's `params`, with the numbers the app was seen to send the
/// registry's reads under (`found`) and the write of snob's it was told to
/// expect (`armed`).
pub(super) fn judge(params: &Value, found: &Rediscovered, armed: &Armed) -> Paused {
    let request = &params["request"];
    let url = request["url"].as_str().unwrap_or_default();
    if params["resourceType"] == "Media" || is_video(url) {
        return Paused::Fail(Paused::VIDEO.to_string());
    }
    if params["resourceType"] == "CSPViolationReport" {
        return Paused::Fail(CSP_REPORT.to_string());
    }
    // Nothing can be said of where it goes, so it goes nowhere, a GET too.
    let Ok(parsed) = Url::parse(url) else {
        return Paused::Fail("a request to an address that does not parse".to_string());
    };
    if parsed.host_str().is_some_and(is_facebook) {
        return Paused::Fail(FACEBOOK.to_string());
    }
    if let Some(host) = parsed.host_str()
        && off_the_site(&parsed)
    {
        return Paused::Fail(format!("a call to {host}, off Instagram and its CDN"));
    }
    let path = parsed.path();
    let method = request["method"].as_str();
    // The one event that goes: snob's own play report, as it was armed.
    if method == Some("POST")
        && path == UNIFIED_CVC
        && let Some(verdict) = snobs_report(request, params["frameId"].as_str(), found, armed)
    {
        return verdict;
    }
    if is_an_event(path) && !(method == Some("GET") && a_profile_loaded(params, path)) {
        let method = method.unwrap_or("a request with no method to");
        return Paused::Fail(format!("{method} {path}"));
    }
    match method {
        Some("GET") => match held_in_a_get(&as_sent(request, Method::Get, None)) {
            None => Paused::Continue,
            Some(what) => Paused::Fail(what),
        },
        Some("POST") => judge_post(request, params["frameId"].as_str(), &parsed, found, armed),
        Some(other) => Paused::Fail(format!("{other} {path}")),
        None => Paused::Fail(format!("a request with no method to {path}")),
    }
}

/// A POST, judged on the form it carries and the frame it was paused from.
fn judge_post(
    request: &Value,
    frame: Option<&str>,
    parsed: &Url,
    found: &Rediscovered,
    armed: &Armed,
) -> Paused {
    let url = request["url"].as_str().unwrap_or_default();
    let path = parsed.path();
    let Ok(form) = form_of(request) else {
        return Paused::Fail(format!(
            "POST {path} with a form the browser did not hand over"
        ));
    };
    if the_claim_call(parsed) && form.as_deref().is_some_and(claim_form) {
        return Paused::Continue;
    }
    let sent = as_sent(request, Method::Post, form);
    // snob's own, held to the allowlist of the tab it was armed on, as
    // everything of snob's is.
    if let Some(tab) = armed.spend(url, sent.body.as_deref(), frame) {
        return match refused_from(tab, &sent, found) {
            None => Paused::Continue,
            Some(what) => Paused::Fail(what),
        };
    }
    match refused_app(&sent, found) {
        None => Paused::Continue,
        Some(what) => {
            warn_of_a_rotation(sent.body.as_deref());
            match operation_named(sent.body.as_deref()) {
                Some(name) => Paused::Fail(format!("{what} ({name})")),
                None => Paused::Fail(what),
            }
        }
    }
}

/// The verdict on a play report paused from `frame`, when it is the one
/// snob armed, which it then spends: held to the allowlist of the tab it was
/// armed on. `None` for any other, which fails as every event does.
fn snobs_report(
    request: &Value,
    frame: Option<&str>,
    found: &Rediscovered,
    armed: &Armed,
) -> Option<Paused> {
    let url = request["url"].as_str().unwrap_or_default();
    let form = form_of(request).ok()?;
    let tab = armed.spend(url, form.as_deref(), frame)?;
    let sent = as_sent(request, Method::Post, form);
    Some(match refused_from(tab, &sent, found) {
        None => Paused::Continue,
        Some(what) => Paused::Fail(what),
    })
}

/// The paused `request` as the allowlist reads one: its address, its
/// headers and its form.
fn as_sent(request: &Value, method: Method, form: Option<String>) -> PageRequest {
    let headers: Vec<(String, String)> = request["headers"]
        .as_object()
        .map(|headers| {
            headers
                .iter()
                .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    PageRequest {
        method,
        url: request["url"].as_str().unwrap_or_default().to_string(),
        headers,
        referrer: String::new(),
        body: form,
        navigate: false,
        cap: 0,
        timeout_ms: 0,
    }
}

/// The operation a refused Relay form says it is, for the log: a refusal read
/// back as `POST /graphql/query` alone says nothing of whether the app was kept
/// from its feed, its tray or a beacon.
fn operation_named(form: Option<&str>) -> Option<String> {
    let name = url::form_urlencoded::parse(form?.as_bytes())
        .find(|(name, _)| name == "fb_api_req_friendly_name")?
        .1;
    let plain = !name.is_empty()
        && name.len() <= 100
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    plain.then(|| name.into_owned())
}

/// The form a paused POST carries: `None` for none at all, and an error when
/// the browser says there is one and does not hand it over, which is judged
/// as the worst it could be.
pub(super) fn form_of(request: &Value) -> Result<Option<String>, ()> {
    if let Some(form) = request["postData"].as_str() {
        return Ok(Some(form.to_string()));
    }
    if let Some(entries) = request["postDataEntries"].as_array() {
        let mut bytes = Vec::new();
        for entry in entries {
            let piece = entry["bytes"].as_str().unwrap_or_default();
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(piece)
                .map_err(|_| ())?;
            bytes.extend(decoded);
        }
        return String::from_utf8(bytes).map(Some).map_err(|_| ());
    }
    if request["hasPostData"].as_bool().unwrap_or(false) {
        return Err(());
    }
    Ok(None)
}

/// Says so when a refused form names one of the registry's operations under
/// another `doc_id`: the app has most likely moved to a new one, and the
/// registry's reads with it would be refused next.
fn warn_of_a_rotation(form: Option<&str>) {
    let Some(form) = form else {
        return;
    };
    let fields: Vec<(String, String)> = url::form_urlencoded::parse(form.as_bytes())
        .into_owned()
        .collect();
    let field = |name: &str| {
        fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let (Some(name), Some(doc_id)) = (field("fb_api_req_friendly_name"), field("doc_id")) else {
        return;
    };
    if let Some(operation) = Operation::named(name)
        && operation.doc_id() != doc_id
    {
        tracing::warn!(
            operation = name,
            doc_id,
            registry = operation.doc_id(),
            "the app sent one of the registry's operations under another doc_id"
        );
    }
}

/// Whether `path` is under one of [`EVENTS`].
fn is_an_event(path: &str) -> bool {
    EVENTS.iter().any(|event| path.starts_with(event))
}

/// Whether the paused request is a document the tab loads, a profile's own
/// page (`snob_ig::allowlist::document`): the one way a GET of a path that
/// starts like one of [`EVENTS`] is not the app's signal, since an account
/// may be called `video`.
fn a_profile_loaded(params: &Value, path: &str) -> bool {
    params["resourceType"] == "Document" && document(path)
}

/// A piece of video, by its address.
fn is_video(url: &str) -> bool {
    [".mp4?", ".webm?", ".m3u8?"]
        .iter()
        .any(|video| url.contains(video))
}

fn is_facebook(host: &str) -> bool {
    host == "facebook.com" || host.ends_with(".facebook.com")
}

/// Whether `url` names a host that is neither Instagram's, nor one its media
/// comes from (`snob_ig::allowlist::refused_asset`), nor the site's own when
/// that is not Instagram (a test's server). Every document, fetch, XHR,
/// beacon and other request of the app's went to those alone but Facebook's
/// and the pixels' (captures of 2026-11-13, 2026-11-14 and 2026-11-21).
fn off_the_site(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    if crate::browser::cdp::is_instagram(host) {
        return false;
    }
    let site = snob_ig::client::site().origin().ascii_serialization();
    refused_asset(&site, url.as_str()).is_some()
        && !super::site::a_tests_own_server(&url.origin().ascii_serialization())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SITE: &str = "https://www.instagram.com";

    /// A call judged with no number rediscovered and no write expected.
    fn judge(params: &Value) -> Paused {
        super::judge(params, &Rediscovered::default(), &Armed::default())
    }

    fn paused(method: &str, url: &str, request: Value) -> Value {
        let mut request = request;
        request["method"] = json!(method);
        request["url"] = json!(url);
        json!({ "requestId": "interception-1", "resourceType": "Fetch", "request": request })
    }

    fn relay_form(name: &str, doc_id: &str, variables: &str) -> String {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_dtsg", "relay:token"),
                ("fb_api_req_friendly_name", name),
                ("variables", variables),
                ("doc_id", doc_id),
            ])
            .finish()
    }

    fn relay(name: &str, doc_id: &str) -> Value {
        relay_asking(name, doc_id, r#"{"id":"2345678901"}"#)
    }

    fn relay_asking(name: &str, doc_id: &str, variables: &str) -> Value {
        paused(
            "POST",
            &format!("{SITE}/api/graphql"),
            json!({
                "headers": { "X-FB-Friendly-Name": name, "Content-Type": "application/x-www-form-urlencoded" },
                "hasPostData": true,
                "postData": relay_form(name, doc_id, variables),
            }),
        )
    }

    fn fails(verdict: &Paused) -> bool {
        matches!(verdict, Paused::Fail(_))
    }

    #[test]
    fn a_get_goes_on() {
        for url in [
            format!("{SITE}/api/v1/friendships/2345678901/followers/?count=12"),
            format!("{SITE}/api/graphql"),
            format!("{SITE}/ajax/bulk-route-definitions/"),
        ] {
            assert_eq!(judge(&paused("GET", &url, json!({}))), Paused::Continue);
        }
    }

    #[test]
    fn a_query_of_the_registrys_goes_on() {
        let hover = Operation::HoverCard;
        assert_eq!(
            judge(&relay(hover.friendly_name(), hover.doc_id())),
            Paused::Continue
        );
    }

    #[test]
    fn the_route_definitions_go_on() {
        let form = "route_urls[0]=%2Fsomeone%2F&routing_namespace=igx_www&__a=1";
        let routes = paused(
            "POST",
            &format!("{SITE}/ajax/bulk-route-definitions/"),
            json!({ "hasPostData": true, "postData": form }),
        );
        assert_eq!(judge(&routes), Paused::Continue);
    }

    /// The app's boot reads that write nothing go on, by name and number, or
    /// by name and the key they ask by; the beacons, the inbox, a grid that
    /// does not ask for one, and everything else it POSTs do not.
    #[test]
    fn the_apps_boot_reads_go_on_and_its_beacons_do_not() {
        let note = "PolarisProfileNoteBubbleQuery";
        assert_eq!(judge(&relay(note, "38260824646898178")), Paused::Continue);
        // Under another number it is anybody's guess.
        assert!(fails(&judge(&relay(note, "1000000000000001"))));
        // Held by the key they ask by, under any number, as they moved
        // between 2026-10-01 and 2026-11-13; not without it.
        for (name, asks) in [
            (
                "QuickPromotionSupportIGSchemaBatchFetchQuery",
                r#"{"scale":1,"surface_nux_ids":["1"],"trigger_context":null}"#,
            ),
            (
                "IGDBadgeCountOffMsysQuery",
                r#"{"device_id_for_iris_subscription":"1"}"#,
            ),
            (
                "PolarisProfilePostsQuery",
                r#"{"data":{"count":12},"username":"someone"}"#,
            ),
        ] {
            for doc_id in ["28774579702164828", "1000000000000001"] {
                let sent = relay_asking(name, doc_id, asks);
                assert_eq!(judge(&sent), Paused::Continue, "{name} {doc_id}");
            }
            assert!(fails(&judge(&relay(name, "28774579702164828"))), "{name}");
        }
        for name in [
            "IGDThreadDetailQuery",
            "PolarisProfilePostsQuery",
            "PolarisProfileSuggestedUsersWithPreloadableQuery",
            "PolarisAPIGetFrCookieQuery",
        ] {
            assert!(fails(&judge(&relay(name, "28570182382647478"))), "{name}");
        }
        for path in ["/ajax/bz", "/ajax/qm/", "/ajax/navigation/"] {
            let post = paused(
                "POST",
                &format!("{SITE}{path}"),
                json!({ "hasPostData": true, "postData": "a=b" }),
            );
            assert!(fails(&judge(&post)), "{path}");
        }
    }

    /// A read the app was seen to send under a number the registry does not
    /// hold goes on under that number, the app's own call included. (What
    /// refuses it without the number is `allowlist`'s test: a refusal of a
    /// registry name under another number warns, and only the test of that
    /// warning may do it here, since a callsite first reached without its
    /// subscriber is not logged for the one that follows.)
    #[test]
    fn a_read_goes_on_under_the_number_the_app_was_seen_to_send() {
        let hover = Operation::HoverCard;
        let moved = "1000000000000777";
        let sent = relay(hover.friendly_name(), moved);
        let found = Rediscovered::of(hover, moved);
        assert_eq!(
            super::judge(&sent, &found, &Armed::default()),
            Paused::Continue
        );
    }

    /// The stories ads pool the app sends as the home page loads and as the
    /// viewer opens (the capture of 2026-11-21) fails, on its own endpoint
    /// and on `/api/graphql`.
    #[test]
    fn the_stories_ads_pool_fails() {
        // In pieces, since only `no_seen.rs` may spell the call.
        let name = ["PolarisStoriesV3Ads", "PoolQuery"].concat();
        let path = ["/ads/igwww", "_ads_graphql/"].concat();
        let doc_id = ["3978978384", "7335845"].concat();
        let variables = r#"{"data":{"is_prefetch":false,"entry_point_index":3}}"#;
        let pooled = paused(
            "POST",
            &format!("{SITE}{path}"),
            json!({
                "headers": { "X-FB-Friendly-Name": name, "Content-Type": "application/x-www-form-urlencoded" },
                "hasPostData": true,
                "postData": relay_form(&name, &doc_id, variables),
            }),
        );
        assert!(fails(&judge(&pooled)));
        assert!(fails(&judge(&relay_asking(&name, &doc_id, variables))));
    }

    /// A Relay call the registry does not name is refused, whatever it
    /// calls itself.
    #[test]
    fn a_relay_call_not_in_the_registry_fails() {
        let verdict = judge(&relay("SomeBadgeQuery", "1000000000000001"));
        assert_eq!(
            verdict,
            Paused::Fail("POST /api/graphql (SomeBadgeQuery)".to_string())
        );
    }

    /// A follow or an unfollow the app sends on its own fails under any
    /// number, the seed's included, and is named in the log.
    #[test]
    fn the_apps_own_follow_and_unfollow_fail() {
        for write in [Operation::Follow, Operation::Unfollow] {
            for doc_id in [write.doc_id(), "1000000000000003"] {
                let mut sent = relay(write.friendly_name(), doc_id);
                sent["request"]["url"] = json!(format!("{SITE}{}", write.path()));
                assert_eq!(
                    judge(&sent),
                    Paused::Fail(format!("POST {} ({})", write.path(), write.friendly_name())),
                    "{write:?} under {doc_id}"
                );
            }
        }
    }

    /// snob's own write goes on as the request armed, matched whole, once,
    /// and only while it is armed: another write while it is, the same one
    /// a second time, and the same one once the fetch has answered all fail.
    #[test]
    fn snobs_own_write_goes_on_once_and_only_as_armed() {
        let follow = Operation::Follow;
        let url = format!("{SITE}{}", follow.path());
        let paused_write = |form: &str| {
            paused(
                "POST",
                &url,
                json!({
                    "headers": { "X-FB-Friendly-Name": follow.friendly_name() },
                    "hasPostData": true,
                    "postData": form,
                }),
            )
        };
        let ours = relay_form(
            follow.friendly_name(),
            follow.doc_id(),
            r#"{"id":"2345678901"}"#,
        );
        let theirs = ours.replace("2345678901", "2345678902");
        let request = PageRequest {
            method: Method::Post,
            url: url.clone(),
            headers: Vec::new(),
            referrer: String::new(),
            body: Some(ours.clone()),
            navigate: false,
            cap: 0,
            timeout_ms: 0,
        };
        let found = Rediscovered::default();
        let armed = Arc::new(Armed::default());
        let judged = |form: &str| super::judge(&paused_write(form), &found, &armed);

        assert!(fails(&judged(&ours)), "not armed yet");
        let expecting = armed.expect(&request);
        assert!(fails(&judged(&theirs)), "another write while armed");
        assert_eq!(judged(&ours), Paused::Continue, "the write armed");
        assert!(fails(&judged(&ours)), "spent");
        drop(expecting);

        let expecting = armed.expect(&request);
        drop(expecting);
        assert!(fails(&judged(&ours)), "the fetch answered without it");

        // A guard dropped late does not take away a write armed since.
        let first = armed.expect(&request);
        let second = armed.expect(&request);
        drop(first);
        assert_eq!(judged(&ours), Paused::Continue, "the second armed");
        drop(second);
    }

    /// A write armed is still held to the allowlist: a form under a name
    /// that is no write's does not go on by matching.
    #[test]
    fn a_write_armed_is_still_held_to_the_allowlist() {
        let url = format!("{SITE}/api/graphql");
        let form = relay_form(
            "SomeBadgeQuery",
            "1000000000000001",
            r#"{"id":"2345678901"}"#,
        );
        let request = PageRequest {
            method: Method::Post,
            url: url.clone(),
            headers: Vec::new(),
            referrer: String::new(),
            body: Some(form.clone()),
            navigate: false,
            cap: 0,
            timeout_ms: 0,
        };
        let armed = Arc::new(Armed::default());
        let _expecting = armed.expect(&request);
        let sent = paused(
            "POST",
            &url,
            json!({ "headers": { "X-FB-Friendly-Name": "SomeBadgeQuery" }, "hasPostData": true, "postData": form }),
        );
        assert!(fails(&super::judge(
            &sent,
            &Rediscovered::default(),
            &armed
        )));
    }

    /// A name that is not a plain identifier is not repeated into the log.
    #[test]
    fn a_refused_operation_is_named_only_when_its_name_is_plain() {
        assert_eq!(
            super::operation_named(Some("a=1&fb_api_req_friendly_name=FeedQuery_x1")),
            Some("FeedQuery_x1".to_string())
        );
        for form in [
            "fb_api_req_friendly_name=",
            "fb_api_req_friendly_name=a%0Ab",
            "fb_api_req_friendly_name=%3Cscript%3E",
            "doc_id=1",
        ] {
            assert_eq!(super::operation_named(Some(form)), None, "{form}");
        }
        assert_eq!(super::operation_named(None), None);
    }

    #[test]
    fn a_post_to_the_rest_api_fails() {
        let post = paused(
            "POST",
            &format!("{SITE}/api/v1/web/some/thing/"),
            json!({ "hasPostData": true, "postData": "a=b" }),
        );
        assert_eq!(
            judge(&post),
            Paused::Fail("POST /api/v1/web/some/thing/".to_string())
        );
    }

    /// The app's POST that hands out the claim goes on with the app's form,
    /// whole or in pieces; any other form, none, and the same form to another
    /// path under the same API, with a query, or to another of Instagram's
    /// hosts are any other POST.
    #[test]
    fn only_the_apps_form_to_the_call_that_hands_out_the_claim_goes_on() {
        let url = format!("{SITE}{CLAIM_HANDED_OUT}");
        let form = |pairs: &[(&str, &str)]| {
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(pairs)
                .finish()
        };
        let token = "NAf:relay:token";
        let made = snob_ig::graphql::jazoest(token);
        let apps = form(&[("fb_dtsg", token), ("jazoest", &made)]);
        let posted = |form: &str| json!({ "hasPostData": true, "postData": form });
        assert_eq!(
            judge(&paused("POST", &url, posted(&apps))),
            Paused::Continue
        );
        let (first, second) = apps.split_at(apps.len() / 2);
        let encode = |piece: &str| base64::engine::general_purpose::STANDARD.encode(piece);
        let pieces = json!({
            "hasPostData": true,
            "postDataEntries": [ { "bytes": encode(first) }, { "bytes": encode(second) } ],
        });
        assert_eq!(judge(&paused("POST", &url, pieces)), Paused::Continue);

        for other in [
            form(&[("jazoest", &made), ("fb_dtsg", token)]),
            form(&[("fb_dtsg", token), ("jazoest", "21234")]),
            form(&[("fb_dtsg", token), ("jazoest", "x")]),
            form(&[("fb_dtsg", ""), ("jazoest", &snob_ig::graphql::jazoest(""))]),
            form(&[("fb_dtsg", token)]),
            form(&[("fb_dtsg", token), ("jazoest", &made), ("a", "b")]),
            form(&[("fb_dtsg", token), ("jazoest", &made), ("jazoest", &made)]),
            "a=b".to_string(),
            String::new(),
        ] {
            assert!(
                fails(&judge(&paused("POST", &url, posted(&other)))),
                "{other}"
            );
        }
        for none in [
            json!({}),
            json!({ "hasPostData": false }),
            json!({ "hasPostData": true, "postDataEntries": [] }),
            json!({ "hasPostData": true }),
        ] {
            assert!(fails(&judge(&paused("POST", &url, none.clone()))), "{none}");
        }
        for beside in [
            format!("{SITE}/api/v1/web/fxcal/other/"),
            format!("{SITE}{CLAIM_HANDED_OUT}?anything=1"),
            format!("{SITE}{CLAIM_HANDED_OUT}?"),
            format!("https://i.instagram.com{CLAIM_HANDED_OUT}"),
            format!("http://www.instagram.com{CLAIM_HANDED_OUT}"),
        ] {
            assert!(
                fails(&judge(&paused("POST", &beside, posted(&apps)))),
                "{beside}"
            );
        }
        // A test's own server stands in for the site.
        let tests = format!("http://127.0.0.1:8080{CLAIM_HANDED_OUT}");
        assert_eq!(
            judge(&paused("POST", &tests, posted(&apps))),
            Paused::Continue
        );
    }

    proptest::proptest! {
        /// Any form at all is read without a panic, and is the app's only
        /// when it decodes to `fb_dtsg`, a token, then that token's
        /// `jazoest`, and nothing else.
        #[test]
        fn the_claim_form_never_panics_and_is_only_the_apps(form in ".*") {
            let fields: Vec<(String, String)> = url::form_urlencoded::parse(form.as_bytes())
                .into_owned()
                .collect();
            let apps = matches!(
                fields.as_slice(),
                [(dtsg_name, dtsg), (jazoest_name, sent)]
                    if dtsg_name == "fb_dtsg"
                        && jazoest_name == "jazoest"
                        && !dtsg.is_empty()
                        && *sent == snob_ig::graphql::jazoest(dtsg)
            );
            proptest::prop_assert_eq!(claim_form(&form), apps);
        }

        /// The app's form is the app's whatever its token.
        #[test]
        fn the_apps_claim_form_is_the_apps_whatever_its_token(token in ".+") {
            let form = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("fb_dtsg", token.as_str()),
                    ("jazoest", &snob_ig::graphql::jazoest(&token)),
                ])
                .finish();
            proptest::prop_assert!(claim_form(&form), "{}", form);
        }
    }

    /// The view count, the event log, the sync and the app's beacons fail as
    /// a GET too, a pixel or a query string being as good a carrier as a
    /// form.
    #[test]
    fn the_event_paths_fail_whatever_the_method() {
        for path in [
            "/video/x/",
            "/video/x/?media=1",
            "/sync/instagram/",
            "/logging_client_events",
            "/logging_client_events?e=1",
            "/ajax/bz",
            "/ajax/bz?__a=1&q=x",
            "/ajax/qm/",
            "/ajax/qm/?__a=1",
        ] {
            let url = format!("{SITE}{path}");
            let post = paused(
                "POST",
                &url,
                json!({ "hasPostData": true, "postData": "a=b" }),
            );
            assert!(fails(&judge(&post)), "POST {path}");
            for kind in ["Fetch", "XHR", "Image", "Ping", "Document"] {
                let mut get = paused("GET", &url, json!({}));
                get["resourceType"] = json!(kind);
                assert!(fails(&judge(&get)), "GET {path} as {kind}");
            }
        }
    }

    /// An account may be called `video`: the tab loading its profile is not
    /// the view count, though a fetch of the same address would be.
    #[test]
    fn a_profile_named_like_an_event_path_still_loads() {
        for path in ["/video/", "/logging_client_events/"] {
            let mut load = paused("GET", &format!("{SITE}{path}"), json!({}));
            load["resourceType"] = json!("Document");
            assert_eq!(judge(&load), Paused::Continue, "{path}");
            load["resourceType"] = json!("Fetch");
            assert!(fails(&judge(&load)), "{path}");
        }
    }

    #[test]
    fn facebook_fails_whatever_the_method() {
        for url in [
            "https://facebook.com/instagram/login_sync/",
            "https://www.facebook.com/instagram/login_sync/",
        ] {
            for method in ["GET", "POST"] {
                assert_eq!(
                    judge(&paused(method, url, json!({}))),
                    Paused::Fail(FACEBOOK.to_string()),
                    "{method} {url}"
                );
            }
        }
        // A host that only ends in the name is somebody else's, and fails as
        // that.
        let lookalike = paused("GET", "https://notfacebook.com/x", json!({}));
        assert_eq!(
            judge(&lookalike),
            Paused::Fail("a call to notfacebook.com, off Instagram and its CDN".to_string())
        );
    }

    /// A request off Instagram and its CDN fails whatever its kind and
    /// method: the login screens' pixels as recorded, and any other host.
    /// Instagram's hosts, the CDN's and a test's own server go on as before.
    #[test]
    fn a_call_off_instagram_and_its_cdn_fails_whatever_its_kind_and_method() {
        for url in [
            "https://www.fbsbx.com/paid_ads_pixel/iframe/?tag_ids%5B0%5D=AW-1",
            "https://www.fbsbx.com/paid_ads_pixel/logging/?funnel_id=1",
            "https://www.google.com/rmkt/collect/1/",
            "https://www.google.com/ccm/collect",
            "https://www.googletagmanager.com/gtag/js?id=AW-1",
            "https://googleads.g.doubleclick.net/pagead/viewthroughconversion/1/",
            "https://cdn.fbsbx.com/v/t59.2708-21/x.jpg",
            "https://example.com/collect",
            "https://instagram.com.evil.test/api/v1/x/",
            "https://evilcdninstagram.com/x.js",
            "http://scontent.cdninstagram.com/v/x.jpg",
        ] {
            let host = Url::parse(url).unwrap().host_str().unwrap().to_string();
            for method in ["GET", "POST"] {
                for kind in [
                    "Document", "Script", "Image", "Fetch", "XHR", "Ping", "Other",
                ] {
                    let mut request = paused(
                        method,
                        url,
                        json!({ "hasPostData": true, "postData": "a=b" }),
                    );
                    request["resourceType"] = json!(kind);
                    assert_eq!(
                        judge(&request),
                        Paused::Fail(format!("a call to {host}, off Instagram and its CDN")),
                        "{kind} {method} {url}"
                    );
                }
            }
        }
        for (kind, url) in [
            ("Document", format!("{SITE}/someone/")),
            ("Fetch", "https://i.instagram.com/api/v1/x/".to_string()),
            ("XHR", "https://graph.instagram.com/x".to_string()),
            (
                "Fetch",
                "https://static.cdninstagram.com/rsrc.php/v4/a.js".to_string(),
            ),
            (
                "Other",
                "https://static.xx.fbcdn.net/rsrc.php/a.css".to_string(),
            ),
            (
                "Fetch",
                "https://instagram.flpa2-1.fna.fbcdn.net/v/t51/x.jpg".to_string(),
            ),
            ("Document", "http://127.0.0.1:8080/someone/".to_string()),
            ("Fetch", "data:text/plain,a".to_string()),
        ] {
            let mut get = paused("GET", &url, json!({}));
            get["resourceType"] = json!(kind);
            assert_eq!(judge(&get), Paused::Continue, "{kind} GET {url}");
        }
    }

    /// A form handed over in pieces is judged as the whole it makes.
    #[test]
    fn a_form_in_pieces_is_judged_whole() {
        let hover = Operation::HoverCard;
        let form = relay_form(
            hover.friendly_name(),
            hover.doc_id(),
            r#"{"id":"2345678901"}"#,
        );
        let (first, second) = form.split_at(form.len() / 2);
        let encode = |piece: &str| base64::engine::general_purpose::STANDARD.encode(piece);
        let registry = paused(
            "POST",
            &format!("{SITE}/api/graphql"),
            json!({
                "headers": { "X-FB-Friendly-Name": hover.friendly_name() },
                "hasPostData": true,
                "postDataEntries": [ { "bytes": encode(first) }, { "bytes": encode(second) } ],
            }),
        );
        assert_eq!(judge(&registry), Paused::Continue);

        let other = relay_form(
            "SomeBadgeQuery",
            "1000000000000001",
            r#"{"id":"2345678901"}"#,
        );
        let invented = paused(
            "POST",
            &format!("{SITE}/api/graphql"),
            json!({
                "headers": { "X-FB-Friendly-Name": "SomeBadgeQuery" },
                "hasPostData": true,
                "postDataEntries": [ { "bytes": encode(&other) } ],
            }),
        );
        assert!(fails(&judge(&invented)));
    }

    /// A form the browser says is there and does not hand over is refused,
    /// even to an address a registry call is sent to.
    #[test]
    fn a_form_not_handed_over_fails() {
        let hidden = paused(
            "POST",
            &format!("{SITE}/api/graphql"),
            json!({ "hasPostData": true }),
        );
        assert_eq!(
            judge(&hidden),
            Paused::Fail("POST /api/graphql with a form the browser did not hand over".to_string())
        );
        let unreadable = paused(
            "POST",
            &format!("{SITE}/api/graphql"),
            json!({ "hasPostData": true, "postDataEntries": [ { "bytes": "not base64!" } ] }),
        );
        assert!(fails(&judge(&unreadable)));
    }

    #[test]
    fn video_fails_by_address_and_by_kind() {
        let piece = paused(
            "GET",
            "https://scontent.cdninstagram.com/v/t50/x.m3u8?oh=1",
            json!({}),
        );
        assert_eq!(judge(&piece), Paused::Fail(Paused::VIDEO.to_string()));
        let mut media = paused("GET", "http://127.0.0.1:8080/a", json!({}));
        media["resourceType"] = json!("Media");
        assert_eq!(judge(&media), Paused::Fail(Paused::VIDEO.to_string()));
    }

    /// A page's report of its Content Security Policy fails, whatever its
    /// address and method: snob sends none.
    #[test]
    fn a_content_security_policy_report_fails() {
        for (method, url) in [
            ("POST", format!("{SITE}/csp-report")),
            ("POST", "https://example.com/r".to_string()),
            ("GET", format!("{SITE}/api/v1/x/")),
        ] {
            let mut report = paused(
                method,
                &url,
                json!({ "hasPostData": true, "postData": "{}" }),
            );
            report["resourceType"] = json!("CSPViolationReport");
            assert_eq!(
                judge(&report),
                Paused::Fail(CSP_REPORT.to_string()),
                "{method} {url}"
            );
        }
    }

    /// A paused request whose address cannot be read is judged on nothing,
    /// so it fails whatever its method: a GET of it went on before.
    #[test]
    fn an_address_that_does_not_parse_fails_whatever_the_method() {
        for url in ["", "/api/v1/x/", "https://", "https://[::1/api/v1/x/"] {
            for method in ["GET", "POST", "PUT"] {
                let mut request = paused(method, url, json!({}));
                for kind in ["Fetch", "Document", "XHR", "Other"] {
                    request["resourceType"] = json!(kind);
                    assert_eq!(
                        judge(&request),
                        Paused::Fail("a request to an address that does not parse".to_string()),
                        "{method} {url:?} as {kind}"
                    );
                }
            }
        }
        let mut no_address = paused("GET", "", json!({}));
        no_address["request"].as_object_mut().unwrap().remove("url");
        assert!(fails(&judge(&no_address)));
    }

    #[test]
    fn a_method_other_than_get_or_post_fails() {
        let put = paused("PUT", &format!("{SITE}/api/v1/x/"), json!({}));
        assert_eq!(judge(&put), Paused::Fail("PUT /api/v1/x/".to_string()));
    }

    /// A registry query under a `doc_id` not the registry's is refused, and
    /// said: the app has most likely moved to another.
    #[test]
    fn a_registry_name_under_another_doc_id_fails_and_warns() {
        use std::sync::{Arc, Mutex};

        #[derive(Clone, Default)]
        struct Lines(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Lines {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let lines = Lines::default();
        let writer = lines.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_max_level(tracing::Level::WARN)
            .with_ansi(false)
            .finish();
        let hover = Operation::HoverCard;
        let verdict = tracing::subscriber::with_default(subscriber, || {
            judge(&relay(hover.friendly_name(), "1000000000000002"))
        });
        assert!(fails(&verdict));
        let said = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
        assert!(said.contains("under another doc_id"), "{said}");
        assert!(said.contains("1000000000000002"), "{said}");
    }

    /// Whatever a page's scripts send, and every document, is paused by its
    /// kind, with no address to miss it by; the kinds that only fetch what a
    /// page shows are not.
    #[test]
    fn what_a_page_sends_is_paused_whatever_its_address() {
        let all = patterns();
        let kinds: Vec<&str> = all["patterns"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p.get("urlPattern").is_none())
            .filter_map(|p| p["resourceType"].as_str())
            .collect();
        for kind in [
            "Document",
            "XHR",
            "Fetch",
            "EventSource",
            "Ping",
            "CSPViolationReport",
            "Other",
        ] {
            assert!(kinds.contains(&kind), "{kind}: {kinds:?}");
        }
        for kind in ["Script", "Stylesheet", "Image", "Font", "Preflight"] {
            assert!(!kinds.contains(&kind), "{kind}");
        }
    }

    /// A POST off every path the API is known under fails as one on them
    /// does, on any host and from any kind of request: a form posted, a
    /// beacon, a fetch.
    #[test]
    fn a_post_off_the_apis_paths_fails() {
        for url in [
            format!("{SITE}/web/likes/1/like/"),
            format!("{SITE}/stories/reel/seen"),
            format!("{SITE}/qp/batch_fetch_web/"),
            format!("{SITE}/"),
            "https://graph.instagram.com/beacon".to_string(),
            "https://example.com/collect".to_string(),
        ] {
            for kind in ["Fetch", "XHR", "Ping", "Document", "Other"] {
                let mut post = paused(
                    "POST",
                    &url,
                    json!({ "hasPostData": true, "postData": "a=b" }),
                );
                post["resourceType"] = json!(kind);
                assert!(fails(&judge(&post)), "{kind} POST {url}");
            }
        }
        // And a GET from any of them, a document, a fetch of the CDN, still
        // goes on.
        for (kind, url) in [
            ("Document", format!("{SITE}/someone/")),
            (
                "Fetch",
                "https://scontent.cdninstagram.com/v/t51/x.jpg".into(),
            ),
            ("Other", format!("{SITE}/favicon.ico")),
        ] {
            let mut get = paused("GET", &url, json!({}));
            get["resourceType"] = json!(kind);
            assert_eq!(judge(&get), Paused::Continue, "{kind} GET {url}");
        }
    }

    /// The main frames of the two tabs, as the browser names them.
    const ACCOUNT_FRAME: &str = "A1B2C3D4E5F60718293A4B5C6D7E8F90";
    const REELS_FRAME: &str = "0F9E8D7C6B5A49382716F5E4D3C2B1A0";

    /// `params` as paused from `frame`.
    fn from_frame(mut params: Value, frame: &str) -> Value {
        params["frameId"] = json!(frame);
        params
    }

    /// The feed's next page as snob builds it, naming one reel shown (the
    /// list's key through its one opening, `web::SEEN_REELS`).
    fn clips_page_form() -> String {
        let page = Operation::ClipsHomePage;
        let variables = format!(
            concat!(
                r#"{{"after":"QVFIinvented","before":null,"data":{{"container_module":"clips_tab_desktop_page",{}:{}}},"#,
                r#""first":10,"last":null,"#,
                r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}}"#
            ),
            Value::from(snob_ig::web::SEEN_REELS),
            Value::from(r#"[{"id":"3100000000000000011"}]"#),
        );
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_dtsg", "relay:token"),
                ("__crn", snob_ig::graphql::CLIPS_ROUTE),
                ("fb_api_req_friendly_name", page.friendly_name()),
                ("variables", variables.as_str()),
                ("doc_id", page.doc_id()),
            ])
            .finish()
    }

    /// `form` as a POST to `path` of the site, `name` in its header.
    fn posted_as(path: &str, name: Option<&str>, form: &str) -> (PageRequest, Value) {
        let url = format!("{SITE}{path}");
        let mut headers = json!({ "Content-Type": "application/x-www-form-urlencoded" });
        if let Some(name) = name {
            headers["X-FB-Friendly-Name"] = json!(name);
        }
        let request = PageRequest {
            method: Method::Post,
            url: url.clone(),
            headers: Vec::new(),
            referrer: String::new(),
            body: Some(form.to_string()),
            navigate: false,
            cap: 0,
            timeout_ms: 0,
        };
        let params = paused(
            "POST",
            &url,
            json!({ "headers": headers, "hasPostData": true, "postData": form }),
        );
        (request, params)
    }

    /// The navigation to `/reels/`, in the app's form.
    fn reels_navigation_form() -> String {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("client_previous_actor_id", "17841400000000001"),
                ("route_url", snob_ig::allowlist::REELS),
                ("routing_namespace", "igx_www"),
            ])
            .finish()
    }

    /// snob's next page of reels goes on once, armed for the reels tab and
    /// paused from that tab's frame: the same page from the account's tab
    /// or from no frame, a second time, or once the fetch has answered
    /// fails, and so does the app's own from either tab, under its pinned
    /// number, armed or not.
    #[test]
    fn snobs_armed_clips_page_goes_once_and_the_apps_never() {
        let page = Operation::ClipsHomePage;
        let (request, params) =
            posted_as(page.path(), Some(page.friendly_name()), &clips_page_form());
        let found = Rediscovered::default();
        let armed = Arc::new(Armed::default());
        let judged = |frame: Option<&str>| {
            let params = match frame {
                Some(frame) => from_frame(params.clone(), frame),
                None => params.clone(),
            };
            super::judge(&params, &found, &armed)
        };

        for frame in [Some(ACCOUNT_FRAME), Some(REELS_FRAME), None] {
            assert!(fails(&judged(frame)), "the app's own, from {frame:?}");
        }
        let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        assert!(
            fails(&judged(Some(ACCOUNT_FRAME))),
            "from the account's tab"
        );
        assert!(fails(&judged(None)), "from no frame");
        assert_eq!(judged(Some(REELS_FRAME)), Paused::Continue, "snob's, armed");
        assert!(fails(&judged(Some(REELS_FRAME))), "spent");
        drop(expecting);

        let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        drop(expecting);
        assert!(
            fails(&judged(Some(REELS_FRAME))),
            "the fetch answered without it"
        );

        // Armed for the account's tab, it is held to that tab's rules.
        let _expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
        assert!(fails(&judged(Some(ACCOUNT_FRAME))));
    }

    /// A play report in the web's form, every value invented.
    fn play_report_form() -> String {
        let d = concat!(
            r#"{"pps":null,"ps":{"m":true,"pf":0,"s":"playing","sa":0},"#,
            r#""si":"f0123456789abcdef","so":"inline::inline","vi":"3100000000000000011"}"#
        );
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("d", d),
                ("__d", "www"),
                ("__user", "0"),
                ("__a", "1"),
                ("__req", "1a"),
                ("__hs", "20000.HYP:instagram_web_pkg.2.1...0"),
                ("dpr", "1"),
                ("__ccg", "EXCELLENT"),
                ("__rev", "1000000001"),
                ("__s", "abc123:def456:ghi789"),
                ("__hsi", "7000000000000000001"),
                ("__dyn", "7xeUmwlE"),
                ("__csr", "gP4ll"),
                ("__hsdp", ""),
                ("__hblp", ""),
                ("__sjsp", "g4o"),
                ("__comet_req", "7"),
                ("fb_dtsg", "relay:token"),
                ("jazoest", "21234"),
                ("lsd", "lsdTokenAAAAAAAAAAAAAA"),
                ("__spin_r", "1000000001"),
                ("__spin_b", "trunk"),
                ("__spin_t", "1790000001"),
                ("__crn", snob_ig::graphql::CLIPS_ROUTE),
            ])
            .finish()
    }

    /// snob's play report goes on once, armed for the reels tab and paused
    /// from that tab's frame: the same report from the account's tab or
    /// from no frame, a second time, or once the fetch has answered fails,
    /// and so does the page's own from either tab, armed or not.
    #[test]
    fn snobs_armed_play_report_goes_once_and_the_apps_never() {
        let (request, params) = posted_as(snob_ig::web::UNIFIED_CVC, None, &play_report_form());
        let found = Rediscovered::default();
        let armed = Arc::new(Armed::default());
        let judged = |frame: Option<&str>| {
            let params = match frame {
                Some(frame) => from_frame(params.clone(), frame),
                None => params.clone(),
            };
            super::judge(&params, &found, &armed)
        };

        for frame in [Some(ACCOUNT_FRAME), Some(REELS_FRAME), None] {
            assert!(fails(&judged(frame)), "the page's own, from {frame:?}");
        }
        let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        assert!(
            fails(&judged(Some(ACCOUNT_FRAME))),
            "from the account's tab"
        );
        assert!(fails(&judged(None)), "from no frame");
        assert_eq!(judged(Some(REELS_FRAME)), Paused::Continue, "snob's, armed");
        assert!(fails(&judged(Some(REELS_FRAME))), "spent");
        drop(expecting);

        let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        drop(expecting);
        assert!(
            fails(&judged(Some(REELS_FRAME))),
            "the fetch answered without it"
        );

        // Armed for the account's tab, it is held to that tab's rules.
        let _expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
        assert!(fails(&judged(Some(ACCOUNT_FRAME))));
    }

    /// A like of the reel `media_id` as the reels tab sends it, every value
    /// invented.
    fn like_form(media_id: &str) -> String {
        let like = Operation::LikeReel;
        let half = format!(
            r#"{{"input":{{"container_module":"reels_tab","media_id":"{media_id}","tracking_token":"invented-token"}}}}"#
        );
        let variables = snob_ig::graphql::with_the_actor(
            snob_ig::graphql::Mutation::LikeReel,
            &half,
            "17841400000000001",
            1,
        )
        .expect("a like's half");
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("av", "17841400000000001"),
                ("fb_dtsg", "relay:token"),
                ("__crn", snob_ig::graphql::CLIPS_ROUTE),
                ("fb_api_req_friendly_name", like.friendly_name()),
                ("variables", variables.as_str()),
                ("doc_id", like.doc_id()),
            ])
            .finish()
    }

    /// A like armed for one reel goes on once, for that reel, from the
    /// reels tab: the like of another reel while it is armed, the same
    /// like from the account's tab, a second time, or once the fetch has
    /// answered fails, and so does the app's own like of either.
    #[test]
    fn a_like_armed_for_one_reel_does_not_carry_another() {
        let like = Operation::LikeReel;
        let (request, armed_for) = posted_as(
            like.path(),
            Some(like.friendly_name()),
            &like_form("3100000000000000011"),
        );
        let (_, another) = posted_as(
            like.path(),
            Some(like.friendly_name()),
            &like_form("3100000000000000012"),
        );
        let found = Rediscovered::default();
        let armed = Arc::new(Armed::default());
        let judged = |params: &Value, frame: &str| {
            super::judge(&from_frame(params.clone(), frame), &found, &armed)
        };

        for params in [&armed_for, &another] {
            for frame in [ACCOUNT_FRAME, REELS_FRAME] {
                assert!(fails(&judged(params, frame)), "the app's own, from {frame}");
            }
        }
        let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        assert!(fails(&judged(&another, REELS_FRAME)), "another reel's like");
        assert!(
            fails(&judged(&armed_for, ACCOUNT_FRAME)),
            "from the account's tab"
        );
        assert_eq!(
            judged(&armed_for, REELS_FRAME),
            Paused::Continue,
            "the like armed"
        );
        assert!(fails(&judged(&armed_for, REELS_FRAME)), "spent");
        assert!(fails(&judged(&another, REELS_FRAME)), "another, once spent");
        drop(expecting);

        let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        drop(expecting);
        assert!(
            fails(&judged(&armed_for, REELS_FRAME)),
            "the fetch answered without it"
        );

        // Armed for the account's tab, a like is held to that tab's rules,
        // which never let one out.
        let _expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
        assert!(fails(&judged(&armed_for, ACCOUNT_FRAME)));
    }

    /// Unarmed, a play report fails as every event does, whatever its
    /// method and kind; armed for another form, or held to the allowlist
    /// as some other report, it fails too.
    #[test]
    fn an_unarmed_play_report_fails_as_every_event_does() {
        let path = snob_ig::web::UNIFIED_CVC;
        let url = format!("{SITE}{path}");
        let (_, post) = posted_as(path, None, &play_report_form());
        assert_eq!(judge(&post), Paused::Fail(format!("POST {path}")));
        for kind in ["Fetch", "XHR", "Image", "Ping", "Document"] {
            let mut get = paused("GET", &format!("{url}?{}", play_report_form()), json!({}));
            get["resourceType"] = json!(kind);
            assert!(fails(&judge(&get)), "GET as {kind}");
        }
        let mut beacon = post.clone();
        beacon["resourceType"] = json!("Ping");
        assert!(fails(&judge(&beacon)), "as a beacon");

        // Armed for one report, another is not it.
        let armed = Arc::new(Armed::default());
        let (request, _) = posted_as(path, None, &play_report_form());
        let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        let other = play_report_form().replace("3100000000000000011", "3100000000000000012");
        let (_, params) = posted_as(path, None, &other);
        let params = from_frame(params, REELS_FRAME);
        assert_eq!(
            super::judge(&params, &Rediscovered::default(), &armed),
            Paused::Fail(format!("POST {path}"))
        );

        // Armed, but not a report the allowlist lets out: snob's own is
        // held to it all the same.
        let armed = Arc::new(Armed::default());
        let under_another_route = play_report_form().replace(
            "PolarisClipsTabDesktopProfiledContentRoute",
            "PolarisFeedRoute",
        );
        let (request, params) = posted_as(path, None, &under_another_route);
        let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        let params = from_frame(params, REELS_FRAME);
        assert!(fails(&super::judge(
            &params,
            &Rediscovered::default(),
            &armed
        )));

        // The rest of the view count still fails, a POST armed or not.
        let (request, params) = posted_as("/video/x/", None, &play_report_form());
        let armed = Arc::new(Armed::default());
        let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        let params = from_frame(params, REELS_FRAME);
        assert!(fails(&super::judge(
            &params,
            &Rediscovered::default(),
            &armed
        )));
    }

    /// The tab loads no video, a play report armed or not: every piece of
    /// one fails by its address and by its kind, so the page's own player
    /// never plays and never reports.
    #[test]
    fn the_tab_still_loads_no_video() {
        let armed = Arc::new(Armed::default());
        let (request, _) = posted_as(snob_ig::web::UNIFIED_CVC, None, &play_report_form());
        let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        for url in [
            "https://scontent.cdninstagram.com/o1/v/t2/f2/m86/x.mp4?efg=1",
            "https://scontent.cdninstagram.com/v/t50/x.webm?oh=1",
            "https://scontent.cdninstagram.com/v/t50/x.m3u8?oh=1",
        ] {
            let piece = from_frame(paused("GET", url, json!({})), REELS_FRAME);
            assert_eq!(
                super::judge(&piece, &Rediscovered::default(), &armed),
                Paused::Fail(Paused::VIDEO.to_string()),
                "{url}"
            );
        }
        let mut media = from_frame(
            paused("GET", "https://scontent.cdninstagram.com/v/a", json!({})),
            REELS_FRAME,
        );
        media["resourceType"] = json!("Media");
        assert_eq!(
            super::judge(&media, &Rediscovered::default(), &armed),
            Paused::Fail(Paused::VIDEO.to_string())
        );
        let patterns = patterns();
        for video in video_patterns() {
            assert!(
                patterns["patterns"].as_array().unwrap().contains(&video),
                "{video}"
            );
        }
    }

    /// The feed's calls go no more as a GET than as a POST: a GET naming one
    /// by its number, its name or its header, naming reels shown, or moving
    /// the app to the feed, fails from either tab; one that only looks like
    /// one goes on.
    #[test]
    fn a_get_carrying_the_feeds_calls_fails_as_their_post_does() {
        let query = |pairs: &[(&str, &str)]| {
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(pairs)
                .finish()
        };
        let shown = format!(
            r#"{{"data":{{{}:"[]"}}}}"#,
            Value::from(snob_ig::web::SEEN_REELS)
        );
        let carrying = [
            (
                "/api/graphql",
                ("doc_id", Operation::ClipsHomePage.doc_id()),
            ),
            (
                "/graphql/query",
                (
                    "fb_api_req_friendly_name",
                    Operation::ClipsHome.friendly_name(),
                ),
            ),
            ("/api/graphql", ("variables", shown.as_str())),
            ("/api/v1/clips/home/", (snob_ig::web::SEEN_REELS, "[]")),
            (
                "/ajax/navigation/",
                ("route_url", snob_ig::allowlist::REELS),
            ),
        ];
        for (path, pair) in carrying {
            let url = format!("{SITE}{path}?{}", query(&[pair]));
            for frame in [ACCOUNT_FRAME, REELS_FRAME] {
                let get = from_frame(paused("GET", &url, json!({})), frame);
                assert!(fails(&judge(&get)), "{url} from {frame}");
            }
        }
        let headed = paused(
            "GET",
            &format!("{SITE}/api/graphql"),
            json!({ "headers": { "X-FB-Friendly-Name": Operation::ClipsHomePage.friendly_name() } }),
        );
        assert!(fails(&judge(&headed)), "named in its header");

        for url in [
            format!(
                "{SITE}/api/v1/users/web_profile_info/?username={}",
                snob_ig::web::SEEN_REELS
            ),
            format!("{SITE}/api/graphql?doc_id=1000000000000009"),
            format!("{SITE}/ajax/navigation/?route_url=/someone/"),
        ] {
            assert_eq!(
                judge(&paused("GET", &url, json!({}))),
                Paused::Continue,
                "{url}"
            );
        }
    }

    /// The navigation to `/reels/` goes on only as the reels tab's own:
    /// armed for the account's tab, paused from it, or sent by the app of
    /// either, it fails.
    #[test]
    fn the_account_tab_still_refuses_the_reels_navigation() {
        let (request, params) = posted_as("/ajax/navigation/", None, &reels_navigation_form());
        let found = Rediscovered::default();
        let armed = Arc::new(Armed::default());
        let judged = |frame: &str| super::judge(&from_frame(params.clone(), frame), &found, &armed);

        assert!(
            fails(&judged(ACCOUNT_FRAME)),
            "the app's, on the account's tab"
        );
        assert!(fails(&judged(REELS_FRAME)), "the app's, on the reels tab");
        let expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
        assert!(
            fails(&judged(ACCOUNT_FRAME)),
            "snob's, armed on the account's tab"
        );
        drop(expecting);
        let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
        assert!(
            fails(&judged(ACCOUNT_FRAME)),
            "armed for the reels tab, paused from the other"
        );
        assert_eq!(judged(REELS_FRAME), Paused::Continue, "the reels tab's own");
    }

    /// Every pattern is at the request stage, and only Facebook's and the
    /// pixels' name a host, so a script or a picture from one is paused too.
    #[test]
    fn only_facebook_and_the_pixels_are_named_by_host() {
        let all = patterns();
        let patterns = all["patterns"].as_array().unwrap();
        assert!(patterns.iter().all(|p| p["requestStage"] == "Request"));
        let hosts: Vec<&str> = patterns
            .iter()
            .filter_map(|p| p["urlPattern"].as_str())
            .filter(|p| p.contains("://"))
            .collect();
        assert_eq!(
            hosts,
            [
                "*://facebook.com/*",
                "*://*.facebook.com/*",
                "*://www.fbsbx.com/*",
                "*://doubleclick.net/*",
                "*://*.doubleclick.net/*",
                "*://google.com/*",
                "*://*.google.com/*",
                "*://googletagmanager.com/*",
                "*://*.googletagmanager.com/*",
            ]
        );
    }
}
