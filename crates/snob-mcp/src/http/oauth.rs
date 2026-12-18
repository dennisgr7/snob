//! `snob mcp --listen --oauth`: the OAuth 2.1 authorization server a client
//! finds from the server's 401, so that it connects with a token of its own
//! and no key to copy (docs/mcp.md, "Over HTTP"; the MCP authorization
//! specification of 2025-11-25 and 2026-07-28).
//!
//! Everything here is asked by somebody who has shown nothing, through the
//! person's tunnel. So:
//!
//! - **No page here allows a client.** [`Authorization::authorize`] shows a
//!   code; the person types it on the computer snob runs on (`snob mcp
//!   grants approve`, or the app), which is the only way a grant is made
//!   (`snob_engine::agents::mcp_server::oauth`).
//! - **The page is held to the browser that asked**: its address carries
//!   half of what names the request and a cookie the other half
//!   ([`COOKIE`]), so a link to it, sent to the person, shows them nothing
//!   and collects nothing.
//! - **What a stranger can make the server do is bounded**: a request's
//!   body ([`MOST_BODY`]), how often each endpoint answers ([`Window`]), how
//!   many documents are fetched and remembered, and how often the terminal
//!   is told ([`TOLD_EVERY`]).
//! - **No token is logged**, and none is in an answer but the one that
//!   hands it to its client, marked `no-store`.
//! - `Host` and `Origin` are checked before any of it, as for `/mcp`
//!   (`Front::answer`): a browser on another site's page is refused, so
//!   these endpoints are for a client's own server and for a browser going
//!   to them, never for a script.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt as _, Full};
use hyper::body::Incoming;
use serde_json::json;
use snob_core::doc::mcp::{AgentKind, McpGrantAsked};
use snob_engine::agents::mcp_server::oauth::{
    self, ACCESS_FOR, ASKED_FOR, Ask, Authorized, CLIENT_PREFIX, Oauth, Page, Refused, SCOPE,
};
use snob_engine::platform::system::sync;
use url::Url;

use super::{PATH, Response, Unread, plain, read};
use crate::ui;

/// Where the documents a client discovers the rest from are (RFC 9728 and
/// RFC 8414). The resource's is served with and without the server's path,
/// which is the first place the specification has a client look.
const RESOURCE_METADATA: &str = "/.well-known/oauth-protected-resource";
const SERVER_METADATA: &str = "/.well-known/oauth-authorization-server";
const REGISTER: &str = "/oauth/register";
const AUTHORIZE: &str = "/oauth/authorize";
const REQUEST: &str = "/oauth/request/";
const TOKEN: &str = "/oauth/token";
const REVOKE: &str = "/oauth/revoke";

/// The largest body taken here: a registration with a client's name, logo
/// and a handful of addresses is under 2 KiB, a token request under 1 KiB.
const MOST_BODY: usize = 16 * 1024;

/// The cookie that holds the half of a request's name its address does not,
/// followed by the half the address has.
const COOKIE: &str = "snob_ask_";

/// How much of a request's name is in the page's address: 16 base64url
/// characters, 96 bits, which is enough to name it and tells nothing of the
/// other 27, which the cookie holds.
const NAMED: usize = 16;

/// How often the page of a client asking looks again.
const LOOKS_EVERY_SECONDS: u32 = 3;

/// How often, at most, the terminal is told a client is asking: a stranger
/// who keeps asking does not scroll it.
const TOLD_EVERY: Duration = Duration::from_secs(30);

/// How long a client's metadata document is remembered: the draft's default
/// where the document's own headers say nothing, kept short since a grant
/// outlives it anyway.
const DOCUMENT_FOR: Duration = Duration::from_secs(10 * 60);

/// The most documents remembered.
const MOST_DOCUMENTS: usize = 16;

/// What fetches a client's metadata document
/// (`snob_engine::agents::mcp_server::client_document::fetch`).
pub(super) type Fetch = Arc<
    dyn Fn(Url) -> Pin<Box<dyn Future<Output = Result<String, &'static str>> + Send>> + Send + Sync,
>;

/// At most `most` in each `every`, counted from the first of them: what
/// keeps a stranger from having the file written, a document fetched or a
/// registration kept as often as they like.
struct Window {
    most: u32,
    every: Duration,
    seen: Mutex<(Instant, u32)>,
}

