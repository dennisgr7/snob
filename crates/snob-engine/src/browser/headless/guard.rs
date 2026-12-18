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
//! - **Nothing goes on once the browser has heard a push-back**
//!   ([`judge_heard`]), snob's own request included: a fetch it began before
//!   the push-back was heard is paused by the browser after it.
//! - **snob's own write goes on only as the request it armed** ([`Armed`]):
//!   the first paused POST matching its address and form exactly, sent from
//!   the frame it was armed on, spends it, and any other write fails. Its
//!   page is the one its `Referer` says, or the armed request's where the
//!   browser does not say: a story's like goes only from the story's own. The
//!   Reels section's container, pages and navigation go out the same way,
//!   held to the reels tab's rules (`Tab::Reels`), and the home feed's next
//!   page from the account's tab; the app's own fail from either tab, under
//!   any number.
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
//!   fetches its pieces with `fetch()`. A player asks again for what it was
//!   refused, at once and for as long as its page is open, so a video
//!   refused past a page's first few is held some seconds before it fails
//!   (`cdp::connection`): the verdict is the same, and comes later.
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
    /// The page it is sent from, for a paused request whose headers do not
    /// say: a story's like is allowed only from the story's own address.
    referrer: String,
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
                referrer: request.referrer.clone(),
                frame: frame.map(str::to_string),
            },
        ));
        Expecting {
            armed: Arc::clone(self),
            number,
        }
    }

    /// The tab and the page of the request expected, when the POST to `url`
    /// with `form` paused from `frame` is it, which it then spends: a second
    /// one like it is not.
    fn spend(&self, url: &str, form: Option<&str>, frame: Option<&str>) -> Option<(Tab, String)> {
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
        armed
            .expected
            .take()
            .map(|(_, expected)| (expected.tab, expected.referrer))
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

/// Why every request is refused once the browser has heard a push-back.
const AFTER_A_PUSH_BACK: &str = "a request after Instagram pushed back";

/// [`judge`], unless the browser has heard a push-back (`pushed_back`): then
/// nothing goes on.
pub(super) fn judge_heard(
    pushed_back: bool,
    params: &Value,
    found: &Rediscovered,
    armed: &Armed,
) -> Paused {
    if pushed_back {
        return Paused::Fail(AFTER_A_PUSH_BACK.to_string());
    }
    judge(params, found, armed)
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
    let mut sent = as_sent(request, Method::Post, form);
    // snob's own, held to the allowlist of the tab it was armed on, as
    // everything of snob's is.
    if let Some((tab, referrer)) = armed.spend(url, sent.body.as_deref(), frame) {
        if sent.referrer.is_empty() {
            sent.referrer = referrer;
        }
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
    let (tab, _) = armed.spend(url, form.as_deref(), frame)?;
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
        referrer: referer_of(&headers),
        headers,
        body: form,
        navigate: false,
        cap: 0,
        timeout_ms: 0,
    }
}

/// The page a paused request says it was sent from, in its `Referer`.
fn referer_of(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("referer"))
        .map(|(_, value)| value.clone())
        .unwrap_or_default()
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
mod tests;
