//! Requests built the way instagram.com's own app builds them.
//!
//! The family of a call decides its headers and form, not its path:
//!
//! - **REST**, `GET /api/v1/…`: the app's identifiers, the CSRF token, the
//!   `X-IG-WWW-Claim` cycle and the web session id. One REST POST is sent,
//!   `friendships/show_many`, a read ([`SHOW_MANY`]).
//! - **Relay**, `POST /api/graphql`: a form of 29 fields, with the operation's
//!   name and `lsd` in the headers; never the claim, `X-Requested-With` or the
//!   web session id. On `/graphql/query`, plus the answer's root field and the
//!   Bloks version.
//! - **Comet**, `POST /ajax/bulk-route-definitions/` and `/ajax/navigation/`:
//!   route addresses in the app's own envelope.
//!
//! **Every value is the page's**: read from the document ([`PageValues`]) or
//! copied from the app's own calls on it ([`AppCalls`]). A value neither has
//! shown is [`Missing`] and the call is not built; nothing is made up. Only
//! the calls of [`crate::allowlist`] are built, and only the headers the app's
//! script sets are listed: the browser adds the rest.

mod ask;
mod comments;
mod looked;
mod play;
mod reels;
mod relay;
mod signed_out;
mod vars;

pub use ask::{Ask, ReelsAsk};
pub use comments::{
    CommentsAsk, CommentsRead, comments_variables, reel_comments, reel_comments_after,
    reel_comments_header, reel_replies,
};
pub(crate) use looked::seen_variables as looked_variables;
pub use looked::{
    SEEN_DOC_ID, SEEN_KEYS, SEEN_NAME, ServedStory, StoryPlayed, StorySeen, story_played,
    story_seen,
};
pub use play::{PlayId, PlayStart, Played, UNIFIED_CVC, played};
pub use reels::{
    NextPage, ReelInfo, SEEN_REELS, clips_home, clips_home_variables, clips_page, reel_info,
    reels_address, reels_navigation,
};
pub use relay::{AppCalls, Context, FEED_ROUTE, STORIES_ROUTE, SentToken, route_of};
pub use signed_out::signed_out_verdict;
pub use vars::{
    HOME_PAGE_FLAGS, gallery_variables, highlight_variables, home_page_after, home_page_variables,
    keys_each_lacks, likers_variables, posts_page_variables, posts_variables, profile_variables,
    reels_page_variables, reels_variables, reposts_page_variables, reposts_variables,
    standalone_variables, tagged_page_variables, tagged_variables,
};

use std::fmt;

use serde::{Deserialize, Serialize};
use snob_core::Pk;

use crate::allowlist::{self, Operation, Rediscovered};
use crate::client::page::{Method, PageRequest, PageResponse};
use crate::model::web::RouteAnswer;
use crate::page_values::{PageValues, Viewer};

pub const BULK_ROUTE_DEFINITIONS: &str = "/ajax/bulk-route-definitions/";

pub const NAVIGATION: &str = "/ajax/navigation/";

/// The REST read the app sends after every list page, a POST
/// ([`crate::allowlist`] says why it is a read).
pub const SHOW_MANY: &str = "/api/v1/friendships/show_many/";

pub(super) const FORM: &str = "application/x-www-form-urlencoded";

pub(super) const ANSWERED_BY_THE_TAB: &str = "answered by the tab, not sent";

/// An [`Ask`], with what its request takes from the client that asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub ask: Ask,
    /// The site's address, such as `https://www.instagram.com`.
    pub origin: String,
    /// The page the call is made from, as a path: `/<user>/`.
    pub referrer: String,
    /// The current `X-IG-WWW-Claim`, for a REST read.
    pub claim: String,
    pub cap: u64,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Told {
    Answer(PageResponse),
    /// Who the document was served to: no token.
    Viewer(Viewer),
    /// `None` when the document holds no tray.
    Tray(Option<Vec<String>>),
    Home(Home),
    /// A document's answer comes without its body.
    Pk {
        answer: PageResponse,
        pk: RouteAnswer,
    },
    /// The document loaded, without its body, and the bundles it names.
    Document {
        answer: PageResponse,
        bundles: Vec<String>,
    },
    /// A reel's document, loaded by the reels tab, without its body: the
    /// bundles it names, and the `result` of its seed preloader, the reel
    /// it preloads (`model::clips::Seed`), as text; `None` when it holds
    /// none.
    Reel {
        answer: PageResponse,
        bundles: Vec<String>,
        seed: Option<String>,
    },
    /// **The body is base64**; a file past the cap is `too_large`, with none.
    Asset(PageResponse),
}