impl Window {
    fn new(most: u32, every: Duration) -> Self {
        Self {
            most,
            every,
            seen: Mutex::new((Instant::now(), 0)),
        }
    }

    /// Whether one more is taken now.
    fn takes(&self) -> bool {
        let mut seen = sync::lock(&self.seen);
        if seen.0.elapsed() >= self.every {
            *seen = (Instant::now(), 0);
        }
        seen.1 += 1;
        seen.1 <= self.most
    }
}

/// The authorization server of one `snob mcp --listen --oauth`.
pub(super) struct Authorization {
    store: Oauth,
    /// The server's origin, as `--public-url` gives it.
    issuer: String,
    /// The address tokens are good for.
    resource: String,
    fetch: Fetch,
    documents: Mutex<HashMap<String, (Instant, Vec<String>)>>,
    registering: Window,
    asking: Window,
    fetching: Window,
    exchanging: Window,
    told: Mutex<Option<Instant>>,
}

/// An endpoint of [`Authorization`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Route {
    Resource,
    Server,
    Register,
    Authorize,
    Request(String),
    Token,
    Revoke,
}

impl Authorization {
    pub(super) fn new(data_dir: &std::path::Path, public: &Url, fetch: Fetch) -> Self {
        let minute = Duration::from_secs(60);
        Self {
            store: Oauth::in_dir(data_dir),
            issuer: oauth::issuer_of(public),
            resource: oauth::resource_of(public),
            fetch,
            documents: Mutex::new(HashMap::new()),
            // A person connects a client a few times a day; these are far
            // past that and far under what would fill the lists in a minute.
            registering: Window::new(10, minute),
            asking: Window::new(30, minute),
            fetching: Window::new(10, minute),
            exchanging: Window::new(120, minute),
            told: Mutex::new(None),
        }
    }

    /// The endpoint at `path`, if it is one of these.
    pub(super) fn route(path: &str) -> Option<Route> {
        if path == RESOURCE_METADATA
            || path
                .strip_prefix(RESOURCE_METADATA)
                .is_some_and(|rest| rest == PATH)
        {
            return Some(Route::Resource);
        }
        match path {
            SERVER_METADATA => Some(Route::Server),
            REGISTER => Some(Route::Register),
            AUTHORIZE => Some(Route::Authorize),
            TOKEN => Some(Route::Token),
            REVOKE => Some(Route::Revoke),
            _ => path
                .strip_prefix(REQUEST)
                .filter(|name| name.len() == NAMED && name.bytes().all(base64url))
                .map(|name| Route::Request(name.to_string())),
        }
    }

    /// What a 401 says beside the scheme: where the document that names
    /// this authorization server is (RFC 9728, 5.1).
    pub(super) fn challenge(&self) -> HeaderValue {
        let said = format!(
            "Bearer realm=\"snob\", resource_metadata=\"{}{RESOURCE_METADATA}{PATH}\", \
             scope=\"{SCOPE}\"",
            self.issuer
        );
        HeaderValue::from_str(&said)
            .unwrap_or_else(|_| HeaderValue::from_static("Bearer realm=\"snob\""))
    }

    /// Whose access token the request carries, if it carries one in force.
    pub(super) async fn authorized(&self, headers: &HeaderMap) -> Option<Authorized> {
        let token = super::bearer(headers)?.to_string();
        let resource = self.resource.clone();
        self.stored(move |store| store.authorized(&token, &resource, snob_core::clock::now_ms()))
            .await
            .flatten()
    }

