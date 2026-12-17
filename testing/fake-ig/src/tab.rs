//! A tab with no browser behind it, on the fake Instagram of [`crate::world`].
//!
//! It does what the headless tab does, the browser aside: a request is sent
//! over `reqwest` with the session's cookies, `X-CSRFToken` written in from
//! the cookie as the page's fetch writes it; an intent is built with the
//! same [`snob_ig::web::build_call`] the tab runs, from the values of the
//! document it is on and the app's calls on it. A document is not loaded
//! but rendered by the world, and the app's boot calls are taken in as the
//! listener takes them, without being sent. A document hands back no bundle
//! URLs, so nothing is ever downloaded for one. A write is built only on
//! the document the last `Ask::Document` loaded at its referrer. **Each of
//! the account's tabs is on a document of its own** (`Tab`), as the
//! headless browser's are, so a load on one leaves the others where they
//! were. The claim
//! the app's [`CLAIM_CALL`] is handed is kept as the page keeps it, and
//! written into a request's `X-IG-WWW-Claim` as the tab's fetch writes it.

use std::collections::HashMap;
use std::sync::Mutex;

use base64::Engine as _;
use std::sync::atomic::{AtomicU64, Ordering};

use snob_core::Pk;
use snob_core::session::Session;
use snob_ig::allowlist::Operation;
use snob_ig::client::page::{AskFuture, Method, Page, PageError, PageRequest, PageResponse, Tab};
use snob_ig::model::web::{RouteAnswer, document_pk, route_answer, tray_ids};
use snob_ig::page_values::PageValues;
use snob_ig::web::{AppCalls, Ask, Call, Seen, Told, build_call, made_from};

use crate::world::{CLAIM, CLAIM_CALL, CSRF, World, hands_out_the_claim};

/// The document the tab is on.
struct Document {
    /// Which load of the tab it is, as a loader names a document.
    load: u64,
    /// The path the tab is on.
    path: String,
    /// When it was loaded, in milliseconds since the epoch, as the page's
    /// `performance.timeOrigin` says it.
    loaded_ms: u64,
    html: String,
    status: u16,
    values: PageValues,
    calls: AppCalls,
}

/// A tab on the world's documents, logged in as one session.
pub struct TestTab {
    world: World,
    http: reqwest::Client,
    sessionid: String,
    pk: Pk,
    /// The document each tab is on, once it has loaded one.
    documents: Mutex<HashMap<Tab, Document>>,
    /// The latest variables the app sent with each registry query, from any
    /// document.
    templates: Mutex<HashMap<Operation, String>>,
    /// How many documents the tab has loaded.
    loads: AtomicU64,
    /// The document the last `Ask::Document` of each tab loaded, by its
    /// load, and the path it was asked for: the only one a write may be
    /// built on.
    asked_document: Mutex<HashMap<Tab, (u64, String)>>,
    /// The claim the page keeps (`www-claim-v2`), once an answer handed one
    /// out.
    claim: Mutex<Option<String>>,
    /// The posts the home tab's feed served, with the token each came with:
    /// the only posts a post's write is built for, as the headless tab
    /// keeps them.
    served_posts: Mutex<HashMap<u64, Option<String>>>,
}

impl TestTab {
    pub fn new(world: &World, session: &Session) -> Self {
        Self {
            world: world.clone(),
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("a client for the fake"),
            sessionid: session.sessionid.expose().to_string(),
            pk: session.ds_user_id,
            documents: Mutex::new(HashMap::new()),
            templates: Mutex::new(HashMap::new()),
            loads: AtomicU64::new(0),
            asked_document: Mutex::new(HashMap::new()),
            claim: Mutex::new(None),
            served_posts: Mutex::new(HashMap::new()),
        }
    }

