//! Document state copied from the app (`AppCalls`) and request building (`Context`).

use std::collections::{BTreeSet, HashMap};

use snob_core::Pk;
use snob_core::secret::Secret;

use crate::IG_APP_ID;
use crate::allowlist::{self, Family, Operation, Rest};
use crate::client::page::Method;
use crate::client_hints::ASBD_ID;
use crate::graphql::{self, CLIPS_ROUTE, PROFILE_ROUTE, jazoest};
use crate::page_values::{PageValues, Site};

use super::play::{Played, UNIFIED_CVC};
use super::reels::{clips_home_variables, reels_address};
use super::vars::{self, with_the_keys_of};
use super::{
    ANSWERED_BY_THE_TAB, Ask, BULK_ROUTE_DEFINITIONS, Built, FORM, Missing, NAVIGATION, ReelsAsk,
    SHOW_MANY, Seen, Unbuilt, base36, owned,
};

/// What the app's own calls on one document carried that the document does
/// not. Made new with each document, as the app's own state is.
///
/// **The counter is the app's, and the app does not see snob's**: a built
/// call takes the number after the highest the app has sent, and the app's
/// next call sends that number again. Whether a `__req` sent twice draws
/// anything is not known (docs/instagram.md, "Open questions").
#[derive(Debug, Clone, Default)]
pub struct AppCalls {
    relay: Option<RelayCopy>,
    /// The `fb_dtsg` of the app's latest Relay or Comet form.
    dtsg: Option<Secret>,
    /// The `fb_dtsg` of the app's latest REST POST ([`Self::rest_token_sent`]).
    rest_token: Option<Secret>,
    comet: Option<Vec<(String, Option<String>)>>,
    /// One past the highest `__req` the app has sent, or snob has taken.
    next_req: u32,
    /// The mutations built on the document: a like's, a save's and their
    /// undoings' `client_mutation_id` is the next (from 1, the recording of
    /// 2026-11-22). The app counts every mutation of the document, a story's
    /// seen too (the recording of 2026-12-17): none of its own goes out from
    /// a tab of snob's, so snob's are all there are to count.
    mutations: u32,
    /// The first `__req` snob took on this document.
    first_taken: Option<u32>,
    /// Every `__req` snob took on this document that the app has not sent
    /// since, and how many of them it has.
    taken: BTreeSet<u32>,
    repeated: u32,
    /// Whether the app has sent a call that names its route (`__crn`). Its
    /// queries right after a cold document name none.
    route_named: bool,
    /// The latest `variables` the app sent with each registry operation.
    variables: HashMap<Operation, String>,
    /// The `doc_id` the app sent each registry read under, when
    /// [`allowlist::vouched`] holds for the call.
    doc_ids: HashMap<Operation, String>,
    app_id: Option<String>,
    asbd_id: Option<String>,
    /// `X-FB-Entry-Nonce`: one value per document, on every Relay and Comet
    /// call and on no REST one (176 of 176 and 9 of 9 in the capture of
    /// 2026-11-13). Copied from the app's own calls, absent until seen; what
    /// Instagram makes of a call without it is not known (docs/instagram.md,
    /// "Open questions").
    entry_nonce: Option<String>,
    /// `X-IG-Max-Touch-Points`: the page's `navigator.maxTouchPoints`, on
    /// every REST and Relay call of the app's and on its route calls
    /// (`/ajax/navigation` and the route definitions; 760 of 760 in the
    /// capture of 2026-11-21). The bootloader and the beacons (`/ajax/bz`,
    /// `/ajax/qm`) send none.
    touch_points: Option<String>,
}

/// Eight characters on every call of the capture of 2026-11-13.
const MOST_NONCE: usize = 64;

/// The fields of the app's latest Relay form that describe the page's state:
/// `dpr`, `__ccg`, and the bitmaps of the modules loaded.
#[derive(Debug, Clone)]
struct RelayCopy {
    dpr: String,
    ccg: String,
    bitmaps: [(&'static str, String); 5],
}

/// The fields of a Comet envelope the page fills in for each call.
const FILLED: [&str; 4] = ["__req", "fb_dtsg", "jazoest", "lsd"];

impl AppCalls {
    /// Takes in one of the app's calls, the form of a POST or the query of a
    /// GET sent to `path`. Returns the registry operation whose variables it
    /// kept, if it was one.
    pub fn saw(&mut self, path: &str, form: &str) -> Option<Operation> {
        self.saw_with(path, form, &[])
    }

    /// [`Self::saw`], with the headers the call went out under.
    pub fn saw_with(
        &mut self,
        path: &str,
        form: &str,
        headers: &[(String, String)],
    ) -> Option<Operation> {
        let fields: Vec<(String, String)> = url::form_urlencoded::parse(form.as_bytes())
            .into_owned()
            .collect();
        let field = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v);
        let header = |name: &str| {
            headers
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.as_str())
        };
        if let Some(req) = field("__req").and_then(|r| u32::from_str_radix(r, 36).ok()) {
            if self.taken.remove(&req) {
                self.repeated += 1;
                // Every call of snob's draws one: the first of a document is
                // worth a line, the rest are counted.
                if self.repeated == 1 {
                    tracing::debug!(req = %base36(req), "the app sent a __req snob had sent on this document");
                } else {
                    tracing::trace!(req = %base36(req), repeated = self.repeated, "the app sent a __req snob had sent on this document");
                }
            }
            self.next_req = self.next_req.max(req.saturating_add(1));
        }
        if field("__crn").is_some_and(|route| !route.is_empty()) {
            self.route_named = true;
        }
        if path.starts_with("/api/") || path == "/graphql/query" {
            let identifier = |name: &str| {
                header(name)
                    .filter(|id| !id.is_empty() && id.len() <= 20)
                    .filter(|id| id.bytes().all(|b| b.is_ascii_digit()))
                    .map(str::to_string)
            };
            if let Some(id) = identifier("x-ig-app-id") {
                self.app_id = Some(id);
            }
            if let Some(id) = identifier("x-asbd-id") {
                self.asbd_id = Some(id);
            }
        }
        let carries_the_relay_token =
            matches!(path, "/api/graphql" | "/graphql/query") || path.starts_with("/ajax/");
        if (path.starts_with("/api/") || path == "/graphql/query" || path.starts_with("/ajax/"))
            && let Some(points) =
                header("x-ig-max-touch-points").and_then(crate::page_values::touch_points)
        {
            self.touch_points = Some(points.to_string());
        }
        if carries_the_relay_token && let Some(dtsg) = field("fb_dtsg") {
            self.dtsg = Some(Secret::new(dtsg.clone()));
        }
        if carries_the_relay_token
            && let Some(nonce) = header("x-fb-entry-nonce").filter(|nonce| {
                (1..=MOST_NONCE).contains(&nonce.len())
                    && nonce
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            })
        {
            self.entry_nonce = Some(nonce.to_string());
        }
        if path.starts_with("/api/v1/")
            && let (Some(dtsg), Some(sent)) = (field("fb_dtsg"), field("jazoest"))
            && !dtsg.is_empty()
            && jazoest(dtsg) == *sent
        {
            self.rest_token = Some(Secret::new(dtsg.clone()));
        }
        match path {
            "/api/graphql" | "/graphql/query" => {
                let copied = (|| {
                    let bitmap = |name: &'static str| Some((name, field(name)?.clone()));
                    Some(RelayCopy {
                        dpr: field("dpr")?.clone(),
                        ccg: field("__ccg")?.clone(),
                        bitmaps: [
                            bitmap("__dyn")?,
                            bitmap("__csr")?,
                            bitmap("__hsdp")?,
                            bitmap("__hblp")?,
                            bitmap("__sjsp")?,
                        ],
                    })
                })();
                if copied.is_some() {
                    self.relay = copied;
                }
                let operation = field("fb_api_req_friendly_name").and_then(|n| Operation::named(n));
                if let (Some(operation), Some(variables)) = (operation, field("variables")) {
                    self.variables.insert(operation, variables.clone());
                    if let Some(doc_id) = field("doc_id")
                        && allowlist::vouched(
                            operation,
                            path,
                            doc_id,
                            variables,
                            header("x-root-field-name"),
                        )
                    {
                        self.doc_ids.insert(operation, doc_id.clone());
                    }
                    return Some(operation);
                }
            }
            BULK_ROUTE_DEFINITIONS if field("routing_namespace").is_some() => {
                self.comet = Some(
                    fields
                        .into_iter()
                        .filter(|(name, _)| !name.starts_with("route_urls["))
                        .map(|(name, value)| {
                            let value = (!FILLED.contains(&name.as_str())).then_some(value);
                            (name, value)
                        })
                        .collect(),
                );
            }
            _ => {}
        }
        None
    }

    pub fn variables_sent(&self, operation: Operation) -> Option<&str> {
        self.variables.get(&operation).map(String::as_str)
    }

    pub fn doc_id_sent(&self, operation: Operation) -> Option<&str> {
        self.doc_ids.get(&operation).map(String::as_str)
    }

    /// The token the app's REST POSTs on this document carried.
    ///
    /// **Taken only from the app's own REST POSTs**, and a call that needs
    /// it is not built until the app has sent one, which its call to
    /// `ig_sso_users` after each signed-in document is. In the capture of
    /// 2026-10-01 every REST POST carried one `jazoest` across three document
    /// loads while the Relay calls' changed with each; in the evening capture
    /// of 2026-11-21, 384 of 386 POSTs carrying a `jazoest` and no Relay name
    /// carried the Relay calls' of the same document, over ten documents. A
    /// `jazoest` is a checksum, so that is agreement, not proof that the two
    /// tokens are one; the token is still not read from the document.
    pub fn rest_token_sent(&self) -> Option<&str> {
        self.rest_token.as_ref().map(Secret::expose)
    }

    pub fn app_id(&self) -> Option<&str> {
        self.app_id.as_deref()
    }

    pub fn asbd_id(&self) -> Option<&str> {
        self.asbd_id.as_deref()
    }

    pub fn entry_nonce(&self) -> Option<&str> {
        self.entry_nonce.as_deref()
    }

    pub fn touch_points(&self) -> Option<&str> {
        self.touch_points.as_deref()
    }

    /// Whether the app has made a route call on this document, whose envelope
    /// a route call built here copies.
    pub fn made_a_route_call(&self) -> bool {
        self.comet.is_some()
    }

    /// Which of `page`'s two tokens the app's Relay and Comet calls carry.
    /// Never the token itself.
    pub fn sent_token(&self, page: &PageValues) -> SentToken {
        let Some(sent) = self.dtsg.as_ref().map(Secret::expose) else {
            return SentToken::NotYet;
        };
        let is =
            |token: &Option<Secret>| token.as_ref().is_some_and(|token| token.expose() == sent);
        if is(&page.relay_dtsg) {
            SentToken::Relay
        } else if is(&page.session_dtsg) {
            SentToken::Session
        } else {
            SentToken::Neither
        }
    }

    fn next_req(&mut self) -> String {
        let req = self.next_req.max(1);
        self.first_taken.get_or_insert(req);
        self.taken.insert(req);
        self.next_req = req.saturating_add(1);
        base36(req)
    }

    #[cfg(test)]
    pub(super) fn next_req_count(&self) -> u32 {
        self.next_req
    }

