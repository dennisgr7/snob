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

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use snob_core::Pk;
use snob_core::secret::Secret;

use crate::IG_APP_ID;
use crate::allowlist::{self, Family, Operation, Rediscovered, Rest};
use crate::client::page::{Method, PageRequest, PageResponse, Tab};
use crate::client_hints::ASBD_ID;
use crate::graphql::{self, CLIPS_ROUTE, Mutation, PROFILE_ROUTE, jazoest};
use crate::model::clips::{Cursor, ServedReel};
use crate::model::comments::CommentsCursor;
use crate::model::web::RouteAnswer;
use crate::page_values::{PageValues, Site, Viewer};
use crate::shortcode::{CommentPk, MediaPk};

pub const BULK_ROUTE_DEFINITIONS: &str = "/ajax/bulk-route-definitions/";

pub const NAVIGATION: &str = "/ajax/navigation/";

/// The REST read the app sends after every list page, a POST
/// ([`crate::allowlist`] says why it is a read).
pub const SHOW_MANY: &str = "/api/v1/friendships/show_many/";

const FORM: &str = "application/x-www-form-urlencoded";

/// The key of the reels feed's next page that names the reels shown since
/// the page before: **its one spelling**, which every other file names
/// through this constant (`crates/snob-core/tests/no_seen.rs`, `OPENINGS`).
pub const SEEN_REELS: &str = "seen_reels";

/// The path of the web's play report, its word that a video started
/// playing: **its one spelling**, which every other file names through this
/// constant (`crates/snob-core/tests/no_seen.rs`, `OPENINGS`). snob sends it
/// for a reel the desktop app's Reels viewer showed, and for nothing else
/// ([`played`]).
pub const UNIFIED_CVC: &str = "/video/unified_cvc/";

/// What a command may ask the tab for: a member of [`crate::allowlist`], never
/// a request. The process holding the browser builds the request from the
/// page's values right before sending it ([`build_call`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Who the tab's document was served to. Nothing is sent.
    Viewer,
    /// The reels the story gallery opens over, of the home document's
    /// stories tray (`model::web::tray_ids`). Nothing is sent.
    Tray,
    /// The pk behind a name: the route definitions, or the profile document
    /// when the app has made no route call to copy.
    Pk { name: String },
    /// The tab loads `path`, the home page or a profile, or from the reels
    /// tab a reel's own document (`/reels/<code>/`). The answer carries the
    /// document's bundles, never its HTML: the first half of a write; a
    /// reel's, the reel it preloads too ([`Told::Reel`]).
    Document { path: String },
    /// A read of the registry's. A write here is refused.
    Query {
        operation: Operation,
        variables: String,
    },
    Rest {
        read: Rest,
        query: Vec<(String, String)>,
    },
    /// The app's router moving to `route`, a [`crate::allowlist::list_route`].
    /// The tab itself does not move.
    Navigation { route: String },
    /// `friendships/show_many` for the accounts a list page just listed. A read.
    Statuses { pks: Vec<Pk> },
    /// One of the three writes, under the `doc_id` found for it: a follow or
    /// an unfollow right after the [`Ask::Document`] of the profile it is
    /// made from; a reel's like or its undo from the reels tab, at the reel's
    /// address, on the document that served it (a reel's document, or the
    /// feed's).
    Write {
        mutation: Mutation,
        variables: String,
        doc_id: String,
        route: String,
    },
    /// A file from the CDN, fetched by the tab; the answer carries it as
    /// base64 ([`Told::Asset`]). Never a video.
    Asset { url: String },
    /// A call of the desktop app's Reels section, asked of the reels tab
    /// alone ([`Tab::Reels`]) and paid as the person's pace
    /// (`Pacer::clear_for_the_person`).
    Reels(ReelsAsk),
    /// The play report of a reel the desktop app's Reels viewer started
    /// playing ([`played`]): from the reels tab alone, armed as a write is,
    /// and paid as the person's pace.
    Played(Played),
}

/// The Reels section's calls (`crate::client::page::Tab::Reels`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReelsAsk {
    /// The feed's first page, two reels ([`clips_home`]), from the page being
    /// left as the section is entered.
    Home,
    /// A next page ([`clips_page`]).
    Page(NextPage),
    /// The app's router moving to `/reels/` on the way in
    /// ([`reels_navigation`]).
    Navigation,
    /// A reel's info again, for addresses that are about to lapse
    /// ([`reel_info`]).
    Info(ReelInfo),
    /// One of a reel's comment calls, as its comments are read
    /// ([`reel_comments_header`], [`reel_comments`], [`reel_comments_after`],
    /// [`reel_replies`]).
    Comments(CommentsAsk),
}

/// A read of a served reel's comments. Made only by the four builders, from
/// a [`ServedReel`], so the person's pace never reads any other post's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentsAsk {
    reel: MediaPk,
    read: CommentsRead,
}

/// Which of a reel's comment calls a [`CommentsAsk`] is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CommentsRead {
    /// What the popover opens with: the count.
    Header,
    /// The first page.
    First,
    /// The page after this cursor, as the page before handed it out.
    After(String),
    /// The first page of the replies under this comment.
    Replies(CommentPk),
}

impl CommentsAsk {
    /// The reel whose comments are read.
    pub fn reel(&self) -> MediaPk {
        self.reel
    }

    pub fn read(&self) -> &CommentsRead {
        &self.read
    }

    pub fn operation(&self) -> Operation {
        match self.read {
            CommentsRead::Header => Operation::ReelCommentsHeader,
            CommentsRead::First => Operation::ReelComments,
            CommentsRead::After(_) => Operation::ReelCommentsPage,
            CommentsRead::Replies(_) => Operation::ReelReplies,
        }
    }

    /// The variables as the reels surface sends them
    /// ([`comments_variables`]).
    pub fn variables(&self) -> String {
        comments_variables(Some(self.reel), &self.read).unwrap_or_default()
    }
}

/// The variables of the comment call `read` of `reel`, exactly as every
/// call of 2026-11-21 sent them, compact and in their order: the popover's
/// `media_id` and its one flag; a first page's `media_id` and five flags; a
/// next page's cursor as it came, ten asked, the fixed values, `media_id`,
/// `sort_order` `popular` and the same five; a thread's comment, its
/// cursors and counts null, and four flags. `None` when a read of the reel
/// names none.
pub fn comments_variables(reel: Option<MediaPk>, read: &CommentsRead) -> Option<String> {
    let media = |reel: Option<MediaPk>| reel.map(|pk| serde_json::Value::from(pk.to_string()));
    Some(match read {
        CommentsRead::Header => format!(
            r#"{{"media_id":{},{}}}"#,
            media(reel)?,
            flags_of(&allowlist::COMMENTS_HEADER_FLAGS)
        ),
        CommentsRead::First => format!(
            r#"{{"media_id":{},{}}}"#,
            media(reel)?,
            flags_of(&allowlist::COMMENTS_FLAGS)
        ),
        CommentsRead::After(after) => format!(
            r#"{{"after":{},"first":10,"is_mobile_web":false,"liked_by_author_badge_enabled":false,"media_id":{},"sort_order":"popular",{}}}"#,
            serde_json::Value::from(after.as_str()),
            media(reel)?,
            flags_of(&allowlist::COMMENTS_FLAGS)
        ),
        CommentsRead::Replies(comment) => format!(
            r#"{{"after":null,"before":null,"parent_comment_id":{},"first":null,"last":null,{}}}"#,
            serde_json::Value::from(comment.to_string()),
            flags_of(&allowlist::REPLIES_FLAGS)
        ),
    })
}

/// What `reel`'s comments popover opens with: its count, by its pk.
pub fn reel_comments_header(reel: &ServedReel) -> Ask {
    comments_ask(reel, CommentsRead::Header)
}

/// `reel`'s first page of comments.
pub fn reel_comments(reel: &ServedReel) -> Ask {
    comments_ask(reel, CommentsRead::First)
}

/// `reel`'s page of comments after `after`, the cursor the page before
/// handed out, **handed back as it came**.
pub fn reel_comments_after(reel: &ServedReel, after: &CommentsCursor) -> Ask {
    comments_ask(reel, CommentsRead::After(after.as_str().to_string()))
}

/// The first page of the replies under `comment`, one of `reel`'s. The
/// thread's next page is not built: its shape was never recorded (the
/// reels spec's B.2.7).
pub fn reel_replies(reel: &ServedReel, comment: CommentPk) -> Ask {
    comments_ask(reel, CommentsRead::Replies(comment))
}

fn comments_ask(reel: &ServedReel, read: CommentsRead) -> Ask {
    Ask::Reels(ReelsAsk::Comments(CommentsAsk {
        reel: reel.pk(),
        read,
    }))
}

/// A served reel's info read again. Made only by [`reel_info`], from a
/// [`ServedReel`], so the person's pace never reads any other post's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReelInfo {
    pk: MediaPk,
}

impl ReelInfo {
    pub fn pk(&self) -> MediaPk {
        self.pk
    }
}

/// A next page of the feed: after the cursor the last page handed out, with
/// the reels shown since that page. Made only by [`clips_page`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextPage {
    after: String,
    shown: Vec<MediaPk>,
}