    /// The tab goes to `path`: the world renders it for this session, and
    /// the app's boot calls on it are taken in, unless the world has the
    /// app make none.
    fn load(&self, path: &str) -> Document {
        let viewer = self.world.viewer_of(&self.sessionid);
        let rendered = self.world.render(viewer, path, "");
        let mut values = PageValues::parse(&rendered.html);
        let mut calls = AppCalls::default();
        if !self.world.is_app_calls_missing() {
            let mut templates = self.templates.lock().unwrap();
            for (to, form) in &rendered.forms {
                if to == CLAIM_CALL {
                    let mut kept = self.claim.lock().unwrap();
                    if hands_out_the_claim(kept.as_deref()) {
                        *kept = Some(CLAIM.to_string());
                    }
                }
                if let Some(operation) = calls.saw(to, form) {
                    let sent = calls.variables_sent(operation).unwrap_or_default();
                    templates.insert(operation, sent.to_string());
                }
                if values.web_session.is_none() {
                    values.web_session = url::form_urlencoded::parse(form.as_bytes())
                        .find(|(n, _)| n == "__s")
                        .map(|(_, v)| v.into_owned());
                }
            }
        }
        Document {
            load: self.loads.fetch_add(1, Ordering::SeqCst) + 1,
            path: path.to_string(),
            loaded_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as u64),
            html: rendered.html,
            status: rendered.status,
            values,
            calls,
        }
    }

    /// Keeps the posts of a page of the home feed as served.
    fn served(&self, feed: &snob_ig::model::home::HomeFeed) {
        let mut served = self.served_posts.lock().unwrap();
        for post in &feed.posts {
            served.insert(post.media.pk.get(), post.token.clone());
        }
    }

    /// How many documents the tab has loaded, on all its tabs.
    pub fn loads(&self) -> u64 {
        self.loads.load(Ordering::SeqCst)
    }

    /// The path `tab` is on, if it has loaded a document.
    pub fn path_of(&self, tab: Tab) -> Option<String> {
        self.documents
            .lock()
            .unwrap()
            .get(&tab)
            .map(|d| d.path.clone())
    }

    /// The tab `call` is answered on: who the document was served to off
    /// the account's tab once it holds a document, else the home tab, as
    /// the headless browser reads it.
    fn tab_of(&self, call: &Call) -> Tab {
        match call.ask {
            Ask::Viewer if self.documents.lock().unwrap().contains_key(&Tab::Account) => {
                Tab::Account
            }
            _ => call.ask.tab(),
        }
    }

    /// Runs `with` on the document `tab` is on, the home page until it has
    /// gone anywhere.
    fn on_document<T>(&self, tab: Tab, with: impl FnOnce(&mut Document) -> T) -> T {
        let mut documents = self.documents.lock().unwrap();
        let document = documents.entry(tab).or_insert_with(|| self.load("/"));
        with(document)
    }

    fn navigated(&self, tab: Tab, path: &str) -> PageResponse {
        let document = self.load(path);
        let answer = PageResponse {
            status: document.status,
            url: path.into(),
            ..Default::default()
        };
        self.documents.lock().unwrap().insert(tab, document);
        answer
    }

    fn signed_in(&self, tab: Tab) -> Result<snob_ig::page_values::Viewer, PageError> {
        let values = self.on_document(tab, |d| d.values.clone());
        Ok(snob_ig::web::viewer_of(&values, self.pk)?.clone())
    }

    /// The request `call` asks for, built on the tab's document.
    ///
    /// As the headless tab builds it: a read about an account the tab is not
    /// showing is made from the page the tab is on, and copies the variables
    /// the app last sent with the same operation.
    pub fn build(&self, call: &Call) -> Result<PageRequest, PageError> {
        let variables = match &call.ask {
            Ask::Query { operation, .. } => self.templates.lock().unwrap().get(operation).cloned(),
            _ => None,
        };
        let served_token = match (call.ask.posted_to(), &call.ask) {
            (Some(post), Ask::Write { mutation, .. }) => {
                let served = self.served_posts.lock().unwrap();
                let Some(token) = served.get(&post.get()) else {
                    return Err(PageError::NotAllowed(
                        "a post the home feed did not serve: read the feed again".into(),
                    ));
                };
                match (mutation.sends_the_token(), token) {
                    (false, _) => None,
                    (true, Some(token)) => Some(token.clone()),
                    (true, None) => {
                        return Err(PageError::NotAllowed(
                            "a like of a post the feed served with nothing to send back".into(),
                        ));
                    }
                }
            }
            _ => None,
        };
        self.on_document(self.tab_of(call), |d| {
            let call = made_from(call, &d.path);
            let rest_token = d.calls.rest_token_sent().map(str::to_string);
            let seen = Seen {
                variables: variables.as_deref(),
                doc_id: None,
                rest_token: rest_token.as_deref(),
                served_token: served_token.as_deref(),
            };
            build_call(&call, &d.values, &mut d.calls, self.pk, &seen)
        })
        .map_err(PageError::from)
    }

    async fn answer(&self, call: Call) -> Result<Told, PageError> {
        let tab = self.tab_of(&call);
        match &call.ask {
            Ask::Viewer => self.signed_in(tab).map(Told::Viewer),
            Ask::Tray => {
                self.signed_in(tab)?;
                Ok(Told::Tray(self.on_document(tab, |d| tray_ids(&d.html))))
            }
            Ask::Home { tray, feed } => {
                self.signed_in(tab)?;
                let (tray, feed) = (*tray, *feed);
                let home = self.on_document(tab, |d| {
                    let from = |wanted: bool, marker: &str| {
                        wanted
                            .then(|| d.html.find(marker).map(|at| d.html[at..].to_string()))
                            .flatten()
                    };
                    snob_ig::web::Home {
                        path: d.path.clone(),
                        loaded_ms: Some(d.loaded_ms),
                        tray: from(tray, snob_ig::model::home::TRAY_MARKER),
                        feed: from(feed, snob_ig::model::home::FEED_MARKER),
                        too_large: false,
                    }
                });
                if let Some(feed) = home
                    .feed
                    .as_deref()
                    .and_then(snob_ig::model::home::home_feed)
                {
                    self.served(&feed);
                }
                Ok(Told::Home(home))
            }
            Ask::Document { path } => {
                self.asked_document.lock().unwrap().remove(&tab);
                let mut answer = self.navigated(tab, path);
                answer.url = format!("{}{path}", call.origin);
                if (200..300).contains(&answer.status) {
                    self.signed_in(tab)?;
                    let load = self.on_document(tab, |d| d.load);
                    self.asked_document
                        .lock()
                        .unwrap()
                        .insert(tab, (load, path.clone()));
                }
                // A reel's document is the reels tab's, which hands back
                // the reel it preloads.
                if tab == Tab::Reels {
                    let seed = self.on_document(tab, |d| {
                        snob_ig::model::clips::preloaded(&d.html, Operation::ClipsSeedMedia)
                    });
                    return Ok(Told::Reel {
                        answer,
                        bundles: Vec::new(),
                        seed: seed.map(|seed| seed.to_string()),
                    });
                }
                Ok(Told::Document {
                    answer,
                    bundles: Vec::new(),
                })
            }
            // Rendered for nobody signed in; the tab stays where it was.
            Ask::SignedOut { name } => {
                let path = format!("/{name}/");
                let rendered = self.world.render(None, &path, "");
                let mut answer = PageResponse {
                    status: rendered.status,
                    url: format!("{}{path}", call.origin),
                    body: rendered.html,
                    ..Default::default()
                };
                let pk = snob_ig::web::signed_out_verdict(&answer, &path);
                answer.body.clear();
                Ok(Told::Pk { answer, pk })
            }
            Ask::Pk { name } => {
                self.signed_in(tab)?;
                let route = format!("/{name}/");
                if self.on_document(tab, |d| d.calls.made_a_route_call()) {
                    let request = self.build(&call)?;
                    let answer = self.send_now(request).await?;
                    let pk = route_answer(&answer.body, &route);
                    return Ok(Told::Pk { answer, pk });
                }
                let mut answer = self.navigated(tab, &route);
                answer.url = format!("{}{route}", call.origin);
                let (from_the_document, from_the_app) = self.on_document(tab, |d| {
                    let app = d
                        .calls
                        .variables_sent(Operation::ProfilePage)
                        .and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok())
                        .and_then(|v| v.get("id")?.as_str()?.parse::<Pk>().ok());
                    (document_pk(&d.html), app)
                });
                let pk = match (from_the_document, from_the_app) {
                    (Some(document), Some(app)) if document != app => RouteAnswer::Error,
                    (Some(pk), _) | (None, Some(pk)) => RouteAnswer::Pk(pk),
                    (None, None) => RouteAnswer::Error,
                };
                Ok(Told::Pk { answer, pk })
            }
            // Stamped as the home tab stamps it, as it goes.
            Ask::StorySeen(seen) => {
                let at = snob_core::clock::now_ms().get() / 1_000;
                let call = Call {
                    ask: Ask::StorySeen(seen.clone().stamped(at)),
                    ..call.clone()
                };
                let request = self.build(&call)?;
                self.send_now(request).await.map(Told::Answer)
            }
            Ask::Write { .. } => {
                let load = self.on_document(tab, |d| d.load);
                let made_from = self.asked_document.lock().unwrap().get(&tab).cloned();
                let feed_like = tab == Tab::Reels
                    && call.ask.liked().is_some()
                    && snob_ig::web::reels_address(&call.referrer);
                // The home tab is on `/` alone: a post's write is made from
                // whichever home document it holds.
                let post_write = tab == Tab::Home
                    && (call.ask.posted_to().is_some() || call.ask.story_liked().is_some());
                if !feed_like && !post_write && made_from != Some((load, call.referrer.clone())) {
                    return Err(PageError::NotReady(
                        "the profile this write is made from".into(),
                    ));
                }
                let request = self.build(&call)?;
                self.send_now(request).await.map(Told::Answer)
            }
            // The reels tab's calls and play reports too: this tab stands in
            // for either, and the allowlist holds each call to the tab it
            // names.
            Ask::Query { .. }
            | Ask::Rest { .. }
            | Ask::Navigation { .. }
            | Ask::Statuses { .. }
            | Ask::Reels(_)
            | Ask::Played(_)
            | Ask::StoryPlayed(_) => {
                let request = self.build(&call)?;
                let answer = self.send_now(request).await?;
                if let Ask::Query {
                    operation: Operation::HomeFeedPage,
                    ..
                } = &call.ask
                    && let Some(feed) = serde_json::from_str::<serde_json::Value>(&answer.body)
                        .ok()
                        .and_then(|body| {
                            snob_ig::model::home::feed_page(
                                body.get("data")?
                                    .get(Operation::HomeFeedPage.root_field())?,
                            )
                        })
                {
                    self.served(&feed);
                }
                Ok(Told::Answer(answer))
            }
            // As the headless tab fetches one: held to the rule the tab
            // holds, with none of the session's cookies, handed back as
            // base64 and `too_large` without a body past the cap.
            Ask::Asset { url } => {
                if let Some(what) = snob_ig::allowlist::refused_asset(&call.origin, url) {
                    return Err(PageError::NotAllowed(what));
                }
                let unreachable = |e: reqwest::Error| PageError::Unreachable(e.to_string());
                let response = self.http.get(url).send().await.map_err(unreachable)?;
                let status = response.status().as_u16();
                let bytes = response.bytes().await.map_err(unreachable)?;
                let too_large = bytes.len() as u64 > call.cap;
                Ok(Told::Asset(PageResponse {
                    status,
                    body: if too_large {
                        String::new()
                    } else {
                        base64::engine::general_purpose::STANDARD.encode(&bytes)
                    },
                    url: url.clone(),
                    too_large,
                    ..Default::default()
                }))
            }
        }
    }

    /// Sends `request` as the page would: the session's cookies, the CSRF
    /// token written in from the cookie where the request names one, no
    /// redirect followed on a fetch, and a navigation's followed and
    /// counted.
    async fn send_now(&self, request: PageRequest) -> Result<PageResponse, PageError> {
        let mut url = request.url.clone();
        let mut hops = 0;
        loop {
            let method = match request.method {
                Method::Get => reqwest::Method::GET,
                Method::Post => reqwest::Method::POST,
            };
            let mut sending = self
                .http
                .request(method, &url)
                .header(
                    "Cookie",
                    format!(
                        "sessionid={}; ds_user_id={}; csrftoken={CSRF}",
                        self.sessionid, self.pk
                    ),
                )
                .header("Referer", &request.referrer);
            let kept = self.claim.lock().unwrap().clone();
            for (name, value) in &request.headers {
                let value = if name.eq_ignore_ascii_case("x-csrftoken") {
                    CSRF
                } else if name.eq_ignore_ascii_case("x-ig-www-claim")
                    && let Some(kept) = &kept
                {
                    kept.as_str()
                } else {
                    value.as_str()
                };
                sending = sending.header(name, value);
            }
            if request.navigate {
                sending = sending.header("Sec-Fetch-Mode", "navigate");
            }
            if let Some(body) = &request.body {
                sending = sending.body(body.clone());
            }
            // Timed as `FETCH` times it in the tab: to the answer's headers.
            let sent = std::time::Instant::now();
            let response = sending
                .send()
                .await
                .map_err(|e| PageError::Unreachable(e.to_string()))?;
            let waited_ms = (!request.navigate)
                .then(|| u32::try_from(sent.elapsed().as_millis()).unwrap_or(u32::MAX));
            let status = response.status().as_u16();
            if response.status().is_redirection() {
                if !request.navigate {
                    return Ok(PageResponse {
                        status: 0,
                        ..Default::default()
                    });
                }
                let to = response
                    .headers()
                    .get("location")
                    .and_then(|l| l.to_str().ok())
                    .unwrap_or_default();
                url = url::Url::parse(&url)
                    .and_then(|u| u.join(to))
                    .map_err(|e| PageError::Unreachable(e.to_string()))?
                    .to_string();
                hops += 1;
                if hops > 10 {
                    return Err(PageError::Unreachable("too many redirects".into()));
                }
                continue;
            }
            if let Some(fresh) = response
                .headers()
                .get("x-ig-set-www-claim")
                .and_then(|v| v.to_str().ok())
            {
                *self.claim.lock().unwrap() = Some(fresh.to_string());
            }
            let headers = response
                .headers()
                .iter()
                .filter(|(n, _)| n.as_str() != "set-cookie")
                .filter_map(|(n, v)| Some((n.as_str().to_string(), v.to_str().ok()?.to_string())))
                .collect();
            let body = response
                .text()
                .await
                .map_err(|e| PageError::Unreachable(e.to_string()))?;
            let too_large = body.len() as u64 > request.cap;
            if request.navigate {
                let path = url::Url::parse(&url)
                    .map(|u| u.path().to_string())
                    .unwrap_or_default();
                let document = self.load(&path);
                self.documents
                    .lock()
                    .unwrap()
                    .insert(Tab::Account, document);
            }
            return Ok(PageResponse {
                status,
                headers,
                body: if too_large { String::new() } else { body },
                redirected: hops > 0,
                hops,
                url,
                too_large,
                waited_ms,
            });
        }
    }
    /// Sends a built `PageRequest` directly through this tab.
    pub async fn send(&self, request: PageRequest) -> Result<PageResponse, PageError> {
        self.send_now(request).await
    }
}

impl Page for TestTab {
    fn ask(&self, call: Call) -> AskFuture<'_> {
        Box::pin(self.answer(call))
    }
}