/// What the tab's document preloads of the home page ([`Ask::Home`]).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Home {
    /// The path the tab is at.
    pub path: String,
    /// When its document began loading, in milliseconds since the epoch
    /// (`performance.timeOrigin`); `None` when it cannot be read.
    pub loaded_ms: Option<u64>,
    /// The text of the stories tray's preload from its marker
    /// (`model::home::TRAY_MARKER`), `None` when it preloads none.
    pub tray: Option<String>,
    /// The same of the feed's first page (`model::home::FEED_MARKER`).
    pub feed: Option<String>,
    /// A part asked was longer than the tab hands back, and is `None`.
    #[serde(default)]
    pub too_large: bool,
}

/// Why no request was built for a [`Call`]. Nothing was sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unbuilt {
    #[error(transparent)]
    Missing(Missing),
    /// The tab's document is signed out, or served to another account.
    #[error("the page is not logged in as this account")]
    LoggedOut,
    /// Carries the method and the path.
    #[error("{0}")]
    NotAllowed(String),
}

/// The request `call` asks for, built from the tab's current document: its
/// values (`page`), the app's calls on it (`app`), and what the app last sent
/// with the operation asked (`seen`). `account` is the session's pk.
///
/// The one pure step between an intent and the wire. In order, the first
/// failure deciding: the intent is checked again
/// ([`allowlist::refused_ask`]); a document signed out, unread or served to
/// another account sends nothing; what the tab answers itself is never built;
/// the call is built and checked as every request from the page is
/// ([`allowlist::refused_with`]), a `doc_id` the app sent standing in for the
/// registry's only when [`Seen::doc_id`] names it.
pub fn build_call(
    call: &Call,
    page: &PageValues,
    app: &mut AppCalls,
    account: Pk,
    seen: &Seen<'_>,
) -> Result<PageRequest, Unbuilt> {
    if let Some(what) = allowlist::refused_ask(&call.ask) {
        return Err(Unbuilt::NotAllowed(what));
    }
    viewer_of(page, account)?;
    if matches!(
        call.ask,
        Ask::Viewer
            | Ask::Tray
            | Ask::Home { .. }
            | Ask::Document { .. }
            | Ask::Asset { .. }
            | Ask::SignedOut { .. }
    ) {
        return Err(Unbuilt::NotAllowed(ANSWERED_BY_THE_TAB.into()));
    }
    let mut context = Context {
        page,
        app,
        csrf: None,
        claim: &call.claim,
    };
    let request = context
        .build(&call.ask, &call.referrer, seen)?
        .into_request(&call.origin, call.cap, call.timeout_ms);
    let found = match (&call.ask, seen.doc_id) {
        (Ask::Query { operation, .. }, Some(doc_id)) => Rediscovered::of(*operation, doc_id),
        _ => Rediscovered::default(),
    };
    match allowlist::refused_from(call.ask.tab(), &request, &found) {
        Some(what) => Err(Unbuilt::NotAllowed(what)),
        None => Ok(request),
    }
}

/// `call`, made from `path`, the page the tab is on, when it is a read the app
/// prefetches from whichever page it is on (a profile, a hover card): that
/// page's address is then the `Referer` and its route the `__crn`.
/// Everything else, a write above all, is left as asked: the story viewers'
/// reads among them, which the app sends from the page whose ring was
/// clicked, the gallery from the home page alone (every call of the captures
/// of 2026-11-13, 2026-11-14 and 2026-11-21).
pub fn made_from(call: &Call, path: &str) -> Call {
    let prefetched = matches!(
        &call.ask,
        Ask::Query {
            operation: Operation::ProfilePage
                | Operation::HoverCard
                | Operation::HighlightsTray
                | Operation::NoteBubble
                | Operation::SchoolPartnerBadge,
            ..
        }
    );
    if !prefetched || path == call.referrer || !allowlist::document(path) {
        return call.clone();
    }
    Call {
        referrer: path.to_string(),
        ..call.clone()
    }
}

/// What the app sent, on any document, with the operation a call asks for.
#[derive(Debug, Clone, Copy, Default)]
pub struct Seen<'a> {
    /// The latest `variables` the app sent with it, whose flags a call copies
    /// ([`Operation::asked_keys`] stay the call's).
    pub variables: Option<&'a str>,
    /// The `doc_id` the app sent it under when it is not the registry's.
    pub doc_id: Option<&'a str>,
    /// The token the app's own REST POSTs carry ([`AppCalls::rest_token_sent`]).
    pub rest_token: Option<&'a str>,
    /// The tracking token the home tab's feed served with the post a post's
    /// like or its undo names: kept by the tab, never asked.
    pub served_token: Option<&'a str>,
}