    #[cfg(test)]
    pub(super) fn mutations_count(&self) -> u32 {
        self.mutations
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SentToken {
    /// `DTSGInitialData`'s, the one a call built here takes.
    Relay,
    /// `DTSGInitData`'s.
    Session,
    /// A token the document does not carry.
    Neither,
    /// The app has sent no Relay or Comet call on the document yet.
    NotYet,
}

pub struct Context<'a> {
    pub page: &'a PageValues,
    pub app: &'a mut AppCalls,
    /// The CSRF token the browser holds, when known. The header goes out
    /// empty without one: the page writes its cookie's in as it sends.
    pub csrf: Option<&'a str>,
    pub claim: &'a str,
}

impl<'a> Context<'a> {
    /// The call `ask` names, made from `referrer`, a path. A [`Ask::Query`] of
    /// a write is refused here too. A query takes the variables the app sent
    /// with the same operation (`seen`), only the asked keys made snob's.
    pub fn build(&mut self, ask: &Ask, referrer: &str, seen: &Seen<'_>) -> Result<Built, Unbuilt> {
        let built = match ask {
            // Pinned whole, its asked half completed with the document's
            // device id: nothing the app sent on the document is copied,
            // since its own pages carry what it showed.
            Ask::Query {
                operation: Operation::HomeFeedPage,
                variables,
            } => {
                let Some(after) = vars::home_page_after(variables, false) else {
                    return Err(Unbuilt::NotAllowed(format!(
                        "POST {}",
                        Operation::HomeFeedPage.path()
                    )));
                };
                let device = self
                    .page
                    .device_id
                    .as_ref()
                    .ok_or(Unbuilt::Missing(Missing("the device id")))?;
                let variables = vars::home_page_variables(&after, Some(device.expose()));
                let route = self.route_on(referrer);
                self.relay(Operation::HomeFeedPage, &variables, route, referrer, None)
            }
            Ask::Query {
                operation,
                variables,
            } => {
                if operation.write().is_some() {
                    return Err(Unbuilt::NotAllowed(format!("POST {}", operation.path())));
                }
                let variables = match seen.variables {
                    Some(seen) => with_the_keys_of(seen, variables, operation.asked_keys())
                        .unwrap_or_else(|| variables.clone()),
                    None => variables.clone(),
                };
                let route = self.route_on(referrer);
                self.relay(*operation, &variables, route, referrer, seen.doc_id)
            }
            Ask::Rest { read, query } => {
                let query: Vec<(&str, &str)> = query
                    .iter()
                    .map(|(name, value)| (name.as_str(), value.as_str()))
                    .collect();
                Ok(self.rest_get(*read, &query, referrer))
            }
            Ask::Write {
                mutation,
                variables,
                doc_id,
                route,
            } if mutation.of_a_reel() => {
                // The page's actor and the document's next count, which only
                // the page knows; the count is taken once the call is built.
                let viewer = self.page.viewer.as_ref();
                let actor = viewer.map(|viewer| viewer.fbid.as_str()).unwrap_or("");
                let counted = self.app.mutations.saturating_add(1);
                let Some(variables) = graphql::with_the_actor(*mutation, variables, actor, counted)
                else {
                    return Err(Unbuilt::NotAllowed(format!("POST {}", mutation.path())));
                };
                let built = self.relay(
                    Operation::of_write(*mutation),
                    &variables,
                    Some(route),
                    referrer,
                    Some(doc_id),
                );
                if built.is_ok() {
                    self.app.mutations = counted;
                }
                built
            }
            Ask::Write {
                mutation,
                variables,
                doc_id,
                route,
            } if mutation.of_a_post() => {
                // As a reel's like, and with the token the feed served with
                // the post, which only the home tab keeps.
                let viewer = self.page.viewer.as_ref();
                let actor = viewer.map(|viewer| viewer.fbid.as_str()).unwrap_or("");
                let counted = self.app.mutations.saturating_add(1);
                let Some(variables) = graphql::post_with_the_actor(
                    *mutation,
                    variables,
                    actor,
                    counted,
                    seen.served_token,
                ) else {
                    return Err(Unbuilt::NotAllowed(format!("POST {}", mutation.path())));
                };
                let built = self.relay(
                    Operation::of_write(*mutation),
                    &variables,
                    Some(route),
                    referrer,
                    Some(doc_id),
                );
                if built.is_ok() {
                    self.app.mutations = counted;
                }
                built
            }
            Ask::Write {
                mutation,
                variables,
                doc_id,
                route,
            } if mutation.of_a_story() => {
                // As a post's, with no token: the story's pk alone.
                let viewer = self.page.viewer.as_ref();
                let actor = viewer.map(|viewer| viewer.fbid.as_str()).unwrap_or("");
                let counted = self.app.mutations.saturating_add(1);
                let Some(variables) =
                    graphql::story_with_the_actor(*mutation, variables, actor, counted)
                else {
                    return Err(Unbuilt::NotAllowed(format!("POST {}", mutation.path())));
                };
                let built = self.relay(
                    Operation::of_write(*mutation),
                    &variables,
                    Some(route),
                    referrer,
                    Some(doc_id),
                );
                if built.is_ok() {
                    self.app.mutations = counted;
                }
                built
            }
            Ask::Write {
                mutation,
                variables,
                doc_id,
                route,
            } => self.relay(
                Operation::of_write(*mutation),
                variables,
                Some(route),
                referrer,
                Some(doc_id),
            ),
            Ask::Pk { name } => self.bulk_route_definitions(&[&format!("/{name}/")], referrer),
            Ask::Navigation { route } => self.navigation(route),
            Ask::Statuses { pks } => self.show_many(pks, referrer, seen.rest_token),
            // Pinned whole: nothing the app sent on the document is copied.
            Ask::Reels(ReelsAsk::Home) => {
                let route = self.route_on(referrer);
                let variables = clips_home_variables();
                self.relay(Operation::ClipsHome, &variables, route, referrer, None)
            }
            Ask::Reels(ReelsAsk::Page(page)) => {
                let route = self.route_on(referrer);
                let variables = page.variables();
                self.relay(Operation::ClipsHomePage, &variables, route, referrer, None)
            }
            Ask::Reels(ReelsAsk::Navigation) => self.navigation(allowlist::REELS),
            Ask::Reels(ReelsAsk::Info(info)) => {
                Ok(self.rest_get(Rest::MediaInfo(info.pk()), &[], referrer))
            }
            Ask::Reels(ReelsAsk::Comments(comments)) => {
                let route = self.route_on(referrer);
                let variables = comments.variables();
                self.relay(comments.operation(), &variables, route, referrer, None)
            }
            Ask::Played(played) => self.report(played, referrer),
            Ask::StoryPlayed(played) => self.report_under(played.played(), referrer, STORIES_ROUTE),
            // As a story's like, under the same count, which counts every
            // mutation of the document, seens included (2026-12-17).
            Ask::StorySeen(seen) => {
                let Some(variables) = seen.variables() else {
                    return Err(Unbuilt::NotAllowed(format!(
                        "POST {}",
                        Operation::StorySeen.path()
                    )));
                };
                let counted = self.app.mutations.saturating_add(1);
                let built = self.relay(
                    Operation::StorySeen,
                    &variables,
                    Some(STORIES_ROUTE),
                    referrer,
                    None,
                );
                if built.is_ok() {
                    self.app.mutations = counted;
                }
                built
            }
            Ask::Viewer
            | Ask::Tray
            | Ask::Home { .. }
            | Ask::Document { .. }
            | Ask::Asset { .. }
            | Ask::SignedOut { .. } => {
                return Err(Unbuilt::NotAllowed(ANSWERED_BY_THE_TAB.into()));
            }
        };
        built.map_err(Unbuilt::Missing)
    }

    /// The `__crn` of a Relay read made from `referrer`. **None for the first
    /// call built on a document whose app has named none**: the queries a cold
    /// document boots with go out without one.
    fn route_on(&self, referrer: &str) -> Option<&'static str> {
        if !self.app.route_named && self.app.first_taken.is_none() {
            return None;
        }
        route_of(referrer)
    }

    fn app_id(&self) -> &str {
        self.app.app_id().unwrap_or(IG_APP_ID)
    }

    fn asbd_id(&self) -> &str {
        self.app.asbd_id().unwrap_or(ASBD_ID)
    }

    /// What the app's calls on the document said of the page's touch points,
    /// else what the page says; neither known, the header is left out.
    fn touch_points(&self) -> Option<&str> {
        self.app
            .touch_points()
            .or(self.page.touch_points.as_deref())
    }

    pub fn rest_get(&self, read: Rest, query: &[(&str, &str)], referrer: &str) -> Built {
        Built {
            method: Method::Get,
            path: read.path(),
            query: owned(query),
            headers: self.rest_headers(),
            referrer: referrer.into(),
            form: None,
        }
    }

    fn rest_headers(&self) -> Vec<(String, String)> {
        let mut headers = vec![
            ("X-IG-App-ID", self.app_id()),
            ("X-ASBD-ID", self.asbd_id()),
            ("X-CSRFToken", self.csrf()),
            ("X-IG-WWW-Claim", self.claim),
            ("X-Requested-With", "XMLHttpRequest"),
        ];
        // The app's very first calls on a page go out without one.
        if let Some(session) = self.page.web_session.as_deref() {
            headers.push(("X-Web-Session-ID", session));
        }
        if let Some(points) = self.touch_points() {
            headers.push(("X-IG-Max-Touch-Points", points));
        }
        owned(&headers)
    }

