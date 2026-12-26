use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::store::paths::AccountPaths;
use snob_core::Pk;
use snob_core::session::Session;
use snob_ig::allowlist::Rediscovered;
use snob_ig::client::page::{PageError, PageRequest, Tab};
use snob_ig::model::clips::Connection;
use snob_ig::model::comments::CommentsPage;
use snob_ig::model::home::HomeFeed;
use snob_ig::shortcode::{self, CommentPk, MediaPk};
use snob_ig::web::{Ask, Call, CommentsRead, ReelsAsk, Seen, SentToken, ServedStory, Unbuilt};

use super::profile::ProfileMark;
use super::{APP_CALLS_PATIENCE, APP_CALLS_POLL, guard, listen, tab, write_back};
use crate::browser::cdp::Cdp;
use crate::platform::system::sync::lock;

pub(super) struct Live {
    pub(super) cdp: Cdp,
    pub(super) profile: std::path::PathBuf,
    pub(super) account: TabState,
    pub(super) checked: bool,
    pub(super) mark: ProfileMark,
    pub(super) listened: Arc<listen::Shared>,
    pub(super) armed: Arc<guard::Armed>,
    pub(super) account_paths: AccountPaths,
    pub(super) mode: Option<(
        crate::platform::system::power::qos::Mode,
        std::time::Instant,
    )>,
    pub(super) dress: Vec<(&'static str, serde_json::Value)>,
    pub(super) reels: Option<ReelsTab>,
    pub(super) home: Option<TabState>,
    pub(super) posts: ServedPosts,
    pub(super) stories: ServedStories,
    pub(super) home_moved: bool,
    pub(super) signed_out_held: bool,
    pub(super) signed_out_context: Option<String>,
}

pub(super) struct ReelsTab {
    pub(super) state: TabState,
    pub(super) entered: Entered,
    served: Served,
    seeded: Option<(String, MediaPk)>,
}

impl ReelsTab {
    pub(super) fn new(opened: super::launch::Tab) -> Self {
        Self {
            state: TabState::of(opened),
            entered: Entered::No,
            served: Served::default(),
            seeded: None,
        }
    }
}

const PLAYS_KEPT: usize = 4_096;

#[derive(Debug, Default)]
struct Served {
    loader: String,
    reels: HashSet<MediaPk>,
    comments: HashSet<(MediaPk, CommentPk)>,
    cursors: HashSet<(MediaPk, String)>,
    played: VecDeque<String>,
}

impl Served {
    fn took(&mut self, loader: &str, body: &str, anew: bool) {
        if anew || self.loader != loader {
            self.loader = loader.to_string();
            self.reels.clear();
            self.comments.clear();
            self.cursors.clear();
        }
        if let Some(page) = Connection::read(body) {
            self.reels
                .extend(page.items.iter().map(|item| item.served().pk()));
        }
    }

    fn took_comments(&mut self, loader: &str, reel: MediaPk, body: &str) {
        if self.loader != loader {
            return;
        }
        if let Some(page) = CommentsPage::read_comments(body) {
            self.comments
                .extend(page.comments.iter().map(|comment| (reel, comment.pk)));
            if let Some(cursor) = page.end_cursor {
                self.cursors.insert((reel, cursor.as_str().to_string()));
            }
        }
    }