/// Who the tab's document was served to, when that is `account`. A signed-out
/// document, and one served to another account, are logged out as far as
/// this session goes; one whose viewer was not read is not ready.
pub fn viewer_of(page: &PageValues, account: Pk) -> Result<&Viewer, Unbuilt> {
    if page.signed_out {
        return Err(Unbuilt::LoggedOut);
    }
    let viewer = page
        .viewer
        .as_ref()
        .ok_or(Unbuilt::Missing(Missing("the viewer")))?;
    if viewer.pk != account {
        return Err(Unbuilt::LoggedOut);
    }
    Ok(viewer)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the page has not shown {0} yet")]
pub struct Missing(pub &'static str);

impl Missing {
    pub const RELAY_CALL: Self = Self("a Relay call of the app's");
    pub const ROUTE_CALL: Self = Self("a route call of the app's");
    pub const WEB_SESSION: Self = Self("the web session id");
    pub const RELAY_TOKEN_SENT: Self = Self("a Relay token the app sent");
    /// Not waited for: the app sends a REST POST with a token only where a
    /// person does something, which on the documents snob loads may never come.
    pub const REST_TOKEN_SENT: Self = Self("a REST token the app sent");

    /// Whether only the app's own calls on the document can fill the gap,
    /// which they may still do a moment later.
    pub fn waits_on_the_app(&self) -> bool {
        [
            Self::RELAY_CALL,
            Self::ROUTE_CALL,
            Self::WEB_SESSION,
            Self::RELAY_TOKEN_SENT,
        ]
        .contains(self)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Built {
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    /// Only the ones the app's script sets, in its order.
    pub headers: Vec<(String, String)>,
    pub referrer: String,
    /// The form of a POST, in the app's order.
    pub form: Option<Vec<(String, String)>>,
}

impl Built {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn field(&self, name: &str) -> Option<&str> {
        self.form
            .as_ref()?
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn target(&self) -> String {
        if self.query.is_empty() {
            return self.path.clone();
        }
        format!("{}?{}", self.path, encoded(&self.query))
    }

    pub fn body(&self) -> Option<String> {
        self.form.as_deref().map(encoded)
    }

    pub fn into_request(self, origin: &str, cap: u64, timeout_ms: u64) -> PageRequest {
        let origin = origin.trim_end_matches('/');
        PageRequest {
            method: self.method,
            url: format!("{origin}{}", self.target()),
            body: self.body(),
            headers: self.headers,
            referrer: format!("{origin}{}", self.referrer),
            navigate: false,
            cap,
            timeout_ms,
        }
    }
}

/// Names only: the form and the headers carry tokens.
impl fmt::Debug for Built {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn names(pairs: &[(String, String)]) -> Vec<&str> {
            pairs.iter().map(|(n, _)| n.as_str()).collect()
        }
        f.debug_struct("Built")
            .field("method", &self.method)
            .field("path", &self.path)
            .field("headers", &names(&self.headers))
            .field("form", &self.form.as_deref().map(names))
            .finish_non_exhaustive()
    }
}

/// `__req` as the app writes it: base 36, lowercase.
pub(super) fn base36(mut n: u32) -> String {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut digits = Vec::new();
    loop {
        digits.push(DIGITS[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    digits.reverse();
    String::from_utf8(digits).expect("ASCII digits")
}

pub(super) fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

pub(super) fn encoded(pairs: &[(String, String)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

#[cfg(test)]
pub(crate) mod fixtures {
    use snob_core::secret::Secret;

    use super::*;
    use crate::page_values::Site;

    /// A logged-in page, with made-up values shaped like the capture's.
    pub(crate) fn page() -> PageValues {
        PageValues {
            viewer: Some(Viewer {
                pk: Pk::new(1_234_567_890),
                username: "some.viewer".into(),
                fbid: "17841400000000001".into(),
                face: crate::page_values::Face::default(),
            }),
            site: Some(Site {
                revision: "1000000001".into(),
                hsi: "7000000000000000001".into(),
                haste_session: "20000.HYP:instagram_web_pkg.2.1...0".into(),
                spin_r: "1000000001".into(),
                spin_b: "trunk".into(),
                spin_t: "1790000001".into(),
            }),
            lsd: Some(Secret::new("lsdTokenAAAAAAAAAAAAAA")),
            relay_dtsg: Some(Secret::new("relay:token")),
            session_dtsg: Some(Secret::new("session:token")),
            bloks_version: Some("0123456789abcdef".repeat(4)),
            device_id: Some(Secret::new("0A1B2C3D-0000-4000-8000-00000000000F")),
            web_session: Some("abc123:def456:ghi789".into()),
            touch_points: Some("10".into()),
            signed_out: false,
        }
    }

    /// The app's own Relay form on the page, with its counter at `c`.
    pub(crate) const APP_RELAY: &str = concat!(
        "av=17841400000000001&__d=www&__user=0&__a=1&__req=c",
        "&__hs=20000.HYP%3Ainstagram_web_pkg.2.1...0&dpr=1&__ccg=EXCELLENT",
        "&__rev=1000000001&__s=abc123%3Adef456%3Aghi789&__hsi=7000000000000000001",
        "&__dyn=7xeUmwlE&__csr=gP4ll&__hsdp=&__hblp=&__sjsp=g4o",
        "&__comet_req=7&fb_dtsg=relay%3Atoken&jazoest=21234&lsd=lsdTokenAAAAAAAAAAAAAA",
        "&__spin_r=1000000001&__spin_b=trunk&__spin_t=1790000001",
        "&fb_api_caller_class=RelayModern&fb_api_req_friendly_name=SomeQuery",
        "&server_timestamps=true&variables=%7B%7D&doc_id=1000000000000001",
    );

    /// The app's own route call on the page.
    pub(crate) const APP_ROUTES: &str = concat!(
        "route_urls[0]=%2Fsomeone%2F&route_urls[1]=%2Fsomeone.else%2F",
        "&routing_namespace=igx_www&__d=www&__user=0&__a=1&__req=d",
        "&__hs=20000.HYP%3Ainstagram_web_pkg.2.1...0&dpr=1&__ccg=EXCELLENT",
        "&__rev=1000000001&__s=abc123%3Adef456%3Aghi789&__hsi=7000000000000000001",
        "&__dyn=7xeUmwlE&__csr=gP4ll&__comet_req=7&fb_dtsg=relay%3Atoken",
        "&jazoest=21234&lsd=lsdTokenAAAAAAAAAAAAAA&__spin_r=1000000001",
        "&__spin_b=trunk&__spin_t=1790000001&__crn=comet.igweb.PolarisProfilePostsTabRoute",
    );

    pub(crate) fn app() -> AppCalls {
        let mut app = AppCalls::default();
        app.saw("/api/graphql", APP_RELAY);
        app.saw(BULK_ROUTE_DEFINITIONS, APP_ROUTES);
        app
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use super::*;
    use crate::graphql::Mutation;

    pub(super) const ORIGIN: &str = "https://www.instagram.com";
    pub(super) const VIEWER: Pk = Pk::new(1_234_567_890);
    pub(super) const PROFILE: Operation = Operation::ProfilePage;
    pub(super) const BY_PK: &str = r#"{"id":"2345678901"}"#;

    pub(super) fn context<'a>(page: &'a PageValues, app: &'a mut AppCalls) -> Context<'a> {
        Context {
            page,
            app,
            csrf: Some("csrfTokenBBBBBBBBBBBBBBBBBBBBBBB"),
            claim: "0",
        }
    }

    pub(super) fn call(ask: Ask) -> Call {
        Call {
            ask,
            origin: ORIGIN.into(),
            referrer: "/someone/".into(),
            claim: "0".into(),
            cap: 1 << 20,
            timeout_ms: 30_000,
        }
    }

    pub(super) fn query(operation: Operation, variables: &str) -> Ask {
        Ask::Query {
            operation,
            variables: variables.into(),
        }
    }

    pub(super) fn write(mutation: Mutation) -> Ask {
        Ask::Write {
            mutation,
            variables: r#"{"target_user_id":"2345678901"}"#.into(),
            doc_id: "1000000000000003".into(),
            route: "comet.igweb.PolarisProfilePostsTabRoute".into(),
        }
    }

    pub(super) fn variables_of(request: &PageRequest) -> String {
        url::form_urlencoded::parse(request.body.as_deref().unwrap().as_bytes())
            .into_owned()
            .find(|(n, _)| n == "variables")
            .unwrap()
            .1
    }

    pub(super) fn field_of(request: &PageRequest, name: &str) -> Option<String> {
        url::form_urlencoded::parse(request.body.as_deref().unwrap().as_bytes())
            .into_owned()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    }

    /// Two reels a clips answer served, with invented pks.
    pub(super) fn served() -> crate::model::clips::Connection {
        crate::model::clips::Connection::read(concat!(
            r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{"edges":["#,
            r#"{"node":{"media":{"pk":"3100000000000000011","code":"DAbCdEfGhIj","product_type":"clips"}}},"#,
            r#"{"node":{"media":{"pk":"3100000000000000012","code":"DAbCdEfGhIk","product_type":"clips"}}}"#,
            r#"],"page_info":{"end_cursor":"QVFI\u002binvented==","has_next_page":true}}}}"#
        ))
        .unwrap()
    }

    pub(super) fn reels_call(ask: Ask, referrer: &str) -> Call {
        Call {
            referrer: referrer.into(),
            ..call(ask)
        }
    }
}