    /// Runs `ask` on the file, off the thread that serves the connections:
    /// it waits for the file's lock, which the command line may hold.
    async fn stored<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&Oauth) -> T + Send + 'static,
    ) -> Option<T> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || ask(&store)).await.ok()
    }

    /// Answers a request to `route`.
    pub(super) async fn answer(&self, route: Route, request: Request<Incoming>) -> Response {
        let (parts, body) = request.into_parts();
        let method = match route {
            Route::Register | Route::Token | Route::Revoke => Method::POST,
            _ => Method::GET,
        };
        if parts.method != method {
            let mut refused = plain(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed", false);
            if let Ok(allowed) = HeaderValue::from_str(method.as_str()) {
                refused.headers_mut().insert(header::ALLOW, allowed);
            }
            return refused;
        }
        let body = if method == Method::POST {
            match read(&parts.headers, body, MOST_BODY).await {
                Ok(body) => body,
                Err(Unread::TooLarge) => {
                    return plain(StatusCode::PAYLOAD_TOO_LARGE, "Payload Too Large", true);
                }
                Err(Unread::TooSlow) => {
                    return plain(StatusCode::REQUEST_TIMEOUT, "Request Timeout", true);
                }
                Err(Unread::Broken) => return plain(StatusCode::BAD_REQUEST, "Bad Request", true),
            }
        } else {
            Bytes::new()
        };
        match route {
            Route::Resource => json_answer(StatusCode::OK, &self.resource_metadata()),
            Route::Server => json_answer(StatusCode::OK, &self.server_metadata()),
            Route::Register => self.register(&body).await,
            Route::Authorize => self.authorize(parts.uri.query().unwrap_or_default()).await,
            Route::Request(name) => self.request(&name, &parts.headers).await,
            Route::Token => self.token(&body).await,
            Route::Revoke => self.revoke(&body).await,
        }
    }

    fn resource_metadata(&self) -> serde_json::Value {
        json!({
            "resource": self.resource,
            "authorization_servers": [self.issuer],
            "scopes_supported": [SCOPE],
            "bearer_methods_supported": ["header"],
            "resource_name": "snob",
        })
    }

    fn server_metadata(&self) -> serde_json::Value {
        let at = |path: &str| format!("{}{path}", self.issuer);
        json!({
            "issuer": self.issuer,
            "authorization_endpoint": at(AUTHORIZE),
            "token_endpoint": at(TOKEN),
            "registration_endpoint": at(REGISTER),
            "revocation_endpoint": at(REVOKE),
            "response_types_supported": ["code"],
            "response_modes_supported": ["query"],
            "grant_types_supported": ["authorization_code", "refresh_token"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "revocation_endpoint_auth_methods_supported": ["none"],
            "scopes_supported": [SCOPE],
            "client_id_metadata_document_supported": true,
            "authorization_response_iss_parameter_supported": true,
        })
    }

    /// RFC 7591: a client registers the addresses its code may be sent to.
    /// **Nothing else it says is kept or shown**, its name least of all.
    async fn register(&self, body: &[u8]) -> Response {
        if !self.registering.takes() {
            return too_many();
        }
        let asked: serde_json::Value = match serde_json::from_slice(body) {
            Ok(asked) => asked,
            Err(_) => {
                return oauth_error(
                    StatusCode::BAD_REQUEST,
                    "invalid_client_metadata",
                    "the registration is not JSON",
                );
            }
        };
        let redirects: Vec<String> = asked
            .get("redirect_uris")
            .and_then(|uris| uris.as_array())
            .map(|uris| {
                uris.iter()
                    .filter_map(|uri| uri.as_str())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let now = snob_core::clock::now_ms();
        let registered = self
            .stored(move |store| store.register(&redirects, now))
            .await;
        match registered {
            Some(Ok(Some(client))) => json_answer(
                StatusCode::CREATED,
                &json!({
                    "client_id": client.id,
                    "client_id_issued_at": now.get() / 1000,
                    "redirect_uris": client.redirect_uris,
                    "token_endpoint_auth_method": "none",
                    "grant_types": ["authorization_code", "refresh_token"],
                    "response_types": ["code"],
                    "scope": SCOPE,
                }),
            ),
            Some(Ok(None)) => oauth_error(
                StatusCode::BAD_REQUEST,
                "invalid_redirect_uri",
                "redirect_uris must hold an https address, or an http one on localhost",
            ),
            _ => oauth_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "temporarily_unavailable",
                "the registration could not be kept",
            ),
        }
    }

    /// The redirect addresses of the client `client_id`, and where its
    /// metadata document is, if it has one.
    async fn client(&self, client_id: &str) -> Result<(Vec<String>, Option<Url>), &'static str> {
        const UNKNOWN: &str = "this server does not know the client";
        if client_id.starts_with(CLIENT_PREFIX) {
            let id = client_id.to_string();
            return match self.stored(move |store| store.registered(&id)).await {
                Some(Ok(Some(client))) => Ok((client.redirect_uris, None)),
                _ => Err(UNKNOWN),
            };
        }
        let Some(address) = oauth::document_address(client_id) else {
            return Err(UNKNOWN);
        };
        if let Some((at, redirects)) = sync::lock(&self.documents).get(client_id)
            && at.elapsed() < DOCUMENT_FOR
        {
            return Ok((redirects.clone(), Some(address)));
        }
        if !self.fetching.takes() {
            return Err("too many clients are asking; try again in a minute");
        }
        let body = (self.fetch)(address.clone()).await?;
        let redirects = oauth::document_redirects(&address, &body)?;
        let mut documents = sync::lock(&self.documents);
        documents.retain(|_, (at, _)| at.elapsed() < DOCUMENT_FOR);
        if documents.len() >= MOST_DOCUMENTS
            && let Some(oldest) = documents
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(id, _)| id.clone())
        {
            documents.remove(&oldest);
        }
        documents.insert(client_id.to_string(), (Instant::now(), redirects.clone()));
        Ok((redirects, Some(address)))
    }

    /// The authorization endpoint. **It allows nothing**: a request that
    /// holds takes a place among those asking and the browser is sent to its
    /// page. What is wrong before the redirect address is known to be the
    /// client's is said here, never sent anywhere (OAuth 2.1, 4.1.2.1).
    async fn authorize(&self, query: &str) -> Response {
        if !self.asking.takes() {
            return too_many();
        }
        let Some(asked) = fields(query.as_bytes()) else {
            return said(
                StatusCode::BAD_REQUEST,
                "This request cannot be read",
                "A parameter is given twice.",
            );
        };
        let get = |name: &str| asked.get(name).map(String::as_str);
        let Some(client_id) = get("client_id").filter(|id| id.len() <= oauth::MOST_TEXT) else {
            return said(
                StatusCode::BAD_REQUEST,
                "This request names no client",
                "Go back to your agent and connect again.",
            );
        };
        let (registered, document) = match self.client(client_id).await {
            Ok(client) => client,
            Err(why) => {
                tracing::debug!("refused a client asking over OAuth: {why}");
                return said(
                    StatusCode::BAD_REQUEST,
                    "snob cannot tell who is asking",
                    why,
                );
            }
        };
        let Some(redirect) =
            get("redirect_uri").and_then(|uri| oauth::allowed_redirect(&registered, uri))
        else {
            return said(
                StatusCode::BAD_REQUEST,
                "snob cannot tell where to answer",
                "The address this client asks to be answered at is not one it registered.",
            );
        };
        let state = get("state");
        let refuse = |error: &str, why: &str| {
            let mut to = redirect.url.clone();
            to.query_pairs_mut()
                .append_pair("error", error)
                .append_pair("error_description", why);
            self.back(to, state)
        };
        if state.is_some_and(|state| state.len() > oauth::MOST_TEXT) {
            return said(
                StatusCode::BAD_REQUEST,
                "This request cannot be read",
                "Its state is too long.",
            );
        }
        if get("response_type") != Some("code") {
            return refuse("unsupported_response_type", "response_type must be code");
        }
        let challenge = get("code_challenge").filter(|challenge| oauth::is_challenge(challenge));
        let Some(challenge) = challenge.filter(|_| get("code_challenge_method") == Some("S256"))
        else {
            return refuse("invalid_request", "PKCE with S256 is required");
        };
        if get("resource").is_some_and(|asked| !oauth::same_resource(asked, &self.resource)) {
            return refuse(
                "invalid_target",
                "this server hands tokens for itself alone",
            );
        }
        let asked = {
            let client_id = client_id.to_string();
            let redirect = redirect.clone();
            let state = state.map(str::to_string);
            let challenge = challenge.to_string();
            self.stored(move |store| {
                store.ask(
                    &Ask {
                        client_id: &client_id,
                        document: document.as_ref(),
                        redirect: &redirect,
                        state: state.as_deref(),
                        challenge: &challenge,
                    },
                    snob_core::clock::now_ms(),
                )
            })
            .await
        };
        let Some(Ok(asked)) = asked else {
            return refuse("temporarily_unavailable", "the request could not be kept");
        };
        self.tell(&asked.told);
        let Some((named, held)) = asked.request.expose().split_at_checked(NAMED) else {
            return refuse("server_error", "the request could not be named");
        };
        let mut response = plain(StatusCode::SEE_OTHER, "", false);
        let headers = response.headers_mut();
        if let Ok(to) = HeaderValue::from_str(&format!("{REQUEST}{named}")) {
            headers.insert(header::LOCATION, to);
        }
        let secure = if self.issuer.starts_with("https://") {
            "; Secure"
        } else {
            ""
        };
        // `Lax`, not `Strict`: the browser arrives at the page from the
        // client's own site, and `Strict` would leave the cookie behind.
        let cookie = format!(
            "{COOKIE}{named}={held}; Path={REQUEST}{named}; Max-Age={}; HttpOnly; \
             SameSite=Lax{secure}",
            ASKED_FOR.as_secs()
        );
        if let Ok(mut cookie) = HeaderValue::from_str(&cookie) {
            cookie.set_sensitive(true);
            headers.insert(header::SET_COOKIE, cookie);
        }
        no_store(headers);
        response
    }

    /// Tells the terminal a client is asking. **Not its code**: the person
    /// reads that on the page their own client opened, and a code printed
    /// here would be one anybody on the internet can have printed.
    fn tell(&self, asked: &McpGrantAsked) {
        let mut told = sync::lock(&self.told);
        if told.is_some_and(|at| at.elapsed() < TOLD_EVERY) {
            return;
        }
        *told = Some(Instant::now());
        ui::info(&format!(
            "{} is asking to connect; its authorization code would be sent to {}. If you just \
             added snob to it, the page your browser opened shows a code: allow it with \"snob \
             mcp grants approve <code>\" on this computer, or in snob's app. If you did not, \
             do nothing: it expires in ten minutes.",
            who(asked.agent),
            where_to(asked),
        ));
    }

    /// The page of a client asking: its code while the person has not
    /// answered, then the way back to the client, once.
    async fn request(&self, named: &str, headers: &HeaderMap) -> Response {
        let Some(held) = cookie(headers, &format!("{COOKIE}{named}")) else {
            return gone();
        };
        let request = format!("{named}{held}");
        let page = self
            .stored(move |store| store.page(&request, snob_core::clock::now_ms()))
            .await;
        match page {
            Some(Ok(Page::Waiting { code, told })) => waiting(&code, &told),
            Some(Ok(Page::Allowed {
                redirect,
                state,
                code,
            })) => {
                let Ok(mut to) = Url::parse(&redirect) else {
                    return gone();
                };
                to.query_pairs_mut().append_pair("code", code.expose());
                let mut response = self.back(to, state.as_deref());
                if let Some(location) = response.headers_mut().get_mut(header::LOCATION) {
                    location.set_sensitive(true);
                }
                response
            }
            Some(Ok(Page::Refused { redirect, state })) => {
                let Ok(mut to) = Url::parse(&redirect) else {
                    return gone();
                };
                to.query_pairs_mut()
                    .append_pair("error", "access_denied")
                    .append_pair("error_description", "the person refused");
                self.back(to, state.as_deref())
            }
            Some(Ok(Page::Handed)) => said(
                StatusCode::OK,
                "Done",
                "The client was allowed and has been answered. You can close this page.",
            ),
            _ => gone(),
        }
    }

    /// Sends the browser back to the client at `to`, with the `state` it
    /// gave and who answers (RFC 9207).
    fn back(&self, mut to: Url, state: Option<&str>) -> Response {
        {
            let mut query = to.query_pairs_mut();
            if let Some(state) = state {
                query.append_pair("state", state);
            }
            query.append_pair("iss", &self.issuer);
        }
        let mut response = plain(StatusCode::SEE_OTHER, "", false);
        let headers = response.headers_mut();
        if let Ok(to) = HeaderValue::from_str(to.as_str()) {
            headers.insert(header::LOCATION, to);
        }
        no_store(headers);
        response
    }

    /// The token endpoint: a code for a grant's first tokens, or a refresh
    /// token for the next.
    async fn token(&self, body: &[u8]) -> Response {
        if !self.exchanging.takes() {
            return too_many();
        }
        let Some(asked) = fields(body) else {
            return oauth_error(
                StatusCode::BAD_REQUEST,
                "invalid_request",
                "a parameter is given twice",
            );
        };
        let get = |name: &str| asked.get(name).cloned();
        if get("resource").is_some_and(|asked| !oauth::same_resource(&asked, &self.resource)) {
            return refused(Refused::InvalidTarget);
        }
        let resource = self.resource.clone();
        let now = snob_core::clock::now_ms();
        let tokens = match get("grant_type").as_deref() {
            Some("authorization_code") => {
                let (Some(code), Some(verifier), Some(client_id)) =
                    (get("code"), get("code_verifier"), get("client_id"))
                else {
                    return oauth_error(
                        StatusCode::BAD_REQUEST,
                        "invalid_request",
                        "code, code_verifier and client_id are required",
                    );
                };
                let redirect = get("redirect_uri");
                self.stored(move |store| {
                    store.exchange(
                        &code,
                        &verifier,
                        &client_id,
                        redirect.as_deref(),
                        &resource,
                        now,
                    )
                })
                .await
            }
            Some("refresh_token") => {
                let Some(token) = get("refresh_token") else {
                    return oauth_error(
                        StatusCode::BAD_REQUEST,
                        "invalid_request",
                        "refresh_token is required",
                    );
                };
                let client_id = get("client_id");
                self.stored(move |store| {
                    store.refresh(&token, client_id.as_deref(), &resource, now)
                })
                .await
            }
            _ => {
                return oauth_error(
                    StatusCode::BAD_REQUEST,
                    "unsupported_grant_type",
                    "authorization_code and refresh_token are the grants there are",
                );
            }
        };
        match tokens {
            Some(Ok(tokens)) => json_answer(
                StatusCode::OK,
                &json!({
                    "access_token": tokens.access.expose(),
                    "token_type": "Bearer",
                    "expires_in": ACCESS_FOR.as_secs(),
                    "refresh_token": tokens.refresh.expose(),
                    "scope": SCOPE,
                }),
            ),
            Some(Err(why)) => refused(why),
            None => refused(Refused::ServerError),
        }
    }

    /// RFC 7009: a client ends its own grant with either of its tokens.
    /// Answered the same whether or not the token was anybody's.
    async fn revoke(&self, body: &[u8]) -> Response {
        if !self.exchanging.takes() {
            return too_many();
        }
        if let Some(token) = fields(body).and_then(|asked| asked.get("token").cloned()) {
            let revoked = self
                .stored(move |store| store.revoke_token(&token, snob_core::clock::now_ms()))
                .await;
            if !matches!(revoked, Some(Ok(()))) {
                return refused(Refused::ServerError);
            }
        }
        let mut response = plain(StatusCode::OK, "", false);
        no_store(response.headers_mut());
        response
    }
}

