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

const CLAIM_HANDED_OUT: &str = "/api/v1/web/fxcal/ig_sso_users/";

fn the_claim_call(url: &Url) -> bool {
    let origin = url.origin().ascii_serialization();
    url.path() == CLAIM_HANDED_OUT
        && url.query().is_none()
        && (origin == snob_ig::client::site().origin().ascii_serialization()
            || super::site::a_tests_own_server(&origin))
}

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

const FACEBOOK: &str = "the app's sync with Facebook";

const PIXELS: [&str; 7] = [
    "*://www.fbsbx.com/*",
    "*://doubleclick.net/*",
    "*://*.doubleclick.net/*",
    "*://google.com/*",
    "*://*.google.com/*",
    "*://googletagmanager.com/*",
    "*://*.googletagmanager.com/*",
];

const EVENTS: [&str; 5] = [
    "/video/",
    "/logging_client_events",
    "/sync/instagram",
    "/ajax/bz",
    "/ajax/qm/",
];

pub(super) fn video_patterns() -> Vec<Value> {
    vec![
        json!({ "urlPattern": "*.mp4\\?*", "requestStage": "Request" }),
        json!({ "urlPattern": "*.webm\\?*", "requestStage": "Request" }),
        json!({ "urlPattern": "*.m3u8\\?*", "requestStage": "Request" }),
        json!({ "resourceType": "Media", "requestStage": "Request" }),
    ]
}

const SENT_BY_A_PAGE: [&str; 7] = [
    "Document",
    "XHR",
    "Fetch",
    "EventSource",
    "Ping",
    "CSPViolationReport",
    "Other",
];

const CSP_REPORT: &str = "a page's report of its content security policy";

pub(super) fn patterns() -> Value {
    let api = [
        "*/api/graphql*",
        "*/graphql/query*",
        "*/ajax/*",
        "*/api/v1/*",
    ]
    .map(str::to_string);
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

#[derive(Default)]
pub(super) struct Armed(Mutex<Held>);

#[derive(Default)]
struct Held {
    expected: Option<(u64, Expected)>,
    next: u64,
}

struct Expected {
    url: String,
    form: String,
    tab: Tab,
    referrer: String,
    frame: Option<String>,
}

impl Armed {
    #[cfg(test)]
    pub(super) fn expect(self: &Arc<Self>, request: &PageRequest) -> Expecting {
        self.expect_from(request, Tab::Account, None)
    }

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

    fn lock(&self) -> std::sync::MutexGuard<'_, Held> {
        crate::platform::system::sync::lock(&self.0)
    }
}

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

fn same_address(asked: &str, paused: &str) -> bool {
    match (Url::parse(asked), Url::parse(paused)) {
        (Ok(asked), Ok(paused)) => asked == paused,
        _ => asked == paused,
    }
}

const AFTER_A_PUSH_BACK: &str = "a request after Instagram pushed back";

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

pub(super) fn judge(params: &Value, found: &Rediscovered, armed: &Armed) -> Paused {
    let request = &params["request"];
    let url = request["url"].as_str().unwrap_or_default();
    if params["resourceType"] == "Media" || is_video(url) {
        return Paused::Fail(Paused::VIDEO.to_string());
    }
    if params["resourceType"] == "CSPViolationReport" {
        return Paused::Fail(CSP_REPORT.to_string());
    }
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

fn referer_of(headers: &[(String, String)]) -> String {
    headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("referer"))
        .map(|(_, value)| value.clone())
        .unwrap_or_default()
}

fn operation_named(form: Option<&str>) -> Option<String> {
    let name = url::form_urlencoded::parse(form?.as_bytes())
        .find(|(name, _)| name == "fb_api_req_friendly_name")?
        .1;
    let plain = !name.is_empty()
        && name.len() <= 100
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    plain.then(|| name.into_owned())
}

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

fn is_an_event(path: &str) -> bool {
    EVENTS.iter().any(|event| path.starts_with(event))
}

fn a_profile_loaded(params: &Value, path: &str) -> bool {
    params["resourceType"] == "Document" && document(path)
}

fn is_video(url: &str) -> bool {
    [".mp4?", ".webm?", ".m3u8?"]
        .iter()
        .any(|video| url.contains(video))
}

fn is_facebook(host: &str) -> bool {
    host == "facebook.com" || host.ends_with(".facebook.com")
}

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