impl NextPage {
    pub fn after(&self) -> &str {
        &self.after
    }

    /// In the order they were made current.
    pub fn shown(&self) -> &[MediaPk] {
        &self.shown
    }

    /// The variables as the app sends them (5 of 5 pages of 2026-11-22):
    /// `after`, `before`, `data` with the list of reels shown as a compact
    /// JSON string, `first` 10, `last`, and the three flags.
    pub fn variables(&self) -> String {
        let shown: Vec<serde_json::Value> = self
            .shown
            .iter()
            .map(|pk| serde_json::json!({ "id": pk.to_string() }))
            .collect();
        let list = serde_json::Value::from(shown).to_string();
        format!(
            r#"{{"after":{},"before":null,"data":{{"container_module":{},{}:{}}},"first":10,"last":null,{}}}"#,
            serde_json::Value::from(self.after.as_str()),
            serde_json::Value::from(allowlist::CLIPS_MODULE),
            serde_json::Value::from(SEEN_REELS),
            serde_json::Value::from(list),
            clips_flags(),
        )
    }
}

/// The feed's first page: two reels, as every entry recorded asked them.
pub fn clips_home() -> Ask {
    Ask::Reels(ReelsAsk::Home)
}

/// The container's variables, exactly as recorded (2026-11-21, 2026-11-22).
pub fn clips_home_variables() -> String {
    format!(
        r#"{{"data":{{"container_module":{}}},"first":2,"useChannelsPagination":false,{}}}"#,
        serde_json::Value::from(allowlist::CLIPS_MODULE),
        clips_flags(),
    )
}

fn clips_flags() -> String {
    flags_of(&allowlist::CLIPS_FLAGS)
}

/// `flags` as the variables close with them, compact.
fn flags_of(flags: &[(&str, bool)]) -> String {
    flags
        .iter()
        .map(|(name, value)| format!("{}:{value}", serde_json::Value::from(*name)))
        .collect::<Vec<_>>()
        .join(",")
}

/// The feed's page after `after`, naming `shown`, the reels made current
/// since the last page in that order, **a reel named twice kept once, at its
/// first**. The one builder of that list: `shown` can only be reels a clips
/// answer served ([`ServedReel`]).
pub fn clips_page(after: &Cursor, shown: &[&ServedReel]) -> Ask {
    let mut pks: Vec<MediaPk> = Vec::with_capacity(shown.len());
    for reel in shown {
        if !pks.contains(&reel.pk()) {
            pks.push(reel.pk());
        }
    }
    Ask::Reels(ReelsAsk::Page(NextPage {
        after: after.as_str().to_string(),
        shown: pks,
    }))
}

/// The app's router moving to `/reels/`, which the web sends between the
/// container and the first reel's address (4 of 4 entries recorded).
pub fn reels_navigation() -> Ask {
    Ask::Reels(ReelsAsk::Navigation)
}

/// `reel`'s info, the REST read a post's is, from the reels tab.
pub fn reel_info(reel: &ServedReel) -> Ask {
    Ask::Reels(ReelsAsk::Info(ReelInfo { pk: reel.pk() }))
}

/// How a play started, as the player tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayStart {
    /// The player's sound choice as the play starts. A mute or an unmute
    /// later sends nothing: the next play start carries the choice.
    pub muted: bool,
    /// Where the play started, in milliseconds into the reel: 0 to 3 for a
    /// play from the top (2026-11-22).
    pub start_ms: u64,
    /// How far it has played since `start_ms` as the report leaves: 0 on 49
    /// of 56 reports recorded, which left 6 to 34 ms after the first frame.
    pub played_ms: u64,
}

/// A play start's own id: `f` and sixteen lowercase hex characters, new for
/// each play start and in no other request (56 of 56, 2026-11-22). Its
/// `Debug` names none: it ties the report to nothing but itself, and is
/// never logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayId(String);

impl PlayId {
    /// The id of `bytes`, drawn by the caller from the system's random
    /// source for each play start.
    pub fn of(bytes: [u8; 8]) -> Self {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Self(format!("f{hex}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `id` is shaped as the web's: `f` and sixteen lowercase hex
    /// characters.
    pub fn holds(id: &str) -> bool {
        id.len() == 17
            && id.starts_with('f')
            && id[1..]
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
}

impl fmt::Debug for PlayId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlayId(<hidden>)")
    }
}

/// A play report. Made only by [`played`], from a reel a clips answer
/// served.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    pk: MediaPk,
    start: PlayStart,
    play: PlayId,
}

impl Played {
    pub fn pk(&self) -> MediaPk {
        self.pk
    }

    pub fn start(&self) -> PlayStart {
        self.start
    }

    pub fn play(&self) -> &PlayId {
        &self.play
    }

    /// The report itself, the form's `d`, as the web writes it (56 of 56,
    /// 2026-11-22): compact JSON, its keys in alphabetical order, the reel
    /// by its media pk as text, `so` the one value ever recorded.
    pub fn d(&self) -> String {
        format!(
            r#"{{"pps":null,"ps":{{"m":{},"pf":{},"s":"playing","sa":{}}},"si":{},"so":"inline::inline","vi":"{}"}}"#,
            self.start.muted,
            self.start.played_ms,
            self.start.start_ms,
            serde_json::Value::from(self.play.as_str()),
            self.pk,
        )
    }
}

/// The play report of `reel`, the one the viewer started playing as `start`
/// says, under `play`, an id new for this play start. **The one builder of a
/// report**: `reel` can only be a reel a clips answer served
/// ([`ServedReel`]).
///
/// Nothing else is reported: a media pk, a post, a story or a highlight
/// does not make one.
///
/// ```compile_fail
/// use snob_ig::shortcode::MediaPk;
/// use snob_ig::web::{PlayId, PlayStart, played};
/// let start = PlayStart { muted: true, start_ms: 0, played_ms: 0 };
/// let _ = played(&MediaPk::new(3_100_000_000_000_000_001), start, PlayId::of([7; 8]));
/// ```
///
/// ```compile_fail
/// use snob_ig::model::post::Media;
/// use snob_ig::web::{Ask, PlayId, PlayStart, played};
/// fn reported(post: &Media, start: PlayStart) -> Ask { played(post, start, PlayId::of([7; 8])) }
/// ```
///
/// ```compile_fail
/// use snob_ig::model::ReelItem;
/// use snob_ig::web::{Ask, PlayId, PlayStart, played};
/// fn reported(story: &ReelItem, start: PlayStart) -> Ask { played(story, start, PlayId::of([7; 8])) }
/// ```
///
/// ```compile_fail
/// use snob_ig::shortcode::MediaPk;
/// use snob_ig::web::{Ask, PlayId, PlayStart, Played};
/// let start = PlayStart { muted: true, start_ms: 0, played_ms: 0 };
/// let _ = Ask::Played(Played { pk: MediaPk::new(3_100_000_000_000_000_001), start, play: PlayId::of([7; 8]) });
/// ```
///
/// The one way is a reel a clips answer served:
///
/// ```
/// use snob_ig::model::clips::Connection;
/// use snob_ig::web::{Ask, PlayId, PlayStart, played};
/// let answer = r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{
///     "edges":[{"node":{"media":{"pk":"3100000000000000001","product_type":"clips"}}}],
///     "page_info":{"end_cursor":"c1","has_next_page":true}}}}"#;
/// let page = Connection::read(answer).unwrap();
/// let start = PlayStart { muted: true, start_ms: 0, played_ms: 0 };
/// let Ask::Played(report) = played(page.items[0].served(), start, PlayId::of([7; 8])) else {
///     unreachable!()
/// };
/// assert_eq!(report.pk().get(), 3_100_000_000_000_000_001);
/// ```
pub fn played(reel: &ServedReel, start: PlayStart, play: PlayId) -> Ask {
    Ask::Played(Played {
        pk: reel.pk(),
        start,
        play,
    })
}

impl Ask {
    /// The path the ask's answer is read as having come from.
    pub fn endpoint(&self) -> String {
        match self {
            Self::Viewer | Self::Tray => "/".into(),
            Self::Pk { .. } => BULK_ROUTE_DEFINITIONS.into(),
            Self::Document { path } => path.clone(),
            Self::Query { operation, .. } => operation.path().into(),
            Self::Rest { read, .. } => read.path(),
            Self::Navigation { .. } => NAVIGATION.into(),
            Self::Statuses { .. } => SHOW_MANY.into(),
            Self::Write { mutation, .. } => Operation::of_write(*mutation).path().into(),
            Self::Asset { url } => url.clone(),
            Self::Reels(ReelsAsk::Home) => Operation::ClipsHome.path().into(),
            Self::Reels(ReelsAsk::Page(_)) => Operation::ClipsHomePage.path().into(),
            Self::Reels(ReelsAsk::Navigation) => NAVIGATION.into(),
            Self::Reels(ReelsAsk::Info(info)) => Rest::MediaInfo(info.pk).path(),
            Self::Reels(ReelsAsk::Comments(comments)) => comments.operation().path().into(),
            Self::Played(_) => UNIFIED_CVC.into(),
        }
    }