/// Whether `byte` is one base64url is written with.
fn base64url(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

/// The fields of a query or a form, or `None` where one is given twice,
/// which OAuth forbids and which lets two readers disagree on a request.
fn fields(text: &[u8]) -> Option<HashMap<String, String>> {
    let mut fields = HashMap::new();
    for (name, value) in url::form_urlencoded::parse(text) {
        if fields
            .insert(name.into_owned(), value.into_owned())
            .is_some()
        {
            return None;
        }
    }
    Some(fields)
}

/// The value of the cookie `name` in a request.
fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(found, _)| *found == name)
        .map(|(_, value)| value.to_string())
        .filter(|value| !value.is_empty() && value.bytes().all(base64url))
}

fn no_store(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::PRAGMA, HeaderValue::from_static("no-cache"));
}

/// A JSON answer, never kept by anything on the way.
fn json_answer(status: StatusCode, said: &serde_json::Value) -> Response {
    let mut response = http::Response::new(Full::new(Bytes::from(said.to_string())).boxed());
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    no_store(headers);
    response
}

/// An error as OAuth words it (RFC 6749, 5.2).
fn oauth_error(status: StatusCode, error: &str, why: &str) -> Response {
    json_answer(status, &json!({ "error": error, "error_description": why }))
}

fn refused(why: Refused) -> Response {
    let status = match why {
        Refused::ServerError => StatusCode::SERVICE_UNAVAILABLE,
        Refused::InvalidGrant | Refused::InvalidTarget => StatusCode::BAD_REQUEST,
    };
    let said = match why {
        Refused::InvalidGrant => "the code or the refresh token is not one that is taken",
        Refused::InvalidTarget => "this server hands tokens for itself alone",
        Refused::ServerError => "the request could not be answered now",
    };
    oauth_error(status, why.as_str(), said)
}