    fn csrf(&self) -> &'a str {
        self.csrf.unwrap_or_default()
    }

    /// The per-load token a Relay or Comet POST carries: the page's, and only
    /// once the app itself sent it on this document, since which of the
    /// document's two tokens that is has not been confirmed.
    fn relay_token(&self) -> Result<&'a str, Missing> {
        let token = self
            .page
            .relay_dtsg
            .as_ref()
            .ok_or(Missing("the Relay token"))?
            .expose();
        match &self.app.dtsg {
            Some(sent) if sent.expose() == token => Ok(token),
            _ => Err(Missing::RELAY_TOKEN_SENT),
        }
    }

    /// A Relay call of `operation`. `route` is `__crn`; `doc_id` stands in for
    /// the registry's, for a number the app was seen to send (a read) or that
    /// was rediscovered (a write).
    pub fn relay(
        &mut self,
        operation: Operation,
        variables: &str,
        route: Option<&str>,
        referrer: &str,
        doc_id: Option<&str>,
    ) -> Result<Built, Missing> {
        let page = self.page;
        let viewer = page.viewer.as_ref().ok_or(Missing("the viewer"))?;
        let site = page.site.as_ref().ok_or(Missing("SiteData"))?;
        let lsd = page.lsd.as_ref().ok_or(Missing("LSD"))?.expose();
        page.relay_dtsg.as_ref().ok_or(Missing("the Relay token"))?;
        let session = page.web_session.as_deref().ok_or(Missing::WEB_SESSION)?;
        let copy = self.app.relay.clone().ok_or(Missing::RELAY_CALL)?;
        let dtsg = self.relay_token()?;
        let xdt = match operation.family() {
            Family::RelayQuery => {
                let bloks = page
                    .bloks_version
                    .as_deref()
                    .ok_or(Missing("the Bloks version"))?;
                Some((operation.root_field(), bloks))
            }
            _ => None,
        };
        let req = self.app.next_req();

        let mut form = owned(&[("av", viewer.fbid.as_str())]);
        form.extend(page_fields(site, copy, session, dtsg, lsd, &req));
        if let Some(route) = route {
            form.push(("__crn".into(), route.into()));
        }
        // In the order of every Relay POST of the captures of 2026-09-29 and
        // 2026-10-01: the timestamps flag before the variables.
        form.extend(owned(&[
            ("fb_api_caller_class", "RelayModern"),
            ("fb_api_req_friendly_name", operation.friendly_name()),
            ("server_timestamps", "true"),
            ("variables", variables),
            ("doc_id", doc_id.unwrap_or(operation.doc_id())),
        ]));

        let mut headers = vec![
            ("X-FB-Friendly-Name", operation.friendly_name()),
            ("X-FB-LSD", lsd),
            ("X-CSRFToken", self.csrf()),
            ("X-IG-App-ID", self.app_id()),
            ("X-ASBD-ID", self.asbd_id()),
        ];
        if let Some(points) = self.touch_points() {
            headers.push(("X-IG-Max-Touch-Points", points));
        }
        headers.push(("Content-Type", FORM));
        if let Some((root_field, bloks)) = xdt {
            headers.extend([
                ("X-Root-Field-Name", root_field),
                ("X-Bloks-Version-Id", bloks),
            ]);
        }
        if let Some(nonce) = self.app.entry_nonce() {
            headers.push(("X-FB-Entry-Nonce", nonce));
        }

        Ok(Built {
            method: Method::Post,
            path: operation.path().into(),
            query: Vec::new(),
            headers: owned(&headers),
            referrer: referrer.into(),
            form: Some(form),
        })
    }

    /// The play report of `played`, made from `referrer`, the reel's
    /// `/reels/<code>/`, as every report recorded went (56 of 56,
    /// 2026-11-22): `d`, then the page's own fields of a Relay form, without
    /// `av` and without the operation, `__crn` the reels feed's route; the
    /// headers of a route call, **without the CSRF token, the app id or an
    /// operation's name**, which no report carried. Not built on a route
    /// call's envelope: that carries `routing_namespace`, which no report
    /// did.
    pub fn report(&mut self, played: &Played, referrer: &str) -> Result<Built, Missing> {
        self.report_under(played, referrer, CLIPS_ROUTE)
    }

    /// [`Context::report`] under `route`: a story video's, the story
    /// viewer's.
    pub fn report_under(
        &mut self,
        played: &Played,
        referrer: &str,
        route: &str,
    ) -> Result<Built, Missing> {
        let page = self.page;
        page.viewer.as_ref().ok_or(Missing("the viewer"))?;
        let site = page.site.as_ref().ok_or(Missing("SiteData"))?;
        let lsd = page.lsd.as_ref().ok_or(Missing("LSD"))?.expose();
        page.relay_dtsg.as_ref().ok_or(Missing("the Relay token"))?;
        let session = page.web_session.as_deref().ok_or(Missing::WEB_SESSION)?;
        let copy = self.app.relay.clone().ok_or(Missing::RELAY_CALL)?;
        let dtsg = self.relay_token()?;
        let req = self.app.next_req();

        let mut form = vec![("d".to_string(), played.d())];
        form.extend(page_fields(site, copy, session, dtsg, lsd, &req));
        form.push(("__crn".into(), route.into()));

        let mut headers = vec![
            ("X-FB-LSD", lsd),
            ("X-IG-D", "www"),
            ("X-ASBD-ID", self.asbd_id()),
        ];
        if let Some(points) = self.touch_points() {
            headers.push(("X-IG-Max-Touch-Points", points));
        }
        headers.push(("Content-Type", FORM));
        if let Some(nonce) = self.app.entry_nonce() {
            headers.push(("X-FB-Entry-Nonce", nonce));
        }

        Ok(Built {
            method: Method::Post,
            path: UNIFIED_CVC.into(),
            query: Vec::new(),
            headers: owned(&headers),
            referrer: referrer.into(),
            form: Some(form),
        })
    }

    /// The route definitions of `routes`, each a path such as `/<user>/`, in
    /// the app's latest envelope on this document.
    pub fn bulk_route_definitions(
        &mut self,
        routes: &[&str],
        referrer: &str,
    ) -> Result<Built, Missing> {
        let leading = routes
            .iter()
            .enumerate()
            .map(|(i, route)| (format!("route_urls[{i}]"), route.to_string()))
            .collect();
        self.comet(BULK_ROUTE_DEFINITIONS, leading, None, referrer)
    }

    /// The app's router moving to `route` (the capture of 2026-10-01 holds one
    /// before every list read). `__crn` is the route moved to, a profile's
    /// posts tab for its mutual followers too, and the `Referer` is the route.
    pub fn navigation(&mut self, route: &str) -> Result<Built, Missing> {
        let viewer = self.page.viewer.as_ref().ok_or(Missing("the viewer"))?;
        let leading = owned(&[
            ("client_previous_actor_id", viewer.fbid.as_str()),
            ("route_url", route),
        ]);
        let profile = route.strip_suffix("followers/mutualOnly").unwrap_or(route);
        self.comet(NAVIGATION, leading, route_of(profile), route)
    }

    /// A Comet call: `leading`, then the app's envelope with the counter and
    /// the tokens filled in and `__crn` made `crn` where one is given.
    fn comet(
        &mut self,
        path: &str,
        leading: Vec<(String, String)>,
        crn: Option<&str>,
        referrer: &str,
    ) -> Result<Built, Missing> {
        let envelope = self.app.comet.clone().ok_or(Missing::ROUTE_CALL)?;
        let lsd = self.page.lsd.as_ref().ok_or(Missing("LSD"))?.expose();
        let dtsg = self.relay_token()?;
        let req = self.app.next_req();
        // The app sends the flows its envelope names in a header as well.
        let flows = envelope
            .iter()
            .find(|(name, _)| name == "qpl_active_flow_ids")
            .and_then(|(_, value)| value.clone())
            .filter(|flows| !flows.is_empty());
        let mut form = leading;
        form.extend(envelope.into_iter().map(|(name, value)| {
            let value = match (name.as_str(), value) {
                ("__crn", Some(theirs)) => crn.map_or(theirs, str::to_string),
                (_, Some(value)) => value,
                ("__req", None) => req.clone(),
                ("fb_dtsg", None) => dtsg.into(),
                ("jazoest", None) => jazoest(dtsg),
                // `lsd`, the last of `FILLED`.
                (_, None) => lsd.into(),
            };
            (name, value)
        }));

        let mut headers = vec![("X-FB-LSD", lsd)];
        if let Some(flows) = flows.as_deref() {
            headers.push(("X-FB-QPL-Active-Flows", flows));
        }
        headers.extend([("X-IG-D", "www"), ("X-ASBD-ID", self.asbd_id())]);
        if let Some(points) = self.touch_points() {
            headers.push(("X-IG-Max-Touch-Points", points));
        }
        headers.push(("Content-Type", FORM));
        if let Some(nonce) = self.app.entry_nonce() {
            headers.push(("X-FB-Entry-Nonce", nonce));
        }

        Ok(Built {
            method: Method::Post,
            path: path.into(),
            query: Vec::new(),
            headers: owned(&headers),
            referrer: referrer.into(),
            form: Some(form),
        })
    }

    /// `friendships/show_many` for `pks`, as the app sends it 0.2 to 0.3 s
    /// after each list page answers (all 16 of the capture of 2026-10-01): the
    /// REST headers and `X-Instagram-AJAX`, and three fields in the app's
    /// order. Not built without `token` ([`AppCalls::rest_token_sent`]).
    pub fn show_many(
        &mut self,
        pks: &[Pk],
        referrer: &str,
        token: Option<&str>,
    ) -> Result<Built, Missing> {
        let site = self.page.site.as_ref().ok_or(Missing("SiteData"))?;
        let token = token.ok_or(Missing::REST_TOKEN_SENT)?;
        let ids = pks
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let mut headers = self.rest_headers();
        headers.extend(owned(&[
            ("X-Instagram-AJAX", site.revision.as_str()),
            ("Content-Type", FORM),
        ]));
        Ok(Built {
            method: Method::Post,
            path: SHOW_MANY.into(),
            query: Vec::new(),
            headers,
            referrer: referrer.into(),
            form: Some(owned(&[
                ("user_ids", ids.as_str()),
                ("jazoest", jazoest(token).as_str()),
                ("fb_dtsg", token),
            ])),
        })
    }
}

/// The fields a Relay form and a play report both carry, from `__d` to
/// `__spin_t`, in the app's order: the page's state as its document and the
/// app's latest Relay form describe it, `req` taken from the document's
/// counter.
fn page_fields(
    site: &Site,
    copy: RelayCopy,
    session: &str,
    dtsg: &str,
    lsd: &str,
    req: &str,
) -> Vec<(String, String)> {
    let mut form = owned(&[
        ("__d", "www"),
        ("__user", "0"),
        ("__a", "1"),
        ("__req", req),
        ("__hs", site.haste_session.as_str()),
        ("dpr", copy.dpr.as_str()),
        ("__ccg", copy.ccg.as_str()),
        ("__rev", site.revision.as_str()),
        ("__s", session),
        ("__hsi", site.hsi.as_str()),
    ]);
    form.extend(copy.bitmaps.map(|(name, value)| (name.to_string(), value)));
    form.extend(owned(&[
        ("__comet_req", "7"),
        ("fb_dtsg", dtsg),
        ("jazoest", jazoest(dtsg).as_str()),
        ("lsd", lsd),
        ("__spin_r", site.spin_r.as_str()),
        ("__spin_b", site.spin_b.as_str()),
        ("__spin_t", site.spin_t.as_str()),
    ]));
    form
}

/// The route the app names for a page, in `__crn`: the feed's for the home
/// page, the posts tab's for a profile, each of the reels, tagged and
/// reposts tabs its own (captures of 2026-11-13 and 2026-11-14), and the
/// reels feed's for `/reels/` and `/reels/<code>/` (2026-11-22).
pub fn route_of(referrer: &str) -> Option<&'static str> {
    if referrer == "/" {
        Some(FEED_ROUTE)
    } else if referrer == allowlist::REELS || reels_address(referrer) {
        Some(CLIPS_ROUTE)
    } else if allowlist::document(referrer) {
        Some(PROFILE_ROUTE)
    } else {
        TAB_ROUTES.iter().find_map(|(tab, route)| {
            referrer
                .strip_suffix(&format!("{tab}/"))
                .is_some_and(|profile| profile != "/" && allowlist::document(profile))
                .then_some(*route)
        })
    }
}

const TAB_ROUTES: [(&str, &str); 3] = [
    ("reels", "comet.igweb.PolarisProfileReelsTabRoute"),
    ("tagged", "comet.igweb.PolarisProfileTaggedTabRoute"),
    ("reposts", "comet.igweb.PolarisProfileRepostsTabRoute"),
];

pub const FEED_ROUTE: &str = "comet.igweb.PolarisFeedRoute";

/// The `__crn` of the story viewer, which a story's like and its undo go
/// under (the recording of 2026-12-17).
pub const STORIES_ROUTE: &str = "comet.igweb.PolarisStoriesV3Route";

#[cfg(test)]
mod tests {
    use super::super::fixtures::{APP_RELAY, APP_ROUTES, app, page};
    use super::super::test_support::{
        BY_PK, ORIGIN, PROFILE, VIEWER, call, context, field_of, query, write,
    };
    use super::super::vars::{
        reels_page_variables, reels_variables, reposts_page_variables, reposts_variables,
        tagged_page_variables, tagged_variables,
    };
    use super::super::{Seen, build_call};
    use super::*;
    use crate::allowlist::Rediscovered;
    use crate::graphql::Mutation;