    fn refused(&mut self, loader: &str, call: &Call) -> Option<String> {
        let here = !loader.is_empty() && self.loader == loader;
        let served = |pk: &MediaPk| here && self.reels.contains(pk);
        let from = reel_at(&call.referrer);
        match &call.ask {
            Ask::Reels(ReelsAsk::Page(page)) => {
                let named = from.as_ref().is_some_and(served) && page.shown().iter().all(served);
                (!named).then(|| "a page of the feed naming a reel its pages did not serve".into())
            }
            Ask::Write { .. } => {
                let named = call
                    .ask
                    .liked()
                    .filter(|pk| from == Some(*pk) && served(pk));
                named
                    .is_none()
                    .then(|| "a like of a reel the feed's pages did not serve".into())
            }
            Ask::Reels(ReelsAsk::Comments(comments)) => {
                let reel = comments.reel();
                let named = from == Some(reel) && served(&reel);
                if !named {
                    return Some("a comment call of a reel the feed's pages did not serve, or from another address than its own".into());
                }
                match comments.read() {
                    CommentsRead::After(after)
                        if !self.cursors.contains(&(reel, after.clone())) =>
                    {
                        Some("a next page of a reel's comments after a cursor its pages did not hand out".into())
                    }
                    CommentsRead::Replies(comment)
                        if !self.comments.contains(&(reel, *comment)) =>
                    {
                        Some("a thread under a comment the reel's pages did not serve".into())
                    }
                    _ => None,
                }
            }
            Ask::Played(played) => {
                if !served(&played.pk()) {
                    return Some("a play report of a reel the feed's pages did not serve".into());
                }
                if from != Some(played.pk()) {
                    return Some("a play report from another address than its reel's".into());
                }
                let id = played.play().as_str();
                if self.played.iter().any(|spent| spent == id) {
                    return Some("a play report under a play id already reported".into());
                }
                if self.played.len() == PLAYS_KEPT {
                    self.played.pop_front();
                }
                self.played.push_back(id.to_string());
                None
            }
            _ => None,
        }
    }
}

fn reel_at(path: &str) -> Option<MediaPk> {
    if !snob_ig::web::reels_address(path) {
        return None;
    }
    let code = path
        .strip_prefix(snob_ig::allowlist::REELS)?
        .strip_suffix('/')?;
    shortcode::pk_of(code)
}

pub(super) const POSTS_KEPT: usize = 600;

#[derive(Debug, Default)]
pub(super) struct ServedPosts {
    order: VecDeque<MediaPk>,
    tokens: HashMap<MediaPk, Option<String>>,
}

impl ServedPosts {
    pub(super) fn took(&mut self, feed: &HomeFeed) {
        for post in &feed.posts {
            let pk = post.media.pk;
            if self.tokens.insert(pk, post.token.clone()).is_some() {
                self.order.retain(|kept| *kept != pk);
            }
            self.order.push_back(pk);
            if self.order.len() > POSTS_KEPT
                && let Some(oldest) = self.order.pop_front()
            {
                self.tokens.remove(&oldest);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.order.len()
    }

    pub(super) fn token_for(&self, call: &Call) -> Result<Option<&str>, String> {
        let again = "read the feed again";
        let Some(pk) = call.ask.posted_to() else {
            return Ok(None);
        };
        let Some(token) = self.tokens.get(&pk) else {
            return Err(format!("a post the home feed did not serve: {again}"));
        };
        let sends = matches!(&call.ask, Ask::Write { mutation, .. } if mutation.sends_the_token());
        if !sends {
            return Ok(None);
        }
        token.as_deref().map(Some).ok_or_else(|| {
            format!("a like of a post the feed served with nothing to send back: {again}")
        })
    }
}

pub(super) const STORIES_KEPT: usize = 1_000;

#[derive(Debug, Default)]
pub(super) struct ServedStories {
    order: VecDeque<MediaPk>,
    served: HashMap<MediaPk, ServedStory>,
}

impl ServedStories {
    pub(super) fn took(&mut self, body: &str) {
        for story in ServedStory::all_in(body) {
            let pk = story.pk();
            if self.served.insert(pk, story).is_some() {
                self.order.retain(|kept| *kept != pk);
            }
            self.order.push_back(pk);
            if self.order.len() > STORIES_KEPT
                && let Some(oldest) = self.order.pop_front()
            {
                self.served.remove(&oldest);
            }
        }
    }

    pub(super) fn served(&self, pk: MediaPk) -> Option<&ServedStory> {
        self.served.get(&pk)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.order.len()
    }

    pub(super) fn refused(&self, call: &Call) -> Option<String> {
        let pk = call.ask.story_liked()?;
        let Some(story) = self.served.get(&pk) else {
            return Some("a story the home tray did not serve: open it again".into());
        };
        (call.referrer != story.address())
            .then(|| "a story's like from another page than the story's own".into())
    }
}

pub(super) struct TabState {
    pub(super) tab: String,
    pub(super) target: Option<String>,
    pub(super) used: std::time::Instant,
    pub(super) origin: String,
    pub(super) world: Option<(String, i64)>,
    pub(super) page: snob_ig::page_values::PageValues,
    pub(super) frame: Option<String>,
    pub(super) token_named: Option<String>,
    pub(super) asked_document: Option<(String, String)>,
}

impl TabState {
    pub(super) fn new(tab: impl Into<String>) -> Self {
        Self {
            tab: tab.into(),
            target: None,
            used: std::time::Instant::now(),
            origin: "about:blank".to_string(),
            world: None,
            page: snob_ig::page_values::PageValues::default(),
            frame: None,
            token_named: None,
            asked_document: None,
        }
    }

    pub(super) fn of(opened: super::launch::Tab) -> Self {
        Self {
            target: Some(opened.target),
            ..Self::new(opened.session)
        }
    }

    pub(super) fn loader(&self) -> String {
        self.world
            .as_ref()
            .map(|(loader, _)| loader.clone())
            .unwrap_or_default()
    }

    fn made_from(&self, loader: &str, path: &str) -> bool {
        self.asked_document
            .as_ref()
            .is_some_and(|(asked, at)| !loader.is_empty() && asked == loader && at == path)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Entered {
    No,
    Homed { loader: String },
    Moved { loader: String, address: String },
}

impl ReelsTab {
    pub(super) fn seed(&mut self, seeded: Option<(String, MediaPk)>) {
        self.seeded = seeded;
    }

    pub(super) fn feed_serves(&self, loader: &str, pk: Option<MediaPk>) -> bool {
        let moved =
            matches!(&self.entered, Entered::Moved { loader: moved, .. } if moved == loader);
        moved
            && !loader.is_empty()
            && self.served.loader == loader
            && pk.is_some_and(|pk| self.served.reels.contains(&pk))
    }

    fn like_made_from(&self, loader: &str, call: &Call) -> bool {
        let (Some(liked), Some(at)) = (call.ask.liked(), reel_at(&call.referrer)) else {
            return false;
        };
        if loader.is_empty() || liked != at {
            return false;
        }
        let by_link = self.state.made_from(loader, &call.referrer)
            && self
                .seeded
                .as_ref()
                .is_some_and(|(seeded, pk)| seeded == loader && *pk == liked);
        let in_the_feed = matches!(
            &self.entered,
            Entered::Moved { loader: moved, address } if moved == loader && *address == call.referrer
        ) && self.feed_serves(loader, Some(liked));
        by_link || in_the_feed
    }

    pub(super) fn served(&mut self, loader: &str, body: &str, anew: bool) {
        self.served.took(loader, body, anew);
    }

    pub(super) fn served_comments(&mut self, loader: &str, reel: MediaPk, body: &str) {
        self.served.took_comments(loader, reel, body);
    }

    pub(super) fn named_unserved(&mut self, loader: &str, call: &Call) -> Option<String> {
        self.served.refused(loader, call)
    }

    fn reels_made_from(&self, loader: &str, call: &Call) -> bool {
        let asked = match &call.ask {
            Ask::Reels(asked) => Some(asked),
            Ask::Played(_) => None,
            _ => return true,
        };
        if loader.is_empty() {
            return false;
        }
        match (asked, &self.entered) {
            (Some(ReelsAsk::Home), Entered::No) => call.referrer == "/",
            (Some(ReelsAsk::Navigation), Entered::Homed { loader: homed }) => {
                homed == loader && call.referrer == snob_ig::allowlist::REELS
            }
            (
                Some(ReelsAsk::Page(_) | ReelsAsk::Info(_) | ReelsAsk::Comments(_)) | None,
                Entered::Moved {
                    loader: moved,
                    address,
                },
            ) => moved == loader && *address == call.referrer,
            _ => false,
        }
    }
}

impl Live {
    pub(super) fn tab_state(&self, tab: Tab) -> Option<&TabState> {
        match tab {
            Tab::Account => Some(&self.account),
            Tab::Reels => self.reels.as_ref().map(|reels| &reels.state),
            Tab::Home => self.home.as_ref(),
        }
    }

    pub(super) fn tab_state_mut(&mut self, tab: Tab) -> Option<&mut TabState> {
        match tab {
            Tab::Account => Some(&mut self.account),
            Tab::Reels => self.reels.as_mut().map(|reels| &mut reels.state),
            Tab::Home => self.home.as_mut(),
        }
    }

    pub(super) fn open_home(&mut self) -> Result<&mut TabState, PageError> {
        self.home
            .as_mut()
            .ok_or_else(|| PageError::NotReady("the home tab".into()))
    }

    pub(super) fn viewer_tab(&self, origin: &str) -> Tab {
        let on = |state: &TabState| state.origin == origin;
        if on(&self.account) {
            Tab::Account
        } else {
            Tab::Home
        }
    }

    pub(super) fn held(&self) -> Option<&str> {
        self.checked.then_some(())?;
        self.mark.session.as_deref()
    }

    pub(super) async fn cookies(&self) -> Option<snob_ig::login::BrowserCookies> {
        self.held()?;
        let host = lock(&self.listened.site).clone()?;
        let cookies = self
            .cdp
            .cookies()
            .await
            .map_err(|e| tracing::debug!(error = %e, "could not read the browser's cookies"))
            .ok()?;
        crate::browser::cdp::collect_for(&cookies, &host)
    }

    pub(super) async fn holds(&self, session: &Session) -> bool {
        self.cookies()
            .await
            .is_some_and(|jar| jar.sessionid.expose() == session.sessionid.expose())
    }

    pub(super) async fn jar(&self, pk: Pk) -> Option<write_back::Rotated> {
        let handed = self.held()?.to_string();
        let jar = self.cookies().await?;
        Some(write_back::Rotated::new(pk, handed, jar))
    }

    pub(super) async fn page_values(
        &mut self,
        tab: Tab,
    ) -> Result<snob_ig::page_values::PageValues, PageError> {
        let state = match tab {
            Tab::Account => &mut self.account,
            Tab::Reels => {
                &mut self
                    .reels
                    .as_mut()
                    .ok_or_else(|| PageError::NotReady("the reels tab".into()))?
                    .state
            }
            Tab::Home => self
                .home
                .as_mut()
                .ok_or_else(|| PageError::NotReady("the home tab".into()))?,
        };
        tab::isolated_world(&self.cdp, &self.listened, state).await?;
        let mut values = state.page.clone();
        values.web_session = state.world.as_ref().and_then(|(loader, _)| {
            lock(&self.listened.documents)
                .get(loader)
                .and_then(|document| document.web_session.clone())
        });
        Ok(values)
    }

    pub(super) async fn build(
        &mut self,
        session: &Session,
        call: &Call,
    ) -> Result<PageRequest, PageError> {
        let tab = call.ask.tab();
        let deadline = tokio::time::Instant::now() + APP_CALLS_PATIENCE;
        loop {
            let page = self.page_values(tab).await?;
            let loader = self
                .tab_state(tab)
                .map_or_else(String::new, TabState::loader);
            if matches!(call.ask, Ask::StorySeen(_) | Ask::StoryPlayed(_))
                && (self.home.is_none() || loader.is_empty())
            {
                return Err(PageError::NotReady(
                    "the home page this story is seen from".into(),
                ));
            }
            if let Ask::Write { mutation, .. } = &call.ask {
                let (made, from) = if mutation.of_a_reel() {
                    (
                        self.reels
                            .as_ref()
                            .is_some_and(|reels| reels.like_made_from(&loader, call)),
                        "the reel this like is made to",
                    )
                } else if mutation.of_a_post() || mutation.of_a_story() {
                    (
                        self.home.is_some() && !loader.is_empty(),
                        "the home page this write is made from",
                    )
                } else {
                    (
                        self.account.made_from(&loader, &call.referrer),
                        "the profile this write is made from",
                    )
                };
                if !made {
                    tracing::debug!("a write asked on a document it was not made from");
                    return Err(PageError::NotReady(from.into()));
                }
            }
            if tab == Tab::Reels
                && !self
                    .reels
                    .as_ref()
                    .is_some_and(|reels| reels.reels_made_from(&loader, call))
            {
                tracing::debug!("a call of the Reels section asked from where its tab is not");
                return Err(PageError::NotReady(
                    "the reels tab, where this call is made from".into(),
                ));
            }
            if let Some(why) = self.stories.refused(call) {
                tracing::error!(request = %why, "refused a call snob may not send");
                return Err(PageError::NotAllowed(why));
            }
            let served_token = self.posts.token_for(call).map_err(|why| {
                tracing::error!(request = %why, "refused a call snob may not send");
                PageError::NotAllowed(why)
            })?;
            let served_token = served_token.map(str::to_string);
            let call = self.made_from_where_the_tab_is(tab, call).await;
            let (built, token, apps) = {
                let mut documents = lock(&self.listened.documents);
                let asked = match &call.ask {
                    Ask::Query { operation, .. } => Some(*operation),
                    _ => None,
                };
                let variables = asked
                    .and_then(|operation| documents.template(operation))
                    .map(str::to_string);
                let doc_id = asked
                    .and_then(|operation| documents.rediscovered().get(operation))
                    .map(str::to_string);
                let rest_token = documents.rest_token().map(str::to_string);
                let document = documents.entry(tab, &loader);
                let token = document.calls.sent_token(&page);
                let built = snob_ig::web::build_call(
                    &call,
                    &page,
                    &mut document.calls,
                    session.ds_user_id,
                    &Seen {
                        variables: variables.as_deref(),
                        doc_id: doc_id.as_deref(),
                        rest_token: rest_token.as_deref(),
                        served_token: served_token.as_deref(),
                    },
                );
                let apps = match &call.ask {
                    Ask::Query { operation, .. } => document
                        .calls
                        .variables_sent(*operation)
                        .map(str::to_string),
                    _ => None,
                };
                (built, token, apps)
            };
            if token != SentToken::NotYet
                && let Some(state) = self.tab_state_mut(tab)
                && state.token_named.as_deref() != Some(&loader)
            {
                tracing::debug!(
                    ?token,
                    "the token the app's Relay and Comet calls carry on this document"
                );
                state.token_named = Some(loader);
            }
            match built {
                Err(Unbuilt::Missing(missing))
                    if missing.waits_on_the_app() && tokio::time::Instant::now() < deadline =>
                {
                    tokio::time::sleep(APP_CALLS_POLL).await;
                }
                Ok(request) => {
                    say_the_variables(&call, &request, apps.as_deref());
                    return Ok(request);
                }
                built => return built.map_err(PageError::from),
            }
        }
    }

    pub(super) fn rediscovered(&self) -> Rediscovered {
        lock(&self.listened.documents).rediscovered().clone()
    }

    async fn made_from_where_the_tab_is(&mut self, tab: Tab, call: &Call) -> Call {
        let state = match tab {
            Tab::Account => &mut self.account,
            Tab::Reels => {
                let Some(reels) = self.reels.as_mut() else {
                    return call.clone();
                };
                &mut reels.state
            }
            Tab::Home => {
                let Some(home) = self.home.as_mut() else {
                    return call.clone();
                };
                home
            }
        };
        let Some(path) = tab::path_of(&self.cdp, &self.listened, state).await else {
            return call.clone();
        };
        let made = snob_ig::web::made_from(call, &path);
        if made.referrer != call.referrer {
            tracing::debug!(
                "a read is made from the page the tab is on, not the one it was asked from"
            );
        }
        made
    }
}

fn say_the_variables(call: &Call, request: &PageRequest, apps: Option<&str>) {
    let Ask::Query {
        operation,
        variables: asked,
    } = &call.ask
    else {
        return;
    };
    let Some(ours) = request.body.as_deref().and_then(|body| {
        url::form_urlencoded::parse(body.as_bytes())
            .find(|(name, _)| name == "variables")
            .map(|(_, value)| value.into_owned())
    }) else {
        return;
    };
    let operation = operation.friendly_name();
    let the_apps = ours != *asked;
    tracing::debug!(
        operation,
        the_apps,
        "a query's variables: the app's flags, or snob's own"
    );
    if let Some((ours_lack, apps_lack)) =
        apps.and_then(|apps| snob_ig::web::keys_each_lacks(&ours, apps))
    {
        tracing::debug!(
            operation,
            ?ours_lack,
            ?apps_lack,
            "the keys snob's variables and the app's each lack"
        );
    }
}

#[cfg(test)]
mod tests {
    use snob_ig::model::clips::Connection;
    use snob_ig::shortcode::{MediaPk, code_of};
    use snob_ig::web::{Ask, Call, PlayId, PlayStart, clips_page, played};

    use super::{POSTS_KEPT, STORIES_KEPT, Served, ServedPosts, ServedStories};

    const FIRST: u64 = 3_100_000_000_000_000_001;
    const SECOND: u64 = 3_100_000_000_000_000_002;
    const NEVER: u64 = 3_100_000_000_000_000_009;

    fn page_of(pks: &[u64]) -> String {
        let edges: Vec<String> = pks
            .iter()
            .map(|pk| {
                format!(
                    r#"{{"node":{{"media":{{"pk":"{pk}","code":"{}","product_type":"clips"}}}}}}"#,
                    code_of(MediaPk::new(*pk))
                )
            })
            .collect();
        format!(
            r#"{{"data":{{"xdt_api__v1__clips__home__connection_v2":{{"edges":[{}],"page_info":{{"end_cursor":"c1","has_next_page":true}}}}}}}}"#,
            edges.join(",")
        )
    }

    fn address_of(pk: u64) -> String {
        format!("/reels/{}/", code_of(MediaPk::new(pk)))
    }

    fn call(ask: Ask, referrer: &str) -> Call {
        Call {
            ask,
            origin: "http://127.0.0.1:9".into(),
            referrer: referrer.into(),
            claim: "0".into(),
            cap: 1024,
            timeout_ms: 1_000,
        }
    }

    fn start() -> PlayStart {
        PlayStart {
            muted: true,
            start_ms: 0,
            played_ms: 0,
        }
    }

    fn crossed(pk: u64, play: &str) -> Ask {
        serde_json::from_str(&format!(
            r#"{{"Played":{{"pk":{pk},"start":{{"muted":true,"start_ms":0,"played_ms":0}},"play":"{play}"}}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn a_play_report_names_only_a_reel_served_on_the_document_once() {
        let mut served = Served::default();
        served.took("doc1", &page_of(&[FIRST]), true);
        served.took("doc1", &page_of(&[SECOND]), false);
        let feed = Connection::read(&page_of(&[FIRST, SECOND])).unwrap();
        let report = |id: u8| played(feed.items[0].served(), start(), PlayId::of([id; 8]));

        assert_eq!(
            served.refused("doc1", &call(report(1), &address_of(FIRST))),
            None
        );
        assert!(
            served
                .refused("doc1", &call(report(1), &address_of(FIRST)))
                .is_some(),
            "a play id reported again"
        );
        assert!(
            served
                .refused("doc1", &call(report(2), &address_of(SECOND)))
                .is_some(),
            "from another reel's address"
        );
        assert!(
            served
                .refused("doc2", &call(report(3), &address_of(FIRST)))
                .is_some(),
            "on another document"
        );
        assert!(
            served
                .refused("", &call(report(4), &address_of(FIRST)))
                .is_some(),
            "on no document"
        );
        assert!(
            served
                .refused(
                    "doc1",
                    &call(crossed(NEVER, "f0101010101010101"), &address_of(NEVER))
                )
                .is_some(),
            "a reel never served, made up on its way"
        );
        assert_eq!(
            served.refused(
                "doc1",
                &call(crossed(SECOND, "f0202020202020202"), &address_of(SECOND))
            ),
            None,
            "a served reel's, however it crossed"
        );

        served.took("doc1", &page_of(&[SECOND]), true);
        assert!(
            served
                .refused("doc1", &call(report(5), &address_of(FIRST)))
                .is_some(),
            "a reel of the visit before"
        );
        served.took("doc3", &page_of(&[FIRST]), false);
        assert_eq!(
            served.refused("doc3", &call(report(6), &address_of(FIRST))),
            None
        );
        assert!(
            served
                .refused("doc3", &call(report(1), &address_of(FIRST)))
                .is_some(),
            "a play id spent on another document"
        );
    }

    #[test]
    fn a_page_names_only_reels_served_on_the_document() {
        let mut served = Served::default();
        served.took("doc1", &page_of(&[FIRST, SECOND]), true);
        let feed = Connection::read(&page_of(&[FIRST, SECOND, NEVER])).unwrap();
        let after = feed.end_cursor.clone().unwrap();
        let page = |at: &[usize]| {
            let shown: Vec<_> = at.iter().map(|at| feed.items[*at].served()).collect();
            clips_page(&after, &shown)
        };
        assert_eq!(
            served.refused("doc1", &call(page(&[0, 1]), &address_of(SECOND))),
            None
        );
        for (why, ask, from) in [
            ("a reel never served", page(&[0, 2]), address_of(FIRST)),
            ("from a reel never served", page(&[0]), address_of(NEVER)),
            ("from no reel", page(&[0]), "/reels/".to_string()),
        ] {
            assert!(served.refused("doc1", &call(ask, &from)).is_some(), "{why}");
        }
        assert!(
            served
                .refused("doc2", &call(page(&[0]), &address_of(FIRST)))
                .is_some(),
            "on another document"
        );
        let crossed: Ask = serde_json::from_str(&format!(
            r#"{{"Reels":{{"Page":{{"after":"c1","shown":[{FIRST},{NEVER}]}}}}}}"#
        ))
        .unwrap();
        assert!(
            served
                .refused("doc1", &call(crossed, &address_of(FIRST)))
                .is_some(),
            "a list made up on its way"
        );
    }

    #[test]
    fn a_like_from_the_feed_names_only_a_reel_served_there_from_its_address() {
        let mut served = Served::default();
        served.took("doc1", &page_of(&[FIRST, SECOND]), true);
        let like = |pk: u64| Ask::Write {
            mutation: snob_ig::graphql::Mutation::LikeReel,
            variables: format!(
                r#"{{"input":{{"container_module":"reels_tab","media_id":"{pk}","tracking_token":"invented"}}}}"#
            ),
            doc_id: "1".into(),
            route: snob_ig::graphql::CLIPS_ROUTE.into(),
        };
        assert_eq!(
            served.refused("doc1", &call(like(FIRST), &address_of(FIRST))),
            None
        );
        for (why, ask, from, document) in [
            (
                "a reel never served",
                like(NEVER),
                address_of(NEVER),
                "doc1",
            ),
            (
                "from another reel's address",
                like(FIRST),
                address_of(SECOND),
                "doc1",
            ),
            ("from no reel", like(FIRST), "/reels/".to_string(), "doc1"),
            (
                "on another document",
                like(FIRST),
                address_of(FIRST),
                "doc2",
            ),
        ] {
            assert!(
                served.refused(document, &call(ask, &from)).is_some(),
                "{why}"
            );
        }
    }

    #[test]
    fn a_reels_comments_are_read_only_for_a_reel_served_there_from_its_address() {
        use snob_ig::shortcode::CommentPk;
        use snob_ig::web::{reel_comments, reel_comments_header, reel_replies};

        let mut served = Served::default();
        served.took("doc1", &page_of(&[FIRST, SECOND]), true);
        let feed = Connection::read(&page_of(&[FIRST, SECOND])).unwrap();
        let first = feed.items[0].served();
        let comment = CommentPk::new(18_000_000_000_000_001);
        served.took_comments("doc1", first.pk(), &comments_of(&[comment], None));
        for ask in [
            reel_comments_header(first),
            reel_comments(first),
            reel_replies(first, comment),
        ] {
            assert_eq!(
                served.refused("doc1", &call(ask.clone(), &address_of(FIRST))),
                None
            );
            for (why, from, document) in [
                ("from another reel's address", address_of(SECOND), "doc1"),
                ("from no reel", "/reels/".to_string(), "doc1"),
                ("on another document", address_of(FIRST), "doc2"),
            ] {
                assert!(
                    served
                        .refused(document, &call(ask.clone(), &from))
                        .is_some(),
                    "{why}"
                );
            }
        }
        let crossed: Ask = serde_json::from_str(&format!(
            r#"{{"Reels":{{"Comments":{{"reel":{NEVER},"read":"First"}}}}}}"#
        ))
        .unwrap();
        assert!(
            served
                .refused("doc1", &call(crossed, &address_of(NEVER)))
                .is_some(),
            "a reel never served, made up on its way"
        );
    }

    fn comments_of(comments: &[snob_ig::shortcode::CommentPk], cursor: Option<&str>) -> String {
        let edges: Vec<serde_json::Value> = comments
            .iter()
            .map(|pk| serde_json::json!({ "node": { "pk": pk.to_string(), "text": "invented" } }))
            .collect();
        serde_json::json!({ "data": { "comments_media": { "comments_connection": {
            "edges": edges,
            "page_info": { "end_cursor": cursor, "has_next_page": cursor.is_some() },
        }}}})
        .to_string()
    }

    #[test]
    fn a_thread_or_a_next_page_of_comments_goes_only_where_the_reels_comments_led() {
        use snob_ig::model::comments::CommentsPage;
        use snob_ig::shortcode::CommentPk;
        use snob_ig::web::{reel_comments_after, reel_replies};

        let mut served = Served::default();
        served.took("doc1", &page_of(&[FIRST, SECOND]), true);
        let feed = Connection::read(&page_of(&[FIRST, SECOND])).unwrap();
        let (first, second) = (feed.items[0].served(), feed.items[1].served());
        let (held, elsewhere) = (
            CommentPk::new(18_000_000_000_000_001),
            CommentPk::new(18_000_000_000_000_002),
        );
        let body = comments_of(&[held], Some(r#"{"server_cursor":"QVFIinvented"}"#));
        let cursor = CommentsPage::read_comments(&body)
            .unwrap()
            .end_cursor
            .unwrap();
        let other = comments_of(&[elsewhere], Some(r#"{"server_cursor":"QVFIother"}"#));
        let made_up = CommentsPage::read_comments(&other)
            .unwrap()
            .end_cursor
            .unwrap();
        let ask = |ask: Ask, from: u64| call(ask, &address_of(from));

        for refused in [
            ask(reel_replies(first, held), FIRST),
            ask(reel_comments_after(first, &cursor), FIRST),
        ] {
            assert!(
                served.refused("doc1", &refused).is_some(),
                "before any page of comments"
            );
        }
        served.took_comments("doc2", first.pk(), &body);
        assert!(
            served
                .refused("doc1", &ask(reel_replies(first, held), FIRST))
                .is_some(),
            "a page of another document's"
        );
        served.took_comments("doc1", first.pk(), &body);
        served.took_comments("doc1", second.pk(), &other);
        assert_eq!(
            served.refused("doc1", &ask(reel_replies(first, held), FIRST)),
            None
        );
        assert_eq!(
            served.refused("doc1", &ask(reel_comments_after(first, &cursor), FIRST)),
            None
        );
        for (why, refused) in [
            (
                "a comment of no page",
                ask(reel_replies(first, CommentPk::new(17)), FIRST),
            ),
            (
                "another reel's comment",
                ask(reel_replies(first, elsewhere), FIRST),
            ),
            (
                "another reel's cursor",
                ask(reel_comments_after(first, &made_up), FIRST),
            ),
        ] {
            assert!(served.refused("doc1", &refused).is_some(), "{why}");
        }
        let crossed: Ask = serde_json::from_value(serde_json::json!({ "Reels": { "Comments": {
            "reel": FIRST, "read": { "After": "a cursor made up on its way" },
        }}}))
        .unwrap();
        assert!(served.refused("doc1", &ask(crossed, FIRST)).is_some());

        served.took("doc1", &page_of(&[FIRST]), true);
        assert!(
            served
                .refused("doc1", &ask(reel_replies(first, held), FIRST))
                .is_some(),
            "a container asked again starts them over"
        );
    }

    #[test]
    fn the_served_stories_hold_their_cap_and_name_the_likes() {
        use snob_ig::graphql::Mutation;

        let gallery = |reels: &[(&str, &str, std::ops::Range<u64>)]| {
            let edges: Vec<_> = reels
                .iter()
                .map(|(id, owner, pks)| {
                    let items: Vec<_> = pks
                        .clone()
                        .map(|pk| serde_json::json!({ "pk": pk.to_string() }))
                        .collect();
                    let user = if id.starts_with("highlight:") {
                        "5"
                    } else {
                        id
                    };
                    serde_json::json!({ "node": {
                        "id": id,
                        "items": items,
                        "user": { "pk": user, "username": owner },
                    }})
                })
                .collect();
            serde_json::json!({ "data": {
                "xdt_api__v1__feed__reels_media__connection": { "edges": edges },
            }})
            .to_string()
        };
        let like = |pk: u64, referrer: &str| Call {
            ask: snob_ig::web::Ask::Write {
                mutation: Mutation::LikeStory,
                variables: format!(r#"{{"input":{{"media_id":"{pk}"}}}}"#),
                doc_id: Mutation::LikeStory.seed_doc_id().into(),
                route: Mutation::LikeStory.route().into(),
            },
            origin: "https://www.instagram.com".into(),
            referrer: referrer.into(),
            claim: "0".into(),
            cap: 1,
            timeout_ms: 1,
        };
        let mut served = ServedStories::default();
        served.took(&gallery(&[
            ("5", "someone", 1..4),
            ("highlight:9", "someone", 50..52),
        ]));
        assert_eq!(served.len(), 3);
        assert_eq!(served.refused(&like(2, "/stories/someone/2/")), None);
        for (call, why) in [
            (
                like(2, "/stories/someone/"),
                "not from the story's own address",
            ),
            (like(2, "/stories/another/2/"), "named with another owner"),
            (like(2, "/"), "from the home page"),
            (like(50, "/stories/someone/50/"), "a highlight's"),
            (like(99, "/stories/someone/99/"), "never served"),
        ] {
            assert!(served.refused(&call).is_some(), "{why}");
        }

        served.took(&gallery(&[(
            "6",
            "other",
            1_000..1_000 + STORIES_KEPT as u64,
        )]));
        assert_eq!(served.len(), STORIES_KEPT);
        assert!(served.refused(&like(1, "/stories/someone/1/")).is_some());
        assert_eq!(served.refused(&like(1_000, "/stories/other/1000/")), None);
    }

    #[test]
    fn the_served_posts_hold_their_cap_and_name_the_writes() {
        use snob_ig::graphql::Mutation;
        use snob_ig::model::home::feed_page;

        let page = |pks: std::ops::Range<u64>, token: bool| {
            let edges: Vec<_> = pks
                .map(|pk| {
                    let mut media = serde_json::json!({ "pk": pk.to_string() });
                    if token {
                        media["organic_tracking_token"] = serde_json::json!(format!("t{pk}"));
                    }
                    serde_json::json!({ "node": { "media": media } })
                })
                .collect();
            feed_page(&serde_json::json!({ "edges": edges })).expect("a page")
        };
        let write = |mutation: Mutation, pk: u64| {
            let asked = snob_ig::web::Ask::Write {
                mutation,
                variables: format!(r#"{{"input":{{"media_id":"{pk}"}}}}"#),
                doc_id: mutation.seed_doc_id().into(),
                route: mutation.route().into(),
            };
            Call {
                ask: asked,
                origin: "https://www.instagram.com".into(),
                referrer: "/".into(),
                claim: "0".into(),
                cap: 1,
                timeout_ms: 1,
            }
        };
        let mut served = ServedPosts::default();
        served.took(&page(1..13, true));
        assert_eq!(
            served.token_for(&write(Mutation::LikePost, 3)),
            Ok(Some("t3"))
        );
        assert_eq!(served.token_for(&write(Mutation::SavePost, 3)), Ok(None));
        let unserved = served
            .token_for(&write(Mutation::UnlikePost, 99))
            .unwrap_err();
        assert!(unserved.contains("read the feed again"), "{unserved}");
        assert!(served.token_for(&write(Mutation::SavePost, 99)).is_err());

        served.took(&page(100..112, false));
        assert!(served.token_for(&write(Mutation::LikePost, 100)).is_err());
        assert_eq!(
            served.token_for(&write(Mutation::UnsavePost, 100)),
            Ok(None)
        );

        served.took(&page(1_000..1_000 + POSTS_KEPT as u64, true));
        assert_eq!(served.len(), POSTS_KEPT);
        assert!(
            served.token_for(&write(Mutation::SavePost, 3)).is_err(),
            "the oldest left first"
        );
        served.took(&page(1_000..1_001, true));
        served.took(&page(5_000..5_001, true));
        assert_eq!(served.len(), POSTS_KEPT);
        assert_eq!(
            served.token_for(&write(Mutation::LikePost, 1_000)),
            Ok(Some("t1000")),
            "served again, the newest"
        );
        assert!(served.token_for(&write(Mutation::LikePost, 1_001)).is_err());
    }
}