fn too_many() -> Response {
    let mut response = plain(StatusCode::TOO_MANY_REQUESTS, "Too Many Requests", true);
    response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
    response
}

/// As a person reads who is asking.
fn who(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Agent => "An agent snob does not know",
        known => known.name(),
    }
}

/// As a person reads where a client's code is sent.
fn where_to(asked: &McpGrantAsked) -> String {
    if asked.loopback {
        format!(
            "a program on the computer the browser runs on ({})",
            asked.sends_to
        )
    } else {
        asked.sends_to.clone()
    }
}

/// Text made safe to put in a page.
fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            c => escaped.push(c),
        }
    }
    escaped
}

/// A page of snob's. **No script, no form and nothing loaded from anywhere**
/// (the policy forbids them all), never framed, never kept.
fn page(status: StatusCode, title: &str, body: &str, looks_again: bool) -> Response {
    let refresh = if looks_again {
        format!("<meta http-equiv=\"refresh\" content=\"{LOOKS_EVERY_SECONDS}\">")
    } else {
        String::new()
    };
    let html = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">{refresh}<meta \
         name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"robots\" \
         content=\"noindex\"><title>{title} - snob</title><style>body{{font:16px/1.5 \
         system-ui,sans-serif;max-width:34rem;margin:3rem auto;padding:0 1rem;color:#1b1b1b;\
         background:#fafafa}}h1{{font-size:1.3rem}}code{{font:1.05rem ui-monospace,monospace;\
         background:#ececec;padding:.15rem .35rem;border-radius:.25rem}}.code{{font-size:2rem;\
         letter-spacing:.12em;display:inline-block;margin:.5rem 0;padding:.4rem .8rem}}\
         .quiet{{color:#5a5a5a;font-size:.9rem}}@media (prefers-color-scheme:dark){{body\
         {{background:#161616;color:#eaeaea}}code{{background:#2a2a2a}}.quiet{{color:#a0a0a0}}}}\
         </style></head><body><h1>{title}</h1>{body}</body></html>",
        title = escaped(title),
    );
    let mut response = http::Response::new(Full::new(Bytes::from(html)).boxed());
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'; base-uri \
             'none'; form-action 'none'",
        ),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    no_store(headers);
    response
}