    #[test]
    fn a_rest_read_carries_the_apps_headers() {
        let (page, mut app) = (page(), app());
        let built = context(&page, &mut app).rest_get(
            Rest::Followers(Pk::new(2_345_678_901)),
            &[("count", "12"), ("search_surface", "follow_list_page")],
            "/someone/",
        );
        assert_eq!(built.method, Method::Get);
        assert_eq!(
            built.target(),
            "/api/v1/friendships/2345678901/followers/?count=12&search_surface=follow_list_page"
        );
        assert_eq!(
            built.headers,
            owned(&[
                ("X-IG-App-ID", "936619743392459"),
                ("X-ASBD-ID", "359341"),
                ("X-CSRFToken", "csrfTokenBBBBBBBBBBBBBBBBBBBBBBB"),
                ("X-IG-WWW-Claim", "0"),
                ("X-Requested-With", "XMLHttpRequest"),
                ("X-Web-Session-ID", "abc123:def456:ghi789"),
                ("X-IG-Max-Touch-Points", "10"),
            ])
        );
        assert_eq!(built.referrer, "/someone/");
        assert_eq!(built.body(), None);
    }

    /// The claim is whatever the cycle is at, and the web session id is left
    /// out until the app has made one, as the app's first calls leave it.
    #[test]
    fn a_rest_read_echoes_the_claim_and_waits_for_the_web_session() {
        let mut page = page();
        page.web_session = None;
        let mut app = app();
        let mut context = context(&page, &mut app);
        context.claim = "hmac.AR2claimCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC";
        let built = context.rest_get(Rest::Following(Pk::new(2_345_678_901)), &[], "/");
        assert_eq!(
            built.header("x-ig-www-claim"),
            Some("hmac.AR2claimCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC")
        );
        assert_eq!(built.header("x-web-session-id"), None);
        assert_eq!(built.target(), "/api/v1/friendships/2345678901/following/");
    }

    /// REST and Relay calls carry `X-CSRFToken` even with no token known,
    /// for the page to write its cookie's in; a route call carries none, as
    /// the app's do not.
    #[test]
    fn the_csrf_header_goes_on_the_families_that_carry_it() {
        let (page, mut app) = (page(), app());
        let mut context = context(&page, &mut app);
        context.csrf = None;
        let rest = context.rest_get(Rest::Followers(Pk::new(2_345_678_901)), &[], "/");
        let relay = context.relay(PROFILE, BY_PK, None, "/", None).unwrap();
        let routes = context.bulk_route_definitions(&["/a/"], "/").unwrap();
        assert_eq!(rest.header("x-csrftoken"), Some(""));
        assert_eq!(relay.header("x-csrftoken"), Some(""));
        assert_eq!(routes.header("x-csrftoken"), None);
    }

    /// The whole form, field by field, in the order the app sends it.
    #[test]
    fn a_relay_call_sends_the_apps_twenty_nine_fields() {
        let (page, mut app) = (page(), app());
        let built = context(&page, &mut app)
            .relay(
                PROFILE,
                BY_PK,
                Some("comet.igweb.PolarisProfilePostsTabRoute"),
                "/someone/",
                None,
            )
            .unwrap();
        assert_eq!(built.method, Method::Post);
        assert_eq!(built.target(), "/api/graphql");
        let expected = owned(&[
            ("av", "17841400000000001"),
            ("__d", "www"),
            ("__user", "0"),
            ("__a", "1"),
            ("__req", "e"),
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
            ("jazoest", jazoest("relay:token").as_str()),
            ("lsd", "lsdTokenAAAAAAAAAAAAAA"),
            ("__spin_r", "1000000001"),
            ("__spin_b", "trunk"),
            ("__spin_t", "1790000001"),
            ("__crn", "comet.igweb.PolarisProfilePostsTabRoute"),
            ("fb_api_caller_class", "RelayModern"),
            ("fb_api_req_friendly_name", "PolarisProfilePageContentQuery"),
            ("server_timestamps", "true"),
            ("variables", r#"{"id":"2345678901"}"#),
            ("doc_id", "40158838120366999"),
        ]);
        assert_eq!(expected.len(), 29);
        assert_eq!(built.form, Some(expected));
        assert_eq!(
            built.headers,
            owned(&[
                ("X-FB-Friendly-Name", "PolarisProfilePageContentQuery"),
                ("X-FB-LSD", "lsdTokenAAAAAAAAAAAAAA"),
                ("X-CSRFToken", "csrfTokenBBBBBBBBBBBBBBBBBBBBBBB"),
                ("X-IG-App-ID", "936619743392459"),
                ("X-ASBD-ID", "359341"),
                ("X-IG-Max-Touch-Points", "10"),
                ("Content-Type", "application/x-www-form-urlencoded"),
            ])
        );
        // Relay never announces itself as the REST client does.
        for rest_only in [
            "X-IG-WWW-Claim",
            "X-Requested-With",
            "X-Web-Session-ID",
            "X-Instagram-AJAX",
        ] {
            assert_eq!(built.header(rest_only), None, "{rest_only}");
        }
    }

    /// Right after a document loads, the app's queries name no route.
    #[test]
    fn a_relay_call_on_no_route_leaves_the_route_out() {
        let (page, mut app) = (page(), app());
        let built = context(&page, &mut app)
            .relay(PROFILE, BY_PK, None, "/", None)
            .unwrap();
        assert_eq!(built.field("__crn"), None);
        assert_eq!(built.form.unwrap().len(), 28);
    }

    /// The story and highlight viewers' reads went to `/api/graphql` by the
    /// capture of 2026-11-21 (5 calls of 5, and the standalone reel's one):
    /// the headers of any Relay read, with no root field and no Bloks
    /// version.
    #[test]
    fn the_viewers_reads_are_relay_reads_with_no_root_field_or_bloks_version() {
        let (page, mut app) = (page(), app());
        let mut context = context(&page, &mut app);
        let variables = r#"{"initial_reel_id":"2345678901"}"#;
        let query = context
            .relay(Operation::ReelGallery, variables, None, "/", None)
            .unwrap();
        let graphql = context
            .relay(Operation::HoverCard, variables, None, "/", None)
            .unwrap();
        assert_eq!(query.target(), "/api/graphql");
        assert_eq!(graphql.target(), "/api/graphql");
        let names = |built: &Built| -> Vec<String> {
            built.headers.iter().map(|(n, _)| n.clone()).collect()
        };
        assert_eq!(names(&query), names(&graphql));

        // The same form, but for the operation and the counter each call
        // takes.
        let shared = |built: &Built| {
            let mut form = built.form.clone().unwrap();
            form.retain(|(name, _)| {
                !["__req", "fb_api_req_friendly_name", "doc_id"].contains(&name.as_str())
            });
            form
        };
        assert_eq!(shared(&query), shared(&graphql));
        assert_eq!(query.field("doc_id"), Some("29558612610465144"));
        assert_eq!(
            query.field("fb_api_req_friendly_name"),
            Some("PolarisStoriesV3ReelPageGalleryQuery")
        );
        assert_eq!(query.field("__req"), Some("e"));
        assert_eq!(graphql.field("__req"), Some("f"));
        for operation in [
            Operation::HighlightsPage,
            Operation::ReelGalleryPage,
            Operation::ReelStandalone,
        ] {
            let built = context
                .relay(operation, variables, None, "/", None)
                .unwrap();
            assert_eq!(built.target(), "/api/graphql", "{operation:?}");
            assert_eq!(names(&built), names(&graphql), "{operation:?}");
        }
    }

    /// In base 36, continuing after the highest `__req` the app has sent on
    /// the page. The app's own counter does not see these, so its next call
    /// repeats one (see [`AppCalls`]).
    #[test]
    fn the_request_counter_continues_the_apps_in_base_36() {
        let page = page();
        let mut app = AppCalls::default();
        app.saw("/api/graphql", APP_RELAY);
        app.saw(BULK_ROUTE_DEFINITIONS, APP_ROUTES);
        app.saw("/ajax/bootloader-endpoint/", "modules=x&__req=z");
        app.saw("/api/graphql", "__req=3");
        let mut context = context(&page, &mut app);
        let next = |context: &mut Context<'_>| {
            context
                .relay(PROFILE, BY_PK, None, "/", None)
                .unwrap()
                .field("__req")
                .unwrap()
                .to_string()
        };
        assert_eq!(next(&mut context), "10");
        assert_eq!(next(&mut context), "11");
        let routes = context.bulk_route_definitions(&["/a/"], "/").unwrap();
        assert_eq!(routes.field("__req"), Some("12"));
    }

    /// Only a number snob took counts as sent twice, and once: the app's own
    /// numbers between snob's are its own.
    #[test]
    fn a_number_is_repeated_when_snob_took_it_and_the_app_sends_it() {
        let mut app = AppCalls::default();
        app.saw("/api/graphql", "__req=3");
        assert_eq!(app.next_req(), "4");
        app.saw("/api/graphql", "__req=4");
        assert_eq!(app.repeated, 1);
        app.saw("/api/graphql", "__req=5");
        app.saw("/api/graphql", "__req=4");
        assert_eq!(app.repeated, 1, "the app's 5, and a 4 already counted");
        assert_eq!(app.next_req(), "6");
        app.saw("/api/graphql", "__req=7");
        assert_eq!(app.repeated, 1, "past snob's 6 without sending it");
        assert_eq!(app.taken, BTreeSet::from([6]));
    }

    #[test]
    fn a_fresh_page_counts_from_one() {
        let mut app = AppCalls::default();
        assert_eq!(app.next_req(), "1");
        assert_eq!(app.next_req(), "2");
        assert_eq!(base36(35), "z");
        assert_eq!(base36(36 * 36), "100");
        assert_eq!(base36(0), "0");
    }

    /// A value the page has not shown is not made up: the call is not
    /// built, and it takes no number from the counter.
    #[test]
    fn a_relay_call_the_page_cannot_fill_is_not_built() {
        type Remove = fn(&mut PageValues, &mut AppCalls);
        let cases: [(Remove, &str); 7] = [
            (|p, _| p.viewer = None, "the viewer"),
            (|p, _| p.site = None, "SiteData"),
            (|p, _| p.lsd = None, "LSD"),
            (|p, _| p.relay_dtsg = None, "the Relay token"),
            (|p, _| p.web_session = None, "the web session id"),
            (|_, a| *a = AppCalls::default(), "a Relay call of the app's"),
            (
                |_, a| a.dtsg = Some("another:token".into()),
                "a Relay token the app sent",
            ),
        ];
        for (remove, what) in cases {
            let (mut page, mut app) = (page(), app());
            remove(&mut page, &mut app);
            let before = app.next_req;
            let mut context = context(&page, &mut app);
            let built = context.relay(Operation::ReelGallery, BY_PK, None, "/", None);
            assert_eq!(built.unwrap_err(), Missing(what));
            assert_eq!(app.next_req, before, "{what}");
        }
        // Only `/graphql/query` takes the Bloks version, and no read of the
        // registry's goes there since the capture of 2026-11-21.
        let (mut page, mut app) = (page(), app());
        page.bloks_version = None;
        let built = context(&page, &mut app).relay(Operation::ReelGallery, BY_PK, None, "/", None);
        assert!(built.is_ok(), "{built:?}");
    }