    /// Which tab asks it: the Reels section's calls, a reel's like and its
    /// undo, and a reel's document the reels tab, everything else the
    /// account's.
    pub fn tab(&self) -> Tab {
        match self {
            Self::Reels(_) | Self::Played(_) => Tab::Reels,
            Self::Write { mutation, .. } if mutation.of_a_reel() => Tab::Reels,
            Self::Document { path } if reels_address(path) => Tab::Reels,
            _ => Tab::Account,
        }
    }

    /// The reel a like or its undo names, from its asked half; `None` for
    /// any other ask.
    pub fn liked(&self) -> Option<MediaPk> {
        let Self::Write {
            mutation,
            variables,
            ..
        } = self
        else {
            return None;
        };
        if !mutation.of_a_reel() {
            return None;
        }
        let variables: serde_json::Value = serde_json::from_str(variables).ok()?;
        let id = variables.get("input")?.get("media_id")?.as_str()?;
        id.parse().ok().map(MediaPk::new)
    }
}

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
        Ask::Viewer | Ask::Tray | Ask::Document { .. } | Ask::Asset { .. }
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

const ANSWERED_BY_THE_TAB: &str = "answered by the tab, not sent";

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

/// What the app's own calls on one document carried that the document does
/// not. Made new with each document, as the app's own state is.
///
/// **The counter is the app's, and the app does not see snob's**: a built
/// call takes the number after the highest the app has sent, and the app's
/// next call sends that number again. Whether a `__req` sent twice draws
/// anything is not known.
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
    /// The mutations built on the document: a like's `client_mutation_id`
    /// is the next (from 1, the recording of 2026-11-22).
    mutations: u32,
    /// The first `__req` snob took on this document.
    first_taken: Option<u32>,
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
    /// Instagram makes of a call without it is not known (AGENTS.md, "Open
    /// questions").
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
            if self
                .first_taken
                .is_some_and(|first| (first..self.next_req).contains(&req))
            {
                tracing::debug!(req = %base36(req), "the app sent a __req snob had sent on this document");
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
        self.next_req = req.saturating_add(1);
        base36(req)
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
                Ok(self.rest_get(Rest::MediaInfo(info.pk), &[], referrer))
            }
            Ask::Reels(ReelsAsk::Comments(comments)) => {
                let route = self.route_on(referrer);
                let variables = comments.variables();
                self.relay(comments.operation(), &variables, route, referrer, None)
            }
            Ask::Played(played) => self.report(played, referrer),
            Ask::Viewer | Ask::Tray | Ask::Document { .. } | Ask::Asset { .. } => {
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
        form.push(("__crn".into(), CLIPS_ROUTE.into()));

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

/// Whether `path` is `/reels/<code>/`, the address of a reel made current in
/// the feed.
pub fn reels_address(path: &str) -> bool {
    path.strip_prefix(allowlist::REELS)
        .and_then(|rest| rest.strip_suffix('/'))
        .is_some_and(|code| {
            !code.contains('/')
                && crate::shortcode::Shortcode::parse(code)
                    .is_ok_and(|parsed| parsed.code() == code)
        })
}

const TAB_ROUTES: [(&str, &str); 3] = [
    ("reels", "comet.igweb.PolarisProfileReelsTabRoute"),
    ("tagged", "comet.igweb.PolarisProfileTaggedTabRoute"),
    ("reposts", "comet.igweb.PolarisProfileRepostsTabRoute"),
];

pub const FEED_ROUTE: &str = "comet.igweb.PolarisFeedRoute";

/// The variables of the app's profile query for `pk`, as sent in the capture
/// of 2026-11-13 (seven flags; five on 2026-10-01). [`Seen::variables`]
/// replaces the flags with the app's own once it has sent a query.
pub fn profile_variables(pk: Pk) -> String {
    format!(
        concat!(
            r#"{{"enable_integrity_filters":true,"id":"{}","#,
            r#""__relay_internal__pv__PolarisCannesGuardianExperienceEnabledrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisCASB976ProfileEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisProfileInformTreatmentBannerEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisWebSchoolsEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisProfileRingsGradientEnabledrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisRepostsConsumptionEnabledrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}}"#
        ),
        pk
    )
}

/// The variables of the app's story and highlight viewers: `reel` opened over
/// `reel_ids`, a window of three after and two before (every gallery and
/// highlights page call of the captures of 2026-11-13, 2026-11-14 and
/// 2026-11-21).
pub fn reel_variables(reel: &str, reel_ids: &[String]) -> String {
    format!(
        concat!(
            r#"{{"initial_reel_id":{},"reel_ids":{},"first":3,"last":2,"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true}}"#
        ),
        serde_json::Value::from(reel),
        serde_json::Value::from(reel_ids.to_vec()),
    )
}

/// The variables of the app's story viewer opened on `reel` alone, from its
/// profile's ring (the one call of the capture of 2026-11-21).
pub fn standalone_variables(reel: &str) -> String {
    format!(
        concat!(
            r#"{{"reel_ids_arr":[{}],"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true}}"#
        ),
        serde_json::Value::from(reel),
    )
}

/// The `data` of both of the grid's queries (captures of 2026-10-01).
const POSTS_DATA: &str = concat!(
    r#"{"count":12,"include_reel_media_seen_timestamp":true,"#,
    r#""include_relationship_info":true,"latest_besties_reel_media":true,"#,
    r#""latest_reel_media":true}"#
);

/// The six flags that close both of the grid's queries, as every grid call
/// of the capture of 2026-11-21 sent them (14 of 14; five on 2026-11-13 and
/// 2026-11-14, three on 2026-10-01).
const POSTS_FLAGS: &str = concat!(
    r#""__relay_internal__pv__PolarisMultiCaptionCarouselEnabledrelayprovider":true,"#,
    r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true,"#,
    r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisProductTagIndicatorEnabledrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false"#
);

pub fn posts_variables(username: &str) -> String {
    format!(
        r#"{{"data":{POSTS_DATA},"username":{},{POSTS_FLAGS}}}"#,
        serde_json::Value::from(username)
    )
}

/// The grid's next page: twelve again, with the caption flag the first page
/// does not carry.
pub fn posts_page_variables(username: &str, after: &str) -> String {
    format!(
        concat!(
            r#"{{"after":{},"before":null,"data":{},"first":12,"#,
            r#""include_multi_captions":true,"last":null,"username":{},{}}}"#
        ),
        serde_json::Value::from(after),
        POSTS_DATA,
        serde_json::Value::from(username),
        POSTS_FLAGS
    )
}

/// The flags that close the tabs' queries (captures of 2026-11-13,
/// 2026-11-14 and 2026-11-21, every call): the grid's sixth is not among
/// them.
const SHORT_DRAMA: &str = r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true"#;
const SEO_CRAWLER: &str = r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false"#;

/// **Five**, as all eleven next pages of the evening capture of 2026-11-21
/// asked (build 1055747125, each answered with five), and the six of
/// 2026-11-13 and the eight of the morning of 2026-11-21: three is a shape
/// only the build of 2026-11-14 sent (seven of seven), and would cost some
/// 1.7 times the pages for the same reels. The first page asks for twelve
/// either way.
const REELS_PER_NEXT_PAGE: u32 = 5;

fn reels_data(pk: Pk) -> String {
    format!(r#"{{"include_feed_video":true,"page_size":12,"target_user_id":"{pk}"}}"#)
}

/// The reels tab's first page (L1753 and L4180 of the capture of 2026-11-14).
pub fn reels_variables(pk: Pk) -> String {
    format!(
        r#"{{"data":{},"user_id":"{pk}",{SHORT_DRAMA}}}"#,
        reels_data(pk)
    )
}

pub fn reels_page_variables(pk: Pk, after: &str) -> String {
    format!(
        r#"{{"after":{},"data":{},"first":{REELS_PER_NEXT_PAGE},"id":"{pk}",{SHORT_DRAMA}}}"#,
        serde_json::Value::from(after),
        reels_data(pk)
    )
}

pub fn tagged_variables(pk: Pk) -> String {
    format!(r#"{{"count":12,"user_id":"{pk}",{SHORT_DRAMA},{SEO_CRAWLER}}}"#)
}

pub fn tagged_page_variables(pk: Pk, after: &str) -> String {
    format!(
        concat!(
            r#"{{"after":{},"before":null,"count":12,"first":12,"last":null,"#,
            r#""user_id":"{}",{},{}}}"#
        ),
        serde_json::Value::from(after),
        pk,
        SHORT_DRAMA,
        SEO_CRAWLER
    )
}

pub fn reposts_variables(pk: Pk) -> String {
    format!(r#"{{"user_id":"{pk}",{SHORT_DRAMA},{SEO_CRAWLER}}}"#)
}

pub fn reposts_page_variables(pk: Pk, max_id: &str) -> String {
    format!(
        r#"{{"max_id":{},"id":"{pk}",{SHORT_DRAMA},{SEO_CRAWLER}}}"#,
        serde_json::Value::from(max_id)
    )
}

/// A post's likers, as the dialog asked them on the evening of 2026-11-21:
/// the post's pk as text, and the rings flag.
pub fn likers_variables(media: crate::shortcode::MediaPk) -> String {
    format!(r#"{{"media_id":"{media}","show_story_rings":true}}"#)
}

/// `template`, a JSON object the app sent, with the values of `keys` replaced
/// by those of `variables`, in the app's order. `None` when either is not an
/// object, when none of `keys` is asked, or when the app's object lacks one.
fn with_the_keys_of(template: &str, variables: &str, keys: &[&str]) -> Option<String> {
    let Ordered::Object(mut fields) = serde_json::from_str(template).ok()? else {
        return None;
    };
    let Ordered::Object(asked) = serde_json::from_str(variables).ok()? else {
        return None;
    };
    let mut replaced = false;
    for (name, value) in asked {
        if !keys.contains(&name.as_str()) {
            continue;
        }
        fields.iter_mut().find(|(have, _)| *have == name)?.1 = value;
        replaced = true;
    }
    replaced.then(|| serde_json::to_string(&Ordered::Object(fields)).ok())?
}

/// The top-level keys each of two JSON objects lacks that the other has:
/// names only, for a log line, since a value can name an account.
pub fn keys_each_lacks(ours: &str, apps: &str) -> Option<(Vec<String>, Vec<String>)> {
    let keys = |json: &str| -> Option<Vec<String>> {
        let Ordered::Object(fields) = serde_json::from_str(json).ok()? else {
            return None;
        };
        Some(fields.into_iter().map(|(name, _)| name).collect())
    };
    let (ours, apps) = (keys(ours)?, keys(apps)?);
    let lacking = |these: &[String], those: &[String]| -> Vec<String> {
        those
            .iter()
            .filter(|name| !these.contains(name))
            .cloned()
            .collect()
    };
    Some((lacking(&ours, &apps), lacking(&apps, &ours)))
}

/// A JSON value that keeps its objects' keys in the order they came in.
enum Ordered {
    Object(Vec<(String, Ordered)>),
    Array(Vec<Ordered>),
    Scalar(serde_json::Value),
}

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Ordered;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON value")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Ordered, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Ordered::Object(fields))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Ordered, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Ordered::Array(items))
            }

            fn visit_bool<E>(self, v: bool) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_str<E>(self, v: &str) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_string<E>(self, v: String) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_unit<E>(self) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(serde_json::Value::Null))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

impl Serialize for Ordered {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap, SerializeSeq};
        match self {
            Self::Object(fields) => {
                let mut map = serializer.serialize_map(Some(fields.len()))?;
                for (name, value) in fields {
                    map.serialize_entry(name, value)?;
                }
                map.end()
            }
            Self::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Self::Scalar(value) => value.serialize(serializer),
        }
    }
}

/// `__req` as the app writes it: base 36, lowercase.
fn base36(mut n: u32) -> String {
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

fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

fn encoded(pairs: &[(String, String)]) -> String {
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
mod tests {
    use snob_core::secret::Secret;

    use super::fixtures::{APP_RELAY, APP_ROUTES, app, page};
    use super::*;

    fn context<'a>(page: &'a PageValues, app: &'a mut AppCalls) -> Context<'a> {
        Context {
            page,
            app,
            csrf: Some("csrfTokenBBBBBBBBBBBBBBBBBBBBBBB"),
            claim: "0",
        }
    }

    const PROFILE: Operation = Operation::ProfilePage;
    const BY_PK: &str = r#"{"id":"2345678901"}"#;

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
        assert_eq!(query.field("doc_id"), Some("30276333305287704"));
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

    /// The gaps only the app's calls fill are the ones worth waiting for;
    /// the document's own values are there or never will be.
    #[test]
    fn only_the_apps_calls_are_waited_on() {
        for waits in [
            Missing::RELAY_CALL,
            Missing::ROUTE_CALL,
            Missing::WEB_SESSION,
            Missing::RELAY_TOKEN_SENT,
        ] {
            assert!(waits.waits_on_the_app(), "{waits}");
        }
        for now in [
            "the viewer",
            "SiteData",
            "LSD",
            "the Relay token",
            "the Bloks version",
        ] {
            assert!(!Missing(now).waits_on_the_app(), "{now}");
        }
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

    /// The keys each side's variables lack are named, in each side's order,
    /// and no value is.
    #[test]
    fn the_keys_each_side_lacks_are_names_only() {
        let (ours, apps) = keys_each_lacks(
            r#"{"id":"2345678901","render_surface":"PROFILE"}"#,
            r#"{"enable_integrity_filters":true,"id":"3456789012","app_flag":false}"#,
        )
        .unwrap();
        assert_eq!(ours, ["enable_integrity_filters", "app_flag"]);
        assert_eq!(apps, ["render_surface"]);
        let printed = format!("{ours:?}{apps:?}");
        for value in ["2345678901", "3456789012", "PROFILE", "true", "false"] {
            assert!(!printed.contains(value), "{printed}");
        }

        let (ours, apps) = keys_each_lacks(BY_PK, BY_PK).unwrap();
        assert!(ours.is_empty() && apps.is_empty());
        assert_eq!(keys_each_lacks(BY_PK, "[]"), None);
        assert_eq!(keys_each_lacks("not json", BY_PK), None);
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
        for operation in Operation::ALL.into_iter().filter(|op| {
            !op.armed_only() && !op.preloaded_only() && !op.write().is_some_and(Mutation::of_a_reel)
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

    const ORIGIN: &str = "https://www.instagram.com";
    const VIEWER: Pk = Pk::new(1_234_567_890);

    fn call(ask: Ask) -> Call {
        Call {
            ask,
            origin: ORIGIN.into(),
            referrer: "/someone/".into(),
            claim: "0".into(),
            cap: 1 << 20,
            timeout_ms: 30_000,
        }
    }

    fn query(operation: Operation, variables: &str) -> Ask {
        Ask::Query {
            operation,
            variables: variables.into(),
        }
    }

    fn write(mutation: Mutation) -> Ask {
        Ask::Write {
            mutation,
            variables: r#"{"target_user_id":"2345678901"}"#.into(),
            doc_id: "1000000000000003".into(),
            route: "comet.igweb.PolarisProfilePostsTabRoute".into(),
        }
    }

    /// Every ask that sends something, sent from the page as it was asked:
    /// on the origin, from the referrer, and past the allowlist.
    #[test]
    fn every_ask_that_sends_builds_a_request_the_allowlist_lets_out() {
        use crate::allowlist::refused;

        let pk = Pk::new(2_345_678_901);
        let asks = [
            query(PROFILE, BY_PK),
            query(Operation::HoverCard, r#"{"userID":"2345678901"}"#),
            query(Operation::ReelGallery, BY_PK),
            Ask::Rest {
                read: Rest::Followers(pk),
                query: vec![
                    ("count".into(), "12".into()),
                    ("search_surface".into(), "follow_list_page".into()),
                ],
            },
            Ask::Rest {
                read: Rest::MutualFollowers(pk),
                query: vec![("page_size".into(), "12".into())],
            },
            Ask::Pk {
                name: "someone".into(),
            },
            write(Mutation::Follow),
            write(Mutation::Unfollow),
        ];
        let (page, mut app) = (page(), app());
        for ask in asks {
            let endpoint = ask.endpoint();
            let request =
                build_call(&call(ask), &page, &mut app, VIEWER, &Seen::default()).unwrap();
            assert_eq!(refused(&request), None, "{endpoint}");
            let url = url::Url::parse(&request.url).unwrap();
            assert_eq!(url.path(), endpoint);
            assert_eq!(request.referrer, "https://www.instagram.com/someone/");
            assert!(!request.navigate);
        }
    }

    #[test]
    fn a_name_is_asked_as_its_route() {
        let (page, mut app) = (page(), app());
        let ask = Ask::Pk {
            name: "some.one_else".into(),
        };
        let request = build_call(&call(ask), &page, &mut app, VIEWER, &Seen::default()).unwrap();
        assert_eq!(
            request.url,
            "https://www.instagram.com/ajax/bulk-route-definitions/"
        );
        let body = request.body.unwrap();
        assert!(
            body.starts_with("route_urls%5B0%5D=%2Fsome.one_else%2F&routing_namespace="),
            "{body}"
        );
    }

    /// A write goes out under the number found for it, on the route it is
    /// made from.
    #[test]
    fn a_write_carries_its_doc_id_and_route() {
        let (page, mut app) = (page(), app());
        let request = build_call(
            &call(write(Mutation::Follow)),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        let form: Vec<(String, String)> =
            url::form_urlencoded::parse(request.body.unwrap().as_bytes())
                .into_owned()
                .collect();
        let field = |name: &str| {
            form.iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(form.len(), 29);
        assert_eq!(field("doc_id"), Some("1000000000000003"));
        assert_eq!(
            field("__crn"),
            Some("comet.igweb.PolarisProfilePostsTabRoute")
        );
        assert_eq!(
            field("fb_api_req_friendly_name"),
            Some("usePolarisFollowMutation")
        );
        assert_eq!(
            field("variables"),
            Some(r#"{"target_user_id":"2345678901"}"#)
        );
        assert_eq!(request.url, "https://www.instagram.com/api/graphql");
    }

    /// A write named as a query is refused where the intent is checked, and
    /// where it is built, whichever is reached: nothing builds it without
    /// the other.
    #[test]
    fn a_query_of_a_write_is_never_built() {
        for mutation in Mutation::ALL {
            let operation = Operation::of_write(mutation);
            let ask = query(operation, BY_PK);
            let (page, mut app) = (page(), app());
            let refused = build_call(
                &call(ask.clone()),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            );
            assert_eq!(
                refused.unwrap_err(),
                Unbuilt::NotAllowed("POST /api/graphql".into())
            );
            let before = app.next_req;
            let built = context(&page, &mut app).build(&ask, "/someone/", &Seen::default());
            assert_eq!(
                built.unwrap_err(),
                Unbuilt::NotAllowed("POST /api/graphql".into())
            );
            assert_eq!(app.next_req, before, "no number taken");
        }
    }

    /// What the tab answers itself is never a request.
    #[test]
    fn the_asks_the_tab_answers_are_not_built() {
        for ask in [
            Ask::Viewer,
            Ask::Tray,
            Ask::Document {
                path: "/someone/".into(),
            },
            Ask::Asset {
                url: "https://scontent.cdninstagram.com/v/a.jpg".into(),
            },
        ] {
            let (page, mut app) = (page(), app());
            let built = build_call(
                &call(ask.clone()),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            );
            assert!(matches!(built, Err(Unbuilt::NotAllowed(_))), "{ask:?}");
            let built = context(&page, &mut app).build(&ask, "/", &Seen::default());
            assert!(matches!(built, Err(Unbuilt::NotAllowed(_))), "{ask:?}");
        }
    }

    /// The profile query takes the app's own variables, flags and all,
    /// with only the id snob's; with none seen, the ask's.
    #[test]
    fn the_profile_query_copies_the_apps_variables_but_the_id() {
        let seen = r#"{"id":"1000000001","render_surface":"PROFILE","a_flag":true,"count":3,"nested":{"z":1,"a":[null,"x"]}}"#;
        let (page, mut app) = (page(), app());
        let request = build_call(
            &call(query(PROFILE, BY_PK)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(seen),
                doc_id: None,
                rest_token: None,
            },
        )
        .unwrap();
        let variables = |request: &PageRequest| {
            url::form_urlencoded::parse(request.body.as_deref().unwrap().as_bytes())
                .into_owned()
                .find(|(n, _)| n == "variables")
                .unwrap()
                .1
        };
        assert_eq!(
            variables(&request),
            r#"{"id":"2345678901","render_surface":"PROFILE","a_flag":true,"count":3,"nested":{"z":1,"a":[null,"x"]}}"#
        );

        let request = build_call(
            &call(query(PROFILE, BY_PK)),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(variables(&request), BY_PK);
        // A template that is not an object, or names no id, is not one.
        for seen in ["[1]", r#"{"userID":"1"}"#, "not json"] {
            let request = build_call(
                &call(query(PROFILE, BY_PK)),
                &page,
                &mut app,
                VIEWER,
                &Seen {
                    variables: Some(seen),
                    doc_id: None,
                    rest_token: None,
                },
            )
            .unwrap();
            assert_eq!(variables(&request), BY_PK, "{seen}");
        }
        // Another query keeps its own variables whatever was seen.
        let hover = r#"{"userID":"2345678901"}"#;
        let request = build_call(
            &call(query(Operation::HoverCard, hover)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(seen),
                doc_id: None,
                rest_token: None,
            },
        )
        .unwrap();
        assert_eq!(variables(&request), hover);
    }

    fn variables_of(request: &PageRequest) -> String {
        url::form_urlencoded::parse(request.body.as_deref().unwrap().as_bytes())
            .into_owned()
            .find(|(n, _)| n == "variables")
            .unwrap()
            .1
    }

    fn field_of(request: &PageRequest, name: &str) -> Option<String> {
        url::form_urlencoded::parse(request.body.as_deref().unwrap().as_bytes())
            .into_owned()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
    }

    /// Before the app has sent a query to copy, the profile query goes with
    /// the capture's nine variables (2026-11-13), in the app's order; once it
    /// has, its flags are the app's and only the id is snob's.
    #[test]
    fn the_profile_query_goes_with_the_apps_nine_variables() {
        let pk = Pk::new(2_345_678_901);
        let ours = profile_variables(pk);
        let keys: Vec<String> =
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&ours)
                .unwrap()
                .keys()
                .cloned()
                .collect();
        assert_eq!(keys.len(), 9);
        assert_eq!(
            ours,
            concat!(
                r#"{"enable_integrity_filters":true,"id":"2345678901","#,
                r#""__relay_internal__pv__PolarisCannesGuardianExperienceEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisCASB976ProfileEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisProfileInformTreatmentBannerEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisWebSchoolsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisProfileRingsGradientEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisRepostsConsumptionEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}"#
            )
        );

        let (page, mut app) = (page(), app());
        let request = build_call(
            &call(query(PROFILE, &ours)),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(variables_of(&request), ours);

        // The app's flags win, with its order, and the id stays the asked one.
        let theirs = r#"{"enable_integrity_filters":true,"id":"1","__relay_internal__pv__PolarisNewFlagrelayprovider":true}"#;
        let request = build_call(
            &call(query(PROFILE, &ours)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(theirs),
                doc_id: None,
                rest_token: None,
            },
        )
        .unwrap();
        assert_eq!(
            variables_of(&request),
            r#"{"enable_integrity_filters":true,"id":"2345678901","__relay_internal__pv__PolarisNewFlagrelayprovider":true}"#
        );
    }

    /// The gallery and the highlights page go with the viewer's flag, and
    /// copy the app's own flags as the profile query does: only the keys
    /// that say what is opened are snob's.
    #[test]
    fn the_viewers_queries_carry_their_flag_and_copy_the_apps() {
        let tray = vec!["2345678901".to_string(), "7".to_string()];
        let ours = reel_variables("2345678901", &tray);
        assert_eq!(
            ours,
            concat!(
                r#"{"initial_reel_id":"2345678901","reel_ids":["2345678901","7"],"first":3,"last":2,"#,
                r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true}"#
            )
        );
        let theirs = concat!(
            r#"{"initial_reel_id":"1","reel_ids":["1"],"first":4,"last":1,"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":false}"#
        );
        let (page, mut app) = (page(), app());
        for operation in [Operation::ReelGallery, Operation::HighlightsPage] {
            let request = build_call(
                &call(query(operation, &ours)),
                &page,
                &mut app,
                VIEWER,
                &Seen {
                    variables: Some(theirs),
                    doc_id: None,
                    rest_token: None,
                },
            )
            .unwrap();
            // The reel and the tray are asked ones, the window and the flag
            // the app's.
            assert_eq!(
                variables_of(&request),
                concat!(
                    r#"{"initial_reel_id":"2345678901","reel_ids":["2345678901","7"],"first":3,"last":2,"#,
                    r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":false}"#
                ),
                "{operation:?}"
            );
        }
        // Another operation's template is not this one's: the hover card
        // names a user, not a reel.
        let request = build_call(
            &call(query(Operation::HoverCard, r#"{"userID":"2345678901"}"#)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(theirs),
                doc_id: None,
                rest_token: None,
            },
        )
        .unwrap();
        assert_eq!(variables_of(&request), r#"{"userID":"2345678901"}"#);

        // The standalone reel, byte for byte the capture of 2026-11-21's,
        // takes the app's flag the same way.
        let ours = standalone_variables("2345678901");
        assert_eq!(
            ours,
            concat!(
                r#"{"reel_ids_arr":["2345678901"],"#,
                r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true}"#
            )
        );
        let theirs = concat!(
            r#"{"reel_ids_arr":["1"],"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":false}"#
        );
        let request = build_call(
            &call(query(Operation::ReelStandalone, &ours)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(theirs),
                doc_id: None,
                rest_token: None,
            },
        )
        .unwrap();
        assert_eq!(
            variables_of(&request),
            concat!(
                r#"{"reel_ids_arr":["2345678901"],"#,
                r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":false}"#
            )
        );
    }

    /// The story viewers' reads keep the page they were asked from, wherever
    /// the tab is: the app sends the gallery from the home page and the
    /// standalone reel from the profile whose ring was clicked. A profile's
    /// own query is made from where the tab is.
    #[test]
    fn the_story_viewers_reads_keep_the_page_they_were_asked_from() {
        let mut gallery = call(query(Operation::ReelGallery, BY_PK));
        gallery.referrer = "/".into();
        assert_eq!(made_from(&gallery, "/someone/").referrer, "/");
        let standalone = call(query(Operation::ReelStandalone, BY_PK));
        assert_eq!(made_from(&standalone, "/").referrer, "/someone/");
        let profile = call(query(PROFILE, BY_PK));
        assert_eq!(made_from(&profile, "/").referrer, "/");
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

    /// A document signed out, or served to another account, sends nothing
    /// as this one; one whose viewer was not read waits on nothing.
    #[test]
    fn a_page_not_logged_in_as_the_account_builds_nothing() {
        let ask = query(Operation::HoverCard, BY_PK);
        let mut signed_out = page();
        signed_out.viewer = None;
        signed_out.signed_out = true;
        let mut app = app();
        let before = app.next_req;
        assert_eq!(
            build_call(
                &call(ask.clone()),
                &signed_out,
                &mut app,
                VIEWER,
                &Seen::default()
            )
            .unwrap_err(),
            Unbuilt::LoggedOut
        );
        assert_eq!(
            build_call(
                &call(ask.clone()),
                &page(),
                &mut app,
                Pk::new(43),
                &Seen::default()
            )
            .unwrap_err(),
            Unbuilt::LoggedOut
        );
        let mut unread = page();
        unread.viewer = None;
        let missing =
            build_call(&call(ask), &unread, &mut app, VIEWER, &Seen::default()).unwrap_err();
        assert_eq!(missing, Unbuilt::Missing(Missing("the viewer")));
        assert!(!Missing("the viewer").waits_on_the_app());
        assert_eq!(app.next_req, before);
    }

    /// What the owner's socket carries reads back as it was written.
    #[test]
    fn asks_and_answers_read_back_as_written() {
        let pk = Pk::new(2_345_678_901);
        for ask in [
            Ask::Viewer,
            Ask::Tray,
            Ask::Pk {
                name: "someone".into(),
            },
            Ask::Document {
                path: "/someone/".into(),
            },
            Ask::Asset {
                url: "https://scontent.cdninstagram.com/v/a.jpg".into(),
            },
            query(Operation::HighlightsTray, BY_PK),
            Ask::Rest {
                read: Rest::Following(pk),
                query: vec![("count".into(), "12".into())],
            },
            write(Mutation::Unfollow),
        ] {
            let call = call(ask);
            let json = serde_json::to_string(&call).unwrap();
            assert_eq!(serde_json::from_str::<Call>(&json).unwrap(), call);
        }

        let answer = PageResponse {
            status: 200,
            body: "{}".into(),
            ..PageResponse::default()
        };
        let told = [
            Told::Answer(answer.clone()),
            Told::Viewer(page().viewer.unwrap()),
            Told::Tray(Some(vec!["1".into(), "2".into()])),
            Told::Tray(None),
            Told::Pk {
                answer: answer.clone(),
                pk: RouteAnswer::Pk(pk),
            },
            Told::Pk {
                answer: answer.clone(),
                pk: RouteAnswer::NoProfile,
            },
            Told::Document {
                answer: answer.clone(),
                bundles: vec!["https://static.cdninstagram.com/rsrc.php/a.js".into()],
            },
            Told::Asset(answer),
        ];
        for told in told {
            let json = serde_json::to_string(&told).unwrap();
            let back: Told = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), json);
        }
    }

    /// Two reels a clips answer served, with invented pks.
    fn served() -> crate::model::clips::Connection {
        crate::model::clips::Connection::read(concat!(
            r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{"edges":["#,
            r#"{"node":{"media":{"pk":"3100000000000000011","code":"DAbCdEfGhIj","product_type":"clips"}}},"#,
            r#"{"node":{"media":{"pk":"3100000000000000012","code":"DAbCdEfGhIk","product_type":"clips"}}}"#,
            r#"],"page_info":{"end_cursor":"QVFI\u002binvented==","has_next_page":true}}}}"#
        ))
        .unwrap()
    }

    fn reels_call(ask: Ask, referrer: &str) -> Call {
        Call {
            referrer: referrer.into(),
            ..call(ask)
        }
    }

    /// A reel served with an invented tracking token, as a like names it.
    fn liked_reel() -> crate::model::clips::LikedReel {
        crate::model::clips::Connection::read(concat!(
            r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{"edges":["#,
            r#"{"node":{"media":{"pk":"3100000000000000011","code":"DAbCdEfGhIj","product_type":"clips","organic_tracking_token":"invented-token"}}}"#,
            r#"],"page_info":{"end_cursor":"c","has_next_page":true}}}}"#
        ))
        .unwrap()
        .items[0]
        .liked()
        .unwrap()
    }

    /// The like's ask, as `IgClient::like_from_the_page` makes it.
    fn like_ask(mutation: Mutation) -> Ask {
        let reel = liked_reel();
        Ask::Write {
            mutation,
            variables: graphql::variables(mutation, graphql::Target::Reel(&reel)).unwrap(),
            doc_id: mutation.seed_doc_id().into(),
            route: mutation.route().into(),
        }
    }

    /// A like and its undo go out from the reel's address under the reels
    /// feed's route, as the web's "for you" sends them: the page's actor,
    /// the document's count of mutations from 1, the like alone naming its
    /// container, and the reels tab's alone.
    #[test]
    fn a_like_is_built_as_the_web_sends_it() {
        let (page, mut app) = (page(), app());
        let from = "/reels/DAbCdEfGhIj/";
        let mut built = Vec::new();
        for mutation in [Mutation::LikeReel, Mutation::UnlikeReel] {
            let call = reels_call(like_ask(mutation), from);
            assert_eq!(call.ask.tab(), Tab::Reels);
            assert_eq!(
                call.ask.liked(),
                Some(MediaPk::new(3_100_000_000_000_000_011))
            );
            let request = build_call(&call, &page, &mut app, VIEWER, &Seen::default()).unwrap();
            assert_eq!(
                field_of(&request, "fb_api_req_friendly_name").as_deref(),
                Some(mutation.friendly_name())
            );
            assert_eq!(
                field_of(&request, "doc_id").as_deref(),
                Some(mutation.seed_doc_id())
            );
            assert_eq!(field_of(&request, "__crn").as_deref(), Some(CLIPS_ROUTE));
            assert_eq!(
                field_of(&request, "av").as_deref(),
                Some("17841400000000001")
            );
            assert_eq!(request.referrer, format!("{ORIGIN}{from}"));
            let found = Rediscovered::default();
            assert_eq!(allowlist::refused_from(Tab::Reels, &request, &found), None);
            assert!(allowlist::refused_from(Tab::Account, &request, &found).is_some());
            built.push(variables_of(&request));
        }
        assert_eq!(
            built,
            [
                r#"{"input":{"actor_id":"17841400000000001","client_mutation_id":"1","container_module":"reels_tab","media_id":"3100000000000000011","tracking_token":"invented-token"}}"#,
                r#"{"input":{"actor_id":"17841400000000001","client_mutation_id":"2","media_id":"3100000000000000011","tracking_token":"invented-token"}}"#,
            ]
        );
        // Another document counts from 1 again.
        let mut fresh = fixtures::app();
        let again = build_call(
            &reels_call(like_ask(Mutation::LikeReel), from),
            &page,
            &mut fresh,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert!(variables_of(&again).contains(r#""client_mutation_id":"1""#));
    }

    /// A like is asked in its asked half's form under its own route alone:
    /// a half naming an actor, another key, the unlike's half for a like or
    /// a follow's route is refused where the intent is checked, nothing
    /// built and no count taken.
    #[test]
    fn a_like_asked_otherwise_is_refused_before_it_is_built() {
        let (page, mut app) = (page(), app());
        let half = |mutation| match like_ask(mutation) {
            Ask::Write { variables, .. } => variables,
            _ => unreachable!(),
        };
        let asked = |mutation, variables: String, route: &str| Ask::Write {
            mutation,
            variables,
            doc_id: Mutation::LikeReel.seed_doc_id().into(),
            route: route.into(),
        };
        let whole =
            graphql::with_the_actor(Mutation::LikeReel, &half(Mutation::LikeReel), "1", 1).unwrap();
        for refused in [
            asked(Mutation::LikeReel, whole, CLIPS_ROUTE),
            asked(Mutation::LikeReel, half(Mutation::UnlikeReel), CLIPS_ROUTE),
            asked(Mutation::UnlikeReel, half(Mutation::LikeReel), CLIPS_ROUTE),
            asked(Mutation::LikeReel, half(Mutation::LikeReel), PROFILE_ROUTE),
            asked(
                Mutation::LikeReel,
                half(Mutation::LikeReel).replace(r#""media_id""#, r#""extra":"1","media_id""#),
                CLIPS_ROUTE,
            ),
            asked(
                Mutation::LikeReel,
                r#"{"target_user_id":"7"}"#.into(),
                CLIPS_ROUTE,
            ),
        ] {
            assert!(allowlist::refused_ask(&refused).is_some(), "{refused:?}");
            let call = reels_call(refused, "/reels/DAbCdEfGhIj/");
            assert!(build_call(&call, &page, &mut app, VIEWER, &Seen::default()).is_err());
        }
        assert_eq!(app.mutations, 0, "no count taken");
    }

    /// The feed's container goes out from the page being left with the
    /// recorded variables; a page from the reel current, under the feed's
    /// route; the navigation to `/reels/` from `/reels/`.
    #[test]
    fn the_feeds_calls_are_built_as_the_app_sends_them() {
        let (page, mut app) = (page(), app());
        let home = build_call(
            &reels_call(clips_home(), "/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(
            field_of(&home, "fb_api_req_friendly_name").as_deref(),
            Some("PolarisClipsTabDesktopContainerQuery")
        );
        assert_eq!(
            field_of(&home, "doc_id").as_deref(),
            Some("29389886087287073")
        );
        assert_eq!(field_of(&home, "__crn").as_deref(), Some(FEED_ROUTE));
        assert_eq!(home.referrer, "https://www.instagram.com/");
        assert_eq!(
            variables_of(&home),
            concat!(
                r#"{"data":{"container_module":"clips_tab_desktop_page"},"first":2,"useChannelsPagination":false,"#,
                r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}"#
            )
        );

        let feed = served();
        let first = feed.items[0].served();
        let second = feed.items[1].served();
        let cursor = feed.end_cursor.as_ref().unwrap();
        let next = build_call(
            &reels_call(
                clips_page(cursor, &[first, second, first]),
                "/reels/DAbCdEfGhIk/",
            ),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(
            field_of(&next, "doc_id").as_deref(),
            Some("40197976026515010")
        );
        assert_eq!(field_of(&next, "__crn").as_deref(), Some(CLIPS_ROUTE));
        assert_eq!(
            next.referrer,
            "https://www.instagram.com/reels/DAbCdEfGhIk/"
        );
        let list = serde_json::Value::from(SEEN_REELS);
        assert_eq!(
            variables_of(&next),
            format!(
                concat!(
                    r#"{{"after":"QVFI+invented==","before":null,"data":{{"container_module":"clips_tab_desktop_page","#,
                    r#"{}:"[{{\"id\":\"3100000000000000011\"}},{{\"id\":\"3100000000000000012\"}}]"}},"#,
                    r#""first":10,"last":null,"#,
                    r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
                    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                    r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}}"#
                ),
                list
            ),
            "the cursor as it came, each reel once, at its first"
        );

        let navigation = build_call(
            &reels_call(reels_navigation(), "/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(navigation.url, "https://www.instagram.com/ajax/navigation/");
        assert_eq!(
            field_of(&navigation, "route_url").as_deref(),
            Some("/reels/")
        );
        assert_eq!(field_of(&navigation, "__crn").as_deref(), Some(CLIPS_ROUTE));
        assert_eq!(navigation.referrer, "https://www.instagram.com/reels/");

        let info = build_call(
            &reels_call(reel_info(first), "/reels/DAbCdEfGhIj/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(
            info.url,
            "https://www.instagram.com/api/v1/media/3100000000000000011/info/"
        );
        assert_eq!(info.method, Method::Get);
    }

    /// The feed's calls are the reels tab's: what the account's tab would
    /// send of them is refused, and a query of them is never built.
    #[test]
    fn the_feeds_calls_are_the_reels_tabs_alone() {
        use crate::allowlist::{refused, refused_from};

        let (page, mut app) = (page(), app());
        let feed = served();
        let cursor = feed.end_cursor.as_ref().unwrap();
        for (ask, referrer) in [
            (clips_home(), "/"),
            (
                clips_page(cursor, &[feed.items[0].served()]),
                "/reels/DAbCdEfGhIj/",
            ),
            (reels_navigation(), "/"),
        ] {
            assert_eq!(ask.tab(), Tab::Reels);
            let request = build_call(
                &reels_call(ask, referrer),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            )
            .unwrap();
            assert_eq!(
                refused_from(Tab::Reels, &request, &Rediscovered::default()),
                None
            );
            assert!(refused(&request).is_some(), "{}", request.url);
        }
        for operation in [
            Operation::ClipsHome,
            Operation::ClipsHomePage,
            Operation::ClipsSeedMedia,
        ] {
            let built = build_call(
                &call(query(operation, &clips_home_variables())),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            );
            assert!(
                matches!(built, Err(Unbuilt::NotAllowed(_))),
                "{operation:?}"
            );
        }
        assert_eq!(query(PROFILE, BY_PK).tab(), Tab::Account);
    }

    /// A page that names no reel, or one cut past what a page may name, is
    /// not built: the allowlist holds the list to its recorded form.
    #[test]
    fn a_page_naming_no_reel_is_not_built() {
        let (page, mut app) = (page(), app());
        let feed = served();
        let cursor = feed.end_cursor.as_ref().unwrap();
        let built = build_call(
            &reels_call(clips_page(cursor, &[]), "/reels/DAbCdEfGhIj/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        );
        assert!(matches!(built, Err(Unbuilt::NotAllowed(_))), "{built:?}");
    }

    /// A served reel's four comment calls go out as the reels surface sent
    /// every one of 2026-11-21: from the reel's address, under the reels
    /// route, by their pinned numbers, the cursor handed back as it came;
    /// the reels tab's alone, and never built as a query.
    #[test]
    fn a_reels_comment_calls_are_built_as_the_reels_surface_sends_them() {
        use crate::allowlist::{refused, refused_from};
        use crate::model::comments::CommentsPage;

        let (page, mut app) = (page(), app());
        let feed = served();
        let reel = feed.items[0].served();
        let cursor = CommentsPage::read_comments(concat!(
            r#"{"data":{"comments_media":{"comments_connection":{"edges":[],"#,
            r#""page_info":{"end_cursor":"{\"server_cursor\":\"QVFI+invented==\"}","has_next_page":true}}}}}"#
        ))
        .unwrap()
        .end_cursor
        .unwrap();
        let comment = CommentPk::parse("18000000000000001").unwrap();
        let flags = concat!(
            r#""__relay_internal__pv__PolarisIsMobileWebrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisLikedByAuthorBadgeEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisIsLoggedInrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisPinnedCommentsEnabledrelayprovider":false}"#
        );
        for (ask, name, doc_id, variables) in [
            (
                reel_comments_header(reel),
                "PolarisClipsDesktopCommentsPopoverQuery",
                "39609627958651343",
                concat!(
                    r#"{"media_id":"3100000000000000011","#,
                    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false}"#
                )
                .to_string(),
            ),
            (
                reel_comments(reel),
                "PolarisPostCommentsContainerQuery",
                "28967752479583802",
                format!(r#"{{"media_id":"3100000000000000011",{flags}"#),
            ),
            (
                reel_comments_after(reel, &cursor),
                "PolarisPostCommentsPaginationQuery",
                "29250323357962155",
                format!(
                    concat!(
                        r#"{{"after":"{{\"server_cursor\":\"QVFI+invented==\"}}","first":10,"is_mobile_web":false,"#,
                        r#""liked_by_author_badge_enabled":false,"media_id":"3100000000000000011","sort_order":"popular",{}"#
                    ),
                    flags
                ),
            ),
            (
                reel_replies(reel, comment),
                "PolarisPostChildCommentsQuery",
                "29474154138887404",
                concat!(
                    r#"{"after":null,"before":null,"parent_comment_id":"18000000000000001","first":null,"last":null,"#,
                    r#""__relay_internal__pv__PolarisIsLoggedInrelayprovider":true,"#,
                    r#""__relay_internal__pv__PolarisLikedByAuthorBadgeEnabledrelayprovider":false,"#,
                    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                    r#""__relay_internal__pv__PolarisPinnedCommentsEnabledrelayprovider":false}"#
                )
                .to_string(),
            ),
        ] {
            assert_eq!(ask.tab(), Tab::Reels);
            let request = build_call(
                &reels_call(ask, "/reels/DAbCdEfGhIj/"),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            )
            .unwrap();
            assert_eq!(
                field_of(&request, "fb_api_req_friendly_name").as_deref(),
                Some(name)
            );
            assert_eq!(field_of(&request, "doc_id").as_deref(), Some(doc_id));
            assert_eq!(field_of(&request, "__crn").as_deref(), Some(CLIPS_ROUTE));
            assert_eq!(
                request.referrer,
                "https://www.instagram.com/reels/DAbCdEfGhIj/"
            );
            assert_eq!(variables_of(&request), variables, "{name}");
            assert_eq!(
                refused_from(Tab::Reels, &request, &Rediscovered::default()),
                None,
                "{name}"
            );
            assert!(refused(&request).is_some(), "{name} from the account's tab");
        }
        for operation in [
            Operation::ReelCommentsHeader,
            Operation::ReelComments,
            Operation::ReelCommentsPage,
            Operation::ReelReplies,
        ] {
            let built = build_call(
                &call(query(operation, r#"{"media_id":"3100000000000000011"}"#)),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            );
            assert!(
                matches!(built, Err(Unbuilt::NotAllowed(_))),
                "{operation:?}"
            );
        }
    }

    /// The play report of a served reel goes as every recorded one went
    /// (56 of 56, 2026-11-22): `d`, then the page's 23 fields in their order,
    /// `__crn` the feed's route; the headers of a route call, the entry nonce
    /// the app's last; no CSRF token, app id or operation's name; from the
    /// reel's address, the reels tab's alone.
    #[test]
    fn a_play_report_is_built_as_the_web_sends_it() {
        use crate::allowlist::{refused, refused_from};

        let page = page();
        let mut app = AppCalls::default();
        app.saw_with(
            "/api/graphql",
            APP_RELAY,
            &[("X-FB-Entry-Nonce".into(), "AbCd1234".into())],
        );
        let feed = served();
        let start = PlayStart {
            muted: true,
            start_ms: 2,
            played_ms: 0,
        };
        let ask = played(feed.items[1].served(), start, PlayId::of([0xab; 8]));
        assert_eq!(ask.tab(), Tab::Reels);
        assert_eq!(ask.endpoint(), UNIFIED_CVC);
        let report = build_call(
            &reels_call(ask, "/reels/DAbCdEfGhIk/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(report.method, Method::Post);
        assert_eq!(
            report.url,
            format!("https://www.instagram.com{UNIFIED_CVC}")
        );
        assert_eq!(
            report.referrer,
            "https://www.instagram.com/reels/DAbCdEfGhIk/"
        );
        let form: Vec<(String, String)> =
            url::form_urlencoded::parse(report.body.as_deref().unwrap().as_bytes())
                .into_owned()
                .collect();
        let names: Vec<&str> = form.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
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
            ]
        );
        assert_eq!(
            field_of(&report, "d").as_deref(),
            Some(concat!(
                r#"{"pps":null,"ps":{"m":true,"pf":0,"s":"playing","sa":2},"#,
                r#""si":"fabababababababab","so":"inline::inline","vi":"3100000000000000012"}"#
            ))
        );
        for (name, value) in [
            ("__d", "www"),
            ("__user", "0"),
            ("__a", "1"),
            ("__req", "d"),
            ("__comet_req", "7"),
            ("fb_dtsg", "relay:token"),
            ("lsd", "lsdTokenAAAAAAAAAAAAAA"),
            ("__crn", CLIPS_ROUTE),
        ] {
            assert_eq!(field_of(&report, name).as_deref(), Some(value), "{name}");
        }
        let headers: Vec<&str> = report.headers.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            headers,
            [
                "X-FB-LSD",
                "X-IG-D",
                "X-ASBD-ID",
                "X-IG-Max-Touch-Points",
                "Content-Type",
                "X-FB-Entry-Nonce"
            ]
        );
        assert!(
            report
                .headers
                .iter()
                .any(|(n, v)| n == "X-FB-Entry-Nonce" && v == "AbCd1234")
        );
        assert_eq!(
            refused_from(Tab::Reels, &report, &Rediscovered::default()),
            None
        );
        assert_eq!(
            refused(&report).as_deref(),
            Some(format!("POST {UNIFIED_CVC}").as_str()),
            "the account's tab sends none"
        );
    }

    /// Until the app has sent a Relay call on the document, whose state a
    /// report copies, none is built; nothing is made up.
    #[test]
    fn a_play_report_waits_for_the_apps_own_relay_call() {
        let page = page();
        let mut app = AppCalls::default();
        let feed = served();
        let start = PlayStart {
            muted: true,
            start_ms: 0,
            played_ms: 0,
        };
        let built = build_call(
            &reels_call(
                played(feed.items[0].served(), start, PlayId::of([1; 8])),
                "/reels/DAbCdEfGhIj/",
            ),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        );
        assert!(
            matches!(&built, Err(Unbuilt::Missing(missing)) if *missing == Missing::RELAY_CALL),
            "{built:?}"
        );
    }

    /// A play id is `f` and sixteen lowercase hex characters, whatever bytes
    /// it is drawn from, and names nothing in its `Debug`.
    #[test]
    fn a_play_id_is_f_and_sixteen_lowercase_hex_characters() {
        for bytes in [[0; 8], [0xff; 8], [0x0f, 0xa0, 1, 2, 3, 4, 5, 6]] {
            let id = PlayId::of(bytes);
            assert!(PlayId::holds(id.as_str()), "{}", id.as_str());
            assert_eq!(format!("{id:?}"), "PlayId(<hidden>)");
        }
        assert_eq!(PlayId::of([0x0f; 8]).as_str(), "f0f0f0f0f0f0f0f0f");
        for wrong in [
            "",
            "f",
            "f0123456789abcde",
            "f0123456789abcdef0",
            "F0123456789abcdef",
            "f0123456789ABCDEF",
            "g0123456789abcdef",
            "f0123456789abcdeg",
            "fø23456789abcdef",
        ] {
            assert!(!PlayId::holds(wrong), "{wrong}");
        }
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
        let missing = super::tests::context(&page, &mut cold).navigation("/someone/");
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

    /// Both are asked by intent, and an intent the tab cannot fill sends
    /// nothing: the token comes from what the app sent, through [`Seen`].
    #[test]
    fn the_list_asks_are_built_from_the_intent() {
        let (page, mut app) = (page(), app());
        let navigation = Ask::Navigation {
            route: "/someone/".into(),
        };
        let request =
            build_call(&call(navigation), &page, &mut app, VIEWER, &Seen::default()).unwrap();
        assert_eq!(request.url, "https://www.instagram.com/ajax/navigation/");
        assert_eq!(request.referrer, "https://www.instagram.com/someone/");

        let statuses = Ask::Statuses {
            pks: vec![Pk::new(7)],
        };
        let unbuilt = build_call(
            &call(statuses.clone()),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        );
        assert_eq!(
            unbuilt.unwrap_err(),
            Unbuilt::Missing(Missing::REST_TOKEN_SENT)
        );
        let seen = Seen {
            rest_token: Some("rest:token"),
            ..Seen::default()
        };
        let request = build_call(&call(statuses), &page, &mut app, VIEWER, &seen).unwrap();
        assert_eq!(
            request.url,
            "https://www.instagram.com/api/v1/friendships/show_many/"
        );
        assert_eq!(request.referrer, "https://www.instagram.com/someone/");
        assert!(allowlist::refused(&request).is_none());

        // A route snob does not read from is refused before it is built.
        let elsewhere = Ask::Navigation {
            route: "/stories/someone/".into(),
        };
        let refused = build_call(&call(elsewhere), &page, &mut app, VIEWER, &Seen::default());
        assert!(matches!(refused, Err(Unbuilt::NotAllowed(_))));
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

    /// The tabs' variables are the capture's (2026-11-14, the same keys on
    /// 2026-11-13), key for key and in their order, with only the pk and
    /// the cursor made snob's.
    #[test]
    fn the_tabs_variables_are_the_apps() {
        let pk = Pk::new(2_345_678_901);
        let drama = r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true"#;
        let seo = r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false"#;
        let data = r#"{"include_feed_video":true,"page_size":12,"target_user_id":"2345678901"}"#;
        assert_eq!(
            reels_variables(pk),
            format!(r#"{{"data":{data},"user_id":"2345678901",{drama}}}"#)
        );
        assert_eq!(
            reels_page_variables(pk, "AQHT\"x"),
            format!(r#"{{"after":"AQHT\"x","data":{data},"first":5,"id":"2345678901",{drama}}}"#)
        );
        assert_eq!(
            tagged_variables(pk),
            format!(r#"{{"count":12,"user_id":"2345678901",{drama},{seo}}}"#)
        );
        assert_eq!(
            tagged_page_variables(pk, "3807824420233075826"),
            format!(
                r#"{{"after":"3807824420233075826","before":null,"count":12,"first":12,"last":null,"user_id":"2345678901",{drama},{seo}}}"#
            )
        );
        assert_eq!(
            reposts_variables(pk),
            format!(r#"{{"user_id":"2345678901",{drama},{seo}}}"#)
        );
        assert_eq!(
            reposts_page_variables(pk, "AQHT-x"),
            format!(r#"{{"max_id":"AQHT-x","id":"2345678901",{drama},{seo}}}"#)
        );
        // Every one names what it asks by the first of its asked keys, as
        // a call that vouches for a moved number must.
        for (operation, variables) in [
            (Operation::ProfileReels, reels_variables(pk)),
            (Operation::ProfileReelsPage, reels_page_variables(pk, "a")),
            (Operation::ProfileTagged, tagged_variables(pk)),
            (Operation::ProfileTaggedPage, tagged_page_variables(pk, "1")),
            (Operation::ProfileReposts, reposts_variables(pk)),
            (
                Operation::ProfileRepostsPage,
                reposts_page_variables(pk, "a"),
            ),
        ] {
            let parsed: serde_json::Value = serde_json::from_str(&variables).unwrap();
            for key in operation.asked_keys() {
                assert!(parsed.get(key).is_some(), "{operation:?} {key}");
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

    /// The grid's variables are the capture's (2026-11-21), key for key and
    /// in their order, with only the name and the cursor made snob's.
    #[test]
    fn the_grids_variables_are_the_apps() {
        assert_eq!(
            posts_variables("some.one"),
            concat!(
                r#"{"data":{"count":12,"include_reel_media_seen_timestamp":true,"#,
                r#""include_relationship_info":true,"latest_besties_reel_media":true,"#,
                r#""latest_reel_media":true},"username":"some.one","#,
                r#""__relay_internal__pv__PolarisMultiCaptionCarouselEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisProductTagIndicatorEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false}"#
            )
        );
        let page: serde_json::Value =
            serde_json::from_str(&posts_page_variables("some.one", "AQH\"x")).unwrap();
        assert_eq!(page["after"], "AQH\"x");
        assert_eq!(page["first"], 12);
        assert_eq!(page["username"], "some.one");
        assert_eq!(page["data"]["count"], 12);
        let keys: Vec<String> = keys_each_lacks("{}", &posts_page_variables("a", "b"))
            .unwrap()
            .0;
        assert_eq!(
            keys,
            [
                "after",
                "before",
                "data",
                "first",
                "include_multi_captions",
                "last",
                "username",
                "__relay_internal__pv__PolarisMultiCaptionCarouselEnabledrelayprovider",
                "__relay_internal__pv__PolarisShortDramaEnabledrelayprovider",
                "__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider",
                "__relay_internal__pv__PolarisProductTagIndicatorEnabledrelayprovider",
                "__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider",
                "__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider"
            ]
        );
    }
}