/// A page that says one thing.
fn said(status: StatusCode, title: &str, why: &str) -> Response {
    page(status, title, &format!("<p>{}</p>", escaped(why)), false)
}

fn gone() -> Response {
    said(
        StatusCode::NOT_FOUND,
        "This request has ended",
        "It was answered, it expired, or this is not the browser it was made in. Go back to \
         your agent and connect again.",
    )
}

/// The page of a client the person has not answered yet.
fn waiting(code: &str, asked: &McpGrantAsked) -> Response {
    let code = escaped(code);
    let unknown = if asked.agent == AgentKind::Agent {
        "<p>snob does not know this client: read where its code would be sent before you \
         allow it.</p>"
    } else {
        ""
    };
    let body = format!(
        "<p><strong>{who}</strong> is asking to use snob on your computer. If you allow it, its \
         authorization code is sent to <strong>{to}</strong>.</p>{unknown}<p>Nobody can allow \
         it from this page. On the computer where snob runs, allow it in snob's app, which \
         asks for this code:</p><p><code class=\"code\">{code}</code></p><p>or type \
         <code>snob mcp grants approve {code}</code> in a terminal.</p><p><strong>Allow it only if you \
         opened this page yourself, just now, by adding snob to your agent.</strong> Whoever \
         asked you to type a code you did not ask for is asking for your Instagram \
         account.</p><p class=\"quiet\">This page looks again every few seconds and goes on by \
         itself once you answer. To refuse, close it, deny it in the app, or type <code>snob \
         mcp grants deny {code}</code>. The code lasts ten minutes.</p>",
        who = escaped(who(asked.agent)),
        to = escaped(&where_to(asked)),
    );
    page(StatusCode::OK, "Connect to snob", &body, true)
}

#[cfg(test)]
mod tests;