    /// A read sent to `/graphql/query`, where none goes since 2026-11-21,
    /// names its root field and the page's Bloks version, and without the
    /// version it is not built.
    #[test]
    fn a_read_on_graphql_query_names_its_root_field_and_the_bloks_version() {
        let operation = Operation::ReelGallery;
        crate::allowlist::ON_QUERY.set(Some(operation));
        let (page, mut app) = (page(), app());
        let built = context(&page, &mut app)
            .relay(operation, BY_PK, None, "/", None)
            .unwrap();
        assert_eq!(built.target(), "/graphql/query");
        assert_eq!(
            built.header("x-root-field-name"),
            Some(operation.root_field())
        );
        let bloks = page.bloks_version.clone();
        assert!(bloks.is_some());
        assert_eq!(built.header("x-bloks-version-id"), bloks.as_deref());

        let (mut page, mut app) = (self::page(), self::app());
        page.bloks_version = None;
        let before = app.next_req;
        let built = context(&page, &mut app).relay(operation, BY_PK, None, "/", None);
        assert_eq!(built.unwrap_err(), Missing("the Bloks version"));
        assert_eq!(app.next_req, before);
        crate::allowlist::ON_QUERY.set(None);

        let (page, mut app) = (self::page(), self::app());
        let built = context(&page, &mut app)
            .relay(operation, BY_PK, None, "/", None)
            .unwrap();
        assert_eq!(built.header("x-root-field-name"), None);
    }

    /// The variables of the registry's operations the app sent are kept,
    /// the latest of each; another operation's, or a route call's, are not.
    #[test]
    fn the_variables_the_app_sent_are_kept_for_the_registrys_operations() {
        let form = |name: &str, variables: &str| {
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("fb_api_req_friendly_name", name),
                    ("variables", variables),
                    ("doc_id", "1000000000000001"),
                ])
                .finish()
        };
        let mut app = AppCalls::default();
        assert_eq!(app.saw("/api/graphql", APP_RELAY), None, "SomeQuery");
        let profile = PROFILE.friendly_name();
        assert_eq!(
            app.saw("/api/graphql", &form(profile, r#"{"id":"1","flag":true}"#)),
            Some(PROFILE)
        );
        assert_eq!(
            app.saw("/api/graphql", &form(profile, r#"{"id":"2","flag":false}"#)),
            Some(PROFILE)
        );
        assert_eq!(
            app.variables_sent(PROFILE),
            Some(r#"{"id":"2","flag":false}"#)
        );
        assert_eq!(app.variables_sent(Operation::HoverCard), None);
        let routes = form(Operation::HoverCard.friendly_name(), "{}");
        assert_eq!(app.saw(BULK_ROUTE_DEFINITIONS, &routes), None);
        assert_eq!(app.variables_sent(Operation::HoverCard), None);
    }

    /// Only a whole Relay form is copied: one missing a bitmap leaves the
    /// last whole one in place.
    #[test]
    fn a_relay_form_is_copied_whole_or_not_at_all() {
        let mut app = AppCalls::default();
        app.saw(
            "/api/graphql",
            "dpr=1&__ccg=GOOD&__dyn=a&__csr=b&__hsdp=&__hblp=",
        );
        assert!(app.relay.is_none());
        app.saw("/graphql/query", APP_RELAY);
        app.saw("/api/graphql", "dpr=2&__ccg=GOOD&__dyn=z");
        let copy = app.relay.unwrap();
        assert_eq!(copy.ccg, "EXCELLENT");
        assert_eq!(copy.bitmaps[0], ("__dyn", "7xeUmwlE".to_string()));
        // A route call is not a Relay form, and a Relay form is not a route
        // call.
        let mut app = AppCalls::default();
        app.saw(BULK_ROUTE_DEFINITIONS, APP_RELAY);
        app.saw("/ajax/navigation/", APP_ROUTES);
        assert!(app.relay.is_none());
        assert!(app.comet.is_none());
    }

    #[test]
    fn route_definitions_go_in_the_apps_envelope() {
        let (page, mut app) = (page(), app());
        let built = context(&page, &mut app)
            .bulk_route_definitions(&["/another/", "/third.one/"], "/someone/")
            .unwrap();
        assert_eq!(built.method, Method::Post);
        assert_eq!(built.target(), "/ajax/bulk-route-definitions/");
        assert_eq!(
            built.form,
            Some(owned(&[
                ("route_urls[0]", "/another/"),
                ("route_urls[1]", "/third.one/"),
                ("routing_namespace", "igx_www"),
                ("__d", "www"),
                ("__user", "0"),
                ("__a", "1"),
                ("__req", "e"),
                ("__hs", "20000.HYP:instagram_web_pkg.2.1...0"),
                ("dpr", "1"),
                ("__ccg", "EXCELLENT"),
                ("__rev", "1000000001"),
                ("__s", "abc123:def456:ghi789"),
                ("__hsi", "7000000000000000001"),
                ("__dyn", "7xeUmwlE"),
                ("__csr", "gP4ll"),
                ("__comet_req", "7"),
                ("fb_dtsg", "relay:token"),
                ("jazoest", jazoest("relay:token").as_str()),
                ("lsd", "lsdTokenAAAAAAAAAAAAAA"),
                ("__spin_r", "1000000001"),
                ("__spin_b", "trunk"),
                ("__spin_t", "1790000001"),
                ("__crn", "comet.igweb.PolarisProfilePostsTabRoute"),
            ]))
        );
        assert_eq!(
            built.headers,
            owned(&[
                ("X-FB-LSD", "lsdTokenAAAAAAAAAAAAAA"),
                ("X-IG-D", "www"),
                ("X-ASBD-ID", "359341"),
                ("X-IG-Max-Touch-Points", "10"),
                ("Content-Type", "application/x-www-form-urlencoded"),
            ])
        );
        assert!(
            built
                .body()
                .unwrap()
                .starts_with("route_urls%5B0%5D=%2Fanother%2F&route_urls%5B1%5D=%2Fthird.one%2F&")
        );
    }

    /// The token in the envelope is the page's current one, and only when
    /// the app itself sent it on this document: which of the page's two
    /// tokens Relay takes is not confirmed.
    #[test]
    fn the_envelope_takes_the_relay_token_the_app_sent() {
        let mut page = page();
        page.relay_dtsg = Some(Secret::new("fresh:token"));
        let mut app = app();
        app.saw("/graphql/query", "fb_dtsg=fresh%3Atoken&__req=1");
        let built = context(&page, &mut app)
            .bulk_route_definitions(&["/a/"], "/")
            .unwrap();
        assert_eq!(built.field("fb_dtsg"), Some("fresh:token"));
        assert_eq!(
            built.field("jazoest"),
            Some(jazoest("fresh:token").as_str())
        );

        // The app's calls sent the other one.
        let mut app = self::app();
        let missing = context(&page, &mut app).bulk_route_definitions(&["/a/"], "/");
        assert_eq!(missing.unwrap_err(), Missing("a Relay token the app sent"));
        // A REST POST's token is not the Relay one.
        let mut app = self::app();
        app.dtsg = None;
        app.saw("/api/v1/web/something/", "fb_dtsg=fresh%3Atoken");
        let missing = context(&page, &mut app).bulk_route_definitions(&["/a/"], "/");
        assert_eq!(missing.unwrap_err(), Missing("a Relay token the app sent"));

        page.relay_dtsg = None;
        let mut app = self::app();
        let missing = context(&page, &mut app).bulk_route_definitions(&["/a/"], "/");
        assert_eq!(missing.unwrap_err(), Missing("the Relay token"));
        let mut app = AppCalls::default();
        assert!(!app.made_a_route_call());
        let missing = context(&self::page(), &mut app).bulk_route_definitions(&["/a/"], "/");
        assert_eq!(missing.unwrap_err(), Missing("a route call of the app's"));
        assert!(self::app().made_a_route_call());
    }

    /// Which token the app's calls carry is told by which of the page's
    /// two it matches, and not before the app has sent one.
    #[test]
    fn the_token_the_app_sent_is_named_and_not_shown() {
        let page = page();
        assert_eq!(app().sent_token(&page), SentToken::Relay);

        let mut app = AppCalls::default();
        assert_eq!(app.sent_token(&page), SentToken::NotYet);
        // A REST call's token is not a Relay or Comet call's.
        app.saw("/api/v1/web/something/", "fb_dtsg=session%3Atoken");
        assert_eq!(app.sent_token(&page), SentToken::NotYet);
        app.saw("/api/graphql", "fb_dtsg=session%3Atoken&__req=1");
        assert_eq!(app.sent_token(&page), SentToken::Session);
        app.saw(BULK_ROUTE_DEFINITIONS, "fb_dtsg=another%3Atoken&__req=2");
        assert_eq!(app.sent_token(&page), SentToken::Neither);

        let printed = format!("{:?}", app.sent_token(&page));
        assert!(!printed.contains("token:"), "{printed}");
    }

    /// A post's like, save, repost and their undoes go out from the home page under
    /// the home feed's route, with the page's actor, the document's count
    /// and, for a like and its undo, the token the feed served the post
    /// with; with no token, a like is not built and no count is taken.
    #[test]
    fn a_posts_write_is_built_as_the_web_sends_it() {
        use crate::client::page::Tab;
        use crate::shortcode::MediaPk;

        let (page, mut app) = (page(), app());
        let post = MediaPk::new(3_100_000_000_000_000_011);
        let ask = |mutation: Mutation| Ask::Write {
            mutation,
            variables: crate::graphql::variables(mutation, crate::graphql::Target::Post(post))
                .unwrap(),
            doc_id: mutation.seed_doc_id().into(),
            route: mutation.route().into(),
        };
        let home = |ask| super::super::Call {
            referrer: "/".into(),
            ..call(ask)
        };
        let token = Seen {
            served_token: Some("invented-token"),
            ..Seen::default()
        };
        let refused = build_call(
            &home(ask(Mutation::LikePost)),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        );
        assert!(refused.is_err(), "a like with no token");
        let counted = app.mutations_count();
        let mut built = Vec::new();
        for mutation in [
            Mutation::LikePost,
            Mutation::SavePost,
            Mutation::UnlikePost,
            Mutation::UnsavePost,
            Mutation::Repost,
            Mutation::UndoRepost,
        ] {
            let call = home(ask(mutation));
            assert_eq!(call.ask.tab(), Tab::Home);
            assert_eq!(call.ask.posted_to(), Some(post));
            let seen = if mutation.sends_the_token() {
                &token
            } else {
                &Seen::default()
            };
            let request = build_call(&call, &page, &mut app, VIEWER, seen).unwrap();
            assert_eq!(field_of(&request, "__crn").as_deref(), Some(FEED_ROUTE));
            assert_eq!(
                field_of(&request, "doc_id").as_deref(),
                Some(mutation.seed_doc_id())
            );
            assert_eq!(request.referrer, format!("{ORIGIN}/"));
            let found = Rediscovered::default();
            assert_eq!(
                crate::allowlist::refused_from(Tab::Home, &request, &found),
                None
            );
            assert!(crate::allowlist::refused_from(Tab::Account, &request, &found).is_some());
            built.push(super::super::test_support::variables_of(&request));
        }
        assert_eq!(app.mutations_count(), counted + 6);
        assert!(
            built[0].contains(r#""client_mutation_id":"1","container_module":"feed_timeline""#),
            "{}",
            built[0]
        );
        assert!(
            built[0].ends_with(r#""tracking_token":"invented-token"}}"#),
            "{}",
            built[0]
        );
        assert!(
            built[1].contains(r#""client_mutation_id":"2""#),
            "{}",
            built[1]
        );
        assert!(!built[1].contains("invented-token"), "{}", built[1]);
        assert!(
            built[4].ends_with(
                r#""client_mutation_id":"5","audience":7,"media_id":"3100000000000000011","note_style":13,"text":""}}"#
            ),
            "{}",
            built[4]
        );
        assert!(
            built[5].ends_with(r#""client_mutation_id":"6","media_id":"3100000000000000011"}}"#),
            "{}",
            built[5]
        );
    }

    /// A story's like and its undo as the web sent them from the story
    /// viewer: the story's pk with the page's actor and the document's
    /// count, under the viewer's route, from the story's own address.
    #[test]
    fn a_storys_like_is_built_as_the_web_sends_it() {
        use crate::client::page::Tab;
        use crate::shortcode::MediaPk;

        let (page, mut app) = (page(), app());
        let story = MediaPk::new(3_200_000_000_000_000_001);
        let address = format!("/stories/someone/{story}/");
        let counted = app.mutations_count();
        for (n, mutation) in [Mutation::LikeStory, Mutation::UnlikeStory]
            .into_iter()
            .enumerate()
        {
            let call = super::super::Call {
                referrer: address.clone(),
                ..call(Ask::Write {
                    mutation,
                    variables: crate::graphql::variables(
                        mutation,
                        crate::graphql::Target::Story(story),
                    )
                    .unwrap(),
                    doc_id: mutation.seed_doc_id().into(),
                    route: mutation.route().into(),
                })
            };
            assert_eq!(call.ask.tab(), Tab::Home);
            assert_eq!(call.ask.story_liked(), Some(story));
            let request = build_call(&call, &page, &mut app, VIEWER, &Seen::default()).unwrap();
            assert_eq!(
                field_of(&request, "__crn").as_deref(),
                Some(super::STORIES_ROUTE)
            );
            assert_eq!(request.referrer, format!("{ORIGIN}{address}"));
            let found = Rediscovered::default();
            assert_eq!(
                crate::allowlist::refused_from(Tab::Home, &request, &found),
                None
            );
            let variables = super::super::test_support::variables_of(&request);
            assert!(
                variables.ends_with(&format!(
                    r#""client_mutation_id":"{}","media_id":"{story}"}}}}"#,
                    counted + 1 + n as u32
                )),
                "{variables}"
            );
        }
    }

    /// A story's seen goes as the web's (2026-12-17): under the story
    /// viewer's route, counted with the document's mutations, from the
    /// story's own address on the home tab alone; the app's own and one
    /// from another story's address are refused. Its video's play report
    /// goes the same way, under the same route.
    #[test]
    fn a_storys_seen_and_play_report_are_built_as_the_web_sends_them() {
        use crate::allowlist::{refused_app_from, refused_from};
        use crate::client::page::Tab;
        use crate::web::{PlayId, PlayStart, ServedStory, story_played, story_seen};

        let (page, mut app) = (page(), app());
        let served = ServedStory::all_in(crate::web::looked::tests::GALLERY);
        let story = &served[0];
        let counted = app.mutations_count();
        let Ask::StorySeen(seen) = story_seen(story) else {
            unreachable!()
        };
        let seen = Ask::StorySeen(seen.stamped(1_797_400_200));
        assert_eq!(seen.tab(), Tab::Home);
        let seen_call = super::super::Call {
            referrer: story.address(),
            ..call(seen.clone())
        };
        let request = build_call(&seen_call, &page, &mut app, VIEWER, &Seen::default()).unwrap();
        assert_eq!(app.mutations_count(), counted + 1, "a seen is counted");
        assert_eq!(
            field_of(&request, "__crn").as_deref(),
            Some(super::STORIES_ROUTE)
        );
        assert_eq!(
            field_of(&request, "doc_id").as_deref(),
            Some(crate::web::SEEN_DOC_ID)
        );
        assert_eq!(request.referrer, format!("{ORIGIN}{}", story.address()));
        let found = Rediscovered::default();
        assert_eq!(refused_from(Tab::Home, &request, &found), None);
        for tab in [Tab::Account, Tab::Reels] {
            assert!(refused_from(tab, &request, &found).is_some(), "{tab:?}");
        }
        assert!(
            refused_app_from(Tab::Home, &request, &found).is_some(),
            "the app's own"
        );
        let elsewhere = super::super::Call {
            referrer: served[1].address(),
            ..call(seen)
        };
        assert!(
            build_call(&elsewhere, &page, &mut app, VIEWER, &Seen::default()).is_err(),
            "from another story's address"
        );

        let start = PlayStart {
            muted: true,
            start_ms: 0,
            played_ms: 0,
        };
        let played = super::super::Call {
            referrer: story.address(),
            ..call(story_played(story, start, PlayId::of([3; 8])))
        };
        assert_eq!(played.ask.tab(), Tab::Home);
        let report = build_call(&played, &page, &mut app, VIEWER, &Seen::default()).unwrap();
        assert_eq!(
            field_of(&report, "__crn").as_deref(),
            Some(super::STORIES_ROUTE)
        );
        assert_eq!(refused_from(Tab::Home, &report, &found), None);
        for tab in [Tab::Account, Tab::Reels] {
            assert!(refused_from(tab, &report, &found).is_some(), "{tab:?}");
        }
    }

    /// What is built is what the page lets out.
    #[test]
    fn every_call_built_here_passes_the_allowlist() {
        use crate::allowlist::refused;

        let (page, mut app) = (page(), app());
        let mut context = context(&page, &mut app);
        let mut built = Vec::new();
        // The feed's and the like's are the reels tab's, held to their
        // variables (`the_feeds_calls_are_built_as_the_app_sends_them`,
        // `a_like_is_built_as_the_web_sends_it`).
        // The home feed's page is held to its variables too
        // (`the_home_feeds_next_page_is_built_as_the_app_sends_it`), and a
        // post's write (`a_posts_write_is_built_as_the_web_sends_it`).
        for operation in Operation::ALL.into_iter().filter(|op| {
            !op.never_the_apps()
                && !op.preloaded_only()
                && !op.write().is_some_and(|write| {
                    write.of_a_reel() || write.of_a_post() || write.of_a_story()
                })
        }) {
            built.push(
                context
                    .relay(operation, BY_PK, None, "/someone/", None)
                    .unwrap(),
            );
        }
        built.push(context.bulk_route_definitions(&["/a/"], "/").unwrap());
        built.push(context.navigation("/someone/").unwrap());
        built.push(context.navigation("/someone/followers/mutualOnly").unwrap());
        for tab in crate::allowlist::PROFILE_TABS {
            built.push(context.navigation(&format!("/someone/{tab}/")).unwrap());
        }
        let pk = Pk::new(2_345_678_901);
        for (operation, variables) in [
            (Operation::ProfileReels, reels_variables(pk)),
            (
                Operation::ProfileReelsPage,
                reels_page_variables(pk, "AQHT-x_y"),
            ),
            (Operation::ProfileTagged, tagged_variables(pk)),
            (
                Operation::ProfileTaggedPage,
                tagged_page_variables(pk, "3807824420233075826"),
            ),
            (Operation::ProfileReposts, reposts_variables(pk)),
            (
                Operation::ProfileRepostsPage,
                reposts_page_variables(pk, "AQHT-x_y"),
            ),
        ] {
            built.push(
                context
                    .relay(operation, &variables, None, "/someone/reels/", None)
                    .unwrap(),
            );
        }
        built.push(
            context
                .show_many(&[pk, VIEWER], "/someone/", Some("rest:token"))
                .unwrap(),
        );
        for read in [
            Rest::Followers(pk),
            Rest::Following(pk),
            Rest::MutualFollowers(pk),
        ] {
            built.push(context.rest_get(read, &[("count", "12")], "/someone/"));
        }
        for built in built {
            let target = built.target();
            let request = built.into_request(ORIGIN, 1 << 20, 30_000);
            assert_eq!(refused(&request), None, "{target}");
        }
    }

    /// The home feed's next page as the app sent it from `/` on 2026-12-17:
    /// to `/graphql/query` under its pinned number, naming its root field
    /// and the Bloks version, the feed's route, the cursor asked and the
    /// document's device id; **never what the app sent beside it**, its
    /// report of what was shown above all, nor a number it sent.
    #[test]
    fn the_home_feeds_next_page_is_built_as_the_app_sends_it() {
        use super::super::Call;
        use super::super::test_support::variables_of;
        use crate::allowlist::{refused, refused_app};

        let operation = Operation::HomeFeedPage;
        let after = "KCEAt-IyNt-mLDgLEqB96iZBOJf8Ahx9-xA4VWuNA097QDgWiq_Xs9BoMhYCgnaokp2yDQA=";
        let asked = vars::home_page_variables(after, None);
        // The app's report of what it showed, its key built from pieces:
        // `crates/snob-core/tests/no_seen.rs` refuses it written whole.
        let apps = format!(
            r#"{{"after":"KCEAother","before":null,"data":{{"device_id":"x","{}":"[]"}},"first":12,"last":null,"variant":"home"}}"#,
            ["feed", "view", "info"].join("_")
        );
        let (page, mut app) = (page(), app());
        let home = Call {
            referrer: "/".into(),
            ..call(query(operation, &asked))
        };
        let seen = Seen {
            variables: Some(&apps),
            doc_id: Some("1000000000000009"),
            rest_token: None,
            served_token: None,
        };
        let request = build_call(&home, &page, &mut app, VIEWER, &seen).unwrap();
        assert_eq!(request.url, format!("{ORIGIN}/graphql/query"));
        assert_eq!(
            variables_of(&request),
            concat!(
                r#"{"after":"KCEAt-IyNt-mLDgLEqB96iZBOJf8Ahx9-xA4VWuNA097QDgWiq_Xs9BoMhYCgnaokp2yDQA=","#,
                r#""before":null,"data":{"device_id":"0A1B2C3D-0000-4000-8000-00000000000F","#,
                r#""is_async_ads_double_request":"0","is_async_ads_in_headload_enabled":"0","#,
                r#""is_async_ads_rti":"0","rti_delivery_backend":"0"},"first":12,"last":null,"#,
                r#""variant":"home","#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisProductTagIndicatorEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisLinksInMediaEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisMultiCaptionCarouselEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisFeaturesViewCountEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisLegalReportEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisAdDebugToolEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisSuggestedUserFeedUnitCardsEnabledrelayprovider":true}"#
            )
        );
        assert_eq!(
            field_of(&request, "doc_id").as_deref(),
            Some("41260003833613225")
        );
        assert_eq!(field_of(&request, "__crn").as_deref(), Some(FEED_ROUTE));
        let header = |name: &str| {
            request
                .headers
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.clone())
        };
        assert_eq!(
            header("x-root-field-name").as_deref(),
            Some("xdt_api__v1__feed__timeline__connection")
        );
        assert_eq!(header("x-bloks-version-id"), page.bloks_version.clone());
        assert_eq!(refused(&request), None);
        // The same request is the app's own, refused under any number.
        assert!(refused_app(&request, &Rediscovered::default()).is_some());

        // No device id on the document: nothing is built.
        let mut bare = self::page();
        bare.device_id = None;
        let mut app = self::app();
        assert_eq!(
            build_call(&home, &bare, &mut app, VIEWER, &Seen::default()).unwrap_err(),
            Unbuilt::Missing(Missing("the device id"))
        );
        // Variables of another shape are refused before they are built.
        for wrong in [
            apps.to_string(),
            vars::home_page_variables(after, Some("0A1B2C3D")),
            asked.replace(r#""first":12"#, r#""first":50"#),
            vars::home_page_variables("not a cursor", None),
        ] {
            let home = Call {
                referrer: "/".into(),
                ..call(query(operation, &wrong))
            };
            let mut app = self::app();
            assert!(
                matches!(
                    build_call(&home, &page, &mut app, VIEWER, &Seen::default()),
                    Err(Unbuilt::NotAllowed(_))
                ),
                "{wrong}"
            );
        }
    }

    /// A read names the route of the page it is made from, `__crn`, the one
    /// the app's own calls on that page carry; none for a page that is
    /// neither the home page nor a profile.
    #[test]
    fn a_read_names_the_route_of_the_page_it_is_made_from() {
        let (page, mut app) = (page(), app());
        let mut context = context(&page, &mut app);
        let built = |context: &mut Context<'_>, referrer: &str| {
            context
                .build(&query(PROFILE, BY_PK), referrer, &Seen::default())
                .unwrap()
        };
        let home = built(&mut context, "/");
        let profile = built(&mut context, "/someone/");
        let other = built(&mut context, "/explore/");
        assert_eq!(home.field("__crn"), Some("comet.igweb.PolarisFeedRoute"));
        assert_eq!(
            profile.field("__crn"),
            Some("comet.igweb.PolarisProfilePostsTabRoute")
        );
        assert_eq!(other.field("__crn"), None);
        assert_eq!(route_of("/"), Some(FEED_ROUTE));
        assert_eq!(route_of("/some.one/"), Some(PROFILE_ROUTE));
        assert_eq!(route_of("/stories/"), None);
        assert_eq!(route_of("/someone/followers/"), None);
        assert_eq!(
            route_of("/someone/reels/"),
            Some("comet.igweb.PolarisProfileReelsTabRoute")
        );
        assert_eq!(
            route_of("/someone/tagged/"),
            Some("comet.igweb.PolarisProfileTaggedTabRoute")
        );
        assert_eq!(
            route_of("/someone/reposts/"),
            Some("comet.igweb.PolarisProfileRepostsTabRoute")
        );
        assert_eq!(route_of("/reels/"), Some(CLIPS_ROUTE));
        assert_eq!(route_of("/reels/DAbCdEfGhIj/"), Some(CLIPS_ROUTE));
        assert_eq!(route_of("/reels/not-a-code!/"), None);
        assert_eq!(route_of("/reels/DAbCdEfGhIj/x/"), None);
        assert_eq!(route_of("/someone/saved/"), None);
        // The field sits where the app puts it: after `__spin_t`, before
        // the caller class.
        let names: Vec<&str> = home
            .form
            .as_ref()
            .unwrap()
            .iter()
            .map(|(n, _)| n.as_str())
            .collect();
        let at = names.iter().position(|n| *n == "__crn").unwrap();
        assert_eq!(names[at - 1], "__spin_t");
        assert_eq!(names[at + 1], "fb_api_caller_class");
    }

    /// The first call built on a document whose app has named no route yet
    /// leaves it out, as the app's own queries right after a cold document
    /// do; the next, and any after the app names one, carry it.
    #[test]
    fn the_first_query_on_a_cold_document_names_no_route() {
        let page = page();
        let mut cold = AppCalls::default();
        cold.saw("/api/graphql", APP_RELAY);
        let mut context = context(&page, &mut cold);
        let first = context
            .build(&query(PROFILE, BY_PK), "/someone/", &Seen::default())
            .unwrap();
        let second = context
            .build(&query(PROFILE, BY_PK), "/someone/", &Seen::default())
            .unwrap();
        assert_eq!(first.field("__crn"), None);
        assert_eq!(first.form.unwrap().len(), 28);
        assert_eq!(
            second.field("__crn"),
            Some("comet.igweb.PolarisProfilePostsTabRoute")
        );

        // The app has named one: the first call carries it.
        let mut warm = AppCalls::default();
        warm.saw(
            "/api/graphql",
            &format!("{APP_RELAY}&__crn=comet.igweb.PolarisFeedRoute"),
        );
        let first = context_of(&page, &mut warm)
            .build(&query(PROFILE, BY_PK), "/", &Seen::default())
            .unwrap();
        assert_eq!(first.field("__crn"), Some("comet.igweb.PolarisFeedRoute"));
    }

    fn context_of<'a>(page: &'a PageValues, app: &'a mut AppCalls) -> Context<'a> {
        context(page, app)
    }

    /// The route call carries `X-FB-QPL-Active-Flows` when the envelope it
    /// copies names its flows, as the app sends it, and none when it does
    /// not.
    #[test]
    fn a_route_call_carries_the_flows_its_envelope_names() {
        let page = page();
        let mut app = AppCalls::default();
        app.saw("/api/graphql", APP_RELAY);
        app.saw(
            BULK_ROUTE_DEFINITIONS,
            &format!("{APP_ROUTES}&qpl_active_flow_ids=175125627%2C516759801"),
        );
        let built = context(&page, &mut app)
            .bulk_route_definitions(&["/a/"], "/")
            .unwrap();
        assert_eq!(
            built.header("x-fb-qpl-active-flows"),
            Some("175125627,516759801")
        );
        assert_eq!(
            built.field("qpl_active_flow_ids"),
            Some("175125627,516759801")
        );
        let names: Vec<&str> = built.headers.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "X-FB-LSD",
                "X-FB-QPL-Active-Flows",
                "X-IG-D",
                "X-ASBD-ID",
                "X-IG-Max-Touch-Points",
                "Content-Type"
            ]
        );

        let mut plain = self::app();
        let built = context(&page, &mut plain)
            .bulk_route_definitions(&["/a/"], "/")
            .unwrap();
        assert_eq!(built.header("x-fb-qpl-active-flows"), None);
    }

    /// The app's identifiers are copied from its own calls when they carry
    /// them, and the constants stand in until then. Only digits are taken,
    /// and only from the app's API calls.
    #[test]
    fn the_apps_identifiers_are_copied_where_its_calls_carry_them() {
        let page = page();
        let headers = |app_id: &str, asbd: &str| {
            vec![
                ("X-IG-App-ID".to_string(), app_id.to_string()),
                ("x-asbd-id".to_string(), asbd.to_string()),
            ]
        };
        let mut app = self::app();
        app.saw_with(
            "/api/graphql",
            APP_RELAY,
            &headers("936619743392460", "359342"),
        );
        let (rest, relay, routes) = {
            let mut context = context(&page, &mut app);
            (
                context.rest_get(Rest::Following(Pk::new(2_345_678_901)), &[], "/"),
                context.relay(PROFILE, BY_PK, None, "/", None).unwrap(),
                context.bulk_route_definitions(&["/a/"], "/").unwrap(),
            )
        };
        for built in [&rest, &relay, &routes] {
            assert_eq!(
                built.header("x-asbd-id"),
                Some("359342"),
                "{:?}",
                built.path
            );
        }
        assert_eq!(rest.header("x-ig-app-id"), Some("936619743392460"));
        assert_eq!(relay.header("x-ig-app-id"), Some("936619743392460"));
        assert_eq!(routes.header("x-ig-app-id"), None);

        // Not digits, or not the app's API: not taken.
        let mut app = self::app();
        app.saw_with("/api/graphql", APP_RELAY, &headers("abc", "<script>"));
        app.saw_with("/ajax/bz", "a=b", &headers("1", "2"));
        let rest =
            context(&page, &mut app).rest_get(Rest::Following(Pk::new(2_345_678_901)), &[], "/");
        assert_eq!(rest.header("x-ig-app-id"), Some(IG_APP_ID));
        assert_eq!(rest.header("x-asbd-id"), Some(ASBD_ID));
    }

    /// `X-IG-Max-Touch-Points` is what the app's calls on the document said,
    /// else what the page says, on every family; with neither known it is
    /// left out, never made up. Only a count is taken.
    #[test]
    fn the_touch_points_are_the_apps_else_the_pages_and_never_made_up() {
        let built = |page: &PageValues, app: &mut AppCalls| {
            let mut context = context(page, app);
            [
                context.rest_get(Rest::Following(Pk::new(2_345_678_901)), &[], "/"),
                context.relay(PROFILE, BY_PK, None, "/", None).unwrap(),
                context.bulk_route_definitions(&["/a/"], "/").unwrap(),
                context
                    .show_many(&[Pk::new(7)], "/a/", Some("rest:token"))
                    .unwrap(),
            ]
        };
        let points = |value: &str| vec![("X-IG-Max-Touch-Points".to_string(), value.to_string())];
        let mut page = page();

        let mut app = self::app();
        app.saw_with("/api/graphql", APP_RELAY, &points("20"));
        for call in built(&page, &mut app) {
            assert_eq!(call.header("x-ig-max-touch-points"), Some("20"), "{call:?}");
        }

        let mut app = self::app();
        app.saw_with("/api/graphql", APP_RELAY, &points("twenty"));
        app.saw_with("/api/graphql", APP_RELAY, &points("1000"));
        app.saw_with("/web/elsewhere/", "a=b", &points("5"));
        for call in built(&page, &mut app) {
            assert_eq!(call.header("x-ig-max-touch-points"), Some("10"), "{call:?}");
        }

        page.touch_points = None;
        let mut app = self::app();
        for call in built(&page, &mut app) {
            assert_eq!(call.header("x-ig-max-touch-points"), None, "{call:?}");
        }
    }

    /// `X-FB-Entry-Nonce` is the app's own: absent until one of its Relay or
    /// Comet calls carried it, then on every Relay and route call built on
    /// that document, and taken only in the shape the app's had.
    #[test]
    fn the_entry_nonce_is_the_apps_own_and_absent_when_none_was_seen() {
        let page = page();
        let built = |app: &mut AppCalls| {
            let mut context = context(&page, app);
            (
                context.relay(PROFILE, BY_PK, None, "/", None).unwrap(),
                context.bulk_route_definitions(&["/a/"], "/").unwrap(),
                context.navigation("/a/").unwrap(),
            )
        };
        let nonce = |value: &str| vec![("x-fb-entry-nonce".to_string(), value.to_string())];

        let mut app = self::app();
        let (relay, routes, navigation) = built(&mut app);
        for call in [&relay, &routes, &navigation] {
            assert_eq!(call.header("x-fb-entry-nonce"), None, "{:?}", call.path);
        }

        for path in ["/api/graphql", "/graphql/query", "/ajax/navigation/"] {
            let mut app = self::app();
            app.saw_with(path, APP_RELAY, &nonce("FIqt3nQG"));
            let (relay, routes, navigation) = built(&mut app);
            for call in [&relay, &routes, &navigation] {
                assert_eq!(
                    call.header("x-fb-entry-nonce"),
                    Some("FIqt3nQG"),
                    "{path} {:?}",
                    call.path
                );
            }
        }

        // Not the shape the app's had, or not from a call that carries it.
        let too_long = "a".repeat(MOST_NONCE + 1);
        for (path, value) in [
            ("/api/graphql", ""),
            ("/api/graphql", "abc\"def"),
            ("/api/graphql", "<script>"),
            ("/api/graphql", too_long.as_str()),
            ("/api/v1/friendships/show_many/", "FIqt3nQG"),
        ] {
            let mut app = self::app();
            app.saw_with(path, APP_RELAY, &nonce(value));
            assert_eq!(app.entry_nonce(), None, "{path} {value}");
        }
    }

    /// No REST call carries the nonce, as none of the app's did.
    #[test]
    fn no_rest_call_carries_the_entry_nonce() {
        let page = page();
        let mut app = self::app();
        app.saw_with(
            "/api/graphql",
            APP_RELAY,
            &[("X-FB-Entry-Nonce".to_string(), "FIqt3nQG".to_string())],
        );
        let rest =
            context(&page, &mut app).rest_get(Rest::Following(Pk::new(2_345_678_901)), &[], "/");
        assert_eq!(rest.header("x-fb-entry-nonce"), None);
    }

    /// The number the app sends a read under is kept when the call vouches
    /// for it, and goes into a call built beside it; one that does not, a
    /// write's, and one for another operation are not.
    #[test]
    fn a_reads_number_follows_the_app_when_its_call_vouches_for_it() {
        let form = |name: &str, doc_id: &str, variables: &str| {
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("fb_api_req_friendly_name", name),
                    ("variables", variables),
                    ("doc_id", doc_id),
                ])
                .finish()
        };
        let moved = "1000000000000777";
        let mut app = AppCalls::default();
        // On /api/graphql the app names no root field.
        assert_eq!(
            app.saw_with(
                "/api/graphql",
                &form(PROFILE.friendly_name(), moved, r#"{"id":"1"}"#),
                &[],
            ),
            Some(PROFILE)
        );
        assert_eq!(app.doc_id_sent(PROFILE), Some(moved));
        // The gallery's call on its old endpoint, its root field named,
        // vouches for nothing; on /api/graphql, naming none, it does.
        let gallery = Operation::ReelGallery;
        let theirs = form(gallery.friendly_name(), moved, r#"{"initial_reel_id":"1"}"#);
        let root = vec![(
            "X-Root-Field-Name".to_string(),
            gallery.root_field().to_string(),
        )];
        app.saw_with("/graphql/query", &theirs, &root);
        assert_eq!(app.doc_id_sent(gallery), None, "the old endpoint");
        app.saw_with("/api/graphql", &theirs, &root);
        assert_eq!(app.doc_id_sent(gallery), None, "a root field named");
        app.saw_with("/api/graphql", &theirs, &[]);
        assert_eq!(app.doc_id_sent(gallery), Some(moved));
        // The variables must carry what the operation asks by; a number
        // that is not one; a write; an endpoint that is not the operation's.
        let hover = Operation::HoverCard;
        app.saw_with(
            "/api/graphql",
            &form(hover.friendly_name(), moved, r#"{"id":"1"}"#),
            &[],
        );
        app.saw_with(
            "/api/graphql",
            &form(
                Operation::HighlightsTray.friendly_name(),
                "12ab",
                r#"{"user_id":"1"}"#,
            ),
            &[],
        );
        app.saw_with(
            "/api/graphql",
            &form(
                Operation::Follow.friendly_name(),
                moved,
                r#"{"target_user_id":"1"}"#,
            ),
            &[],
        );
        app.saw_with(
            "/graphql/query",
            &form(
                Operation::StoriesTray.friendly_name(),
                moved,
                r#"{"data":{}}"#,
            ),
            &[],
        );
        for operation in [
            hover,
            Operation::HighlightsTray,
            Operation::Follow,
            Operation::StoriesTray,
        ] {
            assert_eq!(app.doc_id_sent(operation), None, "{operation:?}");
        }

        // Built beside it, the read goes under the app's number, and the
        // allowlist lets it out under that number and no other.
        let page = page();
        let mut app = self::app();
        let ask = call(query(PROFILE, BY_PK));
        let own = build_call(&ask, &page, &mut app, VIEWER, &Seen::default()).unwrap();
        assert_eq!(field_of(&own, "doc_id").as_deref(), Some(PROFILE.doc_id()));
        let seen = Seen {
            variables: None,
            doc_id: Some(moved),
            rest_token: None,
            served_token: None,
        };
        let found = build_call(&ask, &page, &mut app, VIEWER, &seen).unwrap();
        assert_eq!(field_of(&found, "doc_id").as_deref(), Some(moved));
        assert_eq!(
            allowlist::refused(&found).as_deref(),
            Some("POST /api/graphql")
        );
        assert_eq!(
            allowlist::refused_with(&found, &Rediscovered::of(PROFILE, moved)),
            None
        );
        assert!(
            allowlist::refused_with(&found, &Rediscovered::of(PROFILE, "1000000000000778"))
                .is_some()
        );
        // A number is taken for a read only: it never makes a write's own.
        let follow = call(write(Mutation::Follow));
        let sent = build_call(&follow, &page, &mut app, VIEWER, &seen).unwrap();
        assert_eq!(
            field_of(&sent, "doc_id").as_deref(),
            Some("1000000000000003")
        );
    }

    /// The navigation is the route definitions' envelope after the viewer's
    /// `fbid` and the route, on the route moved to, made from the route:
    /// the capture's 26 fields when the envelope is the app's.
    #[test]
    fn a_navigation_goes_in_the_apps_envelope_on_the_route_moved_to() {
        let (page, mut app) = (page(), app());
        let mut context = context(&page, &mut app);
        let built = context.navigation("/someone/").unwrap();
        assert_eq!(built.method, Method::Post);
        assert_eq!(built.target(), "/ajax/navigation/");
        assert_eq!(built.referrer, "/someone/");
        let names: Vec<&str> = built
            .form
            .as_ref()
            .unwrap()
            .iter()
            .map(|(n, _)| n.as_str())
            .collect();
        assert_eq!(
            names[..3],
            ["client_previous_actor_id", "route_url", "routing_namespace"]
        );
        assert_eq!(
            built.field("client_previous_actor_id"),
            Some("17841400000000001")
        );
        assert_eq!(built.field("route_url"), Some("/someone/"));
        assert_eq!(built.field("__crn"), Some(PROFILE_ROUTE));
        assert_eq!(built.field("__req"), Some("e"));
        assert_eq!(built.field("fb_dtsg"), Some("relay:token"));
        assert!(built.field("route_urls[0]").is_none());
        let routes = context.bulk_route_definitions(&["/a/"], "/").unwrap();
        assert_eq!(built.headers, routes.headers, "the family's headers");

        // The mutual tab is the profile's route; the home page the feed's.
        let mutual = context.navigation("/someone/followers/mutualOnly").unwrap();
        assert_eq!(mutual.field("__crn"), Some(PROFILE_ROUTE));
        assert_eq!(mutual.referrer, "/someone/followers/mutualOnly");
        let home = context.navigation("/").unwrap();
        assert_eq!(home.field("__crn"), Some(FEED_ROUTE));

        // Without a route call of the app's to copy, nothing is built.
        let mut cold = AppCalls::default();
        cold.saw("/api/graphql", APP_RELAY);
        let missing = context_of(&page, &mut cold).navigation("/someone/");
        assert_eq!(missing.unwrap_err(), Missing::ROUTE_CALL);
    }

    /// `show_many` is the REST family's headers and the app's revision, and
    /// a form of the pks, `jazoest` and the REST token, in that order; with
    /// no token the app sent, nothing is built and nothing waits for one.
    #[test]
    fn show_many_is_a_rest_post_with_the_token_the_app_sent() {
        let (page, mut app) = (page(), app());
        let mut context = context(&page, &mut app);
        let pks = [Pk::new(2_345_678_901), Pk::new(7)];
        let built = context
            .show_many(&pks, "/someone/", Some("rest:token"))
            .unwrap();
        assert_eq!(built.method, Method::Post);
        assert_eq!(built.target(), "/api/v1/friendships/show_many/");
        assert_eq!(built.referrer, "/someone/");
        assert_eq!(
            built.form,
            Some(owned(&[
                ("user_ids", "2345678901,7"),
                ("jazoest", jazoest("rest:token").as_str()),
                ("fb_dtsg", "rest:token"),
            ]))
        );
        assert_eq!(
            built.headers,
            owned(&[
                ("X-IG-App-ID", "936619743392459"),
                ("X-ASBD-ID", "359341"),
                ("X-CSRFToken", "csrfTokenBBBBBBBBBBBBBBBBBBBBBBB"),
                ("X-IG-WWW-Claim", "0"),
                ("X-Requested-With", "XMLHttpRequest"),
                ("X-Web-Session-ID", "abc123:def456:ghi789"),
                ("X-IG-Max-Touch-Points", "10"),
                ("X-Instagram-AJAX", "1000000001"),
                ("Content-Type", "application/x-www-form-urlencoded"),
            ])
        );
        let missing = context.show_many(&pks, "/someone/", None).unwrap_err();
        assert_eq!(missing, Missing::REST_TOKEN_SENT);
        assert!(!missing.waits_on_the_app());
        assert!(!format!("{built:?}").contains("rest:token"));
    }

    /// The REST token is the one the app's REST POSTs carried, and only
    /// when the `jazoest` beside it is the one it makes; a Relay or Comet
    /// call's token is not it.
    #[test]
    fn the_rest_token_is_taken_from_the_apps_rest_posts() {
        let mut app = app();
        assert_eq!(app.rest_token_sent(), None, "the Relay token is not it");
        let rest = |token: &str, sent: &str| {
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([("user_ids", "1"), ("jazoest", sent), ("fb_dtsg", token)])
                .finish()
        };
        app.saw("/api/v1/news/inbox/", &rest("rest:token", "1"));
        assert_eq!(app.rest_token_sent(), None, "a jazoest it does not make");
        app.saw(
            "/api/v1/news/inbox/",
            &rest("rest:token", &jazoest("rest:token")),
        );
        assert_eq!(app.rest_token_sent(), Some("rest:token"));
        app.saw("/api/graphql", "fb_dtsg=relay%3Atoken&__req=z");
        assert_eq!(app.rest_token_sent(), Some("rest:token"));
        assert_eq!(app.sent_token(&page()), SentToken::Relay);
    }

    #[test]
    fn a_built_request_does_not_print_its_tokens() {
        let (page, mut app) = (page(), app());
        let mut context = context(&page, &mut app);
        let built = [
            context.relay(PROFILE, BY_PK, None, "/", None).unwrap(),
            context.bulk_route_definitions(&["/a/"], "/").unwrap(),
        ];
        for built in built {
            let printed = format!("{built:?}");
            assert!(printed.contains("fb_dtsg"), "{printed}");
            for token in ["relay:token", "lsdToken", "csrfToken"] {
                assert!(!printed.contains(token), "{printed}");
            }
        }
    }

    /// A tab's next page names the tab's route, and the navigation that
    /// opens the tab names it too, from the tab's own address.
    #[test]
    fn a_tabs_next_page_names_the_tabs_route() {
        let (page, mut app) = (page(), app());
        let mut context = context(&page, &mut app);
        let next = context
            .build(
                &query(
                    Operation::ProfileReelsPage,
                    &reels_page_variables(Pk::new(1), "AQHT"),
                ),
                "/someone/reels/",
                &Seen::default(),
            )
            .unwrap();
        assert_eq!(
            next.field("__crn"),
            Some("comet.igweb.PolarisProfileReelsTabRoute")
        );
        assert_eq!(next.referrer, "/someone/reels/");
        let opened = context.navigation("/someone/tagged/").unwrap();
        assert_eq!(opened.field("route_url"), Some("/someone/tagged/"));
        assert_eq!(
            opened.field("__crn"),
            Some("comet.igweb.PolarisProfileTaggedTabRoute")
        );
        assert_eq!(opened.referrer, "/someone/tagged/");
    }
}
